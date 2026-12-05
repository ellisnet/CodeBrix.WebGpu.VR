//! The `led-eval` subcommand: the live LED tracking path (`codebrix-hmd-tracking`'s
//! [`ControllerPositionCore`], exactly the code the applications run) over a recording
//! and its controller report file, offline and deterministic, with figures per stretch
//! of the recording and per hand.
//!
//! One pass over the recording runs the head tracker and detects the blobs of every
//! frame set (short controller frames with the short-exposure settings, room frames with
//! the room settings); the core is then fed the blobs, the head poses, the headset's
//! clock observations and the controllers' reports in the order of their host times, as
//! live, once per configuration asked for (`--frames`, `--compare`). The search behind
//! the frames runs right after its frame set and its result is taken up before the next
//! one (live it runs on its own thread: there it may come one or more frame sets later).
//!
//! The stretches are the recording's own notes (the steps of `led-session`, the phases of
//! `led-check`) or `--window NAME=FROM:TO` (seconds from the first note, or from the
//! start without notes).
//!
//! It needs no device: it is the judge of a `led-check` or `led-session` recording, and
//! of any change to the LED tracking (run it before and after over the same recordings;
//! the result is deterministic). Per stretch and hand it prints one line (see
//! `report_window`): the shares of frame sets in which the hand was tracking, coasting
//! on its motion sensor, lost, or not yet seen; the share with an LED pose and the median
//! number of LEDs in it; the re-acquisitions (how long the hand was off each time,
//! counted from lost to tracking, so the time it was really out of view is included); the
//! losses by cause; how far the filtered estimate lay from the frame's own LED pose; the
//! noise of the filtered and of the raw position; the cost per frame set. Then the LED
//! census: LEDs a well-lit accepted pose expected to see and that were hardly ever matched,
//! and blobs on the ring no LED explains.
//!
//! What good looks like on the Samsung HMD Odyssey's controllers: tracking near 100 % in
//! still and slow stretches and over 90 % in fast ones; a hand brought back into view
//! tracking again within a few tenths of a second of its first returning blob (0.25 s was
//! measured for the right controller in a "one away and back" phase, whose reported
//! re-acquisition of 3.7 s was the time it was out of view); estimate-to-LED-pose
//! distances of a few millimetres at the 90th percentile, filtered noise well under a millimetre held still.
//! Large estimate-to-pose distances with quiet raw poses point at the filter, not at the
//! LEDs; many "lost" frames in still stretches point at the LED sync (compare the sync
//! history `NAME-sync.txt`, or `led-sync-trace`).
//!
//! The census on the Odyssey's controllers: LEDs 19, 20 and 31 of both rings are seen far
//! less often than the LED model expects. They pulse with the rest, are not dimmer when
//! seen, and stay unseen at every intensity and train type tried; all three face inwards
//! at the bottom of the ring. INFERRED: they are shaded by the controller's own body
//! (the visibility model does not know that shape); a different drive for them was looked
//! for and not found.

use std::fs;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use codebrix_hmd_core::{ControllerEvent, ControllerIdentity, Hand, HmdError, HmdResult, ImuSample};
use codebrix_hmd_record::{Poll, Replay, ReplayPace, SensorEvent, SensorSource};
use codebrix_hmd_constellation::blobs::{Blob, BlobConfig, GreyImage, detect_blobs};
use codebrix_hmd_constellation::rig::CameraRig;
use codebrix_hmd_core::CameraFrameKind;
use codebrix_hmd_tracking::controller_position::{
    ControllerFrames, ControllerInput, ControllerPositionConfig, ControllerPositionCore, DetectedFrameSet, DropCause, LogRow, head_sample_of,
};
use codebrix_hmd_tracking::led_session::{CHECK_NOTE_PREFIX, NOTE_PREFIX};
use codebrix_hmd_tracking::controller_position::PositionState;
use codebrix_hmd_vio::{Vio, VioConfig};
use codebrix_hmd_wmr::controller::ReportDecoder;
use codebrix_hmd_wmr::controller::config::WmrControllerConfig;

/// Options of `led-eval`.
#[derive(Debug, Clone, PartialEq)]
pub struct LedEvalOptions {
    dir: PathBuf,
    controllers: Option<PathBuf>,
    left: Option<PathBuf>,
    right: Option<PathBuf>,
    /// (label, frames, tuning) per run.
    runs: Vec<(String, ControllerFrames, Option<serde_json::Value>)>,
    windows: Vec<(String, f64, f64)>,
    csv: Option<PathBuf>,
    census_csv: Option<PathBuf>,
    blobs_csv: Option<PathBuf>,
    /// Per controller frame set and hand: what the LED sync loop is told, and the offset
    /// and intensity then in effect live (first run only).
    sync_csv: Option<PathBuf>,
    /// The LED sync loops of this build over the same observations: their timeline
    /// (first run only).
    sync_replay: Option<PathBuf>,
    /// Blobs neither controller's accepted pose explains (first run only).
    stray_csv: Option<PathBuf>,
    /// Where the head poses come from: `Some(true)` the recording's head-sample notes (the
    /// live head tracker's outputs), `Some(false)` the head tracker re-run over the room
    /// frames, `None` (default) the notes for a lean recording (room frames thinned), the
    /// re-run otherwise.
    recorded_head: Option<bool>,
}

