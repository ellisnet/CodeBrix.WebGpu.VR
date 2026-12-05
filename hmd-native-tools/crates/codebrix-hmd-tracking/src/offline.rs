//! Running the live pipeline without a display: a render loop that asks a
//! [`HeadTracker`] for a pose at the display's rate, exactly as the demo
//! does (same recentre after the start), and records what it got, for
//! checking the whole path on recordings and synthetic data.
//!
//! With [`RenderLoopOptions::late_latch`] the loop also keeps the demo's
//! frame timing: each frame starts at a (simulated) vblank, does a fixed
//! amount of CPU work standing in for the scene's command encoding, sleeps
//! until the late-latch moment before the next vblank and checks whether
//! the lens-correction pass could still make that vblank. What it measures
//! ([`FrameTiming`]) is the scheduling the render thread gets from the
//! system while the pipeline runs: how late it wakes, how long fixed work
//! takes, and the frames a display would have shown a refresh late.
//!
//! Used by `hmd-tool` (its head-tracking and controller-tracking runs over live sources
//! and recordings) and by this crate's pipeline tests; nothing here opens a display.

use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::{DQuat, DVec3, Quat, Vec3};
use codebrix_hmd_vio::TrackingStatus;

use crate::fusion::PositionMode;
use crate::tracker::{HeadTracker, RenderPose};

/// Settings of [`run_render_loop`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderLoopOptions {
    /// Frames per second.
    pub rate_hz: f64,
    /// From a frame's start to its photon time (default 25 ms: chosen; not
    /// derived from a measurement).
    pub horizon: Duration,
    /// Recentre (heading and position) this long after the start, once an
    /// orientation exists (hmd-demo and `codebrix-hmd-runtime` do this after
    /// 0.8 s).
    pub recentre_after: Option<Duration>,
    /// Stop after this long (also stops when the source ends).
    pub limit: Duration,
    /// Keep the demo's frame timing: sleep until this long before each
    /// frame's vblank (the late latch) and check the composite still makes
    /// it (see [`FrameTiming`]). `None`: only pace the frames.
    pub late_latch: Option<Duration>,
    /// GPU time the lens-correction pass needs after the late latch, plus a
    /// safety margin (default 3.4 ms: about 2.4 ms for the pass, a figure
    /// from early development whose measurement is not recorded, plus 1 ms
    /// chosen as margin). Measured since, by GPU timestamps on the
    /// development laptop's Intel UHD 770 in six game sessions on the headset:
    /// the per-pixel pass with reprojection took 2.54 to 2.55 ms in the mean
    /// and 2.61 to 2.65 ms at the 99th percentile, so 3.4 ms still covers it
    /// there (a slower GPU needs its own figure).
    pub composite_budget: Duration,
    /// Iterations of a fixed arithmetic loop run in every frame, standing in
    /// for the scene's command encoding (see [`work_iterations_for`]); 0:
    /// none.
    pub work_iterations: u64,
}

impl Default for RenderLoopOptions {
    fn default() -> Self {
        Self {
            rate_hz: 90.0,
            horizon: Duration::from_micros(25_000),
            recentre_after: Some(Duration::from_millis(800)),
            limit: Duration::from_secs(600),
            late_latch: None,
            composite_budget: Duration::from_micros(3400),
            work_iterations: 0,
        }
    }
}

/// The render thread's timing in one frame (only with
/// [`RenderLoopOptions::late_latch`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameTiming {
    /// How late the thread started the frame after its vblank, seconds.
    pub start_late: f64,
    /// Wall time of the frame's fixed CPU work, seconds (grows when the
    /// thread is preempted or runs on a slower core).
    pub work: f64,
    /// How late the thread reached the late-latch moment, seconds (0 when
    /// on time).
    pub latch_late: f64,
    /// The composite could no longer make the frame's vblank: a display
    /// would have shown the frame a refresh late (a missed refresh).
    pub missed: bool,
}

/// The fixed CPU work of one frame: `iterations` rounds of a small
/// arithmetic recurrence. Returns its result so the work is not optimised
/// away.
pub fn frame_work(iterations: u64) -> u64 {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    for i in 0..iterations {
        x = std::hint::black_box(x.rotate_left(7) ^ i).wrapping_mul(0x2545_f491_4f6c_dd1d);
    }
    x
}

/// Iterations of [`frame_work`] that take about `target` on this thread at
/// its best: the fastest of several trials, so a busy system does not
/// shrink the work.
pub fn work_iterations_for(target: Duration) -> u64 {
    const TRIAL: u64 = 20_000;
    let mut best = f64::INFINITY;
    for _ in 0..30 {
        let t = Instant::now();
        std::hint::black_box(frame_work(TRIAL));
        best = best.min(t.elapsed().as_secs_f64());
    }
    ((target.as_secs_f64() / best.max(1e-9)) * TRIAL as f64).round() as u64
}

