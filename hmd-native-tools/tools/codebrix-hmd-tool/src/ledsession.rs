//! The `led-session` and `led-analyse` subcommands: the scripted hardware session
//! that measures the basic LED questions (pulsed or constant without a timesync, does
//! the timesync take effect, the best exposure, gain, intensity and pulse offset, can
//! left and right be told apart by frame), and its offline analysis. The experiments
//! are numbered E1 exposure sweep without timesync, E2 phase sweeps, E3 intensity, E5
//! right controller one frame later (there is no E4); the plan
//! and the analysis are in [`codebrix_hmd_tracking::led_session`]. On the Samsung HMD
//! Odyssey's controllers the first run of this session is where the synchronised
//! pulsing was first seen to work; what it showed (one pulse per frame period, the
//! plateau of lit offsets, the dim tail, the intensity as a drive level) is written up
//! in `codebrix_hmd_wmr::controller::led`.
//!
//! It is the tool for a controller model whose LED timing is not yet known: it needs no
//! pose, no LED tracking and no starting guess beyond the reference's "a third of a frame
//! earlier", and its answers are what the profile's and the settings file's LED values
//! are made from. For controllers whose timing is known, `led-check` is the shorter test
//! of the whole tracking path.
//!
//! What to do: connect the headset, switch both controllers on, start the command, and
//! when told ("HOLD BOTH CONTROLLERS ...") hold both about 40 to 60 cm in front of the
//! headset with their LED rings facing it, as still as possible, until the end (about
//! 2.5 minutes; the start waits about 4.5 s per controller while its calibration is read,
//! then counts down 3 s). The steps are printed as they run, one line each: the
//! experiment, the exposure, the offsets, the intensity, and the measured LED energy,
//! blob count and frame-to-frame variation. At the end the analysis prints its answers
//! and a SUMMARY line (does the timesync take effect, what the LEDs do without it, the
//! best offset, the pulse length, the best intensity, can left and right be told apart
//! by frame), a suggested `controller_tracking` settings line, and per controller what
//! was sent (timesyncs, keepalives, whether the clock reset was answered).
//!
//! A good run on the Odyssey's controllers: the clock reset answered, the timesync taking
//! effect, a best offset near -3.5 ms (the plateau's centre; it moved by up to about
//! 0.8 ms between sessions), energy high on the plateau and low elsewhere. A bad run: no
//! timesyncs sent ("reports without a timesync to send": no frame times or controller
//! clock yet), the clock reset NOT answered, or every step equally dark (the controllers
//! out of the cameras' view, or a model that ignores the timesync).
//!
//! `led-session` records the headset at 90 frames per second with controller frames
//! (a normal recording under `captures/NAME`, `captures/` being the run-time captures
//! folder, `codebrix_hmd_core::captures_dir()`), both controllers' raw reports, the
//! timesyncs and keepalives sent to them included (`captures/NAME-controllers.txt`),
//! and their calibrations (`captures/NAME-left-calibration.json`, `-right-`), while it
//! steps through the plan of [`codebrix_hmd_tracking::led_session`]; each step starts with a
//! note in the recording. `led-analyse` measures the recording again and prints the
//! answers; with `--coverage` it also replays the recording through the live
//! controller path twice, LEDs in short frames and in room frames.

use std::fs;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use codebrix_hmd_constellation::BlobConfig;
use codebrix_hmd_core::{Controller, Hand, HmdError, HmdResult};
use codebrix_hmd_record::recording::Recording;
use codebrix_hmd_record::{LiveConfig, LiveHeadset, Note, Poll, RecordingWriter, SensorEvent, SensorSource, WriterOptions};
use codebrix_hmd_tracking::led_session::{CyclePosition, Experiment, SessionPlan, SessionStep, StepResult, analyse, measure_frame_set, next_steps};
use codebrix_hmd_tracking::led_sync::{LedSync, LedSyncSettings};
use codebrix_hmd_wmr::camera::FrameSettings;
use codebrix_hmd_wmr::controller::led::decode_timesync;
use codebrix_hmd_wmr::controller::{RAW_REPORTS_HEADER, WmrController, find_controllers, raw_report_line};
use serde_json::json;

/// Options of `led-session`.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionOptions {
    name: String,
    plan: SessionPlan,
}