impl LedEvalOptions {
    /// Parses `DIR [--controllers FILE --left CAL --right CAL] [--frames short|room|both]
    /// [--tuning JSON] [--compare LABEL=FRAMES:JSON]... [--window NAME=FROM:TO]...
    /// [--csv FILE] [--census-csv FILE] [--blobs-csv FILE] [--sync-csv FILE]
    /// [--sync-replay FILE] [--stray-csv FILE] [--head recorded|replayed|auto]`. The
    /// first run uses
    /// `--frames` (default short) with `--tuning`; each `--compare` adds a run with its
    /// own frames and tuning (the JSON may be left out: `LABEL=FRAMES`). Without
    /// `--controllers` the files beside the recording are used (`DIR-controllers.txt`,
    /// `DIR-left-calibration.json`, `DIR-right-calibration.json`), as `led-session`
    /// and `led-check` write them.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut o = LedEvalOptions { dir: PathBuf::new(), controllers: None, left: None, right: None, runs: Vec::new(), windows: Vec::new(), csv: None, census_csv: None, blobs_csv: None, sync_csv: None, sync_replay: None, stray_csv: None, recorded_head: None };
        let mut dir = None;
        let mut frames = ControllerFrames::Short;
        let mut tuning = None;
        let mut compare = Vec::new();
        let mut it = args.iter();
        while let Some(&arg) = it.next() {
            let mut value = |n: &str| it.next().copied().ok_or_else(|| format!("{n} needs a value"));
            match arg {
                "--controllers" => o.controllers = Some(PathBuf::from(value(arg)?)),
                "--left" => o.left = Some(PathBuf::from(value(arg)?)),
                "--right" => o.right = Some(PathBuf::from(value(arg)?)),
                "--csv" => o.csv = Some(PathBuf::from(value(arg)?)),
                "--census-csv" => o.census_csv = Some(PathBuf::from(value(arg)?)),
                "--blobs-csv" => o.blobs_csv = Some(PathBuf::from(value(arg)?)),
                "--sync-csv" => o.sync_csv = Some(PathBuf::from(value(arg)?)),
                "--sync-replay" => o.sync_replay = Some(PathBuf::from(value(arg)?)),
                "--stray-csv" => o.stray_csv = Some(PathBuf::from(value(arg)?)),
                "--head" => {
                    o.recorded_head = match value(arg)? {
                        "recorded" => Some(true),
                        "replayed" => Some(false),
                        "auto" => None,
                        v => return Err(format!("--head must be recorded, replayed or auto, not {v}")),
                    }
                }
                "--frames" => {
                    let v = value(arg)?;
                    frames = ControllerFrames::parse(v).ok_or_else(|| format!("--frames must be room, short or both, not {v}"))?;
                }
                "--tuning" => tuning = Some(serde_json::from_str(value(arg)?).map_err(|e| format!("--tuning: {e}"))?),
                "--compare" => {
                    let v = value(arg)?;
                    let (label, rest) = v.split_once('=').ok_or("--compare takes LABEL=FRAMES:JSON")?;
                    let (f, json) = rest.split_once(':').unwrap_or((rest, "{}"));
                    let f = ControllerFrames::parse(f).ok_or_else(|| format!("--compare: frames must be room, short or both, not {f}"))?;
                    let json: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("--compare {label}: {e}"))?;
                    compare.push((label.to_string(), f, Some(json)));
                }
                "--window" => {
                    let v = value(arg)?;
                    let (name, range) = v.split_once('=').ok_or("--window takes NAME=FROM:TO")?;
                    let (a, b) = range.split_once(':').ok_or("--window takes NAME=FROM:TO")?;
                    let a: f64 = a.parse().map_err(|_| format!("--window: bad number {a}"))?;
                    let b: f64 = b.parse().map_err(|_| format!("--window: bad number {b}"))?;
                    o.windows.push((name.to_string(), a, b));
                }
                flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
                d => dir = Some(PathBuf::from(d)),
            }
        }
        o.dir = dir.ok_or("led-eval needs the recording directory")?;
        o.runs.push((format!("{} frames", frames.name()), frames, tuning));
        o.runs.extend(compare);
        Ok(o)
    }
}

/// One stretch of the recording.
#[derive(Debug, Clone)]
struct Window {
    name: String,
    from_ns: u64,
    to_ns: u64,
}

/// What the pass over the recording collected.
struct Collected {
    /// The recording's headset profile (the one it carries, or the one supplied for it).
    profile: std::sync::Arc<codebrix_hmd_profile::HeadsetProfile>,
    /// The controllers' LED models (left, right).
    calibration_models: [Option<codebrix_hmd_constellation::model::LedModel>; 2],
    calibration: codebrix_hmd_core::HeadsetCalibration,
    inputs: Vec<(u64, u64, Input)>,
    notes: Vec<(u64, String)>,
    first_host_ns: u64,
    last_host_ns: u64,
    vio_seconds: f64,
}

/// An input kept for replaying into the core (blobs per kind are cloned per run).
enum Input {
    Clock { device_ns: u64, host_ns: u64 },
    Head(codebrix_hmd_constellation::head::HeadSample),
    Frames(DetectedFrameSet),
    Started(Hand, Box<codebrix_hmd_core::ControllerCalibration>),
    Stopped(Hand),
    /// A menu tap accepted in a recorded play session (its note): the controller's
    /// optical tracking starts afresh there, as live.
    Activated(Hand),
    Motion { hand: Hand, samples: Vec<ImuSample>, host_ns: u64 },
}

