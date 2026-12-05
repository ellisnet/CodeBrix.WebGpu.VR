//! The `led-sync-trace` subcommand: what each controller's LED sync loop did in a live
//! session, reconstructed offline from what was sent to the controllers. For a recording
//! that has no history of the loops' own (`NAME-sync.txt`,
//! `codebrix_hmd_tracking::sync_timeline`, which `led-check` writes), and as an
//! independent check of one that has.
//!
//! What is exact and what is estimated:
//!
//! * the **intensity** of every timesync is read straight out of the packet (bits of
//!   bytes 2 and 3, `codebrix_hmd_wmr::controller::led::decode_timesync`): exact;
//! * the **offset** is not in the packet: the packet carries the named frame's time in
//!   the controller's clock plus the offset. The driver (`LedSyncDriver`) is replayed
//!   over the controller's recorded input reports, each report taken as one read (live, a read can
//!   hold several reports; the host time of the read is then that of its last report),
//!   with the frame anchors rebuilt from the recording's frame sets exactly as live
//!   (`LedSync::note_frame_set`). The replay gives the controller clock the driver used
//!   and the frame it named; the packet's time minus that frame's time is the offset,
//!   taken modulo the 33.3 ms anchor period (a misnamed cycle cannot show). Checked on
//!   the Samsung HMD Odyssey's controllers over the re-run steps of a `led-check`
//!   session, where the script set the offsets (known exactly): the reconstructed offsets
//!   agreed with those set to within about 5 us (for example -3900, -2711, -1962 for
//!   -3900, -2711, -1961);
//! * the controller's own **LED sync status** (status report payload bytes 38 to 43,
//!   `codebrix_hmd_wmr::controller::protocol::LedSyncStatus`) is written per report as decoded.
//!
//! Output: a printed timeline (per hand, every offset change of more than
//! [`OFFSET_STEP_US`], the intensity range in between, the recording's notes), and with
//! `--csv FILE` every timesync (`host_ns,hand,intensity,offset_us,ts_ctr,flags,clock_ns`)
//! and with `--status-csv FILE` every status report's sync bytes.
//!
//! How to read the timeline: a controller whose loop found its plateau shows one long
//! stretch at one offset (on the Odyssey's controllers near -3.5 ms) with the intensity
//! moving within it; a loop that lost the LEDs shows stretches stepping through the
//! frame period (the sweep) and the intensity climbing towards 399. The status bytes
//! echo what the controller adopted, not where its pulse is: the "not synced" count says
//! whether the controller followed the timesyncs at all, nothing about whether its LEDs
//! fell into the exposures (`codebrix_hmd_wmr::controller::release` records a case where
//! those bytes and the ring's real state disagreed).
//!
//! `led-sync-shadow` (the second half of this file) answers a different question
//! offline: how a changed LED sync loop WOULD have behaved over the same recording. It
//! runs this build's loops over the observations `led-eval --sync-csv` wrote, with the
//! profile's measured pulse shape standing in for the LEDs' response to a different
//! offset, and prints per window the share of frames the loop's offset would have put on
//! the plateau, in the dim tail or in the dark, against the same for the offsets used
//! live. A better loop shows more "on plateau" and less "dark" than live; the figures are
//! a model's, to compare loop versions, not a measurement.
//!
//! The arithmetic assumes the Samsung HMD Odyssey's cycle (a 33.3 ms anchor period of
//! three 11.1 ms frame periods: the `/ 3.0` in [`reconstruct`] and the fixed 11 111 us
//! of `wrap_frame`), which the LED sync itself also requires.
use std::fs;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};

use codebrix_hmd_core::{CameraFrameKind, ControllerEvent, Hand, HmdResult};
use codebrix_hmd_record::SensorEvent;
use codebrix_hmd_record::recording::Recording;
use codebrix_hmd_tracking::led_session::{CHECK_NOTE_PREFIX, NOTE_PREFIX};
use codebrix_hmd_tracking::led_sync::{LedSync, LedSyncSettings};
use codebrix_hmd_wmr::controller::ReportDecoder;
use codebrix_hmd_wmr::controller::led::{LedSyncDriver, decode_timesync, next_timesync_us};
use codebrix_hmd_wmr::controller::protocol::{IMU_ON_COMMAND, OgInputReport};

