//! The `track` subcommand: the complete live head-tracking path of the demo
//! (one owner of the sensors, the fast orientation path, the
//! visual-inertial tracker on its thread, the pose fusion, a 90 Hz render
//! loop with the demo's recentre), without a display, fed in real time from
//! a recording, from the live headset (`--live`) or from a rendered synthetic
//! recording with known motion. The pipeline itself is `codebrix_hmd_tracking`'s
//! [`HeadTracker`]; the render loop is `codebrix_hmd_tracking::offline`.
//! Reports the state timeline, smoothness (largest per-frame steps), the
//! corrections, behaviour through a forced camera dropout and, for
//! synthetic data, the rendered pose's error against the truth.
//!
//! With `--timing` the render loop also keeps the demo's frame timing (late
//! latch before each 90 Hz vblank, fixed CPU work per frame) and the report
//! says how the render thread was scheduled: late wake-ups, frames a display
//! would have shown late, per-thread CPU and run-queue wait, and how busy the
//! rest of the system was. `--record NAME` records the session as the demo
//! does, `--preload` plays a stretch of a recording from memory (no decoding
//! load, as with the live cameras) and `--cpu-load N` adds N busy threads
//! standing in for other programs, so the costs of each can be measured
//! apart.
//!
//! It answers what a wearer of the demo would feel, without wearing it: whether the
//! drawn head pose moves smoothly (no visible steps when a camera correction arrives),
//! what happens when the cameras drop out (`--dropout`: the orientation must go on, the
//! position hold and recover), and whether the render thread keeps its 90 Hz deadline
//! under load (`--timing`, `--cpu-load`). A synthetic recording gives an exact truth; a
//! real recording only the tracker's own consistency. With `--live`, wear the headset or
//! hold it and move as in normal use for the run (30 s by default); nothing is shown.
//! A good run: the tracker reaches its tracking state soon after the start and stays in
//! it, the largest per-frame steps are small, and no render frame would have missed its
//! vblank; `--plain-priorities` runs the same without the scheduling the demo asks for,
//! to show what that scheduling contributes.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::{DQuat, DVec3, Quat};
use codebrix_hmd_core::{HeadsetCalibration, HmdError, HmdResult};
use codebrix_hmd_record::synthetic::{MemorySource, SYNTHETIC_SENSOR_START_NS, SceneConfig, generate_scene};
use codebrix_hmd_record::{Poll, Recording, Replay, ReplayPace, SensorSource, SourceInfo, WriterOptions};
use codebrix_hmd_tracking::cpu::{CpuTimes, ThreadSched, make_current_thread_responsive, thread_use};
use codebrix_hmd_tracking::offline::{RenderLoopOptions, RenderedFrame, run_render_loop, work_iterations_for};
use codebrix_hmd_tracking::{DropFrames, HeadTracker, HeadTrackerConfig, HeadsetSource, PositionMode, RealTime, RecordTarget};
use codebrix_hmd_vio::sim::{Motion, MotionKind};
use codebrix_hmd_vio::{Rig, TrackingStatus};

/// What to feed the pipeline with.
#[derive(Debug, Clone, PartialEq)]
enum Input {
    Live,
    Recording(PathBuf),
    Synthetic(MotionKind),
}

/// Options of the `track` subcommand.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackOptions {
    input: Input,
    seconds: f64,
    speed: f64,
    dropout: Option<(f64, f64)>,
    csv: Option<PathBuf>,
    from: f64,
    preload: bool,
    record: Option<String>,
    cpu_load: usize,
    late_latch_ms: Option<f64>,
    plain_priorities: bool,
}

/// The demo's late latch (milliseconds before vblank) used by `--timing`
/// (hmd-demo's default; see its `DEFAULT_LATE_LATCH`).
const DEMO_LATE_LATCH_MS: f64 = 5.5;
/// CPU work per frame for `--timing`: taken as about what the demo's render
/// thread spends per frame (5 % of a core at 90 frames per second). An
/// estimate; how it was arrived at is not recorded.
const DEMO_FRAME_WORK: Duration = Duration::from_micros(550);