fn collect(dir: &Path, controllers: &Path, left: &Path, right: &Path, blobs_csv: Option<&Path>, recorded_head: Option<bool>) -> HmdResult<Collected> {
    // Every blob of every frame set: host time of delivery, the frame set's sequence
    // number (room frame, then two controller frames per camera cycle at 90 frames per
    // second), kind, camera, centre, peak, pixels, energy.
    let mut blob_out = match blobs_csv {
        Some(p) => {
            let mut w = std::io::BufWriter::new(fs::File::create(p)?);
            writeln!(w, "host_ns,sequence,room,camera,x,y,peak,pixels,energy")?;
            Some(w)
        }
        None => None,
    };
    let started = Instant::now();
    let mut replay = Replay::open(dir, ReplayPace::AsFastAsPossible, crate::profile::for_recordings()?.as_ref())?;
    crate::profile::announce_recording(replay.recording());
    let profile = std::sync::Arc::clone(replay.profile());
    let calibration = replay.calibration().clone();
    let rig = CameraRig::from_calibration(&calibration)?;
    let mut vio = Vio::new(&calibration, VioConfig::default().for_headset(&profile, &calibration)?)?;
    let (short, room) = (BlobConfig::short_exposure(), BlobConfig::room());
    let mut inputs: Vec<(u64, u64, Input)> = Vec::new();
    let mut notes = Vec::new();
    let mut seq = 0u64;
    let (mut first, mut last) = (u64::MAX, 0u64);
    // The head poses: the head tracker re-run over the room frames, or the live ones from
    // the recording's notes (a lean recording has too few room frames to re-run it).
    let mut use_notes = recorded_head == Some(true);
    loop {
        let event = match replay.poll(Duration::from_secs(1))? {
            Poll::Event(e) => e,
            Poll::Idle => continue,
            Poll::End => break,
        };
        let host = event.host_ns();
        first = first.min(host);
        last = last.max(host);
        match &event {
            SensorEvent::Imu(p) => {
                seq += 1;
                inputs.push((host, seq, Input::Clock { device_ns: p.device_ns(), host_ns: p.host_arrival_ns }));
            }
            SensorEvent::Note(n) => {
                if recorded_head.is_none() && n.text.starts_with(codebrix_hmd_record::LEAN_NOTE) {
                    use_notes = true;
                }
                if use_notes && let Some(sample) = codebrix_hmd_tracking::controller_position::parse_head_note(&n.text) {
                    seq += 1;
                    inputs.push((n.host_ns, seq, Input::Head(sample)));
                }
                notes.push((n.host_ns, n.text.clone()))
            }
            SensorEvent::Frames(set) => {
                if let (Some(kind), Some(time)) = (set.kind(), set.sensor_time_ns()) {
                    let config = if kind == CameraFrameKind::ControllerTracking { &short } else { &room };
                    let mut blobs: Vec<Vec<Blob>> = vec![Vec::new(); rig.cameras.len()];
                    for f in &set.frames {
                        if let Some(position) = rig.position_of(f.camera) {
                            let camera = &rig.cameras[position];
                            blobs[position] = detect_blobs(&GreyImage::of_frame(f), config).into_iter().filter(|b| camera.unproject(b.centre).is_some()).collect();
                        }
                    }
                    if let Some(w) = blob_out.as_mut() {
                        for (camera, list) in blobs.iter().enumerate() {
                            for b in list {
                                writeln!(
                                    w,
                                    "{},{},{},{},{:.2},{:.2},{},{},{:.0}",
                                    set.host_delivered_ns,
                                    set.sequence,
                                    u8::from(kind != CameraFrameKind::ControllerTracking),
                                    camera,
                                    b.centre.x,
                                    b.centre.y,
                                    b.peak,
                                    b.pixels,
                                    b.energy
                                )?;
                            }
                        }
                    }
                    seq += 1;
                    let d = DetectedFrameSet {
                        kind,
                        sensor_time_ns: time,
                        host_exposure_ns: set.frames.first().map_or(0, |f| f.host_exposure_midpoint_ns),
                        host_delivered_ns: set.host_delivered_ns,
                        blobs,
                    };
                    inputs.push((host, seq, Input::Frames(d)));
                }
            }
            _ => {}
        }
        if !use_notes {
            for out in vio.handle_event(&event) {
                seq += 1;
                inputs.push((host, seq, Input::Head(head_sample_of(&out))));
            }
        }
    }
    if let Some(mut w) = blob_out {
        w.flush()?;
    }
    // Menu taps accepted and controllers parked again (REALIGN) in a recorded play
    // session (`codebrix_hmd_runtime::record`): live, both start the controller's optical
    // tracking afresh.
    for (host, text) in &notes {
        if let Some(rest) = text.strip_prefix(codebrix_hmd_tracking::controllers::TAP_ACCEPTED_NOTE).or_else(|| text.strip_prefix(codebrix_hmd_tracking::controllers::PARKED_NOTE)) {
            let hand = match rest.trim() {
                "Left" => Hand::Left,
                "Right" => Hand::Right,
                _ => continue,
            };
            seq += 1;
            inputs.push((*host, seq, Input::Activated(hand)));
        }
    }
    let vio_seconds = started.elapsed().as_secs_f64();
    // The controllers' reports, decoded as the driver decodes them. As live, a controller
    // starts streaming when its driver has switched the motion reports on (the last
    // command of its start sequence: the clock reset, then status reports and motion
    // sensor on); the reports before (the calibration read, the old clock) are not
    // decoded, and the decoder's clock starts afresh there (`WmrController::start`).
    // Decoding from the first report instead was tried and is WRONG: on the Odyssey's
    // controllers that report comes 4.3 to 4.5 s before the motion sensor is switched on,
    // and it mixed the controller's clock from before its reset into the clock mapping,
    // by tens of milliseconds for the whole session; figures from that evaluation were
    // not comparable with this one's (it made the offline coverage look much worse than
    // the live tracking had been).
    // A recording without controllers (only `--blobs-csv` is of use then).
    if !controllers.exists() || !left.exists() || !right.exists() {
        return Ok(Collected { profile, calibration_models: [None, None], calibration, inputs, notes, first_host_ns: first, last_host_ns: last, vio_seconds });
    }
    let configs = [WmrControllerConfig::parse(&fs::read(left)?).map_err(HmdError::Calibration)?, WmrControllerConfig::parse(&fs::read(right)?).map_err(HmdError::Calibration)?];
    let mut lines: Vec<(u64, usize, bool, Vec<u8>)> = Vec::new();
    for line in BufReader::new(fs::File::open(controllers)?).lines() {
        let line = line?;
        if line.starts_with('#') {
            continue;
        }
        let mut f = line.split_whitespace();
        let (Some(host), Some(label), Some(direction), Some(_)) = (f.next(), f.next(), f.next(), f.next()) else { continue };
        let i = match label {
            "Left" => 0,
            "Right" => 1,
            _ => continue,
        };
        let (Ok(host), Ok(bytes)) = (host.parse::<u64>(), f.map(|b| u8::from_str_radix(b, 16)).collect::<Result<Vec<u8>, _>>()) else { continue };
        // ("err" lines: failed writes, with their errno; nothing to replay.)
        if direction != "in" && direction != "out" {
            continue;
        }
        lines.push((host, i, direction == "out", bytes));
    }
    // (The file is written by one thread per controller: sort by host time.)
    lines.sort_by_key(|l| l.0);
    let motion_on = |b: &[u8]| b.len() >= 5 && b[..5] == codebrix_hmd_wmr::controller::protocol::IMU_ON_COMMAND[..5];
    let has_start = [0, 1].map(|i| lines.iter().any(|l| l.1 == i && l.2 && motion_on(&l.3)));
    let decoding = codebrix_hmd_wmr::controller::models::controller_decoding(&profile)?;
    let mut decoders = [ReportDecoder::with_config(decoding.clone(), configs[0].clone()), ReportDecoder::with_config(decoding.clone(), configs[1].clone())];
    let mut started_hands = [false; 2];
    let mut last_report = [0u64; 2];
    for (host, i, out, bytes) in lines {
        let hand = if i == 0 { Hand::Left } else { Hand::Right };
        if out {
            if motion_on(&bytes) {
                // (Re)started: a fresh decoder (its clock), the core told.
                decoders[i] = ReportDecoder::with_config(decoding.clone(), configs[i].clone());
                started_hands[i] = true;
                let calibration = configs[i].to_core(ControllerIdentity { hand: Some(hand), ..Default::default() });
                seq += 1;
                inputs.push((host, seq, Input::Started(hand, Box::new(calibration))));
            }
            continue;
        }
        if !started_hands[i] {
            if has_start[i] {
                continue;
            }
            // A report file without the start sequence: from the first report.
            started_hands[i] = true;
            let calibration = configs[i].to_core(ControllerIdentity { hand: Some(hand), ..Default::default() });
            seq += 1;
            inputs.push((host, seq, Input::Started(hand, Box::new(calibration))));
        }
        last_report[i] = host;
        let mut events = Vec::new();
        decoders[i].handle(&bytes, &mut events);
        let samples: Vec<ImuSample> = events.iter().filter_map(|e| if let ControllerEvent::Imu(s) = e { Some(*s) } else { None }).collect();
        if !samples.is_empty() {
            seq += 1;
            inputs.push((host, seq, Input::Motion { hand, samples, host_ns: host }));
        }
    }
    for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
        // A controller whose reports end well before the recording dropped off.
        if started_hands[i] && last_report[i] + 1_000_000_000 < last {
            seq += 1;
            inputs.push((last_report[i] + 300_000_000, seq, Input::Stopped(hand)));
        }
    }
    inputs.sort_by_key(|(h, s, _)| (*h, *s));
    let calibration_models = [0, 1].map(|i| {
        let hand = if i == 0 { Hand::Left } else { Hand::Right };
        Some(codebrix_hmd_constellation::model::LedModel::from_calibration(hand, &configs[i].to_core(ControllerIdentity { hand: Some(hand), ..Default::default() })))
    });
    Ok(Collected { profile, calibration_models, calibration, inputs, notes, first_host_ns: first, last_host_ns: last, vio_seconds })
}