/// An offset change smaller than this is taken for clock noise of the reconstruction,
/// microseconds. Chosen: the loop moves the offset by its probe step (250 us) or its
/// sweep step (1250 us), while the reconstruction's noise is a few microseconds (module
/// documentation) and the controllers' adopted times scatter by a few tens of
/// microseconds (two development sessions of the Odyssey's controllers: 10th to 90th
/// percentile -24 to +37 us). A
/// centring can move the offset by less than this; such a change merges into the
/// stretch printed.
pub const OFFSET_STEP_US: i64 = 120;

/// Options of `led-sync-trace`.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncTraceOptions {
    dir: PathBuf,
    controllers: Option<PathBuf>,
    csv: Option<PathBuf>,
    status_csv: Option<PathBuf>,
}

impl SyncTraceOptions {
    /// Parses `DIR [--controllers FILE] [--csv FILE] [--status-csv FILE]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut o = SyncTraceOptions { dir: PathBuf::new(), controllers: None, csv: None, status_csv: None };
        let mut dir = None;
        let mut it = args.iter();
        while let Some(&arg) = it.next() {
            let mut value = |n: &str| it.next().copied().ok_or_else(|| format!("{n} needs a value"));
            match arg {
                "--controllers" => o.controllers = Some(PathBuf::from(value(arg)?)),
                "--csv" => o.csv = Some(PathBuf::from(value(arg)?)),
                "--status-csv" => o.status_csv = Some(PathBuf::from(value(arg)?)),
                flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
                d => dir = Some(PathBuf::from(d)),
            }
        }
        o.dir = dir.ok_or("led-sync-trace needs the recording directory")?;
        Ok(o)
    }
}

/// One timesync sent, as reconstructed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SentTimesync {
    /// Host time it was written, ns.
    pub host_ns: u64,
    /// 0 left, 1 right.
    pub hand: usize,
    /// Intensity (exact).
    pub intensity: u16,
    /// Offset (reconstructed), microseconds.
    pub offset_us: i64,
    /// Timesync counter, 0 to 3 (exact).
    pub ts_ctr: u8,
    /// LED train type, the packet's flags (exact).
    pub flags: u8,
    /// The replayed controller-minus-host clock, ns.
    pub clock_ns: f64,
}

/// One status report's LED sync bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatusSample {
    /// Host time it was read, ns.
    pub host_ns: u64,
    /// 0 left, 1 right.
    pub hand: usize,
    /// The decoded bytes 38 to 43.
    pub status: codebrix_hmd_wmr::controller::protocol::LedSyncStatus,
    /// The report's own timestamp, 100 ns ticks.
    pub report_ticks: u32,
    /// The time in bytes 40 to 43, mapped to host time with the replayed clock, as a
    /// phase within the camera frame period after the newest anchor frame's exposure
    /// middle, microseconds (-5556 to 5556). For analysis only (what the time means is
    /// inferred, see `LedSyncStatus`).
    pub phase_us: Option<f64>,
}

/// What [`reconstruct`] found.
#[derive(Debug, Clone, Default)]
pub struct SyncTrace {
    /// Every timesync, in time order.
    pub sent: Vec<SentTimesync>,
    /// Every status report's sync bytes.
    pub status: Vec<StatusSample>,
    /// The recording's notes (host ns, text).
    pub notes: Vec<(u64, String)>,
    /// Host time of each controller's start (the motion-on command), per hand.
    pub starts: [Vec<u64>; 2],
}

impl SyncTrace {
    /// The newest timesync of `hand` sent at or before `host_ns`.
    pub fn in_effect(&self, hand: usize, host_ns: u64) -> Option<&SentTimesync> {
        // (Sorted by time; a binary search over all, then back to the hand's.)
        let k = self.sent.partition_point(|s| s.host_ns <= host_ns);
        self.sent[..k].iter().rev().find(|s| s.hand == hand)
    }
}

enum Item {
    Frame(CameraFrameKind, u64, u64),
    Line(usize, bool, Vec<u8>),
    Note(String),
}