impl TrackOptions {
    /// Parses `DIR | --live | --synthetic slide|wobble|rotation|still` and
    /// `[--seconds S] [--speed X] [--dropout FROM:TO] [--csv FILE]
    /// [--from S] [--preload] [--record NAME] [--cpu-load N] [--timing]
    /// [--late-latch MS] [--plain-priorities]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut input = None;
        let mut o = TrackOptions {
            input: Input::Recording(PathBuf::new()),
            seconds: 0.0,
            speed: 1.0,
            dropout: None,
            csv: None,
            from: 0.0,
            preload: false,
            record: None,
            cpu_load: 0,
            late_latch_ms: None,
            plain_priorities: false,
        };
        let mut seconds = None;
        let mut rest = args.iter();
        while let Some(&arg) = rest.next() {
            let mut value = |name: &str| rest.next().copied().ok_or_else(|| format!("{name} needs a value"));
            match arg {
                "--synthetic" => {
                    let kind = match value(arg)? {
                        "slide" => MotionKind::Slide(1.0),
                        "wobble" => MotionKind::Wobble,
                        "rotation" => MotionKind::Rotation,
                        "still" => MotionKind::Still,
                        other => return Err(format!("unknown synthetic motion {other} (slide, wobble, rotation, still)")),
                    };
                    input = Some(Input::Synthetic(kind));
                }
                "--live" => input = Some(Input::Live),
                "--seconds" => {
                    let v = value(arg)?;
                    let s: f64 = v.parse().map_err(|_| format!("bad value for --seconds: {v}"))?;
                    if !(s > 0.0 && s <= 600.0) {
                        return Err("--seconds must be more than 0 and at most 600".into());
                    }
                    seconds = Some(s);
                }
                "--speed" => {
                    let v = value(arg)?;
                    o.speed = v.parse().map_err(|_| format!("bad value for --speed: {v}"))?;
                    if !(0.1..=4.0).contains(&o.speed) {
                        return Err("--speed must be between 0.1 and 4".into());
                    }
                }
                "--dropout" => {
                    let v = value(arg)?;
                    let (a, b) = v.split_once(':').ok_or("--dropout needs FROM:TO (seconds)")?;
                    let (a, b): (f64, f64) = (
                        a.parse().map_err(|_| format!("bad --dropout start {a}"))?,
                        b.parse().map_err(|_| format!("bad --dropout end {b}"))?,
                    );
                    if !(a >= 0.0 && b > a) {
                        return Err("--dropout needs 0 <= FROM < TO".into());
                    }
                    o.dropout = Some((a, b));
                }
                "--csv" => o.csv = Some(PathBuf::from(value(arg)?)),
                "--from" => {
                    let v = value(arg)?;
                    o.from = v.parse().map_err(|_| format!("bad value for --from: {v}"))?;
                    if !(o.from >= 0.0 && o.from.is_finite()) {
                        return Err("--from must be 0 or more seconds".into());
                    }
                }
                "--preload" => o.preload = true,
                "--record" => {
                    let name = value(arg)?;
                    if !crate::valid_name(name) {
                        return Err("--record: use letters, digits, '-', '_' and '.' only (not first)".into());
                    }
                    o.record = Some(name.to_string());
                }
                "--cpu-load" => {
                    let v = value(arg)?;
                    o.cpu_load = v.parse().map_err(|_| format!("bad value for --cpu-load: {v}"))?;
                    if o.cpu_load > 64 {
                        return Err("--cpu-load is at most 64 threads".into());
                    }
                }
                "--timing" => o.late_latch_ms = o.late_latch_ms.or(Some(DEMO_LATE_LATCH_MS)),
                "--plain-priorities" => o.plain_priorities = true,
                "--late-latch" => {
                    let v = value(arg)?;
                    let ms: f64 = v.parse().map_err(|_| format!("bad value for --late-latch: {v}"))?;
                    if !(0.5..=11.0).contains(&ms) {
                        return Err("--late-latch must be between 0.5 and 11 ms".into());
                    }
                    o.late_latch_ms = Some(ms);
                }
                flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
                path if input.is_none() => input = Some(Input::Recording(PathBuf::from(path))),
                extra => return Err(format!("unexpected argument {extra}")),
            }
        }
        o.input = input.ok_or("give a recording directory or --synthetic MOTION")?;
        if (o.preload || o.from > 0.0) && !matches!(o.input, Input::Recording(_)) {
            return Err("--preload and --from need a recording".into());
        }
        if o.from > 0.0 {
            o.preload = true;
        }
        if o.preload && seconds.is_none() {
            return Err("--preload needs --seconds (the stretch is held in memory)".into());
        }
        if o.preload && seconds.is_some_and(|s| s > 180.0) {
            return Err("--preload holds at most 180 s in memory".into());
        }
        o.seconds = seconds.unwrap_or(match o.input {
            Input::Recording(_) => 600.0,
            Input::Live => 30.0,
            Input::Synthetic(MotionKind::Slide(_)) => 10.0,
            Input::Synthetic(_) => 12.0,
        });
        Ok(o)
    }
}