fn windows_of(c: &Collected, options: &LedEvalOptions) -> Vec<Window> {
    let marks: Vec<&(u64, String)> = c.notes.iter().filter(|(_, t)| t.starts_with(NOTE_PREFIX) || t.starts_with(CHECK_NOTE_PREFIX)).collect();
    let origin = marks.first().map_or(c.first_host_ns, |m| m.0);
    if !options.windows.is_empty() {
        return options
            .windows
            .iter()
            .map(|(n, a, b)| Window { name: n.clone(), from_ns: origin + (a * 1e9) as u64, to_ns: origin + (b * 1e9) as u64 })
            .collect();
    }
    let mut out: Vec<Window> = Vec::new();
    for (k, (host, text)) in marks.iter().enumerate() {
        let to = marks.get(k + 1).map_or(c.last_host_ns, |m| m.0);
        let name = text.strip_prefix(CHECK_NOTE_PREFIX).or_else(|| text.strip_prefix(NOTE_PREFIX)).unwrap_or(text).trim().to_string();
        if !name.starts_with("end") {
            out.push(Window { name, from_ns: *host, to_ns: to });
        }
    }
    if out.is_empty() {
        out.push(Window { name: "whole recording".into(), from_ns: c.first_host_ns, to_ns: c.last_host_ns });
    }
    out
}

/// The core over the collected inputs with one configuration; returns its log and the
/// host time of each log row.
///
/// With `sync`, the LED sync loops run as live (started at the configuration's start
/// offsets) and hear every controller frame set's observation; offline their changes of
/// offset and intensity cannot change the recorded LEDs, so what they show is what this
/// build's loops would decide on what was seen live.
fn run_core(
    c: &Collected,
    config: ControllerPositionConfig,
    sync: Option<&std::sync::Arc<codebrix_hmd_tracking::led_sync::LedSync>>,
) -> HmdResult<(Vec<(u64, LogRow)>, codebrix_hmd_tracking::controller_position::ControllerPositionStats)> {
    let mut core = ControllerPositionCore::new(&c.calibration, ControllerPositionConfig { keep_log: true, search_thread: false, ..config })?;
    core.set_led_sync(sync.cloned());
    let mut rows: Vec<(u64, LogRow)> = Vec::new();
    let mut logged = 0;
    let now = Instant::now();
    // The heading reference a menu tap gives live (the manager hands the drawn heading to
    // the core every frame once the controller is aligned): the heading the cameras saw at
    // the tap, held relative to the motion sensor's orientation filter. Emulated here: the
    // first pose of 10 or more LEDs after a recorded tap sets it (live the tap's own
    // measurement does, a few milliseconds earlier), and it is then held, as live (the
    // manager's orientation filter and the core's run on the same samples with the same
    // settings, so the live reference is constant relative to the core's filter).
    let mut reference_pending = [false; 2];
    for (host, _, input) in &c.inputs {
        if let Input::Activated(hand) = input {
            reference_pending[hand.index()] = true;
        }
        let input = match input {
            Input::Clock { device_ns, host_ns } => ControllerInput::Clock { device_ns: *device_ns, host_ns: *host_ns },
            Input::Head(h) => ControllerInput::Head(*h),
            Input::Frames(d) => ControllerInput::Blobs(d.clone(), now),
            Input::Started(hand, cal) => ControllerInput::Started(*hand, cal.clone()),
            Input::Stopped(hand) => ControllerInput::Stopped(*hand),
            Input::Activated(hand) => ControllerInput::Activated(*hand),
            Input::Motion { hand, samples, host_ns } => ControllerInput::Motion { hand: *hand, samples: samples.clone(), host_ns: *host_ns },
        };
        let frame = matches!(input, ControllerInput::Blobs(..));
        core.input(input);
        if frame || core.frames_waiting() > 0 {
            core.step(now);
            let log = &core.stats().log;
            let mut references = Vec::new();
            for r in &log[logged..] {
                rows.push((*host, *r));
                if reference_pending[r.hand] && r.leds >= 10 && r.consistent
                    && let Some(q) = r.led_orientation
                {
                    reference_pending[r.hand] = false;
                    references.push((if r.hand == 0 { Hand::Left } else { Hand::Right }, codebrix_hmd_core::glam::DQuat::from_array(q)));
                }
            }
            logged = log.len();
            for (hand, q) in references {
                core.input(ControllerInput::Reference(hand, q));
            }
        }
    }
    core.step(now);
    Ok((rows, core.stats().clone()))
}

