//! The `led-check` subcommand: one short hardware session for the LED tracking, run by
//! sound (this command does not open the headset's display, so the wearer sees nothing
//! and the phases are announced by sound alone): a start cue, phases with the hands doing one
//! thing each (still, sweeps, arm's length, wrists, fast, crossed, one away, both on the
//! lap), each announced by its own sound, then optionally a short re-run of measurements
//! (intensity steps, each controller's phase plateau), and a done cue.
//!
//! Everything runs as the applications run it: the cameras at 90 frames per second with
//! the short controller frames at the default exposure and gain, the controllers' LEDs
//! synchronised (each controller's phase found by its loop, the brightness loop on),
//! LED tracking with the default settings (`--train-type` aside). It records the headset
//! (cameras, motion sensor, a note at every phase) to `captures/NAME` (`captures/` is the
//! run-time captures folder, `codebrix_hmd_core::captures_dir()`), both controllers' reports and
//! every packet sent to them to `captures/NAME-controllers.txt`, and their calibrations to
//! `captures/NAME-left-calibration.json` and `-right-`, and the LED sync loops' history
//! (every offset, intensity and state change with the measurement that caused it, and the
//! status lines once a second) to `captures/NAME-sync.txt` (format:
//! `codebrix_hmd_tracking::sync_timeline`). `hmd-tool led-eval captures/NAME` then reports per
//! phase and hand; `hmd-tool led-analyse captures/NAME` the re-run.
//!
//! `--phases` picks phases by letter (a short subset is easier to follow by sound alone;
//! the beeps then count from 1 within the chosen phases),
//! `--train-type` sets the timesyncs' LED train type for the whole session, and
//! `--train-types` appends 3 s each of train types 2 and 3 to the re-run (what they do
//! is documented at `codebrix_hmd_wmr::controller::led::LedSyncSettings::flags`, measured with
//! this option on the Samsung HMD Odyssey's controllers). Phase notes start with
//! `codebrix_hmd_tracking::led_session::CHECK_NOTE_PREFIX`, which `led-eval` splits the
//! recording by.
//!
//! # Running it
//!
//! Wear the headset (or sit with it on the head: its cameras must look where the hands
//! are; it shows no picture) with headphones or the headset's audio on, both controllers
//! switched on. The command waits up to 60 s until both controllers are tracking (it goes
//! on with one if only one comes), plays the start cue and gives 8 s with both held in
//! front while each controller's LED sync loop finds its phase. Then each phase is
//! announced by its animal call and its number in beeps; do what the phase asks (the
//! table of [`PHASES`]; the terminal prints it too, for a helper to read out) until the
//! next cue. Phases are 15 s by default (E 12 s), the whole session about 3 minutes with
//! the re-run, which asks for both controllers held still in front again. Eight
//! activities in a row are hard to follow by sound alone; `--phases` with one or two
//! letters (for example `--phases AE --no-rerun`) is the practical way to test something
//! particular.
//!
//! While it runs the LED tracking's status line is printed every 2 s and the controller
//! manager's notices as they come; at the end, per controller, the connections and
//! losses, the LED tracking's summary lines (shares tracked per hand), what was written,
//! and the commands for the offline analysis. The judgement is made offline: `hmd-tool
//! led-eval captures/NAME` gives per phase and hand the share of frames tracked, the
//! re-acquisitions and the losses by cause. On the Odyssey's controllers, with the
//! tracking as this repository has it, the development sessions replayed at 100 % tracked for still and
//! slow phases (A, B, D), 90 to 100 % for arm's length and crossed hands, and about
//! 94 to 97 % for fast motion. Much lower figures in still phases point at the LED sync
//! (look at `NAME-sync.txt`: offsets wandering, intensity at 399) or at the controllers
//! not facing the cameras; "connection lost" notices point at Bluetooth.
//!
//! The sounds (codebrix-hmd-audio's one-shots, through the headset's headphones when the
//! sound server offers them, else the default output; `--no-sound` runs without them).
//! Phase numbers count within the phases chosen with `--phases`:
//!
//! | when | sound |
//! |------|-------|
//! | start (hold both in front) | three rising tones |
//! | each phase | the phase's animal call, then as many short beeps as its number |
//! | phase H, 60 % of the way through: lift both back up | two low beeps |
//! | main part done | the hand-over chord |
//! | re-run steps (and each `--train-types` step) | one high beep each |
//! | all done | the win shimmer |

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use codebrix_hmd_audio::{AudioEngine, OneShot, OutputConfig, OutputTarget, Placement, Species};
use codebrix_hmd_core::{Controller, ControllerEvent, Hand, HmdError, HmdResult, Pose};
use codebrix_hmd_record::{LiveConfig, LiveHeadset, WriterOptions};
use codebrix_hmd_tracking::controller_position::ControllerPositionConfig;
use codebrix_hmd_tracking::controllers::{ControllerCandidate, ControllerManager, ControllerManagerConfig, ControllerPhase, ControllerSource};
use codebrix_hmd_tracking::led_session::{CHECK_NOTE_PREFIX, Experiment, SessionStep};
use codebrix_hmd_tracking::led_sync::{LedSync, LedSyncSettings};
use codebrix_hmd_tracking::sync_timeline::{SyncTimelineWriter, host_now_ns};
use codebrix_hmd_tracking::{HeadTracker, HeadTrackerConfig, RecordTarget};
use codebrix_hmd_vio::VioConfig;
use codebrix_hmd_wmr::controller::{FoundController, WmrController};