/// Reads the recording's frame sets and notes and the controllers' report file, and
/// replays the driver (see the module documentation).
pub fn reconstruct(dir: &Path, controllers: &Path) -> HmdResult<SyncTrace> {
    let mut items: Vec<(u64, u64, Item)> = Vec::new();
    let mut order = 0u64;
    let recording = Recording::open(dir, crate::profile::for_recordings()?.as_ref())?;
    let decoding = codebrix_hmd_wmr::controller::models::controller_decoding(&recording.header.source.profile)?;
    let mut events = recording.events()?;
    while let Some(event) = events.next_event()? {
        match &event {
            SensorEvent::Frames(set) => {
                if let (Some(kind), Some(first)) = (set.kind(), set.frames.first()) {
                    order += 1;
                    items.push((set.host_delivered_ns, order, Item::Frame(kind, set.sequence, first.host_exposure_midpoint_ns)));
                }
            }
            SensorEvent::Note(n) => {
                order += 1;
                items.push((n.host_ns, order, Item::Note(n.text.clone())));
            }
            _ => {}
        }
    }
    for line in BufReader::new(fs::File::open(controllers)?).lines() {
        let line = line?;
        if line.starts_with('#') {
            continue;
        }
        let mut f = line.split_whitespace();
        let (Some(host), Some(label), Some(direction), Some(_)) = (f.next(), f.next(), f.next(), f.next()) else { continue };
        let hand = match label {
            "Left" => 0,
            "Right" => 1,
            _ => continue,
        };
        let (Ok(host), Ok(bytes)) = (host.parse::<u64>(), f.map(|b| u8::from_str_radix(b, 16)).collect::<Result<Vec<u8>, _>>()) else { continue };
        order += 1;
        items.push((host, order, Item::Line(hand, direction == "out", bytes)));
    }
    items.sort_by_key(|(h, o, _)| (*h, *o));
    // The anchors exactly as live; the controls carry offset 0, so that the replayed
    // driver's time is the named frame's time alone.
    let sync = LedSync::new(LedSyncSettings { enabled: true, offset_us: 0, ..LedSyncSettings::default() });
    let controls = [sync.control(Hand::Left), sync.control(Hand::Right)];
    let mut decoders = [ReportDecoder::new(decoding.clone()), ReportDecoder::new(decoding.clone())];
    let mut drivers = [LedSyncDriver::default(), LedSyncDriver::default()];
    let mut started = [false; 2];
    let mut trace = SyncTrace::default();
    let motion_on = |b: &[u8]| b.len() >= 5 && b[..5] == IMU_ON_COMMAND[..5];
    let has_start = [0, 1].map(|i| items.iter().any(|(_, _, it)| matches!(it, Item::Line(h, true, b) if *h == i && motion_on(b))));
    for (host, _, item) in &items {
        match item {
            Item::Frame(kind, seq, mid) => sync.note_frame_set(*kind, *seq, *mid),
            Item::Note(text) => trace.notes.push((*host, text.clone())),
            Item::Line(i, true, bytes) => {
                let i = *i;
                if motion_on(bytes) {
                    decoders[i] = ReportDecoder::new(decoding.clone());
                    drivers[i] = LedSyncDriver::default();
                    started[i] = true;
                    trace.starts[i].push(*host);
                    continue;
                }
                let (Some(t), Some(anchor), Some(d)) = (decode_timesync(bytes), sync.anchor(), drivers[i].clock_difference_ns()) else { continue };
                let Some(named) = next_timesync_us(anchor, *host, 0, |h| Some((h as f64 + d).max(0.0) as u64)) else { continue };
                let period_us = (anchor.period_ns / 1000).max(1) as i64;
                let raw = t.ts_us as i64 - named as i64;
                let offset_us = (raw + period_us / 2).rem_euclid(period_us) - period_us / 2;
                trace.sent.push(SentTimesync { host_ns: *host, hand: i, intensity: t.intensity, offset_us, ts_ctr: t.ts_ctr, flags: t.flags, clock_ns: d });
            }
            Item::Line(i, false, bytes) => {
                let i = *i;
                if !started[i] && has_start[i] {
                    continue;
                }
                started[i] = true;
                let mut events: Vec<ControllerEvent> = Vec::new();
                decoders[i].handle(bytes, &mut events);
                let report = OgInputReport::decode(bytes).ok();
                let status = report.as_ref().and_then(OgInputReport::led_sync_status);
                if let (Some(s), Some(r)) = (status, report.as_ref()) {
                    let phase_us = sync.anchor().zip(drivers[i].clock_difference_ns()).map(|(a, d)| {
                        let frame = a.period_ns as f64 / 3.0;
                        let host_of_time = f64::from(s.time_ticks) * 100.0 - d;
                        let p = (host_of_time - a.host_ns as f64).rem_euclid(frame);
                        (if p >= frame / 2.0 { p - frame } else { p }) / 1000.0
                    });
                    trace.status.push(StatusSample { host_ns: *host, hand: i, status: s, report_ticks: r.timestamp_ticks, phase_us });
                }
                let mut out = Vec::new();
                drivers[i].after_report(&controls[i], &events, status, *host, &mut out);
            }
        }
    }
    Ok(trace)
}