fn pct(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    v[((v.len() as f64 - 1.0) * q).round() as usize]
}

/// Noise of a position track: the median length of the second difference over three
/// consecutive frame sets (at most 75 ms from first to last) divided by the square root of 6 (white
/// noise of standard deviation s per axis gives about s there; smooth hand motion adds
/// little at 60 frame sets per second), metres; and the number of frame-to-frame steps
/// longer than 5 mm. `points`: (time, position).
fn noise(points: &[(f64, Option<[f64; 3]>)]) -> (f64, usize, usize) {
    let mut d2 = Vec::new();
    let mut jumps = 0;
    for w in points.windows(3) {
        let (Some(a), Some(b), Some(c)) = (w[0].1, w[1].1, w[2].1) else { continue };
        if w[2].0 - w[0].0 > 0.075 {
            continue;
        }
        let v: f64 = (0..3).map(|i| (a[i] - 2.0 * b[i] + c[i]).powi(2)).sum::<f64>().sqrt();
        d2.push(v / 6f64.sqrt());
        if (0..3).map(|i| (c[i] - b[i]).powi(2)).sum::<f64>().sqrt() > 0.005 {
            jumps += 1;
        }
    }
    let n = d2.len();
    (pct(&mut d2, 0.5), n, jumps)
}

fn report_window(w: &Window, rows: &[(u64, LogRow)], hand: usize) -> String {
    let rs: Vec<&LogRow> = rows.iter().filter(|(h, r)| r.hand == hand && *h >= w.from_ns && *h < w.to_ns).map(|(_, r)| r).collect();
    if rs.is_empty() {
        return "not connected".into();
    }
    let n = rs.len() as f64;
    let share = |s: PositionState| 100.0 * rs.iter().filter(|r| r.state == s).count() as f64 / n;
    let solved = rs.iter().filter(|r| r.solved).count();
    let labelled = rs.iter().filter(|r| r.from_labels).count();
    // Re-acquisitions: from lost / not acquired to tracking; how long it was off.
    let mut reacq = Vec::new();
    let mut off_since: Option<f64> = None;
    let mut switches = 0;
    for pair in rs.windows(2) {
        if pair[0].state != pair[1].state {
            switches += 1;
        }
        let tracking = |s: PositionState| matches!(s, PositionState::Tracking);
        if !tracking(pair[1].state) && matches!(pair[1].state, PositionState::Lost | PositionState::NotAcquired) && off_since.is_none() {
            off_since = Some(pair[1].time);
        }
        if tracking(pair[1].state) && let Some(since) = off_since.take() {
            reacq.push(pair[1].time - since);
        }
    }
    let mut causes = [0u32; 8];
    for r in &rs {
        if let Some(c) = r.lost {
            causes[c.index()] += 1;
        }
    }
    let (je, ne, jumps_e) = noise(&rs.iter().map(|r| (r.time, r.estimate_world)).collect::<Vec<_>>());
    let (js, _, jumps_s) = noise(&rs.iter().map(|r| (r.time, r.solution_world)).collect::<Vec<_>>());
    let mut leds: Vec<f64> = rs.iter().filter(|r| r.solved).map(|r| r.leds as f64).collect();
    // How far the filtered estimate is from the frame's own LED pose.
    let mut apart: Vec<f64> = rs
        .iter()
        .filter_map(|r| Some((r.estimate_world?, r.solution_world?)))
        .map(|(e, s)| (0..3).map(|i| (e[i] - s[i]).powi(2)).sum::<f64>().sqrt() * 1e3)
        .collect();
    // The same over the poses the filter took (rejected poses are often wrong ones).
    let mut apart_taken: Vec<f64> = rs
        .iter()
        .filter(|r| r.accepted)
        .filter_map(|r| Some((r.estimate_world?, r.solution_world?)))
        .map(|(e, s)| (0..3).map(|i| (e[i] - s[i]).powi(2)).sum::<f64>().sqrt() * 1e3)
        .collect();
    // Jumps: consecutive frame sets (at most 25 ms apart) with an accepted LED pose in
    // both, where the filtered estimate moved by more than 5 mm differently from the LED
    // poses (the estimate jumping where the measurements do not; real motion, however
    // fast, moves both alike).
    let jumps = rs
        .windows(2)
        .filter(|w| w[1].time - w[0].time <= 0.025 && w[0].accepted && w[1].accepted)
        .filter_map(|w| Some((w[0].estimate_world?, w[1].estimate_world?, w[0].solution_world?, w[1].solution_world?)))
        .filter(|(e0, e1, s0, s1)| (0..3).map(|i| ((e1[i] - e0[i]) - (s1[i] - s0[i])).powi(2)).sum::<f64>().sqrt() > 0.005)
        .count();
    let cost: Vec<f64> = rs.iter().map(|r| f64::from(r.processing) * 1e3).collect();
    let lost: Vec<String> = DropCause::ALL.iter().zip(causes).filter(|(_, n)| *n > 0).map(|(c, n)| format!("{} {n}", c.name())).collect();
    format!(
        "tracking {:5.1} %, coasting {:4.1} %, lost {:5.1} %, not seen yet {:5.1} %; poses in {:5.1} % ({} from labels), LEDs median {:.0}; {} re-acquisitions (median {:.2} s, max {:.2} s); {} state switches; losses: {}; estimate to LED pose median {:.1} mm, 90 % {:.1} mm (accepted poses: median {:.1} mm, 90 % {:.1} mm; {} jumps over 5 mm beyond the LED poses' own motion); noise {:.2} mm filtered ({} frame triples, {} steps over 5 mm), {:.2} mm raw ({} steps over 5 mm); cost median {:.2} ms, max {:.1} ms",
        share(PositionState::Tracking),
        share(PositionState::Coasting),
        share(PositionState::Lost),
        share(PositionState::NotAcquired),
        100.0 * solved as f64 / n,
        labelled,
        pct(&mut leds, 0.5),
        reacq.len(),
        pct(&mut reacq.clone(), 0.5),
        reacq.iter().copied().fold(f64::NAN, f64::max),
        switches,
        if lost.is_empty() { "none".to_string() } else { lost.join(", ") },
        pct(&mut apart.clone(), 0.5),
        pct(&mut apart, 0.9),
        pct(&mut apart_taken.clone(), 0.5),
        pct(&mut apart_taken, 0.9),
        jumps,
        je * 1e3,
        ne,
        jumps_e,
        js * 1e3,
        jumps_s,
        pct(&mut cost.clone(), 0.5),
        cost.iter().copied().fold(0.0, f64::max)
    )
}