impl SessionOptions {
    /// Parses `--name NAME [--gain G] [--centre-offset US]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut name = None;
        let mut plan = SessionPlan::default();
        let mut it = args.iter();
        while let Some(&arg) = it.next() {
            let mut value = |n: &str| it.next().copied().ok_or_else(|| format!("{n} needs a value"));
            match arg {
                "--name" => {
                    let v = value(arg)?;
                    if !super::valid_name(v) {
                        return Err(format!("--name: {v:?} is not a plain name"));
                    }
                    name = Some(v.to_string());
                }
                "--gain" => {
                    let v = value(arg)?;
                    // From the driver's minimum (16, unity gain): it raises anything lower.
                    let min = codebrix_hmd_wmr::camera::MIN_GAIN;
                    plan.gain = v.parse().ok().filter(|g| *g >= min).ok_or_else(|| format!("--gain must be {min} to 255, not {v}"))?;
                }
                "--centre-offset" => {
                    let v = value(arg)?;
                    plan.centre_offset_us = v.parse().ok().filter(|o: &i64| o.abs() <= 40_000).ok_or_else(|| format!("--centre-offset must be -40000 to 40000 us, not {v}"))?;
                }
                other => return Err(format!("unknown option {other}")),
            }
        }
        Ok(Self { name: name.ok_or("--name NAME is needed")?, plan })
    }
}

/// Writes raw controller report lines.
struct RawFile(Mutex<std::io::BufWriter<fs::File>>);

impl RawFile {
    fn line(&self, s: &str) {
        let mut f = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(f, "{s}");
    }
}

/// One controller's thread: opens it with its LED sync, reads its calibration
/// (saved next to the recording), starts it and keeps reading until `stop`.
fn controller_thread(
    found: codebrix_hmd_wmr::controller::FoundController,
    hand: Hand,
    sync: Arc<LedSync>,
    raw: Arc<RawFile>,
    calibration_path: PathBuf,
    stop: Arc<AtomicBool>,
    started: Arc<AtomicBool>,
) -> std::thread::JoinHandle<HmdResult<codebrix_hmd_wmr::controller::led::LedSyncCounters>> {
    let label = if hand == Hand::Left { "Left" } else { "Right" };
    std::thread::spawn(move || {
        let d = &found.device;
        raw.line(&format!("# {label} = {} {:04x}:{:04x} \"{}\"", d.node.display(), d.vendor_id, d.product_id, d.name));
        let mut c = WmrController::open(&found)?;
        c.keep_raw_reports(true);
        c.set_led_control(Some(sync.control(hand)));
        let flush = |c: &mut WmrController| {
            let (reports, discarded) = c.take_raw_reports();
            if discarded > 0 {
                raw.line(&format!("# {label}: {discarded} reports discarded (buffer full)"));
            }
            for r in reports {
                raw.line(&raw_report_line(&r, label));
            }
        };
        let calibration = c.read_calibration();
        flush(&mut c);
        calibration?;
        if let Some(block) = c.config_block() {
            fs::write(&calibration_path, &block.json)?;
        }
        c.start()?;
        flush(&mut c);
        started.store(true, Ordering::Relaxed);
        let mut events = Vec::new();
        while !stop.load(Ordering::Relaxed) {
            events.clear();
            c.poll_events(Duration::from_millis(20), &mut events)?;
            flush(&mut c);
        }
        let _ = c.stop();
        flush(&mut c);
        Ok(c.led_sync_counters())
    })
}

fn apply(sync: &LedSync, step: &SessionStep) {
    for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
        sync.control(hand).set(LedSyncSettings {
            enabled: step.sync,
            intensity: step.intensity,
            offset_us: step.offset_us[i],
            auto_intensity: step.auto_intensity,
            ..LedSyncSettings::default()
        });
    }
}