/// One phase of the session.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CheckPhase {
    /// Letter (A to H) and number (1 to 8).
    pub letter: char,
    /// The animal whose call announces it.
    pub species: Species,
    /// What the wearer does.
    pub what: &'static str,
    /// Its length relative to the standard phase length.
    pub length: f64,
}

/// The phases, in order.
pub const PHASES: [CheckPhase; 8] = [
    CheckPhase { letter: 'A', species: Species::Raccoon, what: "hold both still in front of you, rings towards the headset", length: 1.0 },
    CheckPhase { letter: 'B', species: Species::Bunny, what: "move both slowly side to side and up and down", length: 1.0 },
    CheckPhase { letter: 'C', species: Species::Fox, what: "reach out to arm's length and back, again and again", length: 1.0 },
    CheckPhase { letter: 'D', species: Species::Deer, what: "turn the wrists so the rings face different ways", length: 1.0 },
    CheckPhase { letter: 'E', species: Species::Beaver, what: "move both fast (shake, punch, swing)", length: 0.8 },
    CheckPhase { letter: 'F', species: Species::Raccoon, what: "cross the hands, one behind the other, and back", length: 1.0 },
    CheckPhase { letter: 'G', species: Species::Bunny, what: "lower the right one out of view, then bring it back", length: 1.0 },
    CheckPhase { letter: 'H', species: Species::Fox, what: "rest both on the lap (out of view); at the two low beeps lift both back in front", length: 1.0 },
];

/// Options of `led-check`.
#[derive(Debug, Clone, PartialEq)]
pub struct LedCheckOptions {
    name: String,
    phase_seconds: f64,
    rerun: bool,
    train_types: bool,
    sound: bool,
    /// The phases to run, in the order given (default: all eight).
    phases: Vec<CheckPhase>,
    /// The LED train type the timesyncs carry (1 to 3; see
    /// `codebrix_hmd_wmr::controller::led::LedSyncSettings::flags`).
    train_type: u8,
}