/// The LED census: LEDs that should have been seen but hardly ever were, and places on
/// the controller where blobs no LED explains keep appearing.
fn print_census(stats: &codebrix_hmd_tracking::controller_position::ControllerPositionStats, models: &[Option<codebrix_hmd_constellation::model::LedModel>; 2]) {
    for (i, name) in ["left", "right"].iter().enumerate() {
        let c = &stats.census[i];
        if c.frames == 0 {
            println!("  LED census, {name}: no well-lit accepted poses");
            continue;
        }
        let weak: Vec<String> = (0..c.expected.len())
            .filter(|&l| c.expected[l] >= 30 && f64::from(c.matched[l]) < 0.25 * f64::from(c.expected[l]))
            .map(|l| format!("LED {l} ({} of {} expected)", c.matched[l], c.expected[l]))
            .collect();
        let never: Vec<String> = (0..c.expected.len()).filter(|&l| c.expected[l] == 0).map(|l| l.to_string()).collect();
        println!(
            "  LED census, {name} ({} well-lit poses): LEDs seen in under a quarter of the frames they should have been: {}; never expected in view: {}",
            c.frames,
            if weak.is_empty() { "none".to_string() } else { weak.join(", ") },
            if never.is_empty() { "none".to_string() } else { never.join(" ") }
        );
        // Clusters of unexplained blob points (1 cm).
        let mut clusters: Vec<([f64; 3], usize)> = Vec::new();
        for p in &c.unexplained {
            match clusters.iter_mut().find(|(q, n)| {
                let m = q.map(|v| v / *n as f64);
                (0..3).map(|k| (m[k] - p[k]).powi(2)).sum::<f64>() < 0.01f64.powi(2)
            }) {
                Some((q, n)) => {
                    for k in 0..3 {
                        q[k] += p[k];
                    }
                    *n += 1;
                }
                None => clusters.push((*p, 1)),
            }
        }
        clusters.sort_by_key(|c| std::cmp::Reverse(c.1));
        let threshold = (c.frames as usize / 5).max(20);
        let mut lines = Vec::new();
        for (q, n) in clusters.iter().filter(|(_, n)| *n >= threshold).take(5) {
            let m = q.map(|v| v / *n as f64);
            let nearest = models[i].as_ref().map_or(f64::NAN, |model| {
                model.leds.iter().map(|l| (l.position - codebrix_hmd_core::glam::DVec3::from_array(m)).length()).fold(f64::INFINITY, f64::min)
            });
            lines.push(format!(
                "({:+.1}, {:+.1}, {:+.1}) cm in {} frames ({:.0} %), nearest model LED {:.1} cm away",
                m[0] * 100.0,
                m[1] * 100.0,
                m[2] * 100.0,
                n,
                100.0 * *n as f64 / c.frames as f64,
                nearest * 100.0
            ));
        }
        println!(
            "  LED census, {name}: places with recurring unexplained blobs (controller frame, nearest point of the ring's circle): {}",
            if lines.is_empty() { "none".to_string() } else { lines.join("; ") }
        );
    }
}

/// Writes `--sync-csv` (every observation with the live offset and intensity then in
/// effect, reconstructed from the timesyncs sent: `crate::synctrace`) and `--sync-replay`
/// (this build's loops' timeline over the same observations).
fn write_sync_files(
    options: &LedEvalOptions,
    dir: &Path,
    controllers: &Path,
    c: &Collected,
    sync: &codebrix_hmd_tracking::led_sync::LedSync,
    windows: &[Window],
) -> HmdResult<()> {
    let window_of = |h: u64| windows.iter().find(|w| h >= w.from_ns && h < w.to_ns).map_or("-".to_string(), |w| w.name.split_whitespace().next().unwrap_or("-").to_string());
    if let Some(p) = &options.sync_csv {
        let trace = super::synctrace::reconstruct(dir, controllers)?;
        let mut w = std::io::BufWriter::new(fs::File::create(p)?);
        writeln!(w, "frame_ns,t_s,window,hand,seen,leds,peak,energy,live_offset_us,live_intensity,live_flags,distance_m")?;
        for (hand, o, _) in sync.take_observations() {
            let i = hand.index();
            let live = trace.in_effect(i, o.host_ns);
            writeln!(
                w,
                "{},{:.4},{},{},{},{},{:.1},{:.0},{},{},{},{:.3}",
                o.host_ns,
                (o.host_ns as f64 - c.first_host_ns as f64) * 1e-9,
                window_of(o.host_ns),
                i,
                u8::from(o.seen),
                o.matched,
                o.mean_peak,
                o.energy,
                live.map_or(String::new(), |s| s.offset_us.to_string()),
                live.map_or(String::new(), |s| s.intensity.to_string()),
                live.map_or(String::new(), |s| s.flags.to_string()),
                o.distance_m
            )?;
        }
        w.flush()?;
        println!("  LED sync observations written to {}", p.display());
    }
    if let Some(p) = &options.sync_replay {
        let (events, _) = sync.take_events();
        let mut w = std::io::BufWriter::new(fs::File::create(p)?);
        writeln!(w, "{}", codebrix_hmd_tracking::sync_timeline::SYNC_TIMELINE_HEADER)?;
        writeln!(w, "# offline: this build's loops over the observations of {} (their changes did not reach the recorded LEDs)", dir.display())?;
        for e in &events {
            writeln!(w, "{}", e.line())?;
        }
        w.flush()?;
        println!("  LED sync loops replayed: {} events written to {}", events.len(), p.display());
    }
    Ok(())
}

