//! Running an application on the headset: the display, head tracking (with position when
//! the cameras can be started), the controllers, recentring, the wear sensor, the watchdog
//! and the once-a-second status lines. This is the top of the path from device to picture:
//! `codebrix_hmd_tracking` (sensors, cameras, controllers) feeds it, `codebrix_hmd_display`
//! (output lease, lens correction, present) consumes what it renders; the session layer
//! (`codebrix-hmd-session`) runs [`run_headset`] on a render thread of its own.
//!
//! THREADS. [`run_headset`] runs on the RENDER THREAD (the caller's), which it asks for a
//! short time slice (`codebrix_hmd_tracking::cpu::make_current_thread_responsive`). Beside
//! it run: the head tracker's sensor thread (the motion sensor's 1000 samples a second go
//! through the orientation filter there; the cameras' frames are read there too), the
//! visual-inertial tracker's thread (head position), the controllers' manager thread
//! (their Bluetooth reports: buttons and their own motion sensors) and, with LED tracking on,
//! the LED tracking threads; with `--record`, the recorder's writer thread; and the
//! [`Watchdog`]'s thread. None of them waits for the render thread; it reads their newest
//! results.
//!
//! ONE FRAME, in order (the loop is paced by the display: the panel's refresh, 90 Hz in the
//! Odyssey's native 2880x1600 mode, gives an 11.1 ms frame):
//! 1. `HmdDisplay::begin_frame` waits for a free panel image (FIFO presentation: this is
//!    where the loop waits for the refresh) and works out the frame's target vblank and its
//!    DISPLAY TIME: the moment the panel's middle row is expected to light, from the vblank
//!    estimate, the panel's scan-out (the profile's) and the delay from scan-out to light.
//! 2. The head pose is sampled at once, PREDICTED for that display time
//!    (`HeadTracker::render_pose`): orientation from the fast path's filter, position from
//!    the pose fusion. The orientation is handed back to the frame (for reprojection).
//! 3. The controllers are read for the same display time ([`Controllers::update`]): the menu
//!    button's taps and holds, alignment, the hands' poses in the room.
//! 4. The volume buttons, the recentre chord and the eye separation (smoothed towards its
//!    target) are read; the runtime's interface takes its input ([`crate::activation`]),
//!    then the application's [`App::update`] runs (it may move the play space), then the
//!    interface lays itself out.
//! 5. Both eye views are formed in the world (the play space's transform of the head pose,
//!    the eye poses for this frame's separation, each eye's field of view) and the
//!    application records its eye passes ([`App::render`]); the runtime's own interface pass
//!    is recorded over them.
//! 6. `HmdDisplay::end_frame` submits that work at once, then (late latching, `--late-latch`,
//!    default 5.5 ms) sleeps until that long before the target vblank, and runs the lens
//!    correction; with reprojection on (the default, `--no-reproject`) it first predicts
//!    the orientation again for the moments the panel's top and bottom rows light (the
//!    panel scans out over the refresh) and corrects the picture by the rotation from the
//!    orientation it was rendered for to those. Then it presents. A frame too late for its
//!    target vblank is retargeted to a later one.
//! 7. Afterwards: the watchdog's heartbeat, the dynamic render scale's step (from the eye
//!    passes' GPU times, [`crate::scale`]), recentring, the wear sensor, the status lines.
//!
//! So the head orientation is sampled twice per frame: once at the frame's start, predicted
//! for its display time, to render with, and (with the defaults) once more about 5.5 ms
//! before vblank, to correct the picture for what the head did in between. The position is
//! sampled once; the reprojection corrects rotation only.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::Quat;
use codebrix_hmd_core::{OrientationPredictor, Pose, SeparationSmoother, StereoOptics, TrackingConfig, TrackingService};
use codebrix_hmd_profile::HeadsetProfile;
use codebrix_hmd_display::{DisplayOptions, Eye, HmdDisplay};
use codebrix_hmd_record::{LiveConfig, LiveHeadset};
use codebrix_hmd_tracking::controller_position::ControllerPositionConfig;
use codebrix_hmd_tracking::{HeadTracker, HeadTrackerConfig, PositionMode};
use codebrix_hmd_vio::VioConfig;
use codebrix_hmd_wmr::WmrHeadset;

use crate::app::{App, Control, EyeTargets, Gpu, eye_views};
use crate::args::RuntimeArgs;
use crate::controllers::{Controllers, START_TEXT, recentre_turn};
use crate::input::{FrameInput, HandInput, RecentreChord, RuntimeEvent};
use crate::scale::{RenderScale, ScaleController};
use crate::settings::EyeSeparation;
use crate::stats::TimeStats;

/// Frames left out of the summary statistics (mode set, pipeline warm-up).
const WARM_UP_FRAMES: usize = 10;
/// A frame that takes longer than this ends the process.
const FRAME_HANG: Duration = Duration::from_secs(3);
/// The first frame may take this long (device creation, mode set).
const FIRST_FRAME_HANG: Duration = Duration::from_secs(30);
/// How much longer than a time-limited run the watchdog lets the process live.
const WATCHDOG_GRACE: Duration = Duration::from_secs(30);
/// How long closing down may take once the frame loop has ended (the summary is printed
/// first; then the display closes, the cameras and the recorder stop). The frame rule
/// (`FRAME_HANG`) does not apply then. OBSERVED: when the frame rule still applied, closing
/// down a recorded session of 623 s (10.6 GB) took longer than its 3 s, the watchdog
/// ended the process, and the summary, the end of the session log and the recording's
/// summary.json were lost. The stream there ended with its end record, so the writer had
/// written everything; what it does next, before summary.json, is `sync_all` on the
/// 10.6 GB file, which waits until the gigabytes still in the page cache are on the disk
/// (INFERRED to be the slow step, not measured; the closing-down lines time each step, so
/// a long close shows which one). CHOSEN: 120 s, well above that (several GB at the disk's
/// speed) and the recorder's queue (`codebrix_hmd_record::DEFAULT_QUEUE_DEPTH` events:
/// about 7 s at 30 camera frame sets a second, about 6 s at 90).
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(120);
/// The head is recentred this long after the start (and only once the tracking has a
/// pose), so that the orientation filter has settled. Chosen; not derived from a
/// measurement.
const FIRST_RECENTRE: Duration = Duration::from_millis(800);

