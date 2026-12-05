//! The `controller-live` subcommand: the demo's complete live path for the motion
//! controllers' positions, run in real time without a display, fed from a camera
//! recording and the controllers' raw report file (or from the live headset).
//!
//! Exactly what the demo runs: the sensor pipeline ([`HeadTracker`] over a [`Replay`]
//! paced in real time: the fast orientation path, the head tracker on its thread and
//! controller position tracking on its own, fed by the same single reader), the
//! controller manager ([`ControllerManager`]) with the recorded controllers replayed
//! through the same report decoding as the live driver ([`ReplayedControllers`]), and a
//! 90 Hz render loop with the demo's late-latch timing that asks for the head pose and
//! both controllers every frame. Reported per hand: the share of rendered frames with a
//! measured position, the largest per-frame change of the drawn position and
//! orientation, latency from exposure to result, the cost per frame set, CPU per thread,
//! where the controllers are relative to the head; and with `--compare` the head
//! tracker's own figures without and with controller tracking.
//!
//! What it is for: `led-eval` judges the LED tracking's accuracy deterministically;
//! this command judges what the wearer would see, at the demo's real pace and with its
//! threads competing for the CPU: whether the drawn controllers are there every frame,
//! how smoothly they move, how late they are and what the controller tracking costs the
//! head tracking. Over a recording it needs no device and no person.
//!
//! With `--live`: wear the headset (it shows nothing) or sit with it on the head, both
//! controllers switched on, and move the hands in front of the cameras for the run (20 s
//! by default); the live cameras' controller frames take the profile's settings (on the
//! Samsung HMD Odyssey 400 us at gain 24) unless `--controller-exposure`/`--controller-gain`
//! or the tuning keys say otherwise. As in the applications, a controller counts as
//! "parked" until its heading is aligned: hold it in view and tap its MENU button briefly
//! (at most 600 ms); an accepted tap prints a line with the turn it applied, a refused
//! one prints nothing. The same taps in a replayed report file act alike. A good run shows
//! a high share of rendered frames with a measured position for each hand while it is in
//! view, small per-frame steps of the
//! drawn controllers (large steps are what a wearer sees as jumping hands), and with
//! `--compare` head-tracking figures that hardly change when controller tracking is added.
//! A hand reported as never connected points at Bluetooth or at the controller not having
//! been switched on; one connected but never measured points at the LEDs (run `led-eval`
//! on a recording, or `led-check`).

use std::collections::BTreeMap;
use std::fs;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::{EulerRot, Quat, Vec3};
use codebrix_hmd_core::{Controller, ControllerCalibration, ControllerEvent, ControllerIdentity, Hand, HmdError, HmdResult, Pose};
use codebrix_hmd_record::{Recording, Replay, ReplayPace, SensorSource};
use codebrix_hmd_tracking::controller_position::{ControllerFrames, ControllerPositionConfig, ControllerPositionTracker};
use codebrix_hmd_tracking::controllers::{
    ControllerCandidate, ControllerManager, ControllerManagerConfig, ControllerSource, HeadingAlignment,
};
use codebrix_hmd_tracking::cpu::{ThreadSched, make_current_thread_responsive, thread_use};
use codebrix_hmd_tracking::offline::{RenderLoopOptions, RenderedFrame, run_render_loop_with, work_iterations_for};
use codebrix_hmd_tracking::{HeadTracker, HeadTrackerConfig, TrackerWindow};
use codebrix_hmd_profile::HeadsetProfile;
use codebrix_hmd_wmr::controller::ReportDecoder;
use codebrix_hmd_wmr::controller::models::{ControllerDecoding, controller_decoding};
use codebrix_hmd_wmr::controller::config::WmrControllerConfig;

/// The demo's eye height (the render world's head position is this above the origin).
const EYE_HEIGHT: f32 = 1.6;

/// Options of the `controller-live` subcommand.
#[derive(Debug, Clone, PartialEq)]
pub struct CtrlLiveOptions {
    dir: Option<PathBuf>,
    controllers: Option<PathBuf>,
    left: Option<PathBuf>,
    right: Option<PathBuf>,
    /// `--frames`, if given.
    frames: Option<ControllerFrames>,
    seconds: f64,
    compare: bool,
    poses: usize,
    time_offset_ms: Option<f64>,
    estimate_offset: bool,
    optical_heading: bool,
    log: bool,
    live: bool,
    /// `--controller-exposure`, if given.
    exposure_us: Option<u16>,
    /// `--controller-gain`, if given.
    gain: Option<u8>,
    tuning: Option<serde_json::Value>,
}