impl LedCheckOptions {
    /// Parses `--name NAME [--phase-seconds S] [--phases LETTERS|none] [--train-type N]
    /// [--no-rerun] [--train-types] [--no-sound]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut o = LedCheckOptions { name: String::new(), phase_seconds: 15.0, rerun: true, train_types: false, sound: true, phases: PHASES.to_vec(), train_type: 1 };
        let mut it = args.iter();
        while let Some(&arg) = it.next() {
            let mut value = |n: &str| it.next().copied().ok_or_else(|| format!("{n} needs a value"));
            match arg {
                "--name" => {
                    let v = value(arg)?;
                    if !super::valid_name(v) {
                        return Err(format!("--name: {v:?} is not a plain name"));
                    }
                    o.name = v.to_string();
                }
                "--phase-seconds" => {
                    let v = value(arg)?;
                    o.phase_seconds = v.parse().ok().filter(|s: &f64| (5.0..=60.0).contains(s)).ok_or_else(|| format!("--phase-seconds must be 5 to 60, not {v}"))?;
                }
                "--phases" => {
                    // Letters of the phases to run, in order ("AB"); "none" runs only the re-run.
                    let v = value(arg)?;
                    o.phases = if v == "none" {
                        Vec::new()
                    } else {
                        v.chars()
                            .map(|c| PHASES.iter().find(|p| p.letter == c.to_ascii_uppercase()).copied().ok_or_else(|| format!("--phases: no phase {c:?} (A to H, or none)")))
                            .collect::<Result<_, _>>()?
                    };
                }
                "--train-type" => {
                    let v = value(arg)?;
                    o.train_type = v.parse().ok().filter(|t: &u8| (1..=3).contains(t)).ok_or_else(|| format!("--train-type must be 1, 2 or 3, not {v}"))?;
                }
                "--no-rerun" => o.rerun = false,
                "--train-types" => o.train_types = true,
                "--no-sound" => o.sound = false,
                other => return Err(format!("unknown option {other}")),
            }
        }
        if o.name.is_empty() {
            return Err("--name NAME is needed".into());
        }
        Ok(o)
    }
}

/// Writes raw controller report lines on a thread of its own.
struct RawWriter {
    sender: Mutex<Option<std::sync::mpsc::Sender<String>>>,
    thread: Mutex<Option<std::thread::JoinHandle<std::io::Result<u64>>>>,
}

impl RawWriter {
    fn create(path: &std::path::Path) -> HmdResult<Self> {
        let file = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        let (sender, receiver) = std::sync::mpsc::channel::<String>();
        let thread = std::thread::Builder::new()
            .name("hmd-ctrl-record".into())
            .spawn(move || {
                let mut out = std::io::BufWriter::new(file);
                writeln!(out, "{}", codebrix_hmd_wmr::controller::RAW_REPORTS_HEADER)?;
                let mut lines = 0u64;
                for line in receiver {
                    writeln!(out, "{line}")?;
                    lines += 1;
                }
                out.flush()?;
                Ok(lines)
            })
            .map_err(HmdError::Io)?;
        Ok(Self { sender: Mutex::new(Some(sender)), thread: Mutex::new(Some(thread)) })
    }

    fn write(&self, line: String) {
        if let Some(s) = self.sender.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = s.send(line);
        }
    }

    fn finish(&self) -> Option<std::io::Result<u64>> {
        self.sender.lock().unwrap_or_else(|e| e.into_inner()).take();
        let thread = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        thread.join().ok()
    }
}

/// The real controllers, with the LED sync, every report written out, and the
/// calibrations saved.
struct CheckControllers {
    profile: Arc<codebrix_hmd_profile::HeadsetProfile>,
    found: Mutex<std::collections::HashMap<String, FoundController>>,
    led_sync: Arc<LedSync>,
    raw: Arc<RawWriter>,
    calibration: [PathBuf; 2],
}

impl ControllerSource for CheckControllers {
    fn enumerate(&self) -> HmdResult<Vec<ControllerCandidate>> {
        let found = codebrix_hmd_wmr::controller::find_controllers(&self.profile)?;
        let mut map = self.found.lock().unwrap_or_else(|e| e.into_inner());
        map.clear();
        Ok(found
            .into_iter()
            .map(|f| {
                let key = f.device.node.display().to_string();
                let c = ControllerCandidate { key: key.clone(), hand: f.hand, name: f.device.name.clone() };
                map.insert(key, f);
                c
            })
            .collect())
    }