/// Ends the process if the run hangs: no frame for `FRAME_HANG`, no first frame for
/// `FIRST_FRAME_HANG`, a time-limited run going past its time plus `WATCHDOG_GRACE`, or,
/// once the frame loop has ended ([`Watchdog::closing_down`]), closing down taking longer
/// than `SHUTDOWN_LIMIT`. What it protects: a hung process would keep the headset's output
/// lease (the X server frees it only when the process ends) and the controllers' LED sync.
/// Before exiting it hands the controllers' LED rings back (`codebrix_hmd_wmr::controller::
/// release`: OBSERVED, a controller keeps following the last LED sync it was sent for
/// minutes after the program has gone, its ring lit as the sync drove it), and closes the
/// session log so that what was printed is kept. It checks five times a second on a thread
/// of its own; the frame loop's heartbeat is [`Watchdog::beat`] after every presented frame.
///
/// The watchdog's thread ends when the watchdog is dropped (after closing down finished):
/// an embedding library outlives its sessions, so a finished session's watchdog must not
/// end the process later.
pub struct Watchdog {
    base: Instant,
    heartbeat_ms: Arc<AtomicU64>,
    closing_ms: Arc<AtomicU64>,
    stopped: Arc<std::sync::atomic::AtomicBool>,
}

/// Why the watchdog ends the process now, if it does: `now` since its start, the last
/// frame's and the start of closing down's times (milliseconds since its start,
/// `u64::MAX`: none yet), the run's time limit.
fn watchdog_reason(now: Duration, last_beat_ms: u64, closing_ms: u64, limit: Option<Duration>) -> Option<String> {
    if closing_ms != u64::MAX {
        // Closing down: no frames come any more; only its own limit holds.
        return (now.saturating_sub(Duration::from_millis(closing_ms)) > SHUTDOWN_LIMIT)
            .then(|| format!("closing down took longer than {} s", SHUTDOWN_LIMIT.as_secs()));
    }
    if limit.is_some_and(|l| now > l) {
        Some(format!("the run did not finish within {} s", limit.map_or(0, |l| l.as_secs())))
    } else if last_beat_ms == u64::MAX && now > FIRST_FRAME_HANG {
        Some(format!("no frame within {} s of the start", FIRST_FRAME_HANG.as_secs()))
    } else if last_beat_ms != u64::MAX && now.saturating_sub(Duration::from_millis(last_beat_ms)) > FRAME_HANG {
        Some(format!("no frame for {} s", FRAME_HANG.as_secs()))
    } else {
        None
    }
}

impl Watchdog {
    /// Starts watching (`seconds`: the run's time limit, if it has one).
    pub fn start(seconds: Option<u64>) -> Self {
        let base = Instant::now();
        let heartbeat_ms = Arc::new(AtomicU64::new(u64::MAX));
        let closing_ms = Arc::new(AtomicU64::new(u64::MAX));
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let beat = Arc::clone(&heartbeat_ms);
        let closing = Arc::clone(&closing_ms);
        let stop = Arc::clone(&stopped);
        std::thread::spawn(move || {
            let limit = seconds.map(|s| Duration::from_secs(s) + WATCHDOG_GRACE);
            loop {
                std::thread::sleep(Duration::from_millis(200));
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(reason) = watchdog_reason(base.elapsed(), beat.load(Ordering::Relaxed), closing.load(Ordering::Relaxed), limit) {
                    eprintln!("watchdog: {reason}; exiting (the X server frees the lease)");
                    // The controllers' threads still run: they hand their LED rings back
                    // (bounded) before the process goes (`codebrix_hmd_wmr::controller::release`).
                    if codebrix_hmd_wmr::controller::release::held() > 0
                        && !codebrix_hmd_wmr::controller::release::release_all_and_wait(Duration::from_millis(700))
                    {
                        eprintln!("watchdog: not every controller's LED release finished in time");
                    }
                    let _ = crate::session_log::finish();
                    std::process::exit(3);
                }
            }
        });
        Self { base, heartbeat_ms, closing_ms, stopped }
    }