impl CtrlLiveOptions {
    /// Parses `DIR --controllers FILE --left CAL --right CAL | --live` and `[--frames
    /// room|short|both] [--seconds S] [--compare] [--poses K] [--time-offset MS]
    /// [--estimate-offset] [--optical-heading] [--log] [--controller-exposure US]
    /// [--controller-gain G] [--tuning JSON]` (`--tuning` takes the keys of
    /// [`ControllerPositionConfig::TUNING_KEYS`], as the settings file does).
    ///
    /// Defaults: room frames (unlike the library's default of short frames), 20 s live or
    /// the whole recording (at most 600 s); everything else the library's defaults.
    /// `--tuning` changes those defaults, and an explicit option that is GIVEN wins over
    /// its `--tuning` key (see [`optics`](Self::optics)): `--frames` over `frames`,
    /// `--time-offset` over `time_offset_ms`, `--estimate-offset` over
    /// `estimate_time_offset`, `--controller-exposure` and `--controller-gain` over
    /// `exposure_us` and `gain` (with `--live`, the exposure and gain of the cameras'
    /// controller frames). `--log` (keep and write the per-frame-set log) has no tuning
    /// key.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut o = CtrlLiveOptions {
            dir: None,
            controllers: None,
            left: None,
            right: None,
            frames: None,
            seconds: 600.0,
            compare: false,
            poses: 6,
            time_offset_ms: None,
            estimate_offset: false,
            optical_heading: false,
            log: false,
            live: false,
            exposure_us: None,
            gain: None,
            tuning: None,
        };
        let mut seconds = None;
        let mut it = args.iter();
        while let Some(&arg) = it.next() {
            let mut value = |name: &str| it.next().copied().ok_or_else(|| format!("{name} needs a value"));
            match arg {
                "--controllers" => o.controllers = Some(PathBuf::from(value(arg)?)),
                "--left" => o.left = Some(PathBuf::from(value(arg)?)),
                "--right" => o.right = Some(PathBuf::from(value(arg)?)),
                "--frames" => {
                    let v = value(arg)?;
                    o.frames = Some(ControllerFrames::parse(v).ok_or_else(|| format!("--frames must be room, short or both, not {v}"))?);
                }
                "--seconds" => {
                    let v = value(arg)?;
                    let s: f64 = v.parse().map_err(|_| format!("bad value for --seconds: {v}"))?;
                    if !(s > 0.0 && s <= 600.0) {
                        return Err("--seconds must be more than 0 and at most 600".into());
                    }
                    seconds = Some(s);
                }
                "--compare" => o.compare = true,
                "--estimate-offset" => o.estimate_offset = true,
                "--optical-heading" => o.optical_heading = true,
                "--log" => o.log = true,
                "--tuning" => {
                    let v: serde_json::Value = serde_json::from_str(value(arg)?).map_err(|e| format!("--tuning: {e}"))?;
                    ControllerPositionConfig::default().apply_json(&v)?;
                    o.tuning = Some(v);
                }
                "--live" => o.live = true,
                "--poses" => {
                    let v = value(arg)?;
                    o.poses = v.parse().ok().filter(|k| *k <= 50).ok_or_else(|| format!("--poses must be 0 to 50, not {v}"))?;
                }
                "--time-offset" => {
                    let v = value(arg)?;
                    let ms: f64 = v.parse().map_err(|_| format!("bad value for --time-offset: {v}"))?;
                    if !(-50.0..=50.0).contains(&ms) {
                        return Err("--time-offset must be between -50 and 50 ms".into());
                    }
                    o.time_offset_ms = Some(ms);
                }
                "--controller-exposure" => {
                    let v = value(arg)?;
                    o.exposure_us = Some(v.parse().ok().filter(|e| (1..=9000).contains(e)).ok_or_else(|| format!("bad --controller-exposure {v}"))?);
                }
                "--controller-gain" => {
                    let v = value(arg)?;
                    // From the driver's minimum (16, unity gain): it raises anything lower.
                    let min = codebrix_hmd_wmr::camera::MIN_GAIN;
                    o.gain = Some(v.parse().ok().filter(|g| *g >= min).ok_or_else(|| format!("--controller-gain must be {min} to 255, not {v}"))?);
                }
                flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
                path if o.dir.is_none() => o.dir = Some(PathBuf::from(path)),
                extra => return Err(format!("unexpected argument {extra}")),
            }
        }
        if o.live {
            if o.dir.is_some() || o.controllers.is_some() {
                return Err("--live takes no recording and no report file".into());
            }
            o.seconds = seconds.unwrap_or(20.0);
        } else {
            if o.dir.is_none() {
                return Err("give a recording directory (or --live)".into());
            }
            if o.controllers.is_none() || o.left.is_none() || o.right.is_none() {
                return Err("a recording needs --controllers FILE --left CAL.json --right CAL.json".into());
            }
            o.seconds = seconds.unwrap_or(600.0);
        }
        Ok(o)
    }

    /// The headset profile of a run: the live headset's (required), or the one the
    /// recording carries (the located one for a recording that carries none).
    fn run_profile(&self) -> HmdResult<Arc<HeadsetProfile>> {
        if self.live {
            return crate::profile::required();
        }
        let recording = Recording::open(self.dir.as_ref().expect("checked"), crate::profile::for_recordings()?.as_ref())?;
        crate::profile::announce_recording(&recording);
        Ok(Arc::clone(&recording.header.source.profile))
    }

    /// The controller position configuration of a run, with the warnings of the profile
    /// and of `--tuning`: the headset profile's settings with room frames (this command's
    /// default), then the `--tuning` keys, then every explicit option that was given. An
    /// option left out leaves the (tuned) value alone, so the `--tuning` keys `frames`,
    /// `time_offset_ms`, `estimate_time_offset`, `exposure_us` and `gain` take effect.
    fn optics(&self, profile: &HeadsetProfile) -> Result<(ControllerPositionConfig, Vec<String>), String> {
        let (base, mut warnings) = ControllerPositionConfig::for_profile(profile)?;
        let mut c = ControllerPositionConfig { frames: ControllerFrames::Room, ..base };
        if let Some(v) = &self.tuning {
            warnings.extend(c.apply_json(v)?);
        }
        if let Some(frames) = self.frames {
            c.frames = frames;
        }
        if let Some(ms) = self.time_offset_ms {
            c.time_offset_ns = (ms * 1e6) as i64;
        }
        c.estimate_time_offset |= self.estimate_offset;
        c.keep_log |= self.log;
        if let Some(e) = self.exposure_us {
            c.exposure_us = e;
        }
        if let Some(g) = self.gain {
            c.gain = g;
        }
        Ok((c, warnings))
    }
}