/// Runs `led-session`.
pub fn run_session(options: &SessionOptions) -> HmdResult<()> {
    let captures = super::captures_dir().canonicalize()?;
    let dir = captures.join(&options.name);
    let raw_path = captures.join(format!("{}-controllers.txt", options.name));
    let cal = |h: &str| captures.join(format!("{}-{h}-calibration.json", options.name));
    for p in [&dir, &raw_path, &cal("left"), &cal("right")] {
        if p.exists() {
            return Err(HmdError::InvalidState(format!("{} exists already; choose another --name", p.display())));
        }
    }
    let plan = options.plan;
    println!("LED session: about {:.0} s of steps (E1 exposure sweep, E2 phase sweeps, E3 intensity, E5 split, final check)", plan.seconds());
    let profile = crate::profile::required()?;
    let found = find_controllers(&profile)?;
    let mut hands = Vec::new();
    for f in found {
        if let Some(h) = f.hand
            && !hands.iter().any(|(hh, _)| *hh == h)
        {
            hands.push((h, f));
        }
    }
    if hands.is_empty() {
        return Err(HmdError::NotFound("no controller is connected: switch both on with their Windows buttons first".into()));
    }
    println!("Controllers: {}", hands.iter().map(|(h, _)| format!("{h:?}")).collect::<Vec<_>>().join(", "));
    let sync = LedSync::new(LedSyncSettings::default());
    let raw = Arc::new(RawFile(Mutex::new(std::io::BufWriter::new(fs::OpenOptions::new().write(true).create_new(true).open(&raw_path)?))));
    raw.line(RAW_REPORTS_HEADER);
    let stop = Arc::new(AtomicBool::new(false));
    let mut threads = Vec::new();
    let mut started = Vec::new();
    for (hand, f) in hands {
        let s = Arc::new(AtomicBool::new(false));
        let path = cal(if hand == Hand::Left { "left" } else { "right" });
        threads.push((hand, controller_thread(f, hand, Arc::clone(&sync), Arc::clone(&raw), path, Arc::clone(&stop), Arc::clone(&s))));
        started.push(s);
    }
    let result = record(&profile, &dir, &plan, &sync, &started);
    stop.store(true, Ordering::Relaxed);
    for (hand, t) in threads {
        match t.join() {
            Ok(Ok(c)) => println!(
                "{hand:?} controller: clock reset {}, {} timesyncs, {} keepalives, {} reports without a timesync to send (no frame times or clock yet)",
                if c.clock_reset { "answered" } else if c.clock_reset_failed { "NOT answered" } else { "not sent" },
                c.timesyncs,
                c.keepalives,
                c.waiting
            ),
            Ok(Err(e)) => println!("{hand:?} controller: error {e}"),
            Err(_) => println!("{hand:?} controller: its thread panicked"),
        }
    }
    raw.0.lock().unwrap_or_else(|e| e.into_inner()).flush()?;
    let results = result?;
    let analysis = analyse(&results);
    let text = report_text(&analysis);
    println!("--- analysis (live measurements) ---\n{text}");
    fs::write(dir.join("led-analysis.txt"), &text)?;
    println!("Recording: {}\nController reports: {}\nAgain offline: hmd-tool led-analyse {} [--coverage]", dir.display(), raw_path.display(), dir.display());
    Ok(())
}

fn record(profile: &Arc<codebrix_hmd_profile::HeadsetProfile>, dir: &Path, plan: &SessionPlan, sync: &LedSync, started: &[Arc<AtomicBool>]) -> HmdResult<Vec<StepResult>> {
    let first = plan.opening()[0];
    // The session needs the model's controller frames (90 frames per second on the
    // Samsung HMD Odyssey).
    let frame_rate = codebrix_hmd_wmr::camera::CameraModel::from_profile(profile)?
        .controller_frame_rate()
        .ok_or_else(|| HmdError::InvalidState(format!("the headset profile \"{}\" describes no controller frames", profile.id)))?;
    let config = LiveConfig {
        frame_rate,
        controller_frames: true,
        controller_frame_settings: Some(FrameSettings { exposure_us: first.exposure_us, gain: first.gain }),
        ..LiveConfig::default()
    };
    let mut live = LiveHeadset::open(Arc::clone(profile), config)?;
    let writer = RecordingWriter::create(
        dir,
        live.info(),
        live.calibration_json(),
        &WriterOptions { software: format!("hmd-tool {} led-session", env!("CARGO_PKG_VERSION")), ..WriterOptions::default() },
    );
    let mut writer = match writer {
        Ok(w) => w,
        Err(e) => {
            let _ = live.stop();
            return Err(e);
        }
    };
    let outcome = steps(&mut live, &mut writer, plan, sync, started);
    let stopped = live.stop();
    let finished = writer.finish(json!({ "led_session": true, "error": outcome.as_ref().err().map(|e| e.to_string()) }));
    let results = outcome?;
    stopped?;
    finished?;
    Ok(results)
}