    fn open(&self, candidate: &ControllerCandidate) -> HmdResult<Box<dyn Controller>> {
        let found = self.found.lock().unwrap_or_else(|e| e.into_inner()).get(&candidate.key).cloned();
        let found = found.ok_or_else(|| HmdError::NotFound(candidate.key.clone()))?;
        let hand = found.hand.ok_or_else(|| HmdError::NotFound(format!("{}: which hand?", candidate.key)))?;
        let label = if hand == Hand::Left { "Left" } else { "Right" };
        let d = &found.device;
        self.raw.write(format!("# {label} = {} {:04x}:{:04x} \"{}\"", d.node.display(), d.vendor_id, d.product_id, d.name));
        let mut inner = WmrController::open(&found)?;
        inner.set_led_control(Some(self.led_sync.control(hand)));
        inner.keep_raw_reports(true);
        Ok(Box::new(Recorded { inner, label, raw: Arc::clone(&self.raw), calibration: self.calibration[hand.index()].clone() }))
    }
}

struct Recorded {
    inner: WmrController,
    label: &'static str,
    raw: Arc<RawWriter>,
    calibration: PathBuf,
}

impl Recorded {
    fn flush(&mut self) {
        let (reports, discarded) = self.inner.take_raw_reports();
        if discarded > 0 {
            self.raw.write(format!("# {}: {discarded} reports discarded (buffer full)", self.label));
        }
        for r in reports {
            self.raw.write(codebrix_hmd_wmr::controller::raw_report_line(&r, self.label));
        }
    }
}

impl Controller for Recorded {
    fn model_name(&self) -> &str {
        self.inner.model_name()
    }

    fn hand(&self) -> Option<Hand> {
        self.inner.hand()
    }

    fn read_calibration(&mut self) -> HmdResult<codebrix_hmd_core::ControllerCalibration> {
        let result = self.inner.read_calibration();
        self.flush();
        // The first calibration read of each hand is kept (a reconnection reads it again).
        if let Some(block) = self.inner.config_block()
            && !self.calibration.exists()
        {
            let _ = fs::write(&self.calibration, &block.json);
        }
        result
    }

    fn start(&mut self) -> HmdResult<()> {
        let result = self.inner.start();
        self.flush();
        result
    }

    fn poll_events(&mut self, timeout: Duration, events: &mut Vec<ControllerEvent>) -> HmdResult<usize> {
        let result = self.inner.poll_events(timeout, events);
        self.flush();
        result
    }

    fn stop(&mut self) -> HmdResult<()> {
        let result = self.inner.stop();
        self.flush();
        let c = self.inner.led_sync_counters();
        self.raw.write(format!(
            "# {}: LED sync: clock reset {}, {} timesyncs, {} keepalives, {} held back, {} clock jumps, {} reports synced, {} reports stopped, {} restarts",
            self.label,
            if c.clock_reset { "answered" } else { "not answered" },
            c.timesyncs,
            c.keepalives,
            c.held_back,
            c.clock_jumps,
            c.status_synced,
            c.status_stopped,
            c.restarts
        ));
        result
    }
}

/// The cues.
struct Cues(Option<AudioEngine>);

impl Cues {
    fn play(&self, sound: OneShot) {
        if let Some(e) = &self.0 {
            e.play(sound, Placement::CENTRE);
        }
    }

    fn tone(&self, frequency_hz: f32, seconds: f32) {
        self.play(OneShot::TestTone { frequency_hz, seconds });
    }

    fn start(&self) {
        for f in [440.0, 660.0, 880.0] {
            self.tone(f, 0.25);
            std::thread::sleep(Duration::from_millis(380));
        }
    }