// ---- the recorded controllers, replayed ------------------------------------------------

/// The real time and the recording's host time it stands for.
#[derive(Debug)]
struct ReplayClock {
    start: Instant,
    origin_ns: u64,
}

impl ReplayClock {
    fn now_ns(&self) -> u64 {
        self.origin_ns + self.start.elapsed().as_nanos() as u64
    }
}

/// Reports of one controller: (host time, bytes).
type ReportList = Arc<Vec<(u64, Vec<u8>)>>;

/// A raw report file played back in real time as controllers, through the driver's own
/// report decoding ([`ReportDecoder`]): what the controller manager sees is what it saw
/// live.
pub struct ReplayedControllers {
    clock: Arc<ReplayClock>,
    /// Per hand: reports (host time, bytes), and the calibration.
    hands: [Option<(ReportList, WmrControllerConfig)>; 2],
    opened: AtomicU64,
    decoding: ControllerDecoding,
}

impl ReplayedControllers {
    /// Reads `path` (the format of `hmd-tool controllers --raw`) with the calibrations
    /// `left` and `right`, the reports decoded as `decoding` (the profile's) says; the
    /// recording's host time `origin_ns` is played at `start`.
    fn open(path: &Path, left: &Path, right: &Path, start: Instant, origin_ns: u64, decoding: ControllerDecoding) -> HmdResult<Self> {
        let mut reports: [Vec<(u64, Vec<u8>)>; 2] = [Vec::new(), Vec::new()];
        for line in BufReader::new(fs::File::open(path)?).lines() {
            let line = line?;
            if line.starts_with('#') {
                continue;
            }
            // "HOST_NS LABEL in|out LENGTH BYTES..." (`raw_report_line`); only the
            // controllers' own reports ("in") are replayed, the commands and timesyncs
            // that were sent to them ("out") are skipped.
            let mut f = line.split_whitespace();
            let (Some(host), Some(label), Some("in"), Some(_)) = (f.next(), f.next(), f.next(), f.next()) else { continue };
            let hand = match label {
                "Left" => 0,
                "Right" => 1,
                _ => continue,
            };
            let (Ok(host), Ok(bytes)) = (host.parse::<u64>(), f.map(|b| u8::from_str_radix(b, 16)).collect::<Result<Vec<u8>, _>>()) else {
                continue;
            };
            reports[hand].push((host, bytes));
        }
        let config = |p: &Path| -> HmdResult<WmrControllerConfig> { WmrControllerConfig::parse(&fs::read(p)?).map_err(HmdError::Calibration) };
        let [l, r] = reports;
        let hands = [(l, config(left)?), (r, config(right)?)].map(|(list, config)| (!list.is_empty()).then(|| (Arc::new(list), config)));
        Ok(Self { clock: Arc::new(ReplayClock { start, origin_ns }), hands, opened: AtomicU64::new(0), decoding })
    }
}

impl ControllerSource for ReplayedControllers {
    fn enumerate(&self) -> HmdResult<Vec<ControllerCandidate>> {
        let now = self.clock.now_ns();
        Ok([Hand::Left, Hand::Right]
            .into_iter()
            .filter(|h| {
                self.hands[h.index()]
                    .as_ref()
                    .is_some_and(|(list, _)| list.first().is_some_and(|f| f.0 <= now) && list.last().is_some_and(|l| l.0 >= now))
            })
            .map(|h| ControllerCandidate { key: format!("replay/{h:?}"), hand: Some(h), name: format!("replayed {h:?} controller") })
            .collect())
    }

    fn open(&self, candidate: &ControllerCandidate) -> HmdResult<Box<dyn Controller>> {
        let hand = candidate.hand.ok_or_else(|| HmdError::NotFound("no hand".into()))?;
        let (list, config) = self.hands[hand.index()].clone().ok_or_else(|| HmdError::NotFound("no reports".into()))?;
        self.opened.fetch_add(1, Ordering::Relaxed);
        let next = list.partition_point(|r| r.0 < self.clock.now_ns());
        let calibration = config.to_core(ControllerIdentity { hand: Some(hand), ..Default::default() });
        Ok(Box::new(ReplayedController { hand, list, next, decoder: ReportDecoder::with_config(self.decoding.clone(), config), calibration, clock: Arc::clone(&self.clock) }))
    }

    fn host_now_ns(&self) -> u64 {
        self.clock.now_ns()
    }
}

struct ReplayedController {
    hand: Hand,
    list: ReportList,
    next: usize,
    decoder: ReportDecoder,
    calibration: ControllerCalibration,
    clock: Arc<ReplayClock>,
}

impl Controller for ReplayedController {
    fn model_name(&self) -> &str {
        "replayed controller"
    }

    fn hand(&self) -> Option<Hand> {
        Some(self.hand)
    }

    fn read_calibration(&mut self) -> HmdResult<ControllerCalibration> {
        Ok(self.calibration.clone())
    }

    fn start(&mut self) -> HmdResult<()> {
        Ok(())
    }