fn steps(live: &mut LiveHeadset, writer: &mut RecordingWriter, plan: &SessionPlan, sync: &LedSync, started: &[Arc<AtomicBool>]) -> HmdResult<Vec<StepResult>> {
    let blobs = BlobConfig::short_exposure();
    let mut position = CyclePosition::default();
    // Wait for the controllers, passing frames on. Reading a controller's calibration
    // takes about 4.5 s: MEASURED on the Samsung HMD Odyssey's controllers in the
    // report logs of ten development sessions, both hands, as 4.3 to 4.8 s from the
    // first firmware command to the clock-reset command that follows the read. The
    // 25 s limit is CHOSEN, a wide margin over that.
    let wait_until = Instant::now() + Duration::from_secs(25);
    println!("Waiting for the controllers to read their calibration...");
    println!("HOLD BOTH CONTROLLERS about 40-60 cm in front of the headset, LED rings facing it, as still as you can, until the end.");
    let mut countdown_from: Option<Instant> = None;
    loop {
        let all = started.iter().all(|s| s.load(Ordering::Relaxed));
        if all && countdown_from.is_none() {
            println!("Controllers running. Starting in 3 s.");
            countdown_from = Some(Instant::now());
        }
        if countdown_from.is_some_and(|t| t.elapsed() >= Duration::from_secs(3)) {
            break;
        }
        if Instant::now() > wait_until {
            if started.iter().any(|s| s.load(Ordering::Relaxed)) {
                println!("Not every controller started; going on with those that did.");
                break;
            }
            return Err(HmdError::Timeout("no controller started within 25 s".into()));
        }
        pass_on(live, writer, sync, &mut position)?;
    }
    let mut results: Vec<StepResult> = Vec::new();
    while let Some(stage) = next_steps(plan, &results) {
        let n = stage.len();
        for (k, step) in stage.into_iter().enumerate() {
            apply(sync, &step);
            live.set_controller_frame_settings(FrameSettings { exposure_us: step.exposure_us, gain: step.gain })?;
            writer.push(SensorEvent::Note(Note { host_ns: codebrix_hmd_record::monotonic_ns(), text: step.note() }))?;
            let start = Instant::now();
            let mut frames = Vec::new();
            while start.elapsed().as_secs_f64() < step.seconds {
                if let Some((set, p)) = pass_on(live, writer, sync, &mut position)? {
                    let t = start.elapsed().as_secs_f64();
                    if t >= plan.settle_s
                        && let Some(mut m) = measure_frame_set(&set, &blobs)
                    {
                        m.t = t;
                        m.position = p;
                        frames.push(m);
                        if step.auto_intensity {
                            // Without poses here, the brightest blobs stand in for the
                            // matched ones (the controllers are held in view).
                            for hand in [Hand::Left, Hand::Right] {
                                sync.report_brightness(hand, (m.blobs > 0).then_some(m.top_peak));
                            }
                        }
                    }
                }
            }
            let r = StepResult { step, frames };
            println!(
                "  [{:>5} {:>2}/{n}] {:>4} us, offset {:>6},{:>6} us, intensity {:>3}{}{}: energy {:>7.0}, {:>4.1} blobs, variation {:.2}",
                step.experiment.name(),
                k + 1,
                step.exposure_us,
                step.offset_us[0],
                step.offset_us[1],
                step.intensity,
                if step.sync { "" } else { " (no sync)" },
                if step.auto_intensity { format!(" auto now {}", sync.control(Hand::Left).settings().intensity) } else { String::new() },
                r.energy(),
                r.frames.iter().map(|m| m.blobs as f32).sum::<f32>() / r.frames.len().max(1) as f32,
                r.energy_variation()
            );
            results.push(r);
        }
    }
    Ok(results)
}