/// The head pose of a synthetic motion at device time `ns`.
type Truth = Box<dyn Fn(u64) -> (DQuat, DVec3)>;

/// A stretch of a recording held in memory, played like a live headset:
/// frames arrive without any decoding work, as from the cameras.
struct Preloaded {
    events: MemorySource,
    calibration_json: Vec<u8>,
}

impl Preloaded {
    /// Reads the events of `dir` from `from` seconds after its first event
    /// for `seconds`.
    fn read(dir: &std::path::Path, from: f64, seconds: f64) -> HmdResult<Self> {
        let recording = Recording::open(dir, crate::profile::for_recordings()?.as_ref())?;
        crate::profile::announce_recording(&recording);
        let mut reader = recording.events()?;
        let mut events = Vec::new();
        let mut first = None;
        let (start, end) = ((from * 1e9) as u64, ((from + seconds) * 1e9) as u64);
        while let Some(event) = reader.next_event()? {
            let t = event.host_ns() - *first.get_or_insert(event.host_ns());
            if t >= end {
                break;
            }
            if t >= start {
                events.push(event);
            }
        }
        Ok(Self {
            events: MemorySource::new(recording.calibration.clone(), recording.header.source.clone(), events),
            calibration_json: recording.calibration_json,
        })
    }
}

impl SensorSource for Preloaded {
    fn calibration(&self) -> &HeadsetCalibration {
        self.events.calibration()
    }

    fn info(&self) -> &SourceInfo {
        self.events.info()
    }

    fn poll(&mut self, timeout: Duration) -> HmdResult<Poll> {
        self.events.poll(timeout)
    }
}

impl HeadsetSource for Preloaded {
    fn calibration_json(&self) -> Option<Vec<u8>> {
        Some(self.calibration_json.clone())
    }
}

/// Busy threads standing in for other programs (a compiler, a test run):
/// arithmetic over a few megabytes each, so they compete for the cores and
/// the caches.
struct CpuLoad {
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl CpuLoad {
    fn start(threads: usize) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let threads = (0..threads)
            .map(|i| {
                let stop = Arc::clone(&stop);
                std::thread::Builder::new()
                    .name(format!("cpu-load-{i}"))
                    .spawn(move || {
                        let mut buffer = vec![1u64; 512 * 1024];
                        let mut x = i as u64;
                        while !stop.load(Ordering::Relaxed) {
                            for v in buffer.iter_mut().step_by(7) {
                                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(*v);
                                *v = x;
                            }
                        }
                        std::hint::black_box(buffer);
                    })
                    .expect("spawn a load thread")
            })
            .collect();
        Self { stop, threads }
    }

    fn stop(self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads {
            let _ = t.join();
        }
    }
}

/// Samples the rest of the system's CPU use once a second while the run
/// lasts.
struct LoadMonitor {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<Vec<f64>>,
}

impl LoadMonitor {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("load-monitor".into())
            .spawn(move || {
                let mut busy = Vec::new();
                let mut last = (Instant::now(), CpuTimes::sample());
                while !flag.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(250));
                    if last.0.elapsed() >= Duration::from_secs(1) {
                        let now = (Instant::now(), CpuTimes::sample());
                        if let (Some(a), Some(b)) = (&last.1, &now.1) {
                            busy.push(b.others_busy_since(a, (now.0 - last.0).as_secs_f64()));
                        }
                        last = now;
                    }
                }
                busy
            })
            .expect("spawn the load monitor");
        Self { stop, thread }
    }

    fn finish(self) -> Vec<f64> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join().unwrap_or_default()
    }
}