    /// A frame was presented.
    pub fn beat(&self) {
        self.heartbeat_ms.store(self.base.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    /// The frame loop has ended: from now on only the closing-down limit (120 s) holds.
    pub fn closing_down(&self) {
        self.closing_ms.store(self.base.elapsed().as_millis() as u64, Ordering::Relaxed);
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

/// Starts tracking with the real motion sensor only (rotation), retrying for a while if
/// the headset is busy.
fn start_rotation_tracking(profile: &Arc<HeadsetProfile>) -> Result<TrackingService, Box<dyn std::error::Error>> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let profile = Arc::clone(profile);
        let open = move || {
            let headset = WmrHeadset::open(profile)?;
            codebrix_hmd_tracking::cpu::make_current_thread_responsive();
            Ok(headset)
        };
        match TrackingService::start(open, TrackingConfig::default()) {
            Ok(service) => return Ok(service),
            Err(e) if attempt < 5 => {
                crate::say!("opening the headset failed ({e}); retrying in 3 s");
                std::thread::sleep(Duration::from_secs(3));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Starts the sensor pipeline with the visual-inertial tracker (and, with
/// `controller_positions`, the controllers' LED tracking in the same camera frames:
/// codebrix-hmd-tracking's per-application switch, `HeadTrackerConfig::controller_position`),
/// retrying for a while if the headset is busy.
fn start_position_tracking(
    profile: &Arc<HeadsetProfile>,
    controller_positions: bool,
    args: &RuntimeArgs,
    record: Option<codebrix_hmd_tracking::RecordTarget>,
) -> Result<HeadTracker, Box<dyn std::error::Error>> {
    let leds = match controller_positions {
        false => None,
        true => {
            // The model's measured settings (its profile's), then the application's choices.
            let (mut c, warnings) = ControllerPositionConfig::for_profile(profile)?;
            for w in warnings {
                crate::say!("{w}");
            }
            c.tap.heading_from_cameras = args.tap_heading_from_cameras;
            // Whenever the cameras judge menu taps the parked controllers' ghosts are drawn (no
            // setting judges taps and hides ghosts: `ControllerUse`).
            c.tap.ghosts = true;
            c.tap.straighten = args.hold_to_straighten;
            c.tap.straighten_on_return = args.straighten_on_return;
            Some(c)
        }
    };
    let live = match &leds {
        Some(c) => c.live_config(LiveConfig::default(), profile)?,
        None => LiveConfig::default(),
    };
    let config = HeadTrackerConfig { vio: Some(VioConfig::default()), controller_position: leds, record, ..HeadTrackerConfig::default() };
    let mut attempt = 0;
    loop {
        attempt += 1;
        let profile = Arc::clone(profile);
        match HeadTracker::start(move || LiveHeadset::open(profile, live), config.clone()) {
            Ok(tracker) => return Ok(tracker),
            Err(e) if attempt < 5 => {
                crate::say!("opening the headset's sensors and cameras failed ({e}); retrying in 3 s");
                std::thread::sleep(Duration::from_secs(3));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Refreshes missed among `intervals_ms`: each interval should be one period.
fn missed_refreshes(intervals_ms: &[f64], period_ms: f64) -> u64 {
    intervals_ms.iter().map(|ms| ((ms / period_ms).round() as i64 - 1).max(0) as u64).sum()
}

/// Recentres the head and turns the controllers by the same change of heading.
fn recentre(tracker: &HeadTracker, controllers: Option<&Controllers>) {
    let handle = tracker.handle();
    let now = Instant::now();
    let before = handle.predict(now);
    tracker.recenter();
    if let (Some(c), Some(before), Some(after)) = (controllers, before, handle.predict(now)) {
        c.turn_world(recentre_turn(before, after));
    }
}

/// Runs `app` on the headset `profile` describes until it quits (or `--seconds` runs
/// out), starting from `control`. Without a profile there is no headset to open: the
/// application supplies the profile (a maintainer tool finds it with
/// `codebrix_hmd_profile::locate`, [`RuntimeArgs::profile`]).
pub fn run_headset<A: App>(app: &mut A, args: &RuntimeArgs, mut control: Control, profile: Arc<HeadsetProfile>) -> Result<(), Box<dyn std::error::Error>> {
    // Everything printed from here on (and before, if the application started the log
    // itself) is also kept in PROGRAM-YYYYMMDD-HHMMSS.txt in the captures folder (see
    // crate::session_log); the guard closes it on every way out.
    let _session_log = args.session_log.then(SessionLogGuard::start);
    let watchdog = Watchdog::start(args.seconds);
    // The start-up's steps are timed: what an application waits for between opening and the
    // first frame.
    let opening = Instant::now();
    let max_prediction = TrackingConfig::default().max_prediction;
    // `--record NAME`: the files a led-check session writes (crate::record).
    let record_paths = match &args.record {
        Some(name) => Some(crate::record::RecordPaths::new(&crate::offscreen::captures_dir(), name)?),
        None => None,
    };
    let record_target = record_paths.as_ref().map(|p| codebrix_hmd_tracking::RecordTarget {
        dir: p.dir.clone(),
        options: codebrix_hmd_record::WriterOptions {
            software: format!("codebrix-hmd-runtime {} --record", env!("CARGO_PKG_VERSION")),
            room_frames_every: args.record_room_every,
            max_frame_seconds: args.record_minutes.map(|m| m * 60.0),
            ..codebrix_hmd_record::WriterOptions::default()
        },
    });
    if let Some(p) = &record_paths {
        crate::say!(
            "recording the session to {} (and its -controllers.txt, -sync.txt, calibrations): room frame sets {}, camera frames {}",
            p.dir.display(),
            match args.record_room_every {
                0 => "none".to_string(),
                1 => "all".to_string(),
                n => format!("1 in {n} (the head tracker's poses as notes)"),
            },
            args.record_minutes.map_or("for the whole session".to_string(), |m| format!("for the first {m:.0} minutes"))
        );
    }
    // The controllers' LEDs are tracked only when the application aligns them (inputs only: never).
    let track_leds = args.controllers && args.controller_positions && control.controller_use == crate::input::ControllerUse::Tracked;
    let tracker = if args.position {
        match start_position_tracking(&profile, track_leds, args, record_target) {
            Ok(t) => t,
            Err(e) if !args.cameras_required() => {
                crate::say!("position tracking: the cameras could not be started ({e}); continuing with rotation only");
                HeadTracker::rotation_only(start_rotation_tracking(&profile)?, max_prediction)
            }
            Err(e) => return Err(e),
        }
    } else {
        HeadTracker::rotation_only(start_rotation_tracking(&profile)?, max_prediction)
    };
    // Taps are judged (and ghosts drawn) exactly when the cameras track the controllers' LEDs.
    control.taps_judged = track_leds && tracker.controller_position().is_some();
    // The screen command is the profile's `headset.screenOn` command list (for the Samsung
    // Odyssey models, the one the Monado reference sends: feature report 0x12). Whether it
    // does anything depends on the model: the Odyssey (2017)'s control device declares no
    // feature reports, so on that headset its effect is unknown. OBSERVED on the
    // development headset: the write is accepted ("screens-on command sent" in every
    // logged session), and its panels light whenever they receive a video signal; nothing
    // here depends on the command, so a failure is printed but changes nothing.
    match tracker.set_screens_on(true) {
        Ok(()) => crate::say!("headset: {}; screens-on command sent", tracker.model_name()),
        // Worded so that it does not read as a fault: nothing depends on the command.
        Err(e) => crate::say!(
            "headset: {}; screens-on command not accepted ({e}); not needed, the panels light on the video signal",
            tracker.model_name()
        ),
    }
    crate::say!(
        "position tracking: {}",
        if tracker.position_enabled() { "on (cameras and visual-inertial tracker)" } else { "off (rotation only)" }
    );
    let handle = tracker.handle();
    let calibration = tracker.calibration().clone();
    let optics = StereoOptics::from_calibration(&calibration)?;
    crate::say!("eye separation for the stereo views: {}", args.eye_separation.describe(optics.eye_separation()));
    // The delay from scan-out to light: the profile's, else the calibration's stated one.
    let photon_latency = calibration
        .displays
        .iter()
        .find_map(|d| d.stated_vblank_to_photon_latency)
        .map_or(Duration::ZERO, |ms| Duration::from_secs_f64(f64::from(ms.max(0.0)) / 1000.0));
    // The output (by the profile's EDID), the mode (the profile's native one unless asked)
    // and the panel's scan-out come from the profile.
    let options = codebrix_hmd_display::options_for_profile(
        &profile,
        DisplayOptions {
            mode: args.mode.clone(),
            optics: Some(optics.clone()),
            render_scale: args.scale.start(),
            max_render_scale: matches!(args.scale, RenderScale::Dynamic(_)).then(|| args.scale.max()),
            distortion: args.distortion,
            reprojection: args.reproject,
            photon_latency,
            late_latch: args.late_latch,
            ..Default::default()
        },
    );
    let tracking_ready = opening.elapsed();
    let mut display = HmdDisplay::open(&options)?;
    let display_ready = opening.elapsed();
    if let Some(t) = display.mode_set_time() {
        crate::say!("display: the output's mode was set by a black frame in {:.2} s", t.as_secs_f64());
    }
    let info = display.info().clone();
    crate::say!(
        "output {} mode {}; adapter {}; eye textures {}x{} ({}); lens correction {:?}; reprojection {}; late latch {}",
        info.output_name,
        info.mode,
        info.adapter.name,
        info.eye_width,
        info.eye_height,
        args.scale.describe(),
        info.distortion,
        if args.reproject { "on" } else { "off" },
        args.late_latch.map_or("off".to_string(), |d| format!("{:.1} ms before vblank", d.as_secs_f64() * 1000.0))
    );
    let source_handle = handle.clone();
    let source: Arc<dyn OrientationPredictor> = Arc::new(move |t: Instant| source_handle.predict(t));
    display.set_orientation_source(Some(source));
    let mut interface = crate::activation::Interface::new();
    {
        let gpu = Gpu { device: display.device(), queue: display.queue(), eye_format: info.eye_format, optics: Some(&optics), adapter_name: &info.adapter.name, eye_texture_size: (info.eye_width, info.eye_height) };
        interface.init_gpu(&gpu);
        app.init_gpu(&gpu);
    }
    let mut recording_raw: Option<Arc<crate::record::RawReportFile>> = None;
    let mut recording_sync: Option<codebrix_hmd_tracking::sync_timeline::SyncTimelineWriter> = None;
    let mut controllers = if args.controllers {
        crate::say!("{START_TEXT}");
        // The LEDs pulse in step with the short controller frames when LED tracking uses
        // them (the head tracker owns the sync: it knows where the frames are).
        let led_sync = if track_leds { tracker.led_sync().filter(|s| s.enabled()) } else { None };
        let c = match &record_paths {
            Some(p) => {
                let raw = Arc::new(crate::record::RawReportFile::create(&p.controllers)?);
                recording_raw = Some(Arc::clone(&raw));
                if let Some(sync) = &led_sync {
                    let status: Option<codebrix_hmd_tracking::sync_timeline::StatusLines> =
                        tracker.controller_position().map(|leds| -> codebrix_hmd_tracking::sync_timeline::StatusLines { Box::new(move || leds.status_line().lines().map(String::from).collect()) });
                    recording_sync = Some(codebrix_hmd_tracking::sync_timeline::SyncTimelineWriter::start(&p.sync, Arc::clone(sync), status)?);
                }
                Controllers::start_real_recording(Arc::clone(&profile), led_sync, raw, p.calibration.clone())?
            }
            None => Controllers::start_real_with_led_sync(Arc::clone(&profile), led_sync)?,
        };
        match (track_leds, tracker.controller_position()) {
            (true, Some(leds)) => {
                // Hands carry tracked positions while their LEDs are seen; stand-ins otherwise.
                c.manager().set_position_source(Some(leds.clone()));
                c.manager().set_motion_sink(Some(leds.clone()));
                crate::say!(
                    "controller positions by their LEDs: on ({} frames{}); a controller's LED position is used once it is aligned by its menu tap",
                    leds.config().frames.name(),
                    if leds.config().frames.needs_controller_frames() { ", LEDs pulsing in step with the short controller frames; cameras at 90 frames per second" } else { "" }
                );
            }
            (true, None) => crate::say!("controller positions by their LEDs: asked for, but head position tracking (the cameras) is off: stand-in hand positions"),
            (false, _) => crate::say!("controller positions by their LEDs: off (stand-in hand positions)"),
        }
        Some(c)
    } else {
        crate::say!("controllers: off");
        None
    };
    crate::say!("render thread: {}", codebrix_hmd_tracking::cpu::make_current_thread_responsive().describe());
    crate::say!(
        "start-up: tracking {:.2} s, display {:.2} s, the application's GPU objects and the controllers {:.2} s; the first frame at {:.2} s",
        tracking_ready.as_secs_f64(),
        (display_ready - tracking_ready).as_secs_f64(),
        (opening.elapsed() - display_ready).as_secs_f64(),
        opening.elapsed().as_secs_f64()
    );

    let result = frame_loop(app, &mut interface, &mut display, &tracker, &mut controllers, &optics, args, &mut control, &watchdog);
    // Closing down: the summary first (it needs nothing stopped), then the display, the
    // cameras and the recorder, each timed, under the watchdog's closing-down limit.
    watchdog.closing_down();
    let closing = Instant::now();
    let stats = display.stats(WARM_UP_FRAMES);
    let intervals = display.present_intervals_ms().to_vec();
    let scales = display.gpu_app_samples().1.to_vec();
    // LED tracking's figures (readable before and after the tracker stops).
    let leds = if track_leds { tracker.controller_position() } else { None };
    let timing = match result {
        Ok(t) => t,
        Err(e) => {
            let _ = display.close();
            let _ = tracker.stop();
            return Err(e);
        }
    };
    let measured = intervals.get(WARM_UP_FRAMES.min(intervals.len())..).unwrap_or(&[]);
    crate::say!("summary:");
    crate::say!(
        "  {} frames in {:.1} s; {} refresh(es) missed after the warm-up",
        timing.frames,
        timing.seconds,
        missed_refreshes(measured, stats.nominal_period_ms)
    );
    if let Some(s) = stats.gpu_app {
        crate::say!("  GPU scene (both eyes): mean {:.2} ms, p99 {:.2} ms", s.mean_ms, s.p99_ms);
    }
    if let Some(s) = stats.gpu_composite {
        crate::say!("  GPU lens correction: mean {:.2} ms, p99 {:.2} ms", s.mean_ms, s.p99_ms);
    }
    if let RenderScale::Dynamic(_) = args.scale
        && !scales.is_empty()
    {
        let mean = scales.iter().sum::<f32>() / scales.len() as f32;
        let low = scales.iter().copied().fold(f32::MAX, f32::min);
        let high = scales.iter().copied().fold(f32::MIN, f32::max);
        crate::say!("  dynamic render scale: mean {mean:.2}, lowest {low:.2}, highest {high:.2}; changed in {} frames", timing.scale_changes);
    }
    if let Some(s) = timing.update_us {
        crate::say!("  application update (CPU, render thread): {}", s.describe("us"));
    }
    if let Some(s) = timing.render_us {
        crate::say!("  application render recording (CPU, render thread): {}", s.describe("us"));
    }
    for line in app.summary_lines() {
        crate::say!("  {line}");
    }
    if let Some(leds) = &leds {
        for line in leds.summary_lines() {
            crate::say!("{line}");
        }
    }
    let close = display.close();
    crate::say!("closing down: display closed ({:.1} s)", closing.elapsed().as_secs_f64());
    if let Some(c) = controllers {
        for line in c.finish() {
            crate::say!("{line}");
        }
    }
    if record_paths.is_some() {
        crate::say!("closing down: stopping the cameras and writing the rest of the recording ...");
    }
    let stop = tracker.stop();
    crate::say!("closing down: cameras stopped ({:.1} s)", closing.elapsed().as_secs_f64());
    if let Err(e) = close {
        crate::say!("display: closing failed: {e}");
    }
    if let Err(e) = stop {
        crate::say!("tracking stopped with an error: {e}");
    }
    if let Some(raw) = recording_raw {
        match raw.finish() {
            Some(Ok(n)) => crate::say!("controller reports: {n} lines in {}", raw.path().display()),
            Some(Err(e)) => crate::say!("controller reports: writing failed: {e}"),
            None => {}
        }
    }
    if let Some(Err(e)) = recording_sync.and_then(|t| t.finish()) {
        crate::say!("LED sync timeline: writing failed: {e}");
    }
    if let Some(p) = &record_paths {
        crate::say!("recording: {} (replay: hmd-tool led-eval {})", p.dir.display(), p.dir.display());
    }
    crate::say!("closed down in {:.1} s", closing.elapsed().as_secs_f64());
    Ok(())
}

struct LoopTiming {
    frames: u64,
    scale_changes: u64,
    seconds: f64,
    update_us: Option<TimeStats>,
    render_us: Option<TimeStats>,
}

#[allow(clippy::too_many_arguments)]
fn frame_loop<A: App>(
    app: &mut A,
    interface: &mut crate::activation::Interface,
    display: &mut HmdDisplay,
    tracker: &HeadTracker,
    controllers: &mut Option<Controllers>,
    optics: &StereoOptics,
    args: &RuntimeArgs,
    control: &mut Control,
    watchdog: &Watchdog,
) -> Result<LoopTiming, Box<dyn std::error::Error>> {
    let tracking = tracker.handle();
    let period_ms = 1000.0 / display.info().mode.refresh_hz();
    let start = Instant::now();
    let mut next_status = Duration::from_secs(1);
    let mut status_index = 0usize;
    let mut status_frame = 0u64;
    let mut frames = 0u64;
    let mut recentred = false;
    let stats0 = tracking.stats();
    let mut volume_seen = [stats0.volume_up_presses, stats0.volume_down_presses];
    let mut chord = RecentreChord::default();
    let mut put_ons_seen = tracking.headset_state().put_on_count;
    let mut worn_seen: Option<bool> = None;
    let mut mode_seen: Option<PositionMode> = None;
    let mut pending_recentre: Option<Pose> = None;
    let mut events: Vec<RuntimeEvent> = Vec::new();
    let calibrated_separation = optics.eye_separation();
    let mut smoother = SeparationSmoother::default();
    let mut last_frame = Instant::now();
    let mut last_display: Option<Instant> = None;
    let mut update_us = Vec::new();
    let mut render_us = Vec::new();
    let mut scaler = ScaleController::new(args.scale);
    let mut samples_seen = 0usize;
    let mut lens_seen = 0usize;
    loop {
        let elapsed = start.elapsed();
        if args.seconds.is_some_and(|s| elapsed >= Duration::from_secs(s)) {
            crate::say!("time limit reached");
            break;
        }
        let slot_wait = Instant::now();
        let frame = display.begin_frame()?;
        let sampled = Instant::now();
        let slot_waited = sampled - slot_wait;
        let pose = tracker.render_pose(sampled, frame.display_time());
        let orientation = pose.orientation.unwrap_or(Quat::IDENTITY);
        frame.set_render_orientation(orientation);
        let head_room = Pose::new(orientation, pose.position);
        if let Some(before) = pending_recentre.take() {
            control.keep_world_over_recentre(&before, &head_room);
            events.push(RuntimeEvent::Recentred);
        }
        // (While the loading display is up a tap aligns nothing: the activation flow waits.)
        let capture_taps = control.capture_menu_taps || interface.captures_taps() || control.loading.is_some();
        // (Inputs only: a menu tap aligns nothing - it is the application's, and the menu's.)
        let inputs_only = control.controller_use == crate::input::ControllerUse::InputsOnly;
        let mut hands = match controllers.as_mut() {
            Some(c) => c.update(frame.display_time(), &head_room, capture_taps || inputs_only, &mut events),
            None => [HandInput::absent(codebrix_hmd_core::Hand::Left), HandInput::absent(codebrix_hmd_core::Hand::Right)],
        };
        if inputs_only {
            hands.iter_mut().for_each(crate::input::inputs_only);
        }
        let windows = hands.map(|h| (h.status != crate::input::HandStatus::Absent).then(|| h.held(codebrix_hmd_core::ControllerButton::System)));
        let chord_fired = chord.update(windows, elapsed.as_secs_f64());
        // The headset's volume buttons: events for the application.
        let stats_now = tracking.stats();
        for _ in volume_seen[0]..stats_now.volume_up_presses {
            events.push(RuntimeEvent::VolumeUp);
        }
        for _ in volume_seen[1]..stats_now.volume_down_presses {
            events.push(RuntimeEvent::VolumeDown);
        }
        volume_seen = [stats_now.volume_up_presses, stats_now.volume_down_presses];
        let dt = last_display.map_or(0.0, |l| frame.display_time().saturating_duration_since(l).as_secs_f32().min(0.1));
        last_display = Some(frame.display_time());
        // The eye separation for this frame's views (before the update, so that the
        // application is told the one in use).
        let headset_state = tracking.headset_state();
        let lens = headset_state.lens_separation.and_then(|l| l.metres).map(|m| m as f32);
        let eye_separation = control.eye_separation.unwrap_or(args.eye_separation);
        let separation = smoother.update(eye_separation.target(calibrated_separation, lens), sampled.saturating_duration_since(last_frame));
        last_frame = sampled;
        let mut input = FrameInput {
            time: elapsed.as_secs_f64(),
            dt,
            head_room,
            head_position_tracked: matches!(pose.fused.mode, PositionMode::Tracking | PositionMode::Degraded),
            hands,
            events: std::mem::take(&mut events),
            worn: headset_state.worn,
            lens_separation: lens,
            eye_separation: separation,
            render_scale: display.render_scale(),
            menu_open: false,
            menu_highlighted: None,
            realigning: false,
        };
        interface.update(&mut input, control);
        for e in &input.events {
            match e {
                RuntimeEvent::ControllerNotice(line) => {
                    crate::say!("[{:6.1} s] {line}", elapsed.as_secs_f64());
                    if line.contains("menu tap") {
                        tracker.add_note(line.clone());
                    }
                }
                RuntimeEvent::Aligned(hand) => {
                    crate::say!("[{:6.1} s] {hand:?} controller aligned with the head", elapsed.as_secs_f64());
                    // (Recorded, so that an offline replay starts its tracking afresh here.)
                    tracker.add_note(format!("{} {hand:?}", codebrix_hmd_tracking::controllers::TAP_ACCEPTED_NOTE));
                }
                RuntimeEvent::AlignFailed(hand, why) => crate::say!("[{:6.1} s] {hand:?} controller not aligned: {why}", elapsed.as_secs_f64()),
                RuntimeEvent::TapRefused(hand, _, why) => {
                    crate::say!("[{:6.1} s] {hand:?} controller: menu tap refused: {why}", elapsed.as_secs_f64());
                    tracker.add_note(format!("{} {hand:?}: {why}", codebrix_hmd_tracking::controllers::TAP_REFUSED_NOTE));
                }
                _ => {}
            }
        }
        let begun = Instant::now();
        app.update(&input, control);
        update_us.push(begun.elapsed().as_secs_f64() * 1e6);
        interface.layout(&input, control);

        let eye_poses = optics.eye_poses_with_separation(separation);
        let fovs = [0, 1].map(|i| frame.eye_fov(Eye::BOTH[i]).unwrap_or(optics.eyes[i].fov));
        let head_world = control.space.pose_to_world(&head_room);
        let views = eye_views(&head_world, &eye_poses, fovs);
        let begun = Instant::now();
        let commands = {
            let info = display.info();
            let gpu = Gpu { device: display.device(), queue: display.queue(), eye_format: info.eye_format, optics: Some(optics), adapter_name: &info.adapter.name, eye_texture_size: frame.eye_size() };
            let targets = EyeTargets {
                size: frame.eye_size(),
                viewport: frame.render_size(),
                views: [frame.eye_view(Eye::Left), frame.eye_view(Eye::Right)],
                array_view: info.multiview_enabled.then(|| frame.eye_array_view()),
                timestamps: [frame.app_timestamp_writes(true, false), frame.app_timestamp_writes(false, true)],
            };
            let app_commands = app.render(&gpu, targets, &views);
            // The runtime's interface (controllers, activation plate, menu) over it.
            let marks = app.pass_marks();
            let overlay = interface.render_marked(&gpu, frame.eye_size(), frame.render_size(), [frame.eye_view(Eye::Left), frame.eye_view(Eye::Right)], &views, marks.as_deref());
            std::iter::once(app_commands).chain(overlay)
        };
        render_us.push(begun.elapsed().as_secs_f64() * 1e6);
        let handing = Instant::now();
        display.end_frame(frame, commands)?;
        watchdog.beat();
        frames += 1;
        if frames == 1 {
            // (A first frame that takes long - the output's mode set at its present before the
            // display opened it - delays every application's start; see HmdDisplay::open.)
            crate::say!(
                "frame {frames} handed to the display {:.3} s after the frame loop began (waited {:.3} s for its slot, update {:.3} s, render {:.3} s, hand-over {:.3} s)",
                start.elapsed().as_secs_f64(),
                slot_waited.as_secs_f64(),
                update_us.last().copied().unwrap_or(0.0) / 1e6,
                render_us.last().copied().unwrap_or(0.0) / 1e6,
                handing.elapsed().as_secs_f64()
            );
        }
        // The dynamic render scale: the GPU times measured since the last frame, and whether
        // this frame came a refresh late (not counted while the run warms up).
        {
            // While the loading display asks for it the scale is held: frames that draw only its
            // field say nothing about the application's picture.
            let holding = control.loading.as_ref().is_some_and(|l| l.hold_scale);
            let (times, at) = display.gpu_app_samples();
            if !holding {
                for i in samples_seen..times.len() {
                    scaler.measured(times[i], at[i]);
                }
            }
            let newest = (times.len() > samples_seen).then(|| times[times.len() - 1]);
            samples_seen = times.len();
            let lens = display.gpu_composite_samples();
            if lens.len() > lens_seen {
                app.lens_timing(lens[lens.len() - 1]);
                lens_seen = lens.len();
            }
            let missed = frames > 90 && display.present_intervals_ms().last().is_some_and(|ms| *ms > 1.5 * period_ms);
            app.frame_timing(newest, missed);
            if !holding {
                let next = scaler.end_frame(missed);
                display.set_render_scale(next);
            }
        }
        if control.quit {
            crate::say!("[{:6.1} s] the application asked to quit", elapsed.as_secs_f64());
            break;
        }

        // Recentre once tracking has settled, on both Windows buttons, when put on, or when
        // the application asks.
        let stats = tracking.stats();
        let mut why = None;
        if !recentred && elapsed >= FIRST_RECENTRE && tracking.latest().is_some() {
            recentred = true;
            why = Some("start");
        }
        if chord_fired {
            why = Some("both Windows buttons");
        }
        if headset_state.put_on_count > put_ons_seen {
            put_ons_seen = headset_state.put_on_count;
            events.push(RuntimeEvent::PutOn);
            if control.recentre_on_put_on.unwrap_or(args.recentre_on_put_on) {
                why = Some("headset put on");
            }
        }
        if control.recentre {
            control.recentre = false;
            why = Some("application");
        }
        if control.realign {
            control.realign = false;
            // (Inputs only: nothing is ever parked; a realign is ignored.)
            if control.controller_use == crate::input::ControllerUse::Tracked
                && let Some(c) = controllers.as_mut()
            {
                let parked = c.realign();
                let names: Vec<&str> = parked.iter().map(|h| codebrix_hmd_tracking::controllers::hand_name(*h)).collect();
                crate::say!("[{:6.1} s] realign: {} parked again; each waits for its menu tap", elapsed.as_secs_f64(), if names.is_empty() { "no controller".to_string() } else { names.join(" and ") });
                for hand in &parked {
                    tracker.add_note(format!("{} {hand:?}", codebrix_hmd_tracking::controllers::PARKED_NOTE));
                }
            }
        }
        if let Some(why) = why {
            recentre(tracker, controllers.as_ref());
            pending_recentre = Some(head_world);
            crate::say!("[{:6.1} s] recentred ({why}): straight ahead and the floor re-calibrated", elapsed.as_secs_f64());
        }
        if headset_state.worn.is_some() && headset_state.worn != worn_seen {
            if worn_seen == Some(true) && headset_state.worn == Some(false) {
                events.push(RuntimeEvent::TakenOff);
            }
            worn_seen = headset_state.worn;
            crate::say!("[{:6.1} s] wear sensor: {}", elapsed.as_secs_f64(), if worn_seen == Some(true) { "worn" } else { "not worn" });
        }
        if tracker.position_enabled() && mode_seen != Some(pose.fused.mode) {
            mode_seen = Some(pose.fused.mode);
            crate::say!("[{:6.1} s] head position: {}", elapsed.as_secs_f64(), pose.fused.mode.name());
        }
        if elapsed >= next_status {
            next_status += Duration::from_secs(1);
            let intervals = &display.present_intervals_ms()[status_index..];
            status_index = display.present_intervals_ms().len();
            let recent = display.recent_stats((frames - status_frame) as usize);
            status_frame = frames;
            let fps = if intervals.is_empty() { 0.0 } else { 1000.0 * intervals.len() as f64 / intervals.iter().sum::<f64>() };
            let mean = |s: Option<codebrix_hmd_display::Summary>| s.map_or("-".to_string(), |s| format!("{:.2}", s.mean_ms));
            let n = update_us.len().min(90);
            let recent_update = update_us[update_us.len() - n..].iter().sum::<f64>() / n.max(1) as f64;
            let recent_render = render_us[render_us.len() - n..].iter().sum::<f64>() / n.max(1) as f64;
            crate::say!(
                "[{:6.1} s] {:6.2} fps, missed {}, GPU scene {} ms at render scale {:.2}{}, composite {} ms, CPU update {:.0} us render {:.0} us, eye separation {:.1} mm ({})",
                elapsed.as_secs_f64(),
                fps,
                missed_refreshes(intervals, period_ms),
                mean(recent.gpu_app),
                display.render_scale(),
                if matches!(args.scale, RenderScale::Dynamic(_)) { " (dynamic)" } else { "" },
                mean(recent.gpu_composite),
                recent_update,
                recent_render,
                separation * 1000.0,
                match (args.eye_separation, lens) {
                    (EyeSeparation::FollowLenses, Some(_)) => "following the dial",
                    (EyeSeparation::FollowLenses, None) => "calibration until the dial reports",
                    (EyeSeparation::Calibration, _) => "calibration",
                    (EyeSeparation::Fixed(_), _) => "fixed",
                }
            );
            for line in app.status_lines() {
                crate::say!("           {line}");
            }
            if let Some(c) = controllers.as_ref() {
                for line in c.status_lines() {
                    crate::say!("{line}");
                }
                if args.controller_positions
                    && let Some(leds) = tracker.controller_position()
                {
                    crate::say!("{}", leds.status_line());
                }
            }
            if let Some(error) = &stats.error {
                crate::say!("tracking error: {error}");
            }
        }
    }
    Ok(LoopTiming {
        frames,
        scale_changes: scaler.changes(),
        seconds: start.elapsed().as_secs_f64(),
        update_us: TimeStats::of(update_us.get(WARM_UP_FRAMES.min(update_us.len())..).unwrap_or(&[])),
        render_us: TimeStats::of(render_us.get(WARM_UP_FRAMES.min(render_us.len())..).unwrap_or(&[])),
    })
}

/// Starts the session log (if none is active) and finishes it when dropped, printing the
/// file's path at both ends.
struct SessionLogGuard;

impl SessionLogGuard {
    fn start() -> Self {
        match crate::session_log::start() {
            Ok(path) => crate::say!("session log: everything printed goes to {} as well", path.display()),
            Err(e) => crate::say!("session log: not kept ({e})"),
        }
        Self
    }
}

impl Drop for SessionLogGuard {
    fn drop(&mut self) {
        if let Some(path) = crate::session_log::path() {
            crate::say!("session log: {}", path.display());
        }
        if let Some(path) = crate::session_log::finish() {
            crate::say!("session log saved: {}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missed_refreshes_count_whole_periods() {
        assert_eq!(missed_refreshes(&[11.1, 11.2, 22.2, 33.3, 10.9], 11.11), 3);
    }

    /// While frames come the frame rule holds; once the frame loop has ended (closing
    /// down: the summary, the display, the cameras, the recorder) only the closing-down
    /// limit does, so a recorder taking seconds to finish does not end the process.
    #[test]
    fn the_watchdog_lets_closing_down_take_its_time() {
        let s = Duration::from_secs;
        assert_eq!(watchdog_reason(s(100), 99_000, u64::MAX, None), None);
        assert!(watchdog_reason(s(100), 96_000, u64::MAX, None).is_some_and(|r| r.contains("no frame")));
        assert!(watchdog_reason(s(10), u64::MAX, u64::MAX, None).is_none());
        assert!(watchdog_reason(s(31), u64::MAX, u64::MAX, None).is_some());
        assert!(watchdog_reason(s(100), 50_000, u64::MAX, Some(s(90))).is_some_and(|r| r.contains("did not finish")));
        // Closing down since 96 s, last frame at 96 s: 4 s or 50 s later is fine...
        assert_eq!(watchdog_reason(s(100), 96_000, 96_000, None), None);
        assert_eq!(watchdog_reason(s(146), 96_000, 96_000, Some(s(90))), None);
        // ... longer than the limit is not.
        assert!(watchdog_reason(s(217), 96_000, 96_000, None).is_some_and(|r| r.contains("closing down")));
    }
}