    fn phase(&self, number: usize, species: Species) {
        self.play(OneShot::Call(species));
        std::thread::sleep(Duration::from_millis(900));
        for _ in 0..number {
            self.tone(1320.0, 0.08);
            std::thread::sleep(Duration::from_millis(240));
        }
    }

    fn lift(&self) {
        for _ in 0..2 {
            self.tone(440.0, 0.2);
            std::thread::sleep(Duration::from_millis(350));
        }
    }
}

fn hand_settings(sync: &LedSync) -> [LedSyncSettings; 2] {
    [sync.control(Hand::Left).settings(), sync.control(Hand::Right).settings()]
}

/// Holds for `seconds`, printing the LED tracking's status every 2 s.
fn hold(seconds: f64, tracker: &HeadTracker, manager: &ControllerManager) {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    let mut next_print = Instant::now();
    while Instant::now() < end {
        for n in manager.take_notices() {
            println!("  {n}");
        }
        if Instant::now() >= next_print {
            next_print += Duration::from_secs(2);
            if let Some(leds) = tracker.controller_position() {
                println!("{}", leds.status_line());
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Runs `led-check`.
pub fn run(options: &LedCheckOptions) -> HmdResult<()> {
    let captures = super::captures_dir().canonicalize()?;
    let dir = captures.join(&options.name);
    let raw_path = captures.join(format!("{}-controllers.txt", options.name));
    let cal = |h: &str| captures.join(format!("{}-{h}-calibration.json", options.name));
    let sync_path = codebrix_hmd_tracking::sync_timeline::sync_timeline_path(&dir);
    for p in [&dir, &raw_path, &cal("left"), &cal("right"), &sync_path] {
        if p.exists() {
            return Err(HmdError::InvalidState(format!("{} exists already; choose another --name", p.display())));
        }
    }
    let cues = Cues(if options.sound {
        let config = OutputConfig { target: OutputTarget::HeadsetOrDefault, application_name: "LED check".into(), forest_birds: false, ..OutputConfig::default() };
        match AudioEngine::open(config) {
            Ok(e) => Some(e),
            Err(e) => return Err(HmdError::InvalidState(format!("the sound could not be opened ({e}); --no-sound runs without cues"))),
        }
    } else {
        None
    });
    let profile = crate::profile::required()?;
    let (mut config, warnings) = ControllerPositionConfig::for_profile(&profile).map_err(HmdError::InvalidState)?;
    for w in warnings {
        println!("{w}");
    }
    config.led.flags = options.train_type;
    let live = config.live_config(LiveConfig::default(), &profile)?;
    let headset_profile = Arc::clone(&profile);
    let record = RecordTarget { dir: dir.clone(), options: WriterOptions { software: format!("hmd-tool {} led-check", env!("CARGO_PKG_VERSION")), ..WriterOptions::default() } };
    let tracker = HeadTracker::start(
        move || LiveHeadset::open(headset_profile, live),
        HeadTrackerConfig { vio: Some(VioConfig::default()), controller_position: Some(config), record: Some(record), ..HeadTrackerConfig::default() },
    )?;
    let sync = tracker.led_sync().ok_or_else(|| HmdError::InvalidState("no LED sync (LED tracking did not start)".into()))?;
    let leds = tracker.controller_position().ok_or_else(|| HmdError::InvalidState("LED tracking did not start".into()))?;
    let raw = Arc::new(RawWriter::create(&raw_path)?);
    let status_source = leds.clone();
    let timeline = SyncTimelineWriter::start(&sync_path, Arc::clone(&sync), Some(Box::new(move || status_source.status_line().lines().map(String::from).collect())))?;
    let source = CheckControllers { profile: Arc::clone(&profile), found: Mutex::default(), led_sync: Arc::clone(&sync), raw: Arc::clone(&raw), calibration: [cal("left"), cal("right")] };
    let manager = ControllerManager::start(Arc::new(source), ControllerManagerConfig::default())?;
    manager.set_motion_sink(Some(leds.clone()));
    let result = session(options, &cues, &tracker, &manager, &sync);
    let summary = manager.stop();
    for (hand, s) in [Hand::Left, Hand::Right].iter().zip(&summary) {
        println!("  {} controller: {} connection(s), {} lost", codebrix_hmd_tracking::controllers::hand_name(*hand), s.connections, s.losses);
    }
    for line in leds.summary_lines() {
        println!("{line}");
    }
    match tracker.stop() {
        Ok(report) => {
            if let Some(Err(e)) = &report.recording {
                println!("recording: {e}");
            }
        }
        Err(e) => println!("tracking stopped with an error: {e}"),
    }
    match raw.finish() {
        Some(Ok(n)) => println!("controller reports: {n} lines in {}", raw_path.display()),
        Some(Err(e)) => println!("controller reports: writing failed: {e}"),
        None => {}
    }
    match timeline.finish() {
        Some(Ok(n)) => println!("LED sync timeline: {n} lines in {}", sync_path.display()),
        Some(Err(e)) => println!("LED sync timeline: writing failed: {e}"),
        None => {}
    }
    println!("Recording: {}\nNext: hmd-tool led-eval {} --compare room=room:{{}}\n      hmd-tool led-analyse {}", dir.display(), dir.display(), dir.display());
    if let Some(e) = cues.0 {
        std::thread::sleep(Duration::from_secs(5));
        e.close();
    }
    result
}

fn session(options: &LedCheckOptions, cues: &Cues, tracker: &HeadTracker, manager: &ControllerManager, sync: &LedSync) -> HmdResult<()> {
    println!("LED check: switch both controllers on; hold them in front of you. Waiting for them (up to 60 s)...");
    let waited = Instant::now();
    loop {
        for n in manager.take_notices() {
            println!("  {n}");
        }
        let views = manager.snapshot(Instant::now(), &Pose::IDENTITY);
        let running = views.iter().filter(|v| v.as_ref().is_some_and(|v| v.phase == ControllerPhase::Tracking)).count();
        if running == 2 {
            break;
        }
        if waited.elapsed() > Duration::from_secs(60) {
            if running == 0 {
                return Err(HmdError::Timeout("no controller started within 60 s".into()));
            }
            println!("Only one controller started; going on with it.");
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Start: three rising tones; both held in front while each controller's phase is
    // found (the phase loops sweep until they see their LEDs).
    println!("START: hold both in front (finding the LEDs' phases)");
    tracker.add_note(format!("{CHECK_NOTE_PREFIX} start hold both in front while the phases are found"));
    cues.start();
    hold(8.0, tracker, manager);
    for (k, p) in options.phases.iter().enumerate() {
        println!("PHASE {} ({}): {}", k + 1, p.letter, p.what);
        tracker.add_note(format!("{CHECK_NOTE_PREFIX} {} {}", p.letter, p.what));
        cues.phase(k + 1, p.species);
        let seconds = options.phase_seconds * p.length;
        if p.letter == 'H' {
            hold(seconds * 0.6, tracker, manager);
            println!("  lift both back in front");
            tracker.add_note(format!("{CHECK_NOTE_PREFIX} H2 both lifted back in front"));
            cues.lift();
            hold(seconds * 0.4, tracker, manager);
        } else {
            hold(seconds, tracker, manager);
        }
    }
    tracker.add_note(format!("{CHECK_NOTE_PREFIX} end"));
    println!("MAIN PART DONE");
    cues.play(OneShot::HandOver);
    std::thread::sleep(Duration::from_secs(3));
    if options.rerun {
        rerun(options, cues, tracker, manager, sync);
    }
    println!("ALL DONE");
    cues.play(OneShot::Win);
    Ok(())
}

/// The re-run: both held in front; the sync loops are switched off; intensity steps (20,
/// 60, 120, 250, 399 for 2.5 s each) at the offsets the loops had found, then each
/// controller's offset swept from -2000 to +2000 us around it in 250 us steps of 0.8 s
/// (intensity 120) while the other stays at its own; with `--train-types` 3 s each of
/// train types 2 and 3; finally the settings found are restored and the loops switched on.
fn rerun(options: &LedCheckOptions, cues: &Cues, tracker: &HeadTracker, manager: &ControllerManager, sync: &LedSync) {
    println!("RE-RUN: hold both still in front of you");
    sync.set_loops_enabled(false, false);
    sync.note(host_now_ns(), "re-run: loops off (the steps set offsets and intensities themselves)");
    let found = hand_settings(sync);
    let config = ControllerPositionConfig::default();
    let step = |experiment: Experiment, offsets: [i64; 2], intensity: u16, seconds: f64| {
        for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            sync.control(hand).set(LedSyncSettings { offset_us: offsets[i], intensity, auto_intensity: false, ..found[i] });
        }
        let s = SessionStep {
            experiment,
            exposure_us: config.exposure_us,
            gain: config.gain,
            sync: true,
            offset_us: offsets,
            intensity,
            auto_intensity: false,
            seconds,
        };
        tracker.add_note(s.note());
        sync.note(host_now_ns(), &format!("re-run step: {}", s.note()));
        cues.tone(1760.0, 0.06);
        hold(seconds, tracker, manager);
    };
    let base = [found[0].offset_us, found[1].offset_us];
    println!("  intensity steps at the offsets found ({} and {} us)", base[0], base[1]);
    for intensity in [20u16, 60, 120, 250, 399] {
        step(Experiment::Intensity, base, intensity, 2.5);
    }
    for (i, experiment) in [Experiment::SweepLeft, Experiment::SweepRight].into_iter().enumerate() {
        println!("  {} controller's phase plateau", if i == 0 { "left" } else { "right" });
        for k in -8..=8i64 {
            let mut o = base;
            o[i] += 250 * k;
            step(experiment, o, 120, 0.8);
        }
    }
    if options.train_types {
        println!("  LED train types 2 and 3 (then back to 1)");
        for flags in [2u8, 3] {
            for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
                sync.control(hand).set(LedSyncSettings { flags, offset_us: base[i], intensity: 120, auto_intensity: false, ..found[i] });
            }
            tracker.add_note(format!("{CHECK_NOTE_PREFIX} train flags={flags}"));
            sync.note(host_now_ns(), &format!("re-run: LED train type {flags}, intensity 120"));
            cues.tone(1760.0, 0.06);
            hold(3.0, tracker, manager);
        }
    }
    for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
        sync.control(hand).set(found[i]);
    }
    tracker.add_note(format!("{CHECK_NOTE_PREFIX} rerun end"));
    sync.set_loops_enabled(true, true);
    sync.note(host_now_ns(), "re-run end: the settings found before it restored, loops on");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed_and_the_session_is_two_to_three_minutes() {
        let o = LedCheckOptions::parse(&["--name", "ctrl-check-1"]).unwrap();
        assert_eq!((o.name.as_str(), o.rerun, o.train_types, o.sound), ("ctrl-check-1", true, false, true));
        assert!(LedCheckOptions::parse(&[]).is_err());
        assert!(LedCheckOptions::parse(&["--name", "x", "--phase-seconds", "2"]).is_err());
        let main: f64 = 8.0 + PHASES.iter().map(|p| o.phase_seconds * p.length).sum::<f64>();
        assert!((110.0..=150.0).contains(&main), "{main}");
        // The re-run: 5 intensity steps of 2.5 s and two sweeps of 17 steps of 0.8 s.
        let rerun = 5.0 * 2.5 + 2.0 * 17.0 * 0.8;
        assert!(main + rerun <= 200.0);
        // Each phase's sound differs from its neighbours' (the animal and the beep count).
        for w in PHASES.windows(2) {
            assert_ne!(w[0].species, w[1].species);
        }
    }
}