/// Runs the subcommand.
pub fn run(options: &TrackOptions) -> HmdResult<()> {
    let mut config = HeadTrackerConfig { responsive_threads: !options.plain_priorities, ..HeadTrackerConfig::default() };
    if let Some(name) = &options.record {
        let captures = crate::captures_dir();
        std::fs::create_dir_all(&captures)?;
        let dir = captures.canonicalize()?.join(name);
        if dir.exists() {
            return Err(HmdError::InvalidState(format!("{} exists already; choose another --record name", dir.display())));
        }
        println!("Recording the session to {} (as the demo's --record does)", dir.display());
        config.record = Some(RecordTarget {
            dir,
            options: WriterOptions {
                software: format!("hmd-tool track {}", env!("CARGO_PKG_VERSION")),
                background: !options.plain_priorities,
                ..WriterOptions::default()
            },
        });
    }
    let (tracker, truth): (HeadTracker, Option<Truth>) = match &options.input {
        Input::Recording(dir) if options.preload => {
            let started = Instant::now();
            let source = Preloaded::read(dir, options.from, options.seconds)?;
            println!(
                "Tracking {} from {:.1} s for {:.1} s, held in memory (read in {:.1} s), live (real time x {}) through the demo's pipeline",
                dir.display(),
                options.from,
                options.seconds,
                started.elapsed().as_secs_f64(),
                options.speed
            );
            (start(RealTime::new(source, options.speed), options.dropout, config)?, None)
        }
        Input::Live => {
            println!("Tracking the live headset for {} s through the demo's pipeline (no display)", options.seconds);
            let profile = crate::profile::required()?;
            let tracker = HeadTracker::start(move || codebrix_hmd_record::LiveHeadset::open(profile, codebrix_hmd_record::LiveConfig::default()), config)?;
            (tracker, None)
        }
        Input::Recording(dir) => {
            let replay = Replay::open(dir, ReplayPace::RealTime { speed: options.speed }, crate::profile::for_recordings()?.as_ref())?;
            crate::profile::announce_recording(replay.recording());
            println!(
                "Tracking {} live (real time x {}), {} frames per second, through the demo's pipeline",
                dir.display(),
                options.speed,
                replay.info().frame_rate
            );
            (start(replay, options.dropout, config)?, None)
        }
        Input::Synthetic(kind) => {
            let motion = Motion::new(*kind, options.seconds);
            let scene = SceneConfig { seconds: options.seconds, ..SceneConfig::default() };
            let json = codebrix_hmd_record::synthetic::calibration_json(scene.image_size);
            let calibration = codebrix_hmd_vio::parse_calibration(&json)?;
            let rig = Rig::from_calibration(&calibration)?;
            let (body_rotation, body_position) = rig.body_in_reference;
            let head_rotation = (body_rotation * DQuat::from_mat3(&rig.body_from_head)).normalize();
            let head_position = body_position + body_rotation * rig.head_in_body;
            let reference_in_head = (head_rotation.inverse(), head_rotation.inverse() * -head_position);
            let reference_motion = |t: f64| {
                let (r, p) = motion.head_pose(t);
                ((r * reference_in_head.0).normalize(), p + r * reference_in_head.1)
            };
            let started = Instant::now();
            println!("Rendering a synthetic recording ({kind:?}, {} s, 30 frames per second)...", options.seconds);
            let synthetic = generate_scene(&scene, &reference_motion);
            println!("  rendered in {:.1} s; tracking it live through the demo's pipeline", started.elapsed().as_secs_f64());
            let source = RealTime::new(MemorySource::from(synthetic), options.speed);
            let truth: Truth = Box::new(move |ns: u64| motion.head_pose((ns as f64 - SYNTHETIC_SENSOR_START_NS as f64) * 1e-9));
            (start(source, options.dropout, config)?, Some(truth))
        }
    };
    let work_iterations = if options.late_latch_ms.is_some() { work_iterations_for(DEMO_FRAME_WORK) } else { 0 };
    let loop_options = RenderLoopOptions {
        limit: Duration::from_secs_f64(options.seconds / options.speed + 2.0),
        late_latch: options.late_latch_ms.map(|ms| Duration::from_secs_f64(ms / 1000.0)),
        work_iterations,
        ..RenderLoopOptions::default()
    };
    let load = (options.cpu_load > 0).then(|| {
        println!("Extra CPU load: {} busy threads", options.cpu_load);
        CpuLoad::start(options.cpu_load)
    });
    if options.plain_priorities {
        println!("Priorities:       plain (render and sensor threads at the default time slice, writer at normal priority)");
    } else {
        println!("Render thread:    {}", make_current_thread_responsive().describe());
    }
    let monitor = LoadMonitor::start();
    let sched_before = ThreadSched::sample_all();
    let loop_started = Instant::now();
    let frames = run_render_loop(&tracker, &loop_options);
    let sched_after = ThreadSched::sample_all();
    let loop_seconds = loop_started.elapsed().as_secs_f64();
    let others = monitor.finish();
    if let Some(load) = load {
        load.stop();
    }
    let pipeline = tracker.pipeline_stats();
    let fusion = tracker.fusion_stats();
    let total = tracker.tracker_total();
    let busy = tracker.tracker_busy_seconds();
    let report = tracker.stop()?;
    if let Some(e) = &report.tracking_error {
        println!("Fast path stopped with: {e}");
    }
    print_report(&frames, truth.as_deref());
    println!(
        "Fusion:           {} anchors, {} losses, {} corrections absorbed (largest {:.3} m), largest correction per frame {:.3} mm, largest predicted-position change per frame {:.2} mm",
        fusion.anchors,
        fusion.losses,
        fusion.absorbed,
        fusion.largest_absorbed,
        1e3 * fusion.max_correction_step,
        1e3 * fusion.max_position_step
    );
    if let (Some(p), Some(w)) = (pipeline, total) {
        println!(
            "Tracker:          {} frame sets passed on, {} skipped (busy); per frame set {:.1} points, {:.1} cross-camera, {:.1} features used, {:.2} ms mean, {:.2} ms max; tracker thread busy {:.1} s",
            p.frames_to_tracker,
            p.frames_skipped,
            w.mean_points(),
            w.mean_stereo_points(),
            w.mean_features_used(),
            w.mean_ms(),
            1e3 * w.max_seconds,
            busy.unwrap_or(0.0)
        );
        if let (Some(e), Some(g)) = (w.exposure_us, w.gain) {
            println!("Cameras:          last exposure {e:.0} us, gain {g}, mean grey level {:.1} of 255", w.brightness.unwrap_or(f64::NAN));
        }
    }
    if let Some(p) = pipeline
        && let Some(mean) = p.handover_mean_us
    {
        println!(
            "Sensors:          {} motion reports, {} frame sets ({} camera frames lost); report read to orientation filter mean {:.0} us, max {:.0} us, {} over 1 ms",
            p.imu_reports,
            p.frame_sets,
            p.camera_frames_lost,
            mean,
            p.handover_max_us.unwrap_or(0.0),
            p.handover_over_1ms
        );
    }
    if options.late_latch_ms.is_some() {
        print_timing(&frames, &loop_options);
        println!("Threads:          over the render loop's {loop_seconds:.1} s (CPU % of one core; run-queue wait: ms per second, mean per time on a CPU; preemptions per second):");
        for u in thread_use(&sched_before, &sched_after, loop_seconds) {
            if u.cpu_percent >= 0.1 && !u.name.starts_with("cpu-load") {
                println!(
                    "                  {:<16} {:6.1} %  wait {:6.2} ms/s, {:7.1} us mean; {:6.1} preemptions/s",
                    u.name, u.cpu_percent, u.wait_ms_per_s, u.mean_wait_us, u.preemptions_per_s
                );
            }
        }
        let loads: Vec<_> = thread_use(&sched_before, &sched_after, loop_seconds).into_iter().filter(|u| u.name.starts_with("cpu-load")).collect();
        if !loads.is_empty() {
            println!(
                "                  {} load threads together {:.1} % of one core",
                loads.len(),
                loads.iter().map(|u| u.cpu_percent).sum::<f64>()
            );
        }
        println!(
            "Other processes:  {:.2} CPUs busy on average, {:.2} at most in one second (the load threads count as this process)",
            others.iter().sum::<f64>() / others.len().max(1) as f64,
            others.iter().copied().fold(0.0, f64::max)
        );
    }
    if let Some(Ok(w)) = &report.recording {
        println!(
            "Recording:        {} events, {} frame sets, {:.1} MB written; dropped by the writer: {} frame sets, {} other events; writer encoding {:.1} s, writing {:.1} s; queue high water {}",
            w.events_written,
            w.frames_written,
            w.bytes_written as f64 / 1e6,
            w.frames_dropped,
            w.events_dropped,
            w.encode_ns as f64 * 1e-9,
            w.write_ns as f64 * 1e-9,
            w.queue_high_water
        );
    } else if let Some(Err(e)) = &report.recording {
        println!("Recording failed: {e}");
    }
    if let Some(path) = &options.csv {
        write_csv(path, &frames)?;
        println!("Frames CSV:       {}", path.display());
    }
    Ok(())
}

