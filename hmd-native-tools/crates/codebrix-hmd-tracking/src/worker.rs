//! The visual-inertial tracker on a thread of its own.
//!
//! The thread takes the sensor events the pipeline passes on (every motion
//! sensor report, the camera frames it is not too busy for), runs them
//! through [`Vio`] in arrival order, and after every motion sensor report
//! publishes the newest [`VioOutput`] (the tracker gives one output per
//! motion sample; the last of each report, about 250 a second, is published: the
//! Samsung HMD Odyssey reports 250 times a second with four samples each, see
//! `codebrix_hmd_wmr`) together with per-frame statistics. It gets room-tracking frame
//! sets only (see [`crate::source`]). Each newest output also goes to controller
//! position tracking, which needs the head's pose to place the controllers in the
//! world. Nothing else waits
//! for it: the fast orientation path only hands events over, the render
//! thread only reads the newest output.
//!
//! While the tracker tracks well, it also hands its gyroscope bias
//! estimate to the fast orientation path ([`BiasHandover`]): vision lets it
//! see the bias about the vertical axis, which the fast path's filter can
//! only learn while the headset rests, so the rendered heading stops
//! drifting by it.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::Vec3;
use codebrix_hmd_core::{CameraFrameKind, HmdError, HmdResult, TrackingHandle};
use codebrix_hmd_record::SensorEvent;
use codebrix_hmd_vio::{TrackingStatus, Vio, VioOutput};

use crate::controller_position::{ControllerInput, head_sample_of};
use crate::source::PipelineShared;

/// Statistics of the frames the tracker processed over a stretch of time
/// (see [`crate::HeadTracker::take_tracker_window`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TrackerWindow {
    /// Frame sets processed.
    pub frames: u64,
    /// Points tracked, all cameras, summed over the frames.
    pub points: u64,
    /// Points seen by both cameras (cross-camera matches), summed.
    pub stereo_points: u64,
    /// New cross-camera matches found, summed.
    pub new_stereo_matches: u64,
    /// Features used in updates, summed.
    pub features_used: u64,
    /// Landmark observations used, summed.
    pub landmark_observations: u64,
    /// Frames judged still.
    pub still_frames: u64,
    /// Processing time (front end and filter), summed, seconds.
    pub seconds: f64,
    /// The longest processing time of one frame set, seconds.
    pub max_seconds: f64,
    /// Exposure of the newest frames, microseconds.
    pub exposure_us: Option<f32>,
    /// Gain of the newest frames.
    pub gain: Option<u32>,
    /// Mean grey level of the newest frames (0..255).
    pub brightness: Option<f64>,
}

impl TrackerWindow {
    fn mean(&self, sum: u64) -> f64 {
        sum as f64 / self.frames.max(1) as f64
    }

    /// Mean points per frame set.
    pub fn mean_points(&self) -> f64 {
        self.mean(self.points)
    }

    /// Mean cross-camera matches (points seen by both cameras) per frame set.
    pub fn mean_stereo_points(&self) -> f64 {
        self.mean(self.stereo_points)
    }

    /// Mean features used per frame set.
    pub fn mean_features_used(&self) -> f64 {
        self.mean(self.features_used)
    }

    /// Mean processing time per frame set, milliseconds.
    pub fn mean_ms(&self) -> f64 {
        1e3 * self.seconds / self.frames.max(1) as f64
    }

    fn add(&mut self, other: &TrackerWindow) {
        self.frames += other.frames;
        self.points += other.points;
        self.stereo_points += other.stereo_points;
        self.new_stereo_matches += other.new_stereo_matches;
        self.features_used += other.features_used;
        self.landmark_observations += other.landmark_observations;
        self.still_frames += other.still_frames;
        self.seconds += other.seconds;
        self.max_seconds = self.max_seconds.max(other.max_seconds);
        self.exposure_us = other.exposure_us.or(self.exposure_us);
        self.gain = other.gain.or(self.gain);
        self.brightness = other.brightness.or(self.brightness);
    }
}

/// When the tracker's gyroscope bias estimate is handed to the fast
/// orientation path: only after the tracker has tracked without a break for
/// [`BiasHandover::SETTLE_SECONDS`] and its own uncertainty about the bias
/// is below [`BiasHandover::MAX_SIGMA`], at most once per
/// [`BiasHandover::INTERVAL_SECONDS`]. A re-initialised tracker starts over
/// (its bias may be off for a while after a start in motion). The three
/// limits were chosen; none was derived from a measurement.
#[derive(Debug, Clone, Default)]
pub struct BiasHandover {
    tracking_since_ns: Option<u64>,
    last_handover_ns: Option<u64>,
    resets: u32,
}

impl BiasHandover {
    /// Unbroken tracking needed before the first hand-over, seconds.
    pub const SETTLE_SECONDS: f64 = 5.0;
    /// Largest standard deviation (any axis) of the bias handed over, rad/s.
    pub const MAX_SIGMA: f64 = 0.002;
    /// Least time between hand-overs, seconds.
    pub const INTERVAL_SECONDS: f64 = 1.0;