    fn poll_events(&mut self, timeout: Duration, events: &mut Vec<ControllerEvent>) -> HmdResult<usize> {
        let Some((due, _)) = self.list.get(self.next) else {
            return Err(HmdError::Io(std::io::Error::new(std::io::ErrorKind::NotConnected, "end of the report file")));
        };
        let now = self.clock.now_ns();
        if *due > now {
            std::thread::sleep(Duration::from_nanos(due - now).min(timeout));
        }
        let now = self.clock.now_ns();
        let before = events.len();
        while let Some((t, bytes)) = self.list.get(self.next)
            && *t <= now
        {
            self.decoder.handle(bytes, events);
            self.next += 1;
        }
        Ok(events.len() - before)
    }
}

// ---- the run ---------------------------------------------------------------------------

/// What the render loop saw of one controller in one frame.
#[derive(Debug, Clone, Copy)]
struct Seen {
    t: f64,
    connected: bool,
    pose: Option<(Vec3, Quat, bool)>,
    heading: Option<HeadingAlignment>,
    /// Relative to the head (head's heading frame), metres.
    relative: Option<Vec3>,
}

struct RunResult {
    frames: Vec<RenderedFrame>,
    seen: Vec<[Seen; 2]>,
    heads: Vec<Pose>,
    optics: Option<Arc<ControllerPositionTracker>>,
    tracker_total: Option<TrackerWindow>,
    skipped: u64,
    to_tracker: u64,
    loop_seconds: f64,
    threads: Vec<codebrix_hmd_tracking::cpu::ThreadUse>,
    fusion: codebrix_hmd_tracking::FusionStats,
    /// Per hand: (time, optical heading minus the drawn tap-aligned heading, degrees).
    headings: [Vec<(f64, f64)>; 2],
}

/// Runs the subcommand.
pub fn run(options: &CtrlLiveOptions) -> HmdResult<()> {
    let baseline = if options.compare {
        println!("--- Run 1 of 2: head tracking only (no controller tracking) ---");
        Some(run_once(options, false)?)
    } else {
        None
    };
    if options.compare {
        let frames = options.optics(&*options.run_profile()?).map_err(HmdError::InvalidState)?.0.frames;
        println!("--- Run 2 of 2: with controller tracking ({} frames) ---", frames.name());
    }
    let with = run_once(options, true)?;
    report(options, &with)?;
    if let Some(base) = baseline {
        compare(&base, &with);
    }
    Ok(())
}