/// The render thread's timing (the loop kept the demo's late latch).
fn print_timing(frames: &[RenderedFrame], options: &RenderLoopOptions) {
    let timings: Vec<_> = frames.iter().filter_map(|f| f.timing).collect();
    let ms = |f: fn(&codebrix_hmd_tracking::offline::FrameTiming) -> f64| timings.iter().map(|t| 1e3 * f(t)).collect::<Vec<f64>>();
    let start = ms(|t| t.start_late);
    let work = ms(|t| t.work);
    let latch = ms(|t| t.latch_late);
    let missed = timings.iter().filter(|t| t.missed).count();
    let late_ms = options.late_latch.map_or(0.0, |d| d.as_secs_f64() * 1e3);
    println!(
        "Render timing:    {} frames; late latch {:.1} ms before vblank, composite budget {:.1} ms; frames that would miss their vblank {} ({:.2} %)",
        timings.len(),
        late_ms,
        options.composite_budget.as_secs_f64() * 1e3,
        missed,
        100.0 * missed as f64 / timings.len().max(1) as f64
    );
    for (name, v) in [("frame start late", &start), ("fixed work", &work), ("late latch late", &latch)] {
        println!(
            "                  {name:<17} ms: p50 {:.3}, p99 {:.3}, p99.9 {:.3}, max {:.3}",
            percentile(v, 0.5),
            percentile(v, 0.99),
            percentile(v, 0.999),
            percentile(v, 1.0)
        );
    }
}