/// Runs `led-sync-trace`.
pub fn run(options: &SyncTraceOptions) -> HmdResult<()> {
    let dir = options.dir.canonicalize()?;
    let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let controllers = options.controllers.clone().unwrap_or_else(|| dir.with_file_name(format!("{name}-controllers.txt")));
    println!("Recording:   {}\nControllers: {}", dir.display(), controllers.display());
    let timeline = codebrix_hmd_tracking::sync_timeline::sync_timeline_path(&dir);
    if timeline.exists() {
        println!("(The loops' own history of this session is in {}.)", timeline.display());
    }
    let trace = reconstruct(&dir, &controllers)?;
    let origin = trace.notes.iter().find(|(_, t)| t.starts_with(CHECK_NOTE_PREFIX) || t.starts_with(NOTE_PREFIX)).map_or_else(
        || trace.sent.first().map_or(0, |s| s.host_ns),
        |n| n.0,
    );
    let secs = |h: u64| (h as f64 - origin as f64) * 1e-9;
    for (i, hand) in ["left", "right"].iter().enumerate() {
        println!("--- {hand} controller: starts at {:?} s", trace.starts[i].iter().map(|h| format!("{:.2}", secs(*h))).collect::<Vec<_>>());
        let sent: Vec<&SentTimesync> = trace.sent.iter().filter(|s| s.hand == i).collect();
        let mut k = 0;
        while k < sent.len() {
            // A stretch of one offset (within OFFSET_STEP_US of its first packet).
            let first = sent[k];
            let mut j = k;
            while j + 1 < sent.len() && (sent[j + 1].offset_us - first.offset_us).abs() <= OFFSET_STEP_US {
                j += 1;
            }
            let stretch = &sent[k..=j];
            let (lo, hi) = stretch.iter().fold((u16::MAX, 0), |(a, b), s| (a.min(s.intensity), b.max(s.intensity)));
            let mean_offset = stretch.iter().map(|s| s.offset_us as f64).sum::<f64>() / stretch.len() as f64;
            let notes: Vec<&str> = trace
                .notes
                .iter()
                .filter(|(h, _)| *h >= first.host_ns && *h <= sent[j].host_ns)
                .map(|(_, t)| t.strip_prefix(CHECK_NOTE_PREFIX).or_else(|| t.strip_prefix(NOTE_PREFIX)).unwrap_or(t).trim())
                .collect();
            println!(
                "  {:8.3} .. {:8.3} s: offset {:+6.0} us ({} packets), intensity {} -> {} (range {lo}..{hi}), flags {}{}",
                secs(first.host_ns),
                secs(sent[j].host_ns),
                mean_offset,
                stretch.len(),
                first.intensity,
                sent[j].intensity,
                first.flags,
                if notes.is_empty() { String::new() } else { format!("  [notes: {}]", notes.join(" | ")) }
            );
            k = j + 1;
        }
        let st: Vec<&StatusSample> = trace.status.iter().filter(|s| s.hand == i).collect();
        let mut states: Vec<(u8, usize)> = Vec::new();
        for s in &st {
            match states.iter_mut().find(|(v, _)| *v == s.status.state) {
                Some((_, n)) => *n += 1,
                None => states.push((s.status.state, 1)),
            }
        }
        let unsynced = st.iter().filter(|s| !s.status.synced()).count();
        println!("  status reports: {} (state counts {:?}; not synced in {unsynced})", st.len(), states);
    }
    if let Some(p) = &options.csv {
        let mut w = std::io::BufWriter::new(fs::File::create(p)?);
        writeln!(w, "host_ns,t_s,hand,intensity,offset_us,ts_ctr,flags,clock_ns")?;
        for s in &trace.sent {
            writeln!(w, "{},{:.4},{},{},{},{},{},{:.0}", s.host_ns, secs(s.host_ns), s.hand, s.intensity, s.offset_us, s.ts_ctr, s.flags, s.clock_ns)?;
        }
        w.flush()?;
        println!("Timesyncs written to {}", p.display());
    }
    if let Some(p) = &options.status_csv {
        let mut w = std::io::BufWriter::new(fs::File::create(p)?);
        writeln!(w, "host_ns,t_s,hand,state,ts_counter,adopted,time_ticks,command_echo,report_ticks,time_phase_us")?;
        for s in &trace.status {
            writeln!(
                w,
                "{},{:.4},{},{},{},{},{},{},{},{}",
                s.host_ns,
                secs(s.host_ns),
                s.hand,
                s.status.state,
                s.status.ts_counter,
                u8::from(s.status.adopted),
                s.status.time_ticks,
                s.status.command_echo,
                s.report_ticks,
                s.phase_us.map_or(String::new(), |p| format!("{p:.1}"))
            )?;
        }
        w.flush()?;
        println!("Status bytes written to {}", p.display());
    }
    for (h, t) in &trace.notes {
        println!("  note at {:8.3} s: {t}", secs(*h));
    }
    Ok(())
}