/// One "rendered" frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderedFrame {
    /// Seconds since the loop started.
    pub t: f64,
    /// The photon time on the device clock, nanoseconds (from the fast
    /// path's clock mapping).
    pub photon_device_ns: Option<u64>,
    /// Head orientation used for rendering.
    pub orientation: Option<Quat>,
    /// Head position used for rendering (relative to the origin).
    pub position: Vec3,
    /// The fusion's mode.
    pub mode: PositionMode,
    /// The tracker's status.
    pub status: Option<TrackingStatus>,
    /// Correction applied in this frame, metres.
    pub correction_step: f64,
    /// Whether this frame came right after a recentre.
    pub recentred: bool,
    /// The tracker's own head position (its world), brought to the photon
    /// time with its velocity, when it gives one.
    pub tracker_position: Option<DVec3>,
    /// The tracker's head orientation (its world).
    pub tracker_orientation: Option<DQuat>,
    /// The render thread's timing (with a late latch).
    pub timing: Option<FrameTiming>,
}

/// What a frame hook of [`run_render_loop_with`] is given: the frame's moments and the
/// head pose it is rendered with.
#[derive(Debug, Clone, Copy)]
pub struct FrameContext<'a> {
    /// When the frame was started (the pose sampled).
    pub now: Instant,
    /// The photon time it was predicted for.
    pub at: Instant,
    /// Seconds since the loop started.
    pub t: f64,
    /// The pose from [`HeadTracker::render_pose`].
    pub pose: &'a RenderPose,
}

/// Renders (without a display) until the source ends or the limit passes.
pub fn run_render_loop(tracker: &HeadTracker, options: &RenderLoopOptions) -> Vec<RenderedFrame> {
    run_render_loop_with(tracker, options, &mut |_| {})
}

/// As [`run_render_loop`], calling `hook` in every frame right after the head pose was
/// taken (where the demo updates its controllers), before the frame's fixed work.
pub fn run_render_loop_with(tracker: &HeadTracker, options: &RenderLoopOptions, hook: &mut dyn FnMut(&FrameContext<'_>)) -> Vec<RenderedFrame> {
    let period = Duration::from_secs_f64(1.0 / options.rate_hz);
    let start = Instant::now();
    let mut next = start;
    let mut frames = Vec::new();
    let mut recentred = options.recentre_after.is_none();
    let handle = tracker.handle();
    loop {
        let now = Instant::now();
        if now < next {
            std::thread::sleep(next - now);
        }
        // `next` is this frame's start (a vblank); it is shown at the one
        // after.
        let frame_start = next;
        let vblank = frame_start + period;
        next += period;
        let now = Instant::now();
        let start_late = now.saturating_duration_since(frame_start).as_secs_f64();
        let elapsed = now - start;
        if elapsed > options.limit || tracker.pipeline_stats().is_some_and(|p| p.ended) {
            break;
        }
        let mut just_recentred = false;
        if !recentred && options.recentre_after.is_some_and(|d| elapsed >= d) && handle.latest().is_some() {
            tracker.recenter();
            recentred = true;
            just_recentred = true;
        }
        let at = now + options.horizon;
        let pose = tracker.render_pose(now, at);
        hook(&FrameContext { now, at, t: elapsed.as_secs_f64(), pose: &pose });
        let photon_device_ns = handle.latest().map(|s| HeadTracker::device_time_of(&s, at));
        let tracker_position = match (pose.tracker, photon_device_ns) {
            (Some(out), Some(ns)) => {
                let dt = (ns as f64 - out.timestamp_ns as f64) * 1e-9;
                out.position.map(|p| p + out.velocity * dt)
            }
            _ => None,
        };
        let timing = options.late_latch.map(|margin| {
            let work_started = Instant::now();
            std::hint::black_box(frame_work(options.work_iterations));
            let work = work_started.elapsed().as_secs_f64();
            let latch = vblank.checked_sub(margin).unwrap_or(vblank);
            let now = Instant::now();
            if now < latch {
                std::thread::sleep(latch - now);
            }
            let woke = Instant::now();
            let timing = FrameTiming {
                start_late,
                work,
                latch_late: woke.saturating_duration_since(latch).as_secs_f64(),
                missed: woke + options.composite_budget > vblank,
            };
            // A frame that overran its vblank: the next one starts at the
            // first vblank still ahead (as the display's acquire would).
            while next + period / 2 < Instant::now() {
                next += period;
            }
            timing
        });
        frames.push(RenderedFrame {
            t: elapsed.as_secs_f64(),
            photon_device_ns,
            orientation: pose.orientation,
            position: pose.position,
            mode: pose.fused.mode,
            status: pose.tracker.map(|o| o.status),
            correction_step: pose.fused.correction_step,
            recentred: just_recentred,
            tracker_position,
            tracker_orientation: pose.tracker.and_then(|o| o.orientation),
            timing,
        });
    }
    frames
}