fn run_once(options: &CtrlLiveOptions, controllers_on: bool) -> HmdResult<RunResult> {
    let profile = options.run_profile()?;
    // The explicit options that were given override the tuned values (see `optics`).
    let (optics, warnings) = options.optics(&profile).map_err(HmdError::InvalidState)?;
    for w in warnings {
        println!("  {w}");
    }
    let config = HeadTrackerConfig { controller_position: controllers_on.then_some(optics), ..HeadTrackerConfig::default() };
    let (tracker, source): (HeadTracker, Arc<dyn ControllerSource>) = if options.live {
        // The baseline of --compare runs the cameras as the head tracker alone does.
        let controller_frames = controllers_on && optics.frames.needs_controller_frames();
        let (exposure_us, gain) = (optics.exposure_us, optics.gain);
        let live = if controllers_on {
            optics.live_config(codebrix_hmd_record::LiveConfig::default(), &profile)?
        } else {
            codebrix_hmd_record::LiveConfig::default()
        };
        println!(
            "Live headset:     {} frames per second{}",
            live.frame_rate.per_second(),
            if controller_frames {
                format!(", controller frames at {exposure_us} us, gain {gain}")
            } else {
                String::new()
            }
        );
        let headset_profile = Arc::clone(&profile);
        let tracker = HeadTracker::start(move || codebrix_hmd_record::LiveHeadset::open(headset_profile, live), config)?;
        let source = LiveControllers { profile: Arc::clone(&profile), found: Default::default(), led_sync: tracker.led_sync().filter(|s| s.enabled()) };
        (tracker, Arc::new(source))
    } else {
        let dir = options.dir.as_ref().expect("checked");
        let first = Recording::open(dir, Some(&profile))?.events()?.next_event()?.ok_or_else(|| HmdError::InvalidState("empty recording".into()))?;
        let replay = Replay::open(dir, ReplayPace::RealTime { speed: 1.0 }, Some(&profile))?;
        println!("Recording:        {} ({} frames per second{}), in real time", dir.display(), replay.info().frame_rate, if replay.info().controller_frames { ", controller frames included" } else { "" });
        let controllers = options.controllers.clone().expect("checked");
        let (left, right) = (options.left.clone().expect("checked"), options.right.clone().expect("checked"));
        let tracker = HeadTracker::start(move || Ok(replay), config)?;
        // The replayed headset's clock starts at its first event, read right after the
        // start: the controllers' replay starts with it.
        let source = ReplayedControllers::open(&controllers, &left, &right, Instant::now(), first.host_ns(), controller_decoding(&profile)?)?;
        (tracker, Arc::new(source))
    };
    let manager = ControllerManager::start(source, ControllerManagerConfig { optical_heading: options.optical_heading, ..ControllerManagerConfig::default() })?;
    let optics = tracker.controller_position();
    if let Some(o) = &optics {
        manager.set_position_source(Some(o.clone()));
        manager.set_motion_sink(Some(o.clone()));
    }
    // After the pipeline's threads exist (they would inherit it), as the demo does.
    let render = make_current_thread_responsive();
    println!("Render thread:    {}", render.describe());
    // The demo's frame timing: the pose is latched 5.5 ms before each vblank and
    // about 0.55 ms of busy work stands in for the scene's command encoding (the
    // same figures as `hmd-tool track --timing`).
    let loop_options = RenderLoopOptions {
        limit: Duration::from_secs_f64(options.seconds + 1.0),
        late_latch: Some(Duration::from_secs_f64(5.5e-3)),
        work_iterations: work_iterations_for(Duration::from_micros(550)),
        ..RenderLoopOptions::default()
    };
    let mut seen = Vec::new();
    let mut heads = Vec::new();
    // Alignment as in the applications: each short tap of the MENU button (held at most
    // 600 ms) found in the reports asks the manager to align that controller's heading.
    // With controller tracking on, the manager has a position source and judges the tap
    // by the cameras first (menu button alignment rule); a refused tap leaves the
    // controller as it was and is not printed here.
    let mut taps = [0, 1].map(|_| codebrix_hmd_tracking::controllers::ButtonTap::new(codebrix_hmd_core::ControllerButton::Menu, Duration::from_millis(600)));
    let mut headings: [Vec<(f64, f64)>; 2] = [Vec::new(), Vec::new()];
    let sched_before = ThreadSched::sample_all();
    let loop_started = Instant::now();
    let frames = run_render_loop_with(&tracker, &loop_options, &mut |f| {
        let orientation = f.pose.orientation.unwrap_or(Quat::IDENTITY);
        let head = Pose::new(orientation, Vec3::new(0.0, EYE_HEIGHT, 0.0) + f.pose.position);
        let mut views = manager.snapshot(f.at, &head);
        for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            let input = views[i].and_then(|v| v.input);
            if taps[i].update(input.as_ref(), f.now)
                && let Ok(turn) = manager.align_heading(hand, f.at, &head)
            {
                println!("  [{:6.1} s] {} controller: menu tap, heading aligned (turned {:+.1} deg)", f.t, hand_name(i).to_lowercase(), turn.to_degrees());
                views = manager.snapshot(f.at, &head);
            }
            // The optical heading against the drawn (tap-aligned) one, while tracked.
            if let (Some(o), Some(v)) = (optics.as_ref(), views[i])
                && v.heading == HeadingAlignment::Aligned
                && let (Some(q), Some(p)) = (o.optical_orientation(hand, f.at), v.pose)
            {
                let yaw = |q: Quat| f64::from(q.to_euler(EulerRot::YXZ).0);
                let mut d = yaw(q) - yaw(p.orientation);
                d = (d + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
                headings[i].push((f.t, d.to_degrees()));
            }
        }
        let yaw = Quat::from_rotation_y(orientation.to_euler(EulerRot::YXZ).0);
        seen.push([0, 1].map(|i| {
            let v = views[i];
            let pose = v.and_then(|v| v.pose).map(|p| (p.position, p.orientation, p.position_tracked));
            Seen {
                t: f.t,
                connected: v.is_some(),
                pose,
                heading: v.map(|v| v.heading),
                relative: pose.map(|(p, _, _)| yaw.inverse() * (p - head.position)),
            }
        }));
        heads.push(head);
    });
    let loop_seconds = loop_started.elapsed().as_secs_f64();
    let threads = thread_use(&sched_before, &ThreadSched::sample_all(), loop_seconds);
    let notices = manager.take_notices();
    for n in notices {
        println!("  {n}");
    }
    let tracker_total = tracker.tracker_total();
    let pipeline = tracker.pipeline_stats();
    let fusion = tracker.fusion_stats();
    drop(manager);
    let _ = tracker.stop()?;
    Ok(RunResult {
        frames,
        seen,
        heads,
        optics,
        tracker_total,
        skipped: pipeline.map_or(0, |p| p.frames_skipped),
        to_tracker: pipeline.map_or(0, |p| p.frames_to_tracker),
        loop_seconds,
        threads,
        fusion,
        headings,
    })
}

fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p).round() as usize]
}

fn hand_name(i: usize) -> &'static str {
    if i == 0 { "Left" } else { "Right" }
}