/// Polls one event, records it and keeps the LED sync's frame cadence; returns
/// controller frame sets with their place in the cycle.
fn pass_on(live: &mut LiveHeadset, writer: &mut RecordingWriter, sync: &LedSync, position: &mut CyclePosition) -> HmdResult<Option<(codebrix_hmd_record::FrameSet, u8)>> {
    let event = match live.poll(Duration::from_millis(5))? {
        Poll::Event(e) => e,
        Poll::Idle => return Ok(None),
        Poll::End => return Err(HmdError::InvalidState("the headset stream ended".into())),
    };
    let out = if let SensorEvent::Frames(set) = &event {
        let p = position.next(set.kind());
        if let (Some(kind), Some(f)) = (set.kind(), set.frames.first()) {
            sync.note_frame_set(kind, set.sequence, f.host_exposure_midpoint_ns);
        }
        Some((set.clone(), p))
    } else {
        None
    };
    writer.push(event)?;
    Ok(out)
}

fn report_text(a: &codebrix_hmd_tracking::led_session::LedAnalysis) -> String {
    let mut s = String::new();
    for l in &a.lines {
        s.push_str(l);
        s.push('\n');
    }
    s.push_str(&format!(
        "SUMMARY: timesync takes effect: {}; without timesync: {}; best offset: {}; pulse length: {}; best intensity: {}; left/right by frame: {}\n",
        a.sync_takes_effect.map_or("not tested", |b| if b { "yes" } else { "no" }),
        a.without_sync,
        a.best_offset_us.map_or("none".into(), |o| format!("{o} us")),
        a.pulse_length_us.map_or("unknown".into(), |p| format!("about {p} us or less")),
        a.best_intensity.map_or("none".into(), |i| i.to_string()),
        a.split_works.map_or("not tested", |b| if b { "yes" } else { "no" }),
    ));
    if let Some(o) = a.best_offset_us {
        s.push_str(&format!(
            "Settings file (controller_tracking): {{\"frames\": \"short\", \"led_sync\": true, \"led_offset_us\": {o}, \"led_intensity\": {}, \"exposure_us\": 400}}\n",
            a.best_intensity.unwrap_or(200)
        ));
        // This session drives both controllers with the same offset and cannot tell
        // their blobs apart by frame, so what it finds is one offset for both. The two
        // controllers of the development hardware needed different offsets, and the
        // LED sync loops find each one's own plateau from its start value; hence the
        // note on the per-controller keys.
        s.push_str(
            "  (led_offset_us is one start offset for both controllers, measured here for both together; \
             led_offset_left_us and led_offset_right_us set each controller's own, and the LED sync loops \
             look for each controller's best offset from there)\n",
        );
    }
    s
}

/// Options of `led-analyse`.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalyseOptions {
    dir: PathBuf,
    coverage: bool,
    blobs: Option<PathBuf>,
}

impl AnalyseOptions {
    /// Parses `DIR [--coverage] [--blobs FILE]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut dir = None;
        let mut coverage = false;
        let mut blobs = None;
        let mut it = args.iter();
        while let Some(&a) = it.next() {
            match a {
                "--coverage" => coverage = true,
                "--blobs" => blobs = Some(PathBuf::from(it.next().ok_or("--blobs needs a file")?)),
                o if o.starts_with("--") => return Err(format!("unknown option {o}")),
                d => dir = Some(PathBuf::from(d)),
            }
        }
        Ok(Self { dir: dir.ok_or("led-analyse needs the recording directory")?, coverage, blobs })
    }
}