fn start<S: HeadsetSource + Send + 'static>(source: S, dropout: Option<(f64, f64)>, config: HeadTrackerConfig) -> HmdResult<HeadTracker> {
    match dropout {
        Some((a, b)) => {
            println!("Forced camera dropout: frames exposed {a:.1} s to {b:.1} s after the first motion sample are left out");
            HeadTracker::start(move || Ok(DropFrames::new(source, a, b)), config)
        }
        None => HeadTracker::start(move || Ok(source), config),
    }
}

fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p).round() as usize]
}

/// Rotation about +Y of a world-frame rotation.
fn twist_y(q: DQuat) -> DQuat {
    let t = DQuat::from_xyzw(0.0, q.y, 0.0, q.w);
    if t.length() < 1e-9 { DQuat::IDENTITY } else { t.normalize() }
}

fn print_report(frames: &[RenderedFrame], truth: Option<&dyn Fn(u64) -> (DQuat, DVec3)>) {
    let followed = |f: &RenderedFrame| matches!(f.mode, PositionMode::Tracking | PositionMode::Degraded);
    let duration = frames.last().map_or(0.0, |f| f.t);
    println!("Rendered:         {} frames over {:.1} s ({:.1} per second)", frames.len(), duration, frames.len() as f64 / duration.max(1e-9));
    // Timeline of the fusion's modes.
    let mut line = String::new();
    let mut start = 0usize;
    for i in 1..=frames.len() {
        if i == frames.len() || frames[i].mode != frames[start].mode {
            let _ = write!(line, "{} {:.1}-{:.1} s; ", frames[start].mode.name(), frames[start].t, frames[i - 1].t);
            start = i;
        }
    }
    println!("Shown position:   {}", line.trim_end_matches("; "));
    let mut tracker_line = String::new();
    let mut last: Option<Option<TrackingStatus>> = None;
    for f in frames {
        if last != Some(f.status) {
            last = Some(f.status);
            let _ = write!(tracker_line, "{} from {:.1} s; ", f.status.map_or("-", |s| s.name()), f.t);
        }
    }
    println!("Tracker states:   {}", tracker_line.trim_end_matches("; "));
    // Smoothness: per-frame changes (recentre frames excluded).
    let mut steps = Vec::new();
    let mut angles = Vec::new();
    for w in frames.windows(2) {
        if w[1].recentred {
            continue;
        }
        steps.push(f64::from((w[1].position - w[0].position).length()));
        if let (Some(a), Some(b)) = (w[0].orientation, w[1].orientation) {
            angles.push(f64::from(a.angle_between(b)).to_degrees());
        }
    }
    println!(
        "Per-frame change: position p50 {:.3} mm, p99 {:.3} mm, max {:.3} mm; orientation p50 {:.3} deg, p99 {:.3} deg, max {:.3} deg",
        1e3 * percentile(&steps, 0.5),
        1e3 * percentile(&steps, 0.99),
        1e3 * percentile(&steps, 1.0),
        percentile(&angles, 0.5),
        percentile(&angles, 0.99),
        percentile(&angles, 1.0)
    );
    let shown: Vec<&RenderedFrame> = frames.iter().filter(|f| followed(f)).collect();
    if let Some(f) = frames.last() {
        let far = shown.iter().map(|f| f.position.length()).fold(0.0f32, f32::max);
        println!(
            "Position:         at the end ({:+.4}, {:+.4}, {:+.4}) m ({:.4} m from the origin), farthest while followed {:.4} m",
            f.position.x,
            f.position.y,
            f.position.z,
            f.position.length(),
            far
        );
    }
    let Some(truth) = truth else { return };
    // Truth. Orientation: the render world's heading is fixed at the
    // recentre (the rendered heading against the true one there). Position:
    // compared as displacement since each anchoring (the shown position
    // continues from wherever it was when the tracker's position
    // (re)appeared), in two ways: in that fixed frame, and as seen from the
    // head (the true displacement turned by the heading difference between
    // the rendered and the true orientation at each frame): the second is
    // how far the place where the head was at the anchoring appears from
    // where it really is, so it leaves out the fast path's own heading
    // drift, which turns the whole rendered world (as without position
    // tracking).
    let Some(recentre) = frames.iter().position(|f| f.recentred) else {
        println!("Truth:            no recentre happened; no comparison");
        return;
    };
    let at = |f: &RenderedFrame| f.photon_device_ns.map(truth);
    let Some((q_true_r, _)) = at(&frames[recentre]) else { return };
    let Some(q_render_r) = frames[recentre].orientation else { return };
    let align = twist_y(q_render_r.as_dquat() * q_true_r.inverse());
    let mut orientation_errors = Vec::new();
    let mut fixed_errors = Vec::new();
    let mut seen_errors = Vec::new();
    let mut error_steps = Vec::new();
    let mut segments = 0;
    let mut anchor: Option<(DVec3, DVec3)> = None;
    let mut last_error: Option<DVec3> = None;
    let mut lost_motion: f64 = 0.0;
    let mut lost_start: Option<DVec3> = None;
    let mut tracker_errors = Vec::new();
    let mut tracker_anchor: Option<DVec3> = None;
    for f in &frames[recentre..] {
        let Some((q_t, p_t)) = at(f) else { continue };
        let Some(q) = f.orientation else { continue };
        let e = (q.as_dquat() * (align * q_t).inverse()).normalize();
        orientation_errors.push(2.0 * e.xyz().length().atan2(e.w.abs()).to_degrees());
        let here = twist_y(q.as_dquat() * q_t.inverse());
        if followed(f) {
            if let Some(start) = lost_start.take() {
                lost_motion = lost_motion.max((p_t - start).length());
            }
            let (shown0, true0) = *anchor.get_or_insert_with(|| {
                segments += 1;
                (f.position.as_dvec3(), p_t)
            });
            let shown = f.position.as_dvec3() - shown0;
            fixed_errors.push((shown - align * (p_t - true0)).length());
            let error = shown - here * (p_t - true0);
            seen_errors.push(error.length());
            // The tracker's own output (brought to the photon time with its
            // velocity), compared the same way.
            if let (Some(p_v), Some(q_v)) = (f.tracker_position, f.tracker_orientation) {
                let p_v0 = *tracker_anchor.get_or_insert(p_v);
                let to_true = twist_y(q_t * q_v.inverse());
                tracker_errors.push((to_true * (p_v - p_v0) - (p_t - true0)).length());
            }
            if let Some(le) = last_error {
                error_steps.push((error - le).length());
            }
            last_error = Some(error);
        } else {
            if anchor.is_some() {
                lost_start = Some(p_t);
            }
            anchor = None;
            tracker_anchor = None;
            last_error = None;
        }
    }
    let rms = |v: &[f64]| (v.iter().map(|x| x * x).sum::<f64>() / v.len().max(1) as f64).sqrt();
    println!(
        "Truth position:   {} followed segment(s); error of the displacement since anchoring, as seen from the head: RMS {:.1} mm, p99 {:.1} mm, max {:.1} mm (in the frame fixed at the recentre: RMS {:.1} mm, max {:.1} mm); per-frame change of the error p99 {:.3} mm, max {:.3} mm",
        segments,
        1e3 * rms(&seen_errors),
        1e3 * percentile(&seen_errors, 0.99),
        1e3 * percentile(&seen_errors, 1.0),
        1e3 * rms(&fixed_errors),
        1e3 * percentile(&fixed_errors, 1.0),
        1e3 * percentile(&error_steps, 0.99),
        1e3 * percentile(&error_steps, 1.0)
    );
    println!(
        "Truth, tracker:   its own output compared the same way (same anchoring moments): RMS {:.1} mm, max {:.1} mm (the fusion adds the difference)",
        1e3 * rms(&tracker_errors),
        1e3 * percentile(&tracker_errors, 1.0)
    );
    if lost_motion > 0.0 {
        println!("Truth while lost: the head moved up to {:.3} m while the shown position was frozen", lost_motion);
    }
    println!(
        "Truth rotation:   rendered orientation (fast path, unchanged) vs truth, heading aligned at the recentre: RMS {:.2} deg, max {:.2} deg (the fast path's own error, e.g. yaw drift from an unlearned gyroscope bias)",
        rms(&orientation_errors),
        percentile(&orientation_errors, 1.0)
    );
}