    /// Looks at one output of the tracker; returns the bias to hand over now,
    /// if any.
    pub fn offer(&mut self, out: &VioOutput) -> Option<Vec3> {
        let t = out.timestamp_ns;
        if out.status != TrackingStatus::Tracking || out.resets != self.resets {
            self.resets = out.resets;
            self.tracking_since_ns = None;
            return None;
        }
        let since = *self.tracking_since_ns.get_or_insert(t);
        let seconds = |a: u64, b: u64| b.saturating_sub(a) as f64 * 1e-9;
        let settled = seconds(since, t) >= Self::SETTLE_SECONDS;
        let due = self.last_handover_ns.is_none_or(|last| seconds(last, t) >= Self::INTERVAL_SECONDS);
        let certain = out.gyro_bias_sigma.max_element() <= Self::MAX_SIGMA && out.gyro_bias.is_finite();
        (settled && due && certain).then(|| {
            self.last_handover_ns = Some(t);
            out.gyro_bias.as_vec3()
        })
    }
}

/// What the tracker's thread publishes.
#[derive(Debug, Default)]
pub(crate) struct WorkerShared {
    pub latest: Option<VioOutput>,
    pub window: TrackerWindow,
    pub total: TrackerWindow,
    /// (tracker time of the change, new status).
    pub changes: Vec<(u64, TrackingStatus)>,
    /// Wall time spent inside the tracker, seconds (motion samples and
    /// frames).
    pub busy_seconds: f64,
}

pub(crate) fn lock(shared: &Mutex<WorkerShared>) -> MutexGuard<'_, WorkerShared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts the tracker's thread. With `fast_path`, the tracker's gyroscope
/// bias is handed to the fast orientation path (see [`BiasHandover`]); with
/// `controllers`, each newest output also goes to controller position
/// tracking; while a recording is written
/// (`PipelineShared::record_head_samples`), each newest output also goes
/// into it as a note (`crate::controller_position::head_note`).
pub(crate) fn spawn(
    mut vio: Vio,
    events: Receiver<SensorEvent>,
    shared: Arc<Mutex<WorkerShared>>,
    pipeline: Arc<PipelineShared>,
    fast_path: Option<TrackingHandle>,
    mut controllers: Option<Sender<ControllerInput>>,
) -> HmdResult<JoinHandle<()>> {
    // Thread names stay within Linux's 15 bytes (the kernel keeps no more; tools find
    // threads by name in /proc/self/task/*/comm, see `crate::cpu`).
    std::thread::Builder::new()
        .name("hmd-vio".into())
        .spawn(move || {
            let mut status: Option<TrackingStatus> = None;
            let mut handover = BiasHandover::default();
            loop {
                let event = match events.recv_timeout(Duration::from_millis(200)) {
                    Ok(e) => e,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                let started = Instant::now();
                let mut window = TrackerWindow::default();
                let mut newest = None;
                match &event {
                    SensorEvent::Imu(_) => {
                        newest = vio.handle_event(&event).last().copied();
                    }
                    SensorEvent::Frames(set) => {
                        pipeline.frames_in_flight.fetch_sub(1, Ordering::Relaxed);
                        if set.kind() == Some(CameraFrameKind::RoomTracking) {
                            if let Some(f) = set.frames.first() {
                                window.exposure_us = Some(f.exposure_us);
                                window.gain = Some(f.gain);
                            }
                            let n = set.frames.len().max(1) as f64;
                            window.brightness = Some(set.frames.iter().map(|f| f.statistics(8).mean()).sum::<f64>() / n);
                        }
                        vio.handle_event(&event);
                    }
                    _ => {}
                }
                for r in vio.take_reports() {
                    let s = r.frontend_seconds + r.filter_seconds;
                    window.frames += 1;
                    window.points += r.points as u64;
                    window.stereo_points += r.stereo_points as u64;
                    window.new_stereo_matches += r.cameras.iter().map(|c| c.stereo_matched as u64).sum::<u64>();
                    window.features_used += r.features_used as u64;
                    window.landmark_observations += r.landmark_observations as u64;
                    window.still_frames += u64::from(r.still);
                    window.seconds += s;
                    window.max_seconds = window.max_seconds.max(s);
                }
                if let (Some(out), Some(fast)) = (newest.as_ref(), fast_path.as_ref())
                    && let Some(bias) = handover.offer(out)
                {
                    fast.suggest_gyro_bias(bias);
                }
                if let Some(out) = newest.as_ref()
                    && pipeline.record_head_samples.load(Ordering::Relaxed)
                {
                    pipeline.notes.lock().unwrap_or_else(|e| e.into_inner()).push(crate::controller_position::head_note(&head_sample_of(out)));
                }
                if let (Some(out), Some(sender)) = (newest.as_ref(), controllers.as_ref())
                    && sender.send(ControllerInput::Head(head_sample_of(out))).is_err()
                {
                    controllers = None;
                }
                let busy = started.elapsed().as_secs_f64();
                let mut shared = lock(&shared);
                shared.busy_seconds += busy;
                shared.window.add(&window);
                shared.total.add(&window);
                if let Some(out) = newest {
                    if status != Some(out.status) {
                        status = Some(out.status);
                        shared.changes.push((out.timestamp_ns, out.status));
                    }
                    shared.latest = Some(out);
                }
            }
        })
        .map_err(HmdError::Io)
}