fn report(options: &CtrlLiveOptions, r: &RunResult) -> HmdResult<()> {
    println!("Rendered:         {} frames over {:.1} s", r.frames.len(), r.loop_seconds);
    let Some(optics) = &r.optics else { return Ok(()) };
    let stats = optics.stats();
    for i in 0..2 {
        let connected: Vec<&Seen> = r.seen.iter().map(|s| &s[i]).filter(|s| s.connected && s.pose.is_some()).collect();
        if connected.is_empty() {
            println!("{:5}: never connected", hand_name(i));
            continue;
        }
        let tracked = connected.iter().filter(|s| s.pose.is_some_and(|p| p.2)).count();
        let parked = connected.iter().filter(|s| s.heading == Some(HeadingAlignment::Parked)).count();
        // Per-frame changes of the drawn pose while measured in consecutive frames.
        let (mut steps, mut angles, mut speeds) = (Vec::new(), Vec::new(), Vec::new());
        for w in r.seen.windows(2) {
            if let (Some((p0, q0, true)), Some((p1, q1, true))) = (w[0][i].pose, w[1][i].pose) {
                let d = f64::from((p1 - p0).length());
                steps.push(d);
                angles.push(f64::from(q0.angle_between(q1)).to_degrees());
                speeds.push(d / (w[1][i].t - w[0][i].t).max(1e-3));
            }
        }
        let first = connected.iter().find(|s| s.pose.is_some_and(|p| p.2)).map(|s| s.t);
        println!(
            "{:5}: connected and drawn in {} frames; position measured in {:.1} % of them (first at {}), parked {:.1} %",
            hand_name(i),
            connected.len(),
            100.0 * tracked as f64 / connected.len() as f64,
            first.map_or("never".to_string(), |t| format!("{t:.1} s")),
            100.0 * parked as f64 / connected.len() as f64
        );
        println!(
            "       per-frame change while measured: position p50 {:.1} mm, p99 {:.1} mm, max {:.1} mm; orientation p50 {:.2} deg, p99 {:.2} deg, max {:.2} deg; speed p99 {:.2} m/s",
            percentile(&steps, 0.5) * 1e3,
            percentile(&steps, 0.99) * 1e3,
            percentile(&steps, 1.0) * 1e3,
            percentile(&angles, 0.5),
            percentile(&angles, 0.99),
            percentile(&angles, 1.0),
            percentile(&speeds, 0.99)
        );
        let rel: Vec<Vec3> = connected.iter().filter(|s| s.pose.is_some_and(|p| p.2)).filter_map(|s| s.relative).collect();
        if !rel.is_empty() {
            let axis = |f: fn(&Vec3) -> f32| {
                let v: Vec<f64> = rel.iter().map(|p| f64::from(f(p))).collect();
                (percentile(&v, 0.05), percentile(&v, 0.5), percentile(&v, 0.95))
            };
            let (x, y, z) = (axis(|p| p.x), axis(|p| p.y), axis(|p| p.z));
            println!(
                "       where, relative to the head while measured (5 %, median, 95 %): right {:+.2} {:+.2} {:+.2} m, up {:+.2} {:+.2} {:+.2} m, ahead {:+.2} {:+.2} {:+.2} m",
                x.0, x.1, x.2, y.0, y.1, y.2, -z.0, -z.1, -z.2
            );
        }
        let h = &stats.hands[i];
        let total: f64 = h.seconds.iter().sum();
        println!(
            "       frame sets: tracking {:.1} %, coasting {:.1} %, lost {:.1} %, not seen yet {:.1} %; {} re-acquisitions; poses {} found, {} accepted, {} rejected; false positives rejected: {} unconfirmed, {} out of reach",
            100.0 * h.seconds[1] / total.max(1e-9),
            100.0 * h.seconds[2] / total.max(1e-9),
            100.0 * h.seconds[3] / total.max(1e-9),
            100.0 * h.seconds[0] / total.max(1e-9),
            h.restarts,
            h.solved,
            h.accepted,
            h.rejected,
            h.candidates_dropped,
            h.out_of_reach
        );
    }
    let render = optics.render_stats();
    let minutes = r.loop_seconds / 60.0;
    for (i, s) in render.iter().enumerate() {
        println!(
            "{:5}: render side: largest correction fed in per frame {:.2} mm; {} switches between drawn as tracked and the stand-in ({:.1} per minute); {} re-acquisitions ({:.1} per minute)",
            hand_name(i),
            s.max_correction_step * 1e3,
            s.switches,
            f64::from(s.switches) / minutes.max(1e-9),
            stats.hands[i].restarts,
            stats.hands[i].restarts as f64 / minutes.max(1e-9)
        );
        let h = &r.headings[i];
        if !h.is_empty() {
            let mut d: Vec<f64> = h.iter().map(|(_, d)| d.abs()).collect();
            d.sort_by(f64::total_cmp);
            let signed: Vec<f64> = h.iter().map(|(_, d)| *d).collect();
            println!(
                "       optical heading minus the tap-aligned heading while tracked ({} frames): median {:+.1} deg; |difference| median {:.1}, p90 {:.1}, max {:.1} deg",
                h.len(),
                percentile(&signed, 0.5),
                percentile(&d, 0.5),
                percentile(&d, 0.9),
                percentile(&d, 1.0)
            );
        }
        let why = &stats.hands[i].drops;
        println!(
            "       losses ({}) by cause: {}",
            why.iter().sum::<u32>(),
            codebrix_hmd_tracking::controller_position::DropCause::ALL.iter().zip(why).map(|(c, n)| format!("{} {n}", c.name())).collect::<Vec<_>>().join(", ")
        );
    }
    if options.log
        && let Some(dir) = &options.dir
    {
        let out = dir.join("controller-live");
        fs::create_dir_all(&out)?;
        let path = out.join("log.csv");
        let mut text = String::from("time_s,hand,state,solved,distance_m,rms_px,leds,consistent,accepted,candidate,out_of_reach,estimate_distance_m\n");
        for row in &stats.log {
            let _ = writeln!(
                text,
                "{:.4},{},{},{},{:.4},{:.3},{},{},{},{},{},{}",
                row.time,
                row.hand,
                row.state.name(),
                u8::from(row.solved),
                row.distance,
                row.rms_px,
                row.leds,
                u8::from(row.consistent),
                u8::from(row.accepted),
                u8::from(row.candidate),
                u8::from(row.out_of_reach),
                row.estimate_distance.map_or(String::new(), |d| format!("{d:.4}"))
            );
        }
        fs::write(&path, text)?;
        println!("Log:              {} rows written to {}", stats.log.len(), path.display());
    }
    let p: Vec<f64> = stats.processing.iter().map(|v| f64::from(*v) * 1e3).collect();
    let l: Vec<f64> = stats.latency.iter().map(|v| f64::from(*v) * 1e3).collect();
    println!(
        "Controller frames: {} received, {} processed, {} dropped (queue), {} waited out ({} for motion samples, {} for head poses), {} without a head pose; {:.1} blobs per image",
        stats.frames_received,
        stats.frames_processed,
        stats.frames_dropped,
        stats.frames_waited_out,
        stats.waited_for_samples,
        stats.waited_for_head,
        stats.frames_without_head,
        stats.mean_blobs
    );
    println!(
        "Cost per frame set: mean {:.2} ms, p99 {:.2} ms, max {:.2} ms; exposure to published result: median {:.1} ms, p99 {:.1} ms, max {:.1} ms",
        p.iter().sum::<f64>() / p.len().max(1) as f64,
        percentile(&p, 0.99),
        percentile(&p, 1.0),
        percentile(&l, 0.5),
        percentile(&l, 0.99),
        percentile(&l, 1.0)
    );
    println!(
        "Time offset:      {:+.1} ms at the end ({} online updates); head track re-anchored {} times",
        stats.time_offset_ns as f64 / 1e6,
        stats.time_offset_updates,
        stats.head_reanchors
    );
    print_threads(r);
    if options.poses > 0
        && let Some(dir) = &options.dir
    {
        write_poses(dir, r, options.poses)?;
    }
    Ok(())
}