fn write_csv(path: &std::path::Path, frames: &[RenderedFrame]) -> HmdResult<()> {
    let mut text = String::from("t_s,photon_device_ns,mode,status,px,py,pz,qw,qx,qy,qz,correction_mm,recentred\n");
    for f in frames {
        let q = f.orientation.unwrap_or(Quat::IDENTITY);
        let _ = writeln!(
            text,
            "{:.4},{},{},{},{:.5},{:.5},{:.5},{:.6},{:.6},{:.6},{:.6},{:.4},{}",
            f.t,
            f.photon_device_ns.map_or(String::new(), |n| n.to_string()),
            f.mode.name(),
            f.status.map_or("-", |s| s.name()),
            f.position.x,
            f.position.y,
            f.position.z,
            q.w,
            q.x,
            q.y,
            q.z,
            1e3 * f.correction_step,
            u8::from(f.recentred)
        );
    }
    std::fs::write(path, text).map_err(|e| HmdError::InvalidState(format!("cannot write {}: {e}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed() {
        let o = TrackOptions::parse(&["captures/still-1", "--dropout", "5:7", "--speed", "2"]).unwrap();
        assert_eq!(o.input, Input::Recording(PathBuf::from("captures/still-1")));
        assert_eq!(o.dropout, Some((5.0, 7.0)));
        assert_eq!(o.speed, 2.0);
        let s = TrackOptions::parse(&["--synthetic", "slide"]).unwrap();
        assert_eq!(s.input, Input::Synthetic(MotionKind::Slide(1.0)));
        assert_eq!(s.seconds, 10.0);
        assert!(TrackOptions::parse(&["--dropout", "7:5", "x"]).is_err());
        assert!(TrackOptions::parse(&[]).is_err());
    }
}