/// Writes every blob of every frame set of a recording as one CSV line (for analysis
/// outside the tool): controller frames with the short-exposure detector, room frames
/// with the room detector; the recording's notes as lines starting with `note`.
fn export_blobs(dir: &Path, out: &Path) -> HmdResult<()> {
    let recording = Recording::open(dir, crate::profile::for_recordings()?.as_ref())?;
    let mut events = recording.events()?;
    events.set_threads(2);
    let mut w = std::io::BufWriter::new(fs::File::create(out)?);
    writeln!(w, "host_ns,sequence,kind,position,camera,exposure_us,gain,x,y,peak,pixels,energy,radius,background")?;
    let (short, room) = (BlobConfig::short_exposure(), BlobConfig::room());
    let mut position = CyclePosition::default();
    let mut sets = 0u64;
    while let Some(event) = events.next_event()? {
        match &event {
            SensorEvent::Note(n) => writeln!(w, "note,{},{}", n.host_ns, n.text.replace(',', ";"))?,
            SensorEvent::Frames(set) => {
                sets += 1;
                let p = position.next(set.kind());
                let controller = set.kind() == Some(codebrix_hmd_core::CameraFrameKind::ControllerTracking);
                let kind = if controller { 'c' } else { 'r' };
                for f in &set.frames {
                    let blobs = codebrix_hmd_constellation::detect_blobs(&codebrix_hmd_constellation::GreyImage::of_frame(f), if controller { &short } else { &room });
                    // A frame without blobs still gets one line (camera, settings).
                    if blobs.is_empty() {
                        writeln!(w, "{},{},{kind},{p},{},{},{},,,,,,,", f.host_exposure_midpoint_ns, set.sequence, f.camera, f.exposure_us, f.gain)?;
                    }
                    for b in blobs {
                        writeln!(
                            w,
                            "{},{},{kind},{p},{},{},{},{:.2},{:.2},{},{},{:.0},{:.2},{:.1}",
                            f.host_exposure_midpoint_ns, set.sequence, f.camera, f.exposure_us, f.gain, b.centre.x, b.centre.y, b.peak, b.pixels, b.energy, b.radius, b.background
                        )?;
                    }
                }
            }
            _ => {}
        }
    }
    w.flush()?;
    println!("{sets} frame sets written to {}", out.display());
    Ok(())
}

/// Runs `led-analyse`.
pub fn run_analyse(options: &AnalyseOptions) -> HmdResult<()> {
    let dir = options.dir.canonicalize()?;
    if let Some(out) = &options.blobs {
        return export_blobs(&dir, out);
    }
    let blobs = BlobConfig::short_exposure();
    let recording = Recording::open(&dir, crate::profile::for_recordings()?.as_ref())?;
    crate::profile::announce_recording(&recording);
    let mut events = recording.events()?;
    let mut position = CyclePosition::default();
    let mut results: Vec<StepResult> = Vec::new();
    let mut current: Option<(SessionStep, u64, Vec<codebrix_hmd_tracking::led_session::FrameMeasure>)> = None;
    let mut step_starts: Vec<(u64, SessionStep)> = Vec::new();
    while let Some(event) = events.next_event()? {
        match &event {
            SensorEvent::Note(n) => {
                if let Some(step) = SessionStep::parse_note(&n.text) {
                    if let Some((s, _, frames)) = current.take() {
                        results.push(StepResult { step: s, frames });
                    }
                    step_starts.push((n.host_ns, step));
                    current = Some((step, n.host_ns, Vec::new()));
                }
            }
            SensorEvent::Frames(set) => {
                let p = position.next(set.kind());
                if let Some((step, start, frames)) = current.as_mut() {
                    let t = set.host_delivered_ns.saturating_sub(*start) as f64 * 1e-9;
                    if t >= SessionPlan::default().settle_s
                        && t <= step.seconds
                        && let Some(mut m) = measure_frame_set(set, &blobs)
                    {
                        m.t = t;
                        m.position = p;
                        frames.push(m);
                    }
                }
            }
            _ => {}
        }
    }
    if let Some((s, _, frames)) = current.take() {
        results.push(StepResult { step: s, frames });
    }
    if results.is_empty() {
        return Err(HmdError::InvalidState(format!("{} has no led-session steps", dir.display())));
    }
    let analysis = analyse(&results);
    println!("{} steps measured.\n{}", results.len(), report_text(&analysis));
    // What was sent to the controllers, per step.
    let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let raw_path = dir.with_file_name(format!("{name}-controllers.txt"));
    let timeline = codebrix_hmd_tracking::sync_timeline::sync_timeline_path(&dir);
    if timeline.exists() {
        println!("LED sync history of this session (the loops' changes as they happened): {}", timeline.display());
    }
    if raw_path.exists() {
        sent_per_step(&raw_path, &step_starts)?;
    } else {
        println!("(no {} beside the recording: the packets sent are not checked)", raw_path.display());
    }
    if options.coverage {
        let cal = |h: &str| dir.with_file_name(format!("{name}-{h}-calibration.json"));
        for frames in ["short", "room"] {
            println!("--- coverage with the LEDs looked for in {frames} frames (replay in real time) ---");
            // Without a measured best offset: -3704 us, the session plan's default
            // centre (`SessionPlan::centre_offset_us`: a third of the 11.1 ms frame
            // period earlier, the reference driver's timing). This is not the LED
            // tracking's own start offset (`ControllerPositionConfig::led_offsets_us`).
            // The single key `led_offset_us` sets both controllers' start offsets.
            let tuning = format!(
                "{{\"led_offset_us\": {}, \"led_intensity\": {}}}",
                analysis.best_offset_us.unwrap_or(-3704),
                analysis.best_intensity.unwrap_or(200)
            );
            let args = [
                dir.to_str().unwrap_or_default(),
                "--controllers",
                raw_path.to_str().unwrap_or_default(),
                "--left",
                &cal("left").display().to_string(),
                "--right",
                &cal("right").display().to_string(),
                "--frames",
                frames,
                "--tuning",
                &tuning,
            ]
            .map(String::from);
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let o = super::ctrllive::CtrlLiveOptions::parse(&refs).map_err(HmdError::InvalidState)?;
            super::ctrllive::run(&o)?;
        }
    }
    Ok(())
}