fn print_threads(r: &RunResult) {
    println!("Threads (CPU % of one core over {:.1} s):", r.loop_seconds);
    for u in &r.threads {
        if u.cpu_percent >= 0.5 {
            println!("    {:<18} {:6.1} %  wait {:5.2} ms/s", u.name, u.cpu_percent, u.wait_ms_per_s);
        }
    }
    let timings: Vec<_> = r.frames.iter().filter_map(|f| f.timing).collect();
    let missed = timings.iter().filter(|t| t.missed).count();
    let late: Vec<f64> = timings.iter().map(|t| t.latch_late * 1e3).collect();
    println!(
        "Render timing:    {} frames, {} would have missed their vblank; late latch late p99 {:.3} ms, max {:.3} ms",
        timings.len(),
        missed,
        percentile(&late, 0.99),
        percentile(&late, 1.0)
    );
}

/// Head-tracker figures of the two runs side by side.
fn compare(base: &RunResult, with: &RunResult) {
    println!("--- Head tracking without / with controller tracking ---");
    let line = |name: &str, a: String, b: String| println!("  {name:<44} {a:>12} {b:>12}");
    let w = |r: &RunResult| r.tracker_total.unwrap_or_default();
    line("frame sets passed to the head tracker", base.to_tracker.to_string(), with.to_tracker.to_string());
    line("frame sets skipped (head tracker busy)", base.skipped.to_string(), with.skipped.to_string());
    line("head tracker ms per frame set, mean", format!("{:.2}", w(base).mean_ms()), format!("{:.2}", w(with).mean_ms()));
    line("head tracker ms per frame set, max", format!("{:.2}", 1e3 * w(base).max_seconds), format!("{:.2}", 1e3 * w(with).max_seconds));
    line("points per frame set", format!("{:.1}", w(base).mean_points()), format!("{:.1}", w(with).mean_points()));
    line("cross-camera points per frame set", format!("{:.1}", w(base).mean_stereo_points()), format!("{:.1}", w(with).mean_stereo_points()));
    let opt = |v: Option<f64>| v.map_or("-".to_string(), |v| format!("{v:.0}"));
    line("room frames: last exposure us", opt(w(base).exposure_us.map(f64::from)), opt(w(with).exposure_us.map(f64::from)));
    line("room frames: last gain", opt(w(base).gain.map(f64::from)), opt(w(with).gain.map(f64::from)));
    line("room frames: last mean grey level", opt(w(base).brightness), opt(w(with).brightness));
    let cpu = |r: &RunResult, name: &str| r.threads.iter().filter(|u| u.name == name).map(|u| u.cpu_percent).sum::<f64>();
    // Thread names as the threads are named (hmd-vio: codebrix-hmd-tracking's worker.rs;
    // hmd-tracking: codebrix-hmd-core's tracking.rs; hmd-ctrl-optics: controller_position),
    // each within Linux's 15 bytes.
    line("hmd-vio thread CPU %", format!("{:.1}", cpu(base, "hmd-vio")), format!("{:.1}", cpu(with, "hmd-vio")));
    line("hmd-tracking thread CPU %", format!("{:.1}", cpu(base, "hmd-tracking")), format!("{:.1}", cpu(with, "hmd-tracking")));
    line("hmd-ctrl-optics thread CPU %", format!("{:.1}", cpu(base, "hmd-ctrl-optics")), format!("{:.1}", cpu(with, "hmd-ctrl-optics")));
    let missed = |r: &RunResult| r.frames.iter().filter_map(|f| f.timing).filter(|t| t.missed).count();
    line("render frames that would miss their vblank", missed(base).to_string(), missed(with).to_string());
    line("head position: largest change per frame mm", format!("{:.2}", 1e3 * base.fusion.max_position_step), format!("{:.2}", 1e3 * with.fusion.max_position_step));
    line("head position: losses", base.fusion.losses.to_string(), with.fusion.losses.to_string());
}