/// Runs `led-eval`.
pub fn run(options: &LedEvalOptions) -> HmdResult<()> {
    let dir = options.dir.canonicalize()?;
    let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let beside = |suffix: &str| dir.with_file_name(format!("{name}-{suffix}"));
    let controllers = options.controllers.clone().unwrap_or_else(|| beside("controllers.txt"));
    let left = options.left.clone().unwrap_or_else(|| beside("left-calibration.json"));
    let right = options.right.clone().unwrap_or_else(|| beside("right-calibration.json"));
    println!("Recording:        {}", dir.display());
    let timeline = codebrix_hmd_tracking::sync_timeline::sync_timeline_path(&dir);
    if timeline.exists() {
        println!("LED sync history: {} (the loops' changes as they happened live)", timeline.display());
    } else {
        println!("LED sync history: none beside the recording (hmd-tool led-sync-trace reconstructs it from the timesyncs sent)");
    }
    let c = collect(&dir, &controllers, &left, &right, options.blobs_csv.as_deref(), options.recorded_head)?;
    if c.calibration_models.iter().all(Option::is_none) {
        println!("No controller report file or calibrations beside the recording ({}): only the blobs were exported{}.", controllers.display(), if options.blobs_csv.is_some() { "" } else { " (none asked for)" });
        return Ok(());
    }
    println!(
        "Pass over it:     {:.1} s (head tracker and blob detection); {} inputs for the LED tracking; {:.1} s of recording",
        c.vio_seconds,
        c.inputs.len(),
        (c.last_host_ns - c.first_host_ns) as f64 * 1e-9
    );
    let windows = windows_of(&c, options);
    let mut csv = match &options.csv {
        Some(p) => Some(std::io::BufWriter::new(fs::File::create(p)?)),
        None => None,
    };
    if let Some(w) = csv.as_mut() {
        writeln!(w, "run,host_s,hand,state,solved,leds,rms_px,from_labels,accepted,estimate_x,estimate_y,estimate_z,solution_x,solution_y,solution_z,processing_ms,solution_tilt_deg,filter_tilt_deg,speed,accel_bias,host_ns,sensor_yaw_offset_deg,led_qx,led_qy,led_qz,led_qw,sensor_qx,sensor_qy,sensor_qz,sensor_qw,head_x,head_y,head_z,head_qx,head_qy,head_qz,head_qw,refused,reference_offset_deg,bias_x,bias_y,bias_z")?;
    }
    for (label, frames, tuning) in &options.runs {
        // The recording's headset profile's settings, the run's frames, then its tuning.
        let (base, warnings) = ControllerPositionConfig::for_profile(&c.profile).map_err(HmdError::InvalidState)?;
        for warning in warnings {
            println!("  {warning}");
        }
        let mut config = ControllerPositionConfig { frames: *frames, ..base };
        if let Some(t) = tuning {
            for warning in config.apply_json(t).map_err(HmdError::InvalidState)? {
                println!("  {warning}");
            }
        }
        let started = Instant::now();
        let first_run = label == &options.runs[0].0;
        let sync = (first_run && (options.sync_csv.is_some() || options.sync_replay.is_some())).then(|| {
            let sync = codebrix_hmd_tracking::led_sync::LedSync::new(config.led);
            for (hand, offset_us) in [Hand::Left, Hand::Right].into_iter().zip(config.led_offsets_us) {
                let control = sync.control(hand);
                control.set(codebrix_hmd_tracking::led_sync::LedSyncSettings { offset_us, ..control.settings() });
            }
            sync.keep_observations(true);
            sync.set_timeline(true);
            sync
        });
        let (rows, stats) = run_core(&c, config, sync.as_ref())?;
        if let Some(sync) = &sync {
            write_sync_files(options, &dir, &controllers, &c, sync, &windows)?;
        }
        if let (Some(p), true) = (&options.stray_csv, first_run) {
            let mut w = std::io::BufWriter::new(fs::File::create(p)?);
            writeln!(w, "time_s,camera,x,y,peak,energy,pixels,left_ring_x,left_ring_y,right_ring_x,right_ring_y,nearest_led_px,left_matched_peak,right_matched_peak")?;
            for b in &stats.strays {
                writeln!(
                    w,
                    "{:.4},{},{:.1},{:.1},{},{:.0},{},{:.1},{:.1},{:.1},{:.1},{:.1},{:.0},{:.0}",
                    b.time, b.camera, b.x, b.y, b.peak, b.energy, b.pixels, b.ring_px[0][0], b.ring_px[0][1], b.ring_px[1][0], b.ring_px[1][1], b.nearest_led_px, b.matched_peak[0], b.matched_peak[1]
                )?;
            }
            w.flush()?;
            println!("  {} blobs unexplained by both controllers' poses written to {}", stats.strays.len(), p.display());
        }
        println!(
            "=== {label} ({} search{}): {} frame sets processed in {:.1} s; searches behind the frames {} (mean {:.1} ms, max {:.1} ms); poses from the prediction {}, from labels {}",
            match config.tracker.search_mode {
                codebrix_hmd_constellation::tracker::SearchMode::Deferred => "deferred",
                codebrix_hmd_constellation::tracker::SearchMode::Inline => "inline",
            },
            if config.tracker.search_mode == codebrix_hmd_constellation::tracker::SearchMode::Deferred { " behind the frames" } else { "" },
            stats.frames_processed,
            started.elapsed().as_secs_f64(),
            stats.search_seconds.len(),
            1e3 * stats.search_seconds.iter().map(|v| f64::from(*v)).sum::<f64>() / stats.search_seconds.len().max(1) as f64,
            1e3 * stats.search_seconds.iter().copied().fold(0.0f32, f32::max),
            stats.search.predicted,
            stats.search.labelled
        );
        println!(
            "  motion samples: left {} ({} dropped), right {} ({} dropped); head track re-anchored {} times",
            stats.hands[0].samples,
            stats.hands[0].samples_dropped,
            stats.hands[1].samples,
            stats.hands[1].samples_dropped,
            stats.head_reanchors
        );
        // The whole session counted exactly as the live summary counts it (seconds of
        // processed frame sets in each state, `ControllerPositionTracker::summary_lines`).
        for (i, name) in ["left ", "right"].iter().enumerate() {
            let h = &stats.hands[i];
            let total: f64 = h.seconds.iter().sum();
            if total > 0.0 {
                let share = |k: usize| 100.0 * h.seconds[k] / total;
                println!(
                    "  whole session, {name} (as the live summary): tracked {:.1} %, coasting {:.1} %, lost {:.1} %, not seen yet {:.1} % of {:.1} s; {} re-acquisitions",
                    share(1),
                    share(2),
                    share(3),
                    share(0),
                    total,
                    h.restarts
                );
            }
        }
        print_census(&stats, &c.calibration_models);
        if let Some(p) = &options.census_csv {
            // Per LED facing a camera in each accepted pose of 10 LEDs or more
            // (`ControllerPositionStats::probes`); written by the first run only (later
            // runs keep the file the first run wrote).
            if !p.exists() || label == &options.runs[0].0 {
                let mut out = std::io::BufWriter::new(fs::File::create(p)?);
                writeln!(out, "host_ns,hand,room,led,camera,facing,ring_hidden,pose_leds,distance_m,matched,matched_peak,near_dx,near_dy,near_peak")?;
                // (Host time of the frame set: the log row of the same frame.)
                let host_of = |t: f64| rows.get(rows.partition_point(|(_, r)| r.time < t - 1e-6)).map_or(0, |(h, _)| *h);
                for q in &stats.probes {
                    writeln!(
                        out,
                        "{},{},{},{},{},{:.3},{},{},{:.3},{},{},{:.1},{:.1},{}",
                        host_of(q.time),
                        q.hand,
                        u8::from(q.room),
                        q.led,
                        q.camera,
                        q.facing,
                        u8::from(q.ring_hidden),
                        q.pose_leds,
                        q.distance,
                        u8::from(q.matched),
                        q.matched_peak,
                        q.near.0,
                        q.near.1,
                        q.near.2
                    )?;
                }
                out.flush()?;
            }
        }
        for w in &windows {
            println!("  {} ({:.1} s, from host {} ns):", w.name, (w.to_ns - w.from_ns) as f64 * 1e-9, w.from_ns);
            for (i, hand) in ["left ", "right"].iter().enumerate() {
                println!("    {hand}: {}", report_window(w, &rows, i));
            }
        }
        if let Some(out) = csv.as_mut() {
            let f = |v: Option<[f64; 3]>, i: usize| v.map_or(String::new(), |p| format!("{:.5}", p[i]));
            for (host, r) in &rows {
                writeln!(
                    out,
                    "{label},{:.4},{},{},{},{},{:.3},{},{},{},{},{},{},{},{},{:.3},{:.2},{:.2},{:.3},{:.3},{},{:.1},{},{},{:.4},{:.4},{:.4},{:.5},{:.5},{:.5},{:.5},{},{:.1},{:.6},{:.6},{:.6}",
                    (*host - c.first_host_ns) as f64 * 1e-9,
                    r.hand,
                    r.state.name(),
                    r.solved,
                    r.leds,
                    r.rms_px,
                    r.from_labels,
                    r.accepted,
                    f(r.estimate_world, 0),
                    f(r.estimate_world, 1),
                    f(r.estimate_world, 2),
                    f(r.solution_world, 0),
                    f(r.solution_world, 1),
                    f(r.solution_world, 2),
                    f64::from(r.processing) * 1e3,
                    r.solution_tilt_deg,
                    r.filter_tilt_deg,
                    r.speed,
                    r.accel_bias,
                    host,
                    r.sensor_yaw_offset_deg,
                    r.led_orientation.map_or(",,,".to_string(), |q| format!("{:.5},{:.5},{:.5},{:.5}", q[0], q[1], q[2], q[3])),
                    r.sensor_orientation.map_or(",,,".to_string(), |q| format!("{:.5},{:.5},{:.5},{:.5}", q[0], q[1], q[2], q[3])),
                    r.head_world.0[0],
                    r.head_world.0[1],
                    r.head_world.0[2],
                    r.head_world.1[0],
                    r.head_world.1[1],
                    r.head_world.1[2],
                    r.head_world.1[3],
                    r.refused.map_or("", |c| c.name()),
                    r.reference_offset_deg,
                    r.gyro_bias_taught[0],
                    r.gyro_bias_taught[1],
                    r.gyro_bias_taught[2]
                )?;
            }
        }
    }
    if let Some(mut w) = csv {
        w.flush()?;
    }
    println!(
        "(Room-frame figures are comparable with short-frame ones only where the room frames show the LEDs: in a guided session with both controllers held still in view they did all the time, synced or not; the head tracker uses the room frames whatever is chosen here.)"
    );
    Ok(())
}