/// Counts the timesyncs and keepalives written to each controller in each step, and
/// the intensities sent during the final step (the brightness loop at work).
fn sent_per_step(raw_path: &Path, steps: &[(u64, SessionStep)]) -> HmdResult<()> {
    let mut counts = vec![[0u32; 4]; steps.len()];
    let mut final_intensity: [Vec<u16>; 2] = [Vec::new(), Vec::new()];
    for line in BufReader::new(fs::File::open(raw_path)?).lines() {
        let line = line?;
        let mut f = line.split_whitespace();
        let (Some(host), Some(label), Some("out"), Some(_)) = (f.next(), f.next(), f.next(), f.next()) else { continue };
        let Ok(host) = host.parse::<u64>() else { continue };
        let hand = match label {
            "Left" => 0,
            "Right" => 1,
            _ => continue,
        };
        let bytes: Vec<u8> = f.filter_map(|b| u8::from_str_radix(b, 16).ok()).collect();
        let Some(i) = steps.iter().rposition(|(t, _)| *t <= host) else { continue };
        // Report 0x03 is the LED-control timesync, 0x05 the keepalive (both from the
        // reference driver; see codebrix_hmd_wmr::controller::led).
        match bytes.first() {
            Some(0x03) => {
                counts[i][hand * 2] += 1;
                if steps[i].1.experiment == Experiment::Final
                    && let Some(t) = decode_timesync(&bytes)
                {
                    final_intensity[hand].push(t.intensity);
                }
            }
            Some(0x05) => counts[i][hand * 2 + 1] += 1,
            _ => {}
        }
    }
    let quiet = steps.iter().zip(&counts).filter(|((_, s), c)| s.sync && c[0] + c[2] == 0).count();
    let total: [u32; 4] = counts.iter().fold([0; 4], |a, c| [a[0] + c[0], a[1] + c[1], a[2] + c[2], a[3] + c[3]]);
    println!(
        "Sent: left {} timesyncs and {} keepalives, right {} and {}; {} steps with timesync on had none",
        total[0], total[1], total[2], total[3], quiet
    );
    for (h, v) in final_intensity.iter().enumerate() {
        if let (Some(a), Some(b)) = (v.first(), v.last()) {
            println!(
                "Final step, {} controller: intensity {a} -> {b} (range {}..{}) with the brightness loop on",
                if h == 0 { "left" } else { "right" },
                v.iter().min().unwrap_or(a),
                v.iter().max().unwrap_or(b)
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed() {
        let o = SessionOptions::parse(&["--name", "ctrl-leds-3", "--gain", "32"]).unwrap();
        assert_eq!((o.name.as_str(), o.plan.gain), ("ctrl-leds-3", 32));
        assert!(SessionOptions::parse(&[]).is_err());
        assert!(SessionOptions::parse(&["--name", "../x"]).is_err());
        assert!(SessionOptions::parse(&["--name", "a", "--gain", "0"]).is_err());
        assert!(SessionOptions::parse(&["--name", "a", "--gain", "15"]).is_err());
        let a = AnalyseOptions::parse(&["captures/x", "--coverage"]).unwrap();
        assert!(a.coverage);
        assert!(AnalyseOptions::parse(&["--coverage"]).is_err());
    }
}