// ---- led-sync-shadow: this build's loop over recorded observations, with a pulse model ----

/// Options of `led-sync-shadow`.
#[derive(Debug, Clone, PartialEq)]
pub struct ShadowOptions {
    obs: PathBuf,
    /// Plateau centre per hand in the session's offset coordinates, microseconds.
    centres: [i64; 2],
    /// Start offsets (default: the headset profile's, `ControllerPositionConfig::for_profile`).
    start: Option<[i64; 2]>,
    timeline: Option<PathBuf>,
}

impl ShadowOptions {
    /// Parses `OBS.csv --centres L,R [--start L,R] [--timeline FILE]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let pair = |v: &str| -> Result<[i64; 2], String> {
            let (a, b) = v.split_once(',').ok_or("expected L,R")?;
            Ok([a.trim().parse().map_err(|_| format!("bad number {a}"))?, b.trim().parse().map_err(|_| format!("bad number {b}"))?])
        };
        let mut obs = None;
        let mut centres = None;
        let mut start = None;
        let mut timeline = None;
        let mut it = args.iter();
        while let Some(&arg) = it.next() {
            let mut value = |n: &str| it.next().copied().ok_or_else(|| format!("{n} needs a value"));
            match arg {
                "--centres" => centres = Some(pair(value(arg)?)?),
                "--start" => start = Some(pair(value(arg)?)?),
                "--timeline" => timeline = Some(PathBuf::from(value(arg)?)),
                flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
                f => obs = Some(PathBuf::from(f)),
            }
        }
        Ok(Self { obs: obs.ok_or("led-sync-shadow needs the observations CSV (led-eval --sync-csv)")?, centres: centres.ok_or("--centres L,R is needed")?, start, timeline })
    }
}

/// The LEDs' relative energy per LED at an offset `d_us` from the plateau's centre: the
/// controller model's measured pulse, its headset profile's `controllers.ledPulse` (for the
/// Samsung HMD Odyssey measured on a `led-check` re-run at intensity 120, both
/// controllers alike, and from what a later session showed of the dim tail at
/// intensity 300 to 399: dark more than 1.625 ms before the centre, a rise over the next
/// 0.75 ms, the lit plateau (1.0) within 0.875 ms of the centre, a fall to 9 % over the
/// next 0.5 ms, then the dim tail (9 %, measured 7 to 10 %) up to 4.5 ms after the centre,
/// dark beyond).
pub fn pulse_model(pulse: &codebrix_hmd_profile::PulseModel, d_us: i64) -> f64 {
    pulse.level(d_us as f64)
}