/// Writes the drawn poses of `k` evenly spaced frames in which both controllers were
/// measured, relative to the head with its heading removed, to
/// `DIR/controller-live/poses.txt` (for `hmd-demo --selftest-offscreen DIR2
/// --controller-poses FILE`).
fn write_poses(dir: &Path, r: &RunResult, k: usize) -> HmdResult<()> {
    let both: Vec<usize> = (0..r.seen.len()).filter(|&f| r.seen[f].iter().all(|s| s.pose.is_some_and(|p| p.2))).collect();
    if both.is_empty() {
        println!("Poses:            no frame with both controllers measured");
        return Ok(());
    }
    let out_dir = dir.join("controller-live");
    fs::create_dir_all(&out_dir)?;
    let path = out_dir.join("poses.txt");
    let mut text = String::from("# frame t_s | head pitch roll (deg) | per hand: tracked x y z qw qx qy qz, relative to the head's position, heading removed (+x right, +y up, -z ahead)\n");
    let mut chosen = BTreeMap::new();
    for j in 0..k {
        let f = both[(j * both.len()) / k + both.len() / (2 * k)];
        chosen.insert(f, ());
    }
    for &f in chosen.keys() {
        let head = r.heads[f];
        let (yaw, pitch, roll) = head.orientation.to_euler(EulerRot::YXZ);
        let unturn = Quat::from_rotation_y(-yaw);
        let _ = write!(text, "{f} {:.3} {:.2} {:.2}", r.seen[f][0].t, pitch.to_degrees(), roll.to_degrees());
        for s in &r.seen[f] {
            let (p, q, tracked) = s.pose.expect("chosen");
            let p = unturn * (p - head.position);
            let q = (unturn * q).normalize();
            let _ = write!(text, " {} {:.4} {:.4} {:.4} {:.5} {:.5} {:.5} {:.5}", u8::from(tracked), p.x, p.y, p.z, q.w, q.x, q.y, q.z);
        }
        text.push('\n');
    }
    fs::write(&path, text)?;
    println!("Poses:            {} frames written to {}", chosen.len(), path.display());
    Ok(())
}

/// The real Bluetooth controllers the profile accepts (for `--live`).
struct LiveControllers {
    profile: Arc<HeadsetProfile>,
    found: std::sync::Mutex<std::collections::HashMap<String, codebrix_hmd_wmr::controller::FoundController>>,
    led_sync: Option<Arc<codebrix_hmd_tracking::led_sync::LedSync>>,
}

impl ControllerSource for LiveControllers {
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
        let mut controller = codebrix_hmd_wmr::controller::WmrController::open(&found)?;
        controller.set_led_control(self.led_sync.as_ref().zip(found.hand).map(|(sync, hand)| sync.control(hand)));
        Ok(Box::new(controller))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed() {
        let o = CtrlLiveOptions::parse(&["d", "--controllers", "c", "--left", "l", "--right", "r", "--frames", "both", "--compare"]).unwrap();
        assert_eq!((o.frames, o.compare, o.seconds), (Some(ControllerFrames::Both), true, 600.0));
        assert!(CtrlLiveOptions::parse(&["d"]).is_err());
        assert!(CtrlLiveOptions::parse(&["--live", "d"]).is_err());
        let l = CtrlLiveOptions::parse(&["--live", "--frames", "short", "--seconds", "15"]).unwrap();
        assert!(l.live && l.seconds == 15.0);
        assert!(CtrlLiveOptions::parse(&["--live", "--frames", "x"]).is_err());
        assert!(CtrlLiveOptions::parse(&["--live", "--controller-gain", "15"]).is_err());
        assert!(CtrlLiveOptions::parse(&["--live", "--controller-gain", "16"]).is_ok());
    }

    /// `--tuning` keys take effect unless the matching explicit option is given (never
    /// overridden by the options' defaults).
    #[test]
    fn explicit_options_win_over_tuning_only_when_given() {
        let odyssey = codebrix_hmd_profile::testing::odyssey();
        let tuning = r#"{"frames":"short","time_offset_ms":-7,"estimate_time_offset":true,"exposure_us":300,"gain":40}"#;
        let (c, _) = CtrlLiveOptions::parse(&["--live", "--tuning", tuning]).unwrap().optics(&odyssey).unwrap();
        assert_eq!((c.frames, c.time_offset_ns, c.estimate_time_offset, c.keep_log), (ControllerFrames::Short, -7_000_000, true, false));
        assert_eq!((c.exposure_us, c.gain), (300, 40));
        let live = c.live_config(codebrix_hmd_record::LiveConfig::default(), &odyssey).unwrap();
        assert_eq!(live.controller_frame_settings, Some(codebrix_hmd_record::FrameSettings { exposure_us: 300, gain: 40 }));

        let args = ["--live", "--tuning", tuning, "--frames", "both", "--time-offset", "-9", "--controller-exposure", "500", "--controller-gain", "30", "--log"];
        let (c, _) = CtrlLiveOptions::parse(&args).unwrap().optics(&odyssey).unwrap();
        assert_eq!((c.frames, c.time_offset_ns, c.exposure_us, c.gain, c.keep_log), (ControllerFrames::Both, -9_000_000, 500, 30, true));

        // Nothing given: room frames (this command's default) and the headset profile's values.
        let (c, _) = CtrlLiveOptions::parse(&["--live"]).unwrap().optics(&odyssey).unwrap();
        let profile = ControllerPositionConfig::for_profile(&odyssey).unwrap().0;
        assert_eq!((c.frames, c.time_offset_ns, c.estimate_time_offset, c.keep_log), (ControllerFrames::Room, profile.time_offset_ns, false, false));
        assert_eq!((c.exposure_us, c.gain), (profile.exposure_us, profile.gain));
        assert_eq!((c.time_offset_ns, c.gain), (-11_000_000, 24));
    }
}