fn wrap_frame(us: i64) -> i64 {
    (us + 5555).rem_euclid(11_111) - 5555
}

/// Runs `led-sync-shadow`: per hand a fresh LED sync loop of this build over the
/// recorded observations, each changed by the pulse model ([`pulse_model`]) for the
/// difference between the loop's offset and the live one, and by the intensity
/// (energy and peak scaled by the intensity ratio to the power 0.7, fitted to the
/// intensity steps of a `led-check` re-run on the Odyssey's controllers: per-LED energy
/// 597, 1605, 2588, 3946, 4486 at 20, 60, 120, 250, 399). A frame counts as "in view" when the
/// controller was seen live, or the live offset was not dark by the model (then it was
/// in view but not found); frames whose live offset was dark by the model and unseen
/// are unknown and given to the loop as unseen. No motion boosts (the observations
/// hold no accelerations).
pub fn run_shadow(options: &ShadowOptions) -> HmdResult<()> {
    // The controllers' measured pulse: a fact of the model, from its profile.
    let profile = crate::profile::required()?;
    let pulse = profile.controllers.as_ref().and_then(|c| c.led_pulse.clone()).ok_or_else(|| {
        codebrix_hmd_core::HmdError::InvalidState(format!("the headset profile \"{}\" gives no measured LED pulse (controllers.ledPulse)", profile.id))
    })?;
    use codebrix_hmd_tracking::led_sync::{BrightnessConfig, HandLoop, LedObservation, PhaseLoopConfig};
    let text = fs::read_to_string(&options.obs)?;
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap_or_default().split(',').collect();
    let col = |n: &str| header.iter().position(|h| *h == n);
    let (Some(c_frame), Some(c_window), Some(c_hand), Some(c_seen), Some(c_leds), Some(c_peak), Some(c_energy), Some(c_off), Some(c_int)) = (
        col("frame_ns"),
        col("window"),
        col("hand"),
        col("seen"),
        col("leds"),
        col("peak"),
        col("energy"),
        col("live_offset_us"),
        col("live_intensity"),
    ) else {
        return Err(codebrix_hmd_core::HmdError::InvalidState("not an observations CSV".into()));
    };
    let c_distance = col("distance_m");
    // The model's start settings (its profile's), as a live session starts.
    let (config, _) = codebrix_hmd_tracking::controller_position::ControllerPositionConfig::for_profile(&profile)
        .map_err(codebrix_hmd_core::HmdError::InvalidState)?;
    let start = options.start.unwrap_or(config.led_offsets_us);
    let mut loops = [codebrix_hmd_core::Hand::Left, codebrix_hmd_core::Hand::Right].map(|h| HandLoop::new(PhaseLoopConfig::default(), BrightnessConfig::default()).for_hand(h));
    for l in &mut loops {
        l.set_timeline(options.timeline.is_some());
    }
    let mut settings = [0, 1].map(|i| LedSyncSettings { offset_us: start[i], ..config.led });
    // Per window and hand: frames in view, on the plateau (model >= 0.6), in the tail,
    // dark; and the same for the live offsets.
    let mut stats: Vec<(String, [[u32; 4]; 2], [[u32; 4]; 2])> = Vec::new();
    let mut intensities: [Vec<u16>; 2] = [Vec::new(), Vec::new()];
    let class = |m: f64| if m >= 0.6 { 1 } else if m >= 0.05 { 2 } else { 3 };
    for line in lines {
        let f: Vec<&str> = line.split(',').collect();
        let (Ok(frame_ns), Ok(hand)) = (f[c_frame].parse::<u64>(), f[c_hand].parse::<usize>()) else { continue };
        let (Ok(live_off), Ok(live_int)) = (f[c_off].parse::<i64>(), f[c_int].parse::<u16>()) else { continue };
        let seen_live = f[c_seen] == "1";
        let m_live = pulse_model(&pulse, wrap_frame(live_off - options.centres[hand]));
        let s = &mut settings[hand];
        let m_shadow = pulse_model(&pulse, wrap_frame(s.offset_us - options.centres[hand]));
        let in_view = seen_live || m_live >= 0.05;
        let scale = (f64::from(s.intensity) / f64::from(live_int.max(1))).powf(0.7) * m_shadow / m_live.max(0.05);
        let seen = in_view && seen_live && m_shadow >= 0.05;
        let obs = LedObservation {
            host_ns: frame_ns,
            seen,
            matched: if seen { f[c_leds].parse().unwrap_or(0) } else { 0 },
            mean_peak: if seen { (f[c_peak].parse::<f64>().unwrap_or(0.0) * scale).min(255.0) as f32 } else { 0.0 },
            energy: if seen { (f[c_energy].parse::<f64>().unwrap_or(0.0) * scale) as f32 } else { 0.0 },
            distance_m: c_distance.and_then(|c| f.get(c)?.parse().ok()).unwrap_or(0.0),
        };
        // (Live, the loop acts when the frame set has been processed: taken as 28 ms after
        // its exposure middle, an estimate judged from the probe lengths in the timesyncs
        // sent, not a direct measurement.)
        loops[hand].observe(s, &obs, frame_ns + 28_000_000);
        let window = f[c_window].to_string();
        if stats.last().is_none_or(|w| w.0 != window) {
            stats.push((window, [[0; 4]; 2], [[0; 4]; 2]));
        }
        let w = stats.last_mut().expect("pushed");
        if in_view {
            w.1[hand][0] += 1;
            w.1[hand][class(m_shadow)] += 1;
            w.2[hand][0] += 1;
            w.2[hand][class(m_live)] += 1;
        }
        intensities[hand].push(s.intensity);
    }
    println!("Shadow replay of {} (plateau centres {} / {} us; start {} / {} us)", options.obs.display(), options.centres[0], options.centres[1], start[0], start[1]);
    for (name, shadow, live) in &stats {
        let mut parts = Vec::new();
        for (i, hand) in ["left", "right"].iter().enumerate() {
            let pct = |v: [u32; 4], k: usize| 100.0 * f64::from(v[k]) / f64::from(v[0].max(1));
            parts.push(format!(
                "{hand} {} in view: loop on plateau {:5.1} % (tail {:4.1}, dark {:4.1}); live {:5.1} % (tail {:4.1}, dark {:4.1})",
                shadow[i][0],
                pct(shadow[i], 1),
                pct(shadow[i], 2),
                pct(shadow[i], 3),
                pct(live[i], 1),
                pct(live[i], 2),
                pct(live[i], 3)
            ));
        }
        println!("  {name}: {}", parts.join("; "));
    }
    let mut events = Vec::new();
    for (i, l) in loops.iter_mut().enumerate() {
        let st = l.status();
        let mut v = intensities[i].clone();
        v.sort_unstable();
        let q = |p: f64| v.get(((v.len() as f64 - 1.0) * p).round() as usize).copied().unwrap_or(0);
        println!(
            "  {}: end offset {} us ({:+} from the centre), {} sweeps, {} centrings, locked {}; intensity quartiles {} / {} / {}, max {}",
            if i == 0 { "left" } else { "right" },
            settings[i].offset_us,
            wrap_frame(settings[i].offset_us - options.centres[i]),
            st.sweeps,
            st.centrings,
            st.locked,
            q(0.25),
            q(0.5),
            q(0.75),
            q(1.0)
        );
        events.extend(l.take_events().0);
    }
    if let Some(p) = &options.timeline {
        events.sort_by_key(|e| e.host_ns);
        let mut w = std::io::BufWriter::new(fs::File::create(p)?);
        writeln!(w, "{}", codebrix_hmd_tracking::sync_timeline::SYNC_TIMELINE_HEADER)?;
        for e in &events {
            writeln!(w, "{}", e.line())?;
        }
        w.flush()?;
    }
    Ok(())
}
