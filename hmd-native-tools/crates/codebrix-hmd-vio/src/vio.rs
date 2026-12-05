//! The tracker: initialisation, the per-frame filter cycle, feature
//! bookkeeping, health, and the output at the motion sensor's rate.
//!
//! [`Vio`] is single-threaded and driven by its caller: every motion
//! sample ([`Vio::add_imu`], in time order) and every room-tracking frame
//! set ([`Vio::add_frames`]) goes in, in arrival order (in live use on the
//! tracker thread of `codebrix-hmd-tracking`'s `worker.rs`). A frame set
//! waits in a queue until motion samples cover its exposure; then
//! `process_frame` runs the front end and `filter_cycle` one filter cycle
//! (the order is listed in the crate documentation). Two
//! copies of the body state exist: the filter's, which stops at the last
//! processed exposure, and the output state, which the motion samples after
//! it step forward so that every sample gets an output without waiting for
//! the camera path.
//!
//! The crate documentation describes the frames, the time base, the
//! initialisation and the health states; the comments below give the
//! reasons for the individual limits. Every number in this file not taken
//! from [`VioConfig`] is a CHOSEN value of this code unless said otherwise.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use glam::{DMat3, DQuat, DVec3};
use codebrix_hmd_core::{CameraFrameKind, HeadsetCalibration, HmdError, HmdResult, ImuSample, Pose};
use codebrix_hmd_record::{FrameSet, SensorEvent};

use crate::filter::{Filter, TD};
use crate::frontend::{CameraReport, FrontEnd, FrontEndConfig, TrackedPoint};
use crate::geometry::{exp_so3, level_from_up, yaw_of};
use crate::imu::{GRAVITY, ImuMeasurement, NavState};
use crate::linalg::{Mat, chi_square_quantile, nullspace_project, qr_compress};
use crate::msckf::{Observation, TriangulationConfig, TriangulationFailure, camera_pose, linearise, triangulate};
use crate::rig::{ImuNoise, Rig};

/// Settings of the tracker.
///
/// The defaults are what the live head tracker (`codebrix_hmd_tracking`,
/// and through it `codebrix_hmd_runtime` and the tools) runs with.
///
/// Provenance: apart from [`noise`](Self::noise) (the motion sensor noise, a fact
/// of the headset model from its profile, see [`ImuNoise`]) every default here, in [`FrontEndConfig`]
/// and in [`TriangulationConfig`] is CHOSEN: set by hand while the tracker
/// was developed, checked against the simulation tests (`tests/simulation.rs`,
/// `tests/end_to_end.rs`) and by running the tracker on recordings of the
/// development headset lying still and turning in place; none is derived
/// from a measurement, and no record of how each individual value was
/// arrived at exists. For comparison when judging the stillness limits:
/// the motion sensor's own noise lying still (MEASURED on the development
/// headset, see [`ImuNoise::from_figures`]) is 0.002 to 0.003 rad/s and
/// 0.014 to 0.016 m/s^2 per sample and axis at 1000 samples per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VioConfig {
    /// The visual front end.
    pub frontend: FrontEndConfig,
    /// Motion sensor noise; `None`, the default: the headset's, from its profile
    /// ([`VioConfig::for_headset`] fills it in; [`Vio::new`] refuses a configuration
    /// without one).
    pub noise: Option<ImuNoise>,
    /// Most clones (past exposures) kept in the state.
    pub max_clones: usize,
    /// Fewest observations for a feature to be used.
    pub min_track_views: usize,
    /// Triangulation limits.
    pub triangulation: TriangulationConfig,
    /// Probability of the chi-square gates (0.95 or 0.99).
    pub chi_square_probability: f64,
    /// Most features per update.
    pub max_features_per_update: usize,
    /// Most landmarks kept in the state (0: none).
    pub max_landmarks: usize,
    /// Use first-estimates Jacobians.
    pub first_estimates: bool,
    /// Estimate the camera time offset.
    pub estimate_time_offset: bool,
    /// Start value of the camera time offset (added to the frames'
    /// recorded times), seconds.
    pub initial_time_offset: f64,
    /// Its standard deviation, seconds.
    pub time_offset_sigma: f64,
    /// Length of the still period needed for the static initialisation,
    /// seconds.
    pub static_init_seconds: f64,
    /// Without a still period, initialise dynamically after this long,
    /// seconds.
    pub dynamic_init_after: f64,
    /// Window of the dynamic initialisation, seconds.
    pub dynamic_init_window: f64,
    /// Largest deviation of a gyroscope sample from the window's mean for
    /// the headset to count as still, rad/s.
    pub still_gyro_deviation: f64,
    /// Largest mean rotation rate (bias removed) for stillness, rad/s.
    pub still_gyro_rate: f64,
    /// Largest standard deviation of the accelerometer per axis for
    /// stillness, m/s^2.
    pub still_accel_std: f64,
    /// Largest median image motion beyond rotation for stillness, pixels
    /// (the larger of the cameras' medians, see
    /// [`CameraReport::residual_flow`]).
    pub still_flow_pixels: f64,
    /// Without an image motion to judge (no images, or fewer than 8 points
    /// followed), the motion sensor alone must show stillness this long,
    /// seconds.
    pub imu_only_still_seconds: f64,
    /// Standard deviation of the zero-velocity measurement, m/s.
    pub zupt_velocity_sigma: f64,
    /// After this many frames in a row in which the motion sensor and the
    /// images both show a headset at rest but the zero-velocity update is
    /// rejected (the state's velocity contradicts the stillness beyond its
    /// own uncertainty), the state is given up at once and re-initialised
    /// from the rest; 0: never (coast until vision returns or
    /// [`max_coast`](Self::max_coast) passes).
    pub still_contradiction_frames: u32,
    /// Without a visual (or zero-velocity) update for this long the state
    /// is "degraded", seconds.
    pub degraded_after: f64,
    /// Longest coasting on the motion sensor alone before the position is
    /// given up ("lost"), seconds.
    pub max_coast: f64,
    /// Position standard deviation above which the position is given up,
    /// metres.
    pub max_position_sigma: f64,
    /// Velocity standard deviation above which the state is only
    /// "degraded" (twice it: "lost"), m/s.
    pub max_velocity_sigma: f64,
    /// Speed above which the state is implausible for a head ("lost"),
    /// m/s.
    pub max_speed: f64,
    /// Fewest features in an update for it to count as tracking.
    pub min_update_features: usize,
}

impl VioConfig {
    /// This configuration with the headset's motion sensor noise
    /// ([`ImuNoise::for_headset`]) when none is set.
    pub fn for_headset(self, profile: &codebrix_hmd_profile::HeadsetProfile, calibration: &HeadsetCalibration) -> HmdResult<Self> {
        match self.noise {
            Some(_) => Ok(self),
            None => Ok(Self { noise: Some(ImuNoise::for_headset(profile, calibration)?), ..self }),
        }
    }
}

impl Default for VioConfig {
    fn default() -> Self {
        Self {
            frontend: FrontEndConfig::default(),
            noise: None,
            max_clones: 11,
            min_track_views: 3,
            triangulation: TriangulationConfig::default(),
            chi_square_probability: 0.95,
            max_features_per_update: 50,
            max_landmarks: 12,
            first_estimates: true,
            estimate_time_offset: true,
            initial_time_offset: 0.0,
            time_offset_sigma: 0.003,
            static_init_seconds: 0.5,
            dynamic_init_after: 1.5,
            dynamic_init_window: 1.0,
            still_gyro_deviation: 0.025,
            still_gyro_rate: 0.012,
            still_accel_std: 0.045,
            still_flow_pixels: 0.3,
            imu_only_still_seconds: 1.0,
            zupt_velocity_sigma: 0.003,
            still_contradiction_frames: 6,
            degraded_after: 0.5,
            max_coast: 1.0,
            max_position_sigma: 0.3,
            max_velocity_sigma: 0.15,
            max_speed: 4.0,
            min_update_features: 3,
        }
    }
}

/// Health of the position estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TrackingStatus {
    /// Gravity and biases are being found, or vision has not yet confirmed
    /// the state: no position.
    Initialising,
    /// Vision (or stillness) constrains the state.
    Tracking,
    /// No visual update for a while: coasting on the motion sensor, the
    /// position still given but growing uncertain.
    Degraded,
    /// The position has been given up; the tracker re-initialises.
    Lost,
}

impl TrackingStatus {
    /// Short name.
    pub fn name(self) -> &'static str {
        match self {
            TrackingStatus::Initialising => "initialising",
            TrackingStatus::Tracking => "tracking",
            TrackingStatus::Degraded => "degraded",
            TrackingStatus::Lost => "lost",
        }
    }
}

/// The tracker's output for one motion sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VioOutput {
    /// Motion sensor time of the sample, nanoseconds.
    pub timestamp_ns: u64,
    /// Health.
    pub status: TrackingStatus,
    /// Head orientation (head to world; world +Y up, -Z forward at the
    /// start); `None` before the first initialisation.
    pub orientation: Option<DQuat>,
    /// Head position in the world, metres; `None` unless tracking or
    /// degraded.
    pub position: Option<DVec3>,
    /// Head velocity in the world, m/s.
    pub velocity: DVec3,
    /// Angular velocity in the head frame, rad/s (bias removed).
    pub angular_velocity: DVec3,
    /// Gyroscope bias estimate, rad/s.
    pub gyro_bias: DVec3,
    /// Accelerometer bias estimate, m/s^2.
    pub accel_bias: DVec3,
    /// Standard deviation of the position per world axis, metres (at the
    /// last filter update).
    pub position_sigma: DVec3,
    /// Standard deviation of the velocity per world axis, m/s.
    pub velocity_sigma: DVec3,
    /// Standard deviation of the orientation per world axis, radians.
    pub orientation_sigma: DVec3,
    /// Standard deviation of the gyroscope bias estimate per axis, rad/s.
    pub gyro_bias_sigma: DVec3,
    /// Camera time offset estimate, seconds.
    pub time_offset: f64,
    /// How many times the position was given up and re-initialised.
    pub resets: u32,
}

impl VioOutput {
    /// The head pose (single precision), when a position is given.
    pub fn pose(&self) -> Option<Pose> {
        Some(Pose::new(self.orientation?.as_quat(), self.position?.as_vec3()))
    }
}

/// Statistics of one processed frame set.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrameReport {
    /// Recorded exposure time on the motion sensor's clock, nanoseconds.
    pub time_ns: u64,
    /// Status after the frame.
    pub status: Option<TrackingStatus>,
    /// Front-end statistics per rig camera (empty when features were
    /// given directly).
    pub cameras: Vec<CameraReport>,
    /// Points tracked after the frame, all cameras.
    pub points: usize,
    /// Features seen by both cameras in this frame.
    pub stereo_points: usize,
    /// The headset was judged still.
    pub still: bool,
    /// A zero-velocity update was applied.
    pub zupt: bool,
    /// Features whose track ended or whose oldest clone was marginalised
    /// (candidates for an update).
    pub candidates: usize,
    /// Features used in the update.
    pub features_used: usize,
    /// Landmark observations used.
    pub landmark_observations: usize,
    /// Landmarks in the state after the frame.
    pub landmarks: usize,
    /// Candidates rejected by the chi-square gate.
    pub rejected_gate: usize,
    /// Candidates whose triangulation failed: too few views or low
    /// parallax, bad depth, large residual.
    pub triangulation_failures: [usize; 3],
    /// Rows of the update (after compression).
    pub update_rows: usize,
    /// Normalised innovation squared of the update and its degrees of
    /// freedom.
    pub nis: Option<(f64, usize)>,
    /// Time spent in the front end, seconds.
    pub frontend_seconds: f64,
    /// Time spent in the filter, seconds.
    pub filter_seconds: f64,
    /// Position standard deviation (largest axis) after the frame,
    /// metres.
    pub position_sigma: f64,
    /// Time offset estimate after the frame, seconds.
    pub time_offset: f64,
}

/// Observations of one frame given directly (bypassing the image front
/// end), for simulation and tests.
#[derive(Debug, Clone, PartialEq)]
pub struct FeatureFrame {
    /// Recorded exposure time on the motion sensor's clock, nanoseconds.
    pub time_ns: u64,
    /// The points seen, all cameras.
    pub points: Vec<TrackedPoint>,
}

enum FrameInput {
    Images(FrameSet),
    Features(Vec<TrackedPoint>),
}

struct PendingFrame {
    t: f64,
    time_ns: u64,
    input: FrameInput,
}

#[derive(Debug, Clone, Default)]
struct FeatureTrack {
    observations: Vec<Observation>,
    last_seen: u64,
    landmark_failures: u32,
}

/// The visual-inertial tracker.
pub struct Vio {
    config: VioConfig,
    noise: ImuNoise,
    rig: Rig,
    frontend: FrontEnd,
    filter: Option<Filter>,
    origin_ns: Option<u64>,
    history: VecDeque<ImuMeasurement>,
    pending: VecDeque<ImuMeasurement>,
    queue: VecDeque<PendingFrame>,
    features: HashMap<u64, FeatureTrack>,
    next_clone: u64,
    frame_counter: u64,
    previous_frame_t: Option<f64>,
    last_visual_t: f64,
    last_flow: Option<f64>,
    confirmed: bool,
    status: TrackingStatus,
    reset_start_t: Option<f64>,
    continuity: Option<(DVec3, f64)>,
    last_good_head: Option<DVec3>,
    resets: u32,
    still_rejected: u32,
    out_nav: Option<NavState>,
    out_last: Option<ImuMeasurement>,
    output: VioOutput,
    reports: Vec<FrameReport>,
    time_offset_carry: f64,
    filter_started_t: f64,
    previous_points: HashMap<(u64, usize), DVec3>,
}

impl Vio {
    /// A tracker for the headset with `calibration`.
    pub fn new(calibration: &HeadsetCalibration, config: VioConfig) -> HmdResult<Self> {
        let rig = Rig::from_calibration(calibration)?;
        Self::with_rig(rig, config)
    }

    /// A tracker for a rig. Refuses a configuration without the motion sensor's noise
    /// ([`VioConfig::noise`]).
    pub fn with_rig(rig: Rig, config: VioConfig) -> HmdResult<Self> {
        let noise = config.noise.ok_or_else(|| {
            HmdError::InvalidState("the tracker needs the motion sensor's noise: take it from the headset profile (VioConfig::for_headset)".into())
        })?;
        let frontend = FrontEnd::new(config.frontend, rig.cameras.len());
        Ok(Self {
            config,
            noise,
            rig,
            frontend,
            filter: None,
            origin_ns: None,
            history: VecDeque::new(),
            pending: VecDeque::new(),
            queue: VecDeque::new(),
            features: HashMap::new(),
            next_clone: 0,
            frame_counter: 0,
            previous_frame_t: None,
            last_visual_t: 0.0,
            last_flow: None,
            confirmed: false,
            status: TrackingStatus::Initialising,
            reset_start_t: None,
            continuity: None,
            last_good_head: None,
            resets: 0,
            still_rejected: 0,
            out_nav: None,
            out_last: None,
            output: VioOutput {
                timestamp_ns: 0,
                status: TrackingStatus::Initialising,
                orientation: None,
                position: None,
                velocity: DVec3::ZERO,
                angular_velocity: DVec3::ZERO,
                gyro_bias: DVec3::ZERO,
                accel_bias: DVec3::ZERO,
                position_sigma: DVec3::ZERO,
                velocity_sigma: DVec3::ZERO,
                orientation_sigma: DVec3::ZERO,
                gyro_bias_sigma: DVec3::ZERO,
                time_offset: config.initial_time_offset,
                resets: 0,
            },
            reports: Vec::new(),
            time_offset_carry: config.initial_time_offset,
            filter_started_t: 0.0,
            previous_points: HashMap::new(),
        })
    }

    /// The rig.
    pub fn rig(&self) -> &Rig {
        &self.rig
    }

    /// The settings.
    pub fn config(&self) -> &VioConfig {
        &self.config
    }

    /// The filter, once initialised.
    pub fn filter(&self) -> Option<&Filter> {
        self.filter.as_ref()
    }

    /// The front end (its currently tracked points).
    pub fn frontend(&self) -> &FrontEnd {
        &self.frontend
    }

    /// The newest output.
    pub fn output(&self) -> &VioOutput {
        &self.output
    }

    /// Takes the reports of the frames processed since the last call.
    pub fn take_reports(&mut self) -> Vec<FrameReport> {
        std::mem::take(&mut self.reports)
    }

    /// Time (seconds since the first motion sample) at which the current
    /// filter was initialised; `None` before.
    pub fn initialised_at(&self) -> Option<f64> {
        self.filter.as_ref().map(|_| self.filter_started_t)
    }

    /// Number of frame reports waiting to be taken.
    pub fn reports_pending(&self) -> usize {
        self.reports.len()
    }

    /// Current status.
    pub fn status(&self) -> TrackingStatus {
        self.status
    }

    fn time_of(&self, ns: u64) -> f64 {
        let origin = self.origin_ns.unwrap_or(ns);
        (ns as i128 - origin as i128) as f64 * 1e-9
    }

    fn ns_of(&self, t: f64) -> u64 {
        let origin = self.origin_ns.unwrap_or(0) as f64;
        (origin + t * 1e9).round().max(0.0) as u64
    }

    fn time_offset(&self) -> f64 {
        self.filter.as_ref().map_or(self.time_offset_carry, |f| f.time_offset)
    }

    /// Feeds any event of a [`codebrix_hmd_record::SensorSource`]. Returns the
    /// outputs produced (one per motion sample).
    pub fn handle_event(&mut self, event: &SensorEvent) -> Vec<VioOutput> {
        match event {
            SensorEvent::Imu(packet) => packet.samples.iter().map(|s| self.add_imu(&s.sample)).collect(),
            SensorEvent::Frames(set) => {
                self.add_frames(set);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Feeds one motion sample; returns the output for its time.
    pub fn add_imu(&mut self, sample: &ImuSample) -> VioOutput {
        if self.origin_ns.is_none() {
            self.origin_ns = Some(sample.timestamp_ns);
        }
        let t = self.time_of(sample.timestamp_ns);
        if self.history.back().is_some_and(|m| m.t >= t) {
            return self.output;
        }
        let m = ImuMeasurement {
            t,
            gyro: sample.gyro.as_dvec3(),
            accel: sample.accel.as_dvec3(),
        };
        self.history.push_back(m);
        // The last 3 s of samples are kept (chosen): enough for the
        // stillness windows, the dynamic initialisation's window and the
        // gyroscope rotation between two exposures.
        while self.history.front().is_some_and(|h| h.t < t - 3.0) {
            self.history.pop_front();
        }
        if self.filter.is_some() {
            self.pending.push_back(m);
        } else {
            self.try_initialise(t);
        }
        // Frames whose exposure is now covered by motion samples (with a
        // 2 ms margin beyond it, chosen, so the propagation to the exposure
        // never has to extrapolate past the newest sample).
        while let Some(frame) = self.queue.front() {
            if frame.t + self.time_offset() + 0.002 > t {
                break;
            }
            let frame = self.queue.pop_front().expect("checked");
            self.process_frame(frame);
        }
        // Coasting without frames at all.
        if self.filter.is_some() && self.confirmed {
            let since = t - self.last_visual_t;
            if since > self.config.max_coast {
                self.give_up(t);
            } else if since > self.config.degraded_after {
                self.status = TrackingStatus::Degraded;
            }
            // Without exposures the filter would stand still at the last
            // one: every quarter second (chosen) it is propagated to now,
            // so the reported standard deviations grow with the coasting
            // and the samples waiting for the filter do not pile up.
            if since > 0.25 && self.filter.as_ref().is_some_and(|f| t - f.nav.t > 0.25) {
                self.propagate_filter(t);
                self.refresh_output_state();
            }
        }
        self.advance_output(m);
        self.output
    }

    /// Feeds a frame set (only room-tracking frames are used). It is
    /// processed once motion samples beyond its exposure have arrived.
    pub fn add_frames(&mut self, set: &FrameSet) {
        if set.kind() != Some(CameraFrameKind::RoomTracking) {
            return;
        }
        let Some(time_ns) = set.sensor_time_ns() else { return };
        if self.origin_ns.is_none() {
            return;
        }
        let t = self.time_of(time_ns);
        self.enqueue(PendingFrame {
            t,
            time_ns,
            input: FrameInput::Images(set.clone()),
        });
    }

    /// Feeds the observations of one frame directly (simulation).
    pub fn add_features(&mut self, frame: FeatureFrame) {
        if self.origin_ns.is_none() {
            return;
        }
        let t = self.time_of(frame.time_ns);
        self.enqueue(PendingFrame {
            t,
            time_ns: frame.time_ns,
            input: FrameInput::Features(frame.points),
        });
    }

    fn enqueue(&mut self, frame: PendingFrame) {
        let newest = self.history.back().map_or(f64::NEG_INFINITY, |m| m.t);
        if frame.t + self.time_offset() + 0.002 <= newest && self.queue.is_empty() {
            self.process_frame(frame);
        } else {
            self.queue.push_back(frame);
        }
    }

    /// Statistics of the motion samples in `(t0, t1]`: mean gyroscope,
    /// mean accelerometer, largest gyroscope deviation, largest
    /// accelerometer standard deviation, count.
    fn window_stats(&self, t0: f64, t1: f64) -> Option<(DVec3, DVec3, f64, f64, usize)> {
        let samples: Vec<&ImuMeasurement> = self.history.iter().filter(|m| m.t > t0 && m.t <= t1).collect();
        let n = samples.len();
        if n < 5 {
            return None;
        }
        let mean_g = samples.iter().map(|m| m.gyro).sum::<DVec3>() / n as f64;
        let mean_a = samples.iter().map(|m| m.accel).sum::<DVec3>() / n as f64;
        let dev_g = samples.iter().map(|m| (m.gyro - mean_g).length()).fold(0.0, f64::max);
        let var_a = samples.iter().map(|m| (m.accel - mean_a) * (m.accel - mean_a)).sum::<DVec3>() / n as f64;
        Some((mean_g, mean_a, dev_g, var_a.max_element().sqrt(), n))
    }

    /// Whether the motion samples of `(t0, t1]` show a headset at rest.
    fn imu_still(&self, t0: f64, t1: f64, bias: Option<DVec3>) -> bool {
        let Some((mean_g, mean_a, dev_g, std_a, _)) = self.window_stats(t0, t1) else {
            return false;
        };
        // Before the gyroscope bias is known (the static initialisation) the
        // raw mean rate must be below 0.06 rad/s (chosen: a few times the
        // development headset's own bias of about 0.013 rad/s); the specific
        // force must be within 0.4 m/s^2 of gravity (chosen).
        let rate_ok = match bias {
            Some(b) => (mean_g - b).length() < self.config.still_gyro_rate,
            None => mean_g.length() < 0.06,
        };
        rate_ok
            && dev_g < self.config.still_gyro_deviation
            && std_a < self.config.still_accel_std
            && (mean_a.length() - GRAVITY).abs() < 0.4
    }

    fn try_initialise(&mut self, t: f64) {
        let start = *self.reset_start_t.get_or_insert(self.history.front().map_or(t, |m| m.t));
        let window = self.config.static_init_seconds;
        let flow_still = self.last_flow.is_none_or(|f| f <= self.config.still_flow_pixels);
        if t - start >= window && self.imu_still(t - window, t, None) && flow_still {
            let (mean_g, mean_a, _, _, _) = self.window_stats(t - window, t).expect("checked");
            let orientation = level_from_up(mean_a.normalize());
            // Start standard deviations (chosen): orientation per world axis
            // (yaw about +Y only 0.001 rad: it is fixed by convention, not
            // measured), position, velocity (at rest), gyroscope bias (the
            // window's mean rate is a good estimate) and accelerometer bias.
            let sigmas = [
                DVec3::new(0.01, 0.001, 0.01),
                DVec3::splat(1e-3),
                DVec3::splat(0.01),
                DVec3::splat(0.002),
                DVec3::splat(0.05),
            ];
            self.start_filter(t, orientation, DVec3::ZERO, mean_g, sigmas);
            return;
        }
        if t - start >= self.config.dynamic_init_after.max(self.config.dynamic_init_window)
            && let Some((orientation, velocity)) = self.dynamic_initial_state(t)
        {
            // Start standard deviations, chosen, in the same order as for
            // the static start, looser: 0.035 rad (2 degrees) for the
            // gravity direction from the dynamic window's assumption, on
            // every axis because the tilt error also makes the yaw
            // convention (zero yaw at the start) uncertain at the same
            // level; 0.25 m/s for the velocity.
            let sigmas = [
                DVec3::splat(0.035),
                DVec3::splat(1e-3),
                DVec3::splat(0.25),
                DVec3::splat(0.015),
                DVec3::splat(0.1),
            ];
            let bias = self.out_nav.map_or(DVec3::ZERO, |n| n.gyro_bias);
            self.start_filter(t, orientation, velocity, bias, sigmas);
        }
    }

    /// Gravity direction and velocity from a window of motion samples on
    /// the assumption that the headset ends the window where it started,
    /// moving as fast as at the start (true on average for a head or a
    /// hand that stays in one place): the integrated specific force then
    /// equals minus gravity times the window's length.
    fn dynamic_initial_state(&self, t: f64) -> Option<(DQuat, DVec3)> {
        let w = self.config.dynamic_init_window;
        let samples: Vec<&ImuMeasurement> = self.history.iter().filter(|m| m.t >= t - w && m.t <= t).collect();
        // At least 100 samples (chosen; a tenth of a second at the
        // Odyssey's rate, the default window holds a thousand).
        if samples.len() < 100 {
            return None;
        }
        let bias = self.out_nav.map_or(DVec3::ZERO, |n| n.gyro_bias);
        // Body orientation relative to the first sample, specific force
        // integrated once (velocity) and twice (position) in that frame.
        let mut rotation = DQuat::IDENTITY;
        let mut s1 = DVec3::ZERO;
        let mut s2 = DVec3::ZERO;
        for pair in samples.windows(2) {
            let dt = pair[1].t - pair[0].t;
            let w_mean = 0.5 * (pair[0].gyro + pair[1].gyro) - bias;
            let r1 = (rotation * exp_so3(w_mean * dt)).normalize();
            let f = 0.5 * (rotation * pair[0].accel + r1 * pair[1].accel);
            s2 += s1 * dt + 0.5 * f * dt * dt;
            s1 += f * dt;
            rotation = r1;
        }
        let span = samples.last()?.t - samples.first()?.t;
        // In the first sample's body frame: v_end = v0 + g T + s1 and
        // p_end = v0 T + g T^2 / 2 + s2. With p_end = 0 and v_end = v0
        // (the assumption) g = -s1 / T and v0 = -(g T^2 / 2 + s2) / T. A
        // result far from 1 g (outside 0.5 to 1.5 g, chosen) means the
        // assumption failed: no start yet.
        let g_first = -s1 / span;
        if !(g_first.length() > 0.5 * GRAVITY && g_first.length() < 1.5 * GRAVITY) {
            return None;
        }
        let g_first = g_first.normalize() * GRAVITY;
        let v0 = -(0.5 * g_first * span * span + s2) / span;
        let v_end = v0 + g_first * span + s1;
        let world_from_first = level_from_up(-g_first.normalize());
        let orientation = (world_from_first * rotation).normalize();
        Some((orientation, world_from_first * v_end))
    }

    fn start_filter(&mut self, t: f64, orientation: DQuat, velocity: DVec3, gyro_bias: DVec3, sigmas: [DVec3; 5]) {
        let m = *self.history.back().expect("samples");
        // Yaw: zero at the very start; across re-initialisations, the
        // heading the output state has kept integrating since the position
        // was given up (the head may have turned meanwhile).
        let (head_target, saved_yaw) = self.continuity.unwrap_or((DVec3::ZERO, 0.0));
        let yaw_target = match (self.continuity, self.out_nav) {
            (Some(_), Some(nav)) => yaw_of(nav.orientation * DQuat::from_mat3(&self.rig.body_from_head)),
            _ => saved_yaw,
        };
        let head_orientation = orientation * DQuat::from_mat3(&self.rig.body_from_head);
        let turn = DQuat::from_rotation_y(yaw_target - yaw_of(head_orientation));
        let orientation = (turn * orientation).normalize();
        let velocity = turn * velocity;
        let position = head_target - orientation * self.rig.head_in_body;
        let nav = NavState {
            t,
            orientation,
            position,
            velocity,
            gyro_bias,
            accel_bias: DVec3::ZERO,
        };
        let td_sigma = if self.config.estimate_time_offset {
            self.config.time_offset_sigma
        } else {
            0.0
        };
        let mut filter = Filter::new(nav, m, self.time_offset_carry, sigmas, td_sigma, self.noise);
        filter.fej = self.config.first_estimates;
        if !self.config.estimate_time_offset {
            filter.cov[(TD, TD)] = 0.0;
        }
        self.filter = Some(filter);
        self.filter_started_t = t;
        self.pending.clear();
        self.features.clear();
        self.confirmed = false;
        self.reset_start_t = None;
        self.refresh_output_state();
    }

    /// Integrates the filter up to time `t` (motion samples must cover
    /// it) and brings its covariance up to date.
    fn propagate_filter(&mut self, t: f64) {
        let Some(filter) = self.filter.as_mut() else { return };
        while let Some(m) = self.pending.front() {
            if m.t <= t {
                filter.integrate(m);
                self.pending.pop_front();
            } else {
                filter.integrate_until(t, m);
                break;
            }
        }
        filter.commit();
    }

    /// Re-derives the fast output state from the filter's state and the
    /// motion samples after it.
    fn refresh_output_state(&mut self) {
        let Some(filter) = self.filter.as_ref() else { return };
        let mut nav = filter.nav;
        let mut last = *filter.last_measurement();
        for m in &self.pending {
            if m.t > nav.t {
                nav.step(&last, m);
                last = *m;
            }
        }
        self.out_nav = Some(nav);
        self.out_last = Some(last);
    }

    fn advance_output(&mut self, m: ImuMeasurement) {
        if let (Some(nav), Some(last)) = (self.out_nav.as_mut(), self.out_last.as_mut())
            && m.t > nav.t
        {
            nav.step(last, &m);
            *last = m;
        }
        let ts = self.ns_of(m.t);
        self.output.timestamp_ns = ts;
        self.output.status = self.status;
        self.output.resets = self.resets;
        self.output.time_offset = self.time_offset();
        if let Some(nav) = self.out_nav {
            let head_orientation = (nav.orientation * DQuat::from_mat3(&self.rig.body_from_head)).normalize();
            let omega_body = m.gyro - nav.gyro_bias;
            let r = DMat3::from_quat(nav.orientation);
            self.output.orientation = Some(head_orientation);
            self.output.velocity = nav.velocity + r * omega_body.cross(self.rig.head_in_body);
            self.output.angular_velocity = self.rig.body_from_head.transpose() * omega_body;
            self.output.gyro_bias = nav.gyro_bias;
            self.output.accel_bias = nav.accel_bias;
            let claim = matches!(self.status, TrackingStatus::Tracking | TrackingStatus::Degraded) && self.filter.is_some();
            self.output.position = claim.then(|| nav.position + r * self.rig.head_in_body);
        }
        if let Some(f) = self.filter.as_ref() {
            let s = f.core_sigmas();
            self.output.orientation_sigma = DVec3::new(s[0], s[1], s[2]);
            self.output.position_sigma = DVec3::new(s[3], s[4], s[5]);
            self.output.velocity_sigma = DVec3::new(s[6], s[7], s[8]);
            self.output.gyro_bias_sigma = DVec3::new(s[9], s[10], s[11]);
        }
    }

    /// For every rig camera `c`, the rotation turning rays of `c` at time
    /// `t0` into its frame at `t1` (`new_from_previous`), from the
    /// gyroscope with the current bias estimate.
    fn camera_rotations(&self, t0: f64, t1: f64) -> Vec<DMat3> {
        let bias = self.out_nav.map_or(DVec3::ZERO, |n| n.gyro_bias);
        let mut q = DQuat::IDENTITY; // body(t1) -> body(t0)
        let mut previous: Option<&ImuMeasurement> = None;
        for m in self.history.iter() {
            if let Some(p) = previous {
                let a = p.t.max(t0);
                let b = m.t.min(t1);
                if b > a {
                    let w = 0.5 * (p.gyro + m.gyro) - bias;
                    q = (q * exp_so3(w * (b - a))).normalize();
                }
            }
            previous = Some(m);
        }
        let delta = DMat3::from_quat(q);
        self.rig
            .cameras
            .iter()
            .map(|c| c.body_from_camera.transpose() * delta.transpose() * c.body_from_camera)
            .collect()
    }

    fn process_frame(&mut self, frame: PendingFrame) {
        let started = Instant::now();
        let td = self.time_offset();
        let t_frame = frame.t + td;
        let mut report = FrameReport {
            time_ns: frame.time_ns,
            ..FrameReport::default()
        };
        let previous_t = self.previous_frame_t;
        if previous_t.is_some_and(|p| t_frame <= p) {
            return;
        }
        // Front end.
        let points: Vec<TrackedPoint> = match &frame.input {
            FrameInput::Images(set) => {
                let rotations = match previous_t {
                    Some(p) => self.camera_rotations(p, t_frame),
                    None => vec![DMat3::IDENTITY; self.rig.cameras.len()],
                };
                let frames: Vec<(usize, &codebrix_hmd_core::CameraFrame)> = set
                    .frames
                    .iter()
                    .filter_map(|f| self.rig.camera_by_calibration_index(f.camera).map(|c| (c, f)))
                    .collect();
                report.cameras = self.frontend.process(&self.rig, &frames, &rotations);
                self.frontend.points().copied().collect()
            }
            FrameInput::Features(points) => points.clone(),
        };
        report.frontend_seconds = started.elapsed().as_secs_f64();
        let flows: Vec<f64> = report.cameras.iter().filter_map(|c| c.residual_flow).collect();
        self.last_flow = (!flows.is_empty()).then(|| flows.iter().copied().fold(0.0, f64::max));
        if let FrameInput::Features(points) = &frame.input
            && let Some(p) = previous_t
        {
            self.last_flow = self.feature_flow(points, p, t_frame);
        }
        if let FrameInput::Features(points) = &frame.input {
            self.previous_points = points.iter().map(|p| ((p.id, p.camera), p.bearing)).collect();
        }
        self.previous_frame_t = Some(t_frame);
        report.points = points.len();
        let mut ids = HashSet::new();
        let mut stereo = 0;
        for p in &points {
            if !ids.insert(p.id) {
                stereo += 1;
            }
        }
        report.stereo_points = stereo;
        let filter_started = Instant::now();
        let ready = self.filter.as_ref().is_some_and(|f| t_frame > f.nav.t);
        if ready {
            self.filter_cycle(t_frame, previous_t, &points, &mut report);
        }
        report.filter_seconds = filter_started.elapsed().as_secs_f64();
        report.status = Some(self.status);
        report.time_offset = self.time_offset();
        if let Some(f) = self.filter.as_ref() {
            let s = f.core_sigmas();
            report.position_sigma = s[3].max(s[4]).max(s[5]);
            report.landmarks = f.landmarks.len();
        }
        self.frame_counter += 1;
        self.reports.push(report);
    }

    /// Median motion beyond rotation of directly given points, pixels
    /// (for stillness detection in simulation).
    fn feature_flow(&self, points: &[TrackedPoint], t0: f64, t1: f64) -> Option<f64> {
        let rotations = self.camera_rotations(t0, t1);
        let previous = &self.previous_points;
        let mut flows: Vec<f64> = points
            .iter()
            .filter_map(|p| {
                let b = previous.get(&(p.id, p.camera))?;
                Some((rotations[p.camera] * *b).angle_between(p.bearing) * self.config.frontend.pixel_sigma / p.sigma)
            })
            .collect();
        if flows.len() < 8 {
            return None;
        }
        flows.sort_by(f64::total_cmp);
        Some(flows[flows.len() / 2])
    }

    fn filter_cycle(&mut self, t_frame: f64, previous_t: Option<f64>, points: &[TrackedPoint], report: &mut FrameReport) {
        self.propagate_filter(t_frame);
        let bias = self.filter.as_ref().map(|f| f.nav.gyro_bias);
        // Stillness is judged over the motion samples since the previous
        // exposure (one frame period, 33 ms at 30 frames per second; at
        // most 0.1 s back after a gap, chosen).
        let window_start = previous_t.unwrap_or(t_frame - 0.033).max(t_frame - 0.1);
        let imu_still = self.imu_still(window_start, t_frame, bias);
        let flow_still = match self.last_flow {
            Some(f) => f <= self.config.still_flow_pixels,
            None => self.imu_still(t_frame - self.config.imu_only_still_seconds, t_frame, bias),
        };
        let still = imu_still && flow_still;
        report.still = still;
        let mut visual_ok = false;
        if still && self.zupt(window_start, t_frame) {
            report.zupt = true;
            visual_ok = true;
            self.still_rejected = 0;
        } else if still {
            self.still_rejected += 1;
        } else {
            self.still_rejected = 0;
        }
        let clone_id = if still {
            None
        } else {
            self.next_clone += 1;
            let id = self.next_clone;
            self.filter.as_mut().expect("ready").add_clone(id);
            Some(id)
        };
        // Observations into the feature tracks and landmark list.
        let counter = self.frame_counter;
        let mut landmark_obs: Vec<(usize, Observation)> = Vec::new();
        let mut seen = HashSet::new();
        {
            let filter = self.filter.as_ref().expect("ready");
            for p in points {
                seen.insert(p.id);
                if let Some(j) = filter.landmarks.iter().position(|l| l.id == p.id) {
                    self.features.entry(p.id).or_default().last_seen = counter;
                    if let Some(cid) = clone_id {
                        landmark_obs.push((
                            j,
                            Observation {
                                clone: cid,
                                camera: p.camera,
                                bearing: p.bearing,
                                sigma: p.sigma,
                            },
                        ));
                    }
                    continue;
                }
                let track = self.features.entry(p.id).or_default();
                track.last_seen = counter;
                if let Some(cid) = clone_id {
                    track.observations.push(Observation {
                        clone: cid,
                        camera: p.camera,
                        bearing: p.bearing,
                        sigma: p.sigma,
                    });
                }
            }
        }
        // Landmarks no longer seen leave the state.
        {
            let filter = self.filter.as_mut().expect("ready");
            let mut j = 0;
            while j < filter.landmarks.len() {
                if !seen.contains(&filter.landmarks[j].id) {
                    let id = filter.landmarks[j].id;
                    filter.remove_landmark(j);
                    self.features.remove(&id);
                    landmark_obs.retain(|(k, _)| *k != j);
                    for (k, _) in landmark_obs.iter_mut() {
                        if *k > j {
                            *k -= 1;
                        }
                    }
                } else {
                    j += 1;
                }
            }
        }
        // Candidates: ended tracks, and tracks reaching back to the clone
        // about to be marginalised.
        let mut candidates: Vec<(u64, Vec<Observation>, bool)> = Vec::new();
        let mut ended: Vec<u64> = self
            .features
            .iter()
            .filter(|(_, f)| f.last_seen != counter)
            .map(|(id, _)| *id)
            .collect();
        ended.sort_unstable();
        for id in ended {
            let f = self.features.remove(&id).expect("listed");
            candidates.push((id, f.observations, false));
        }
        let filter_clones = self.filter.as_ref().expect("ready").clones.len();
        let marginalise = (filter_clones > self.config.max_clones).then(|| self.filter.as_ref().expect("ready").clones[0].id);
        if let Some(oldest) = marginalise {
            let mut ids: Vec<u64> = self
                .features
                .iter()
                .filter(|(_, f)| f.observations.iter().any(|o| o.clone == oldest))
                .map(|(id, _)| *id)
                .collect();
            ids.sort_unstable();
            for id in ids {
                let f = self.features.get_mut(&id).expect("listed");
                let long = f.observations.iter().map(|o| o.clone).collect::<HashSet<_>>().len() >= self.config.max_clones;
                candidates.push((id, std::mem::take(&mut f.observations), long));
            }
        }
        report.candidates = candidates.len();
        let accepted = self.update_features(candidates, landmark_obs, report);
        if accepted >= self.config.min_update_features {
            visual_ok = true;
        }
        if let Some(oldest) = marginalise {
            let filter = self.filter.as_mut().expect("ready");
            if let Some(i) = filter.clone_position(oldest) {
                filter.remove_clone(i);
            }
            for f in self.features.values_mut() {
                f.observations.retain(|o| o.clone != oldest);
            }
        }
        if !self.filter.as_ref().is_some_and(|f| f.healthy()) {
            self.give_up(t_frame);
            return;
        }
        // At rest by both the motion sensor and the images, yet the state
        // insists on moving: its velocity (and the position integrated from
        // it) went wrong while vision was too thin to hold it, typically in a
        // fast motion with few features just before. Coasting on would only
        // carry the error on; starting over from the rest takes half a second.
        let limit = self.config.still_contradiction_frames;
        if self.confirmed && limit > 0 && self.still_rejected >= limit {
            self.give_up(t_frame);
            return;
        }
        // Health.
        if visual_ok {
            self.last_visual_t = t_frame;
            // Confirmed once vision has pinned the velocity down.
            let sigma_v = self.filter.as_ref().map_or(f64::INFINITY, |f| {
                let s = f.core_sigmas();
                s[6].max(s[7]).max(s[8])
            });
            if sigma_v <= self.config.max_velocity_sigma {
                self.confirmed = true;
            }
        }
        let since = t_frame - self.last_visual_t;
        let (sigma, sigma_v, speed) = self.filter.as_ref().map_or((f64::INFINITY, f64::INFINITY, 0.0), |f| {
            let s = f.core_sigmas();
            (s[3].max(s[4]).max(s[5]), s[6].max(s[7]).max(s[8]), f.nav.velocity.length())
        });
        // Accepted updates alone do not prove the position is held: under
        // rotation-dominated motion without depth from the cross-camera
        // pairs the velocity may be poorly observable, so its uncertainty
        // and plausibility decide as well.
        let held = sigma_v <= self.config.max_velocity_sigma && speed <= self.config.max_speed;
        let lost = sigma > self.config.max_position_sigma || sigma_v > 2.0 * self.config.max_velocity_sigma || speed > self.config.max_speed;
        if self.confirmed && lost {
            self.give_up(t_frame);
            return;
        }
        if !self.confirmed {
            self.status = if self.resets > 0 { TrackingStatus::Lost } else { TrackingStatus::Initialising };
            if t_frame - self.filter_started_t > self.config.max_coast + 2.0 {
                // Vision never confirmed the initial state: start over
                // (the 2 s on top of the coasting limit are chosen).
                self.give_up(t_frame);
                return;
            }
        } else if since <= self.config.degraded_after && held {
            self.status = TrackingStatus::Tracking;
        } else if since <= self.config.max_coast {
            self.status = TrackingStatus::Degraded;
        } else {
            self.give_up(t_frame);
            return;
        }
        if self.status == TrackingStatus::Tracking
            && let Some(f) = self.filter.as_ref()
        {
            self.last_good_head = Some(f.nav.position + f.nav.orientation * self.rig.head_in_body);
        }
        self.refresh_output_state();
    }

    /// The zero-velocity update: velocity zero and the gyroscope reading
    /// its bias, over the motion samples of `(t0, t1]`.
    fn zupt(&mut self, t0: f64, t1: f64) -> bool {
        let Some((mean_g, _, _, _, n)) = self.window_stats(t0, t1) else {
            return false;
        };
        // The mean rate of n samples: the noise density times the square
        // root of the sample rate per sample, divided by the square root of
        // n; never below 5e-4 rad/s (a chosen floor).
        let per_sample = self.noise.gyro_noise * (n as f64 / (t1 - t0).max(1e-3)).sqrt();
        let sigma_w = (per_sample / (n as f64).sqrt()).max(5e-4);
        let sigma_v = self.config.zupt_velocity_sigma;
        let filter = self.filter.as_mut().expect("ready");
        let mut h = Mat::zeros(6, 6);
        let mut r = vec![0.0; 6];
        for k in 0..3 {
            h[(k, k)] = 1.0 / sigma_v;
            r[k] = -filter.nav.velocity[k] / sigma_v;
            h[(3 + k, 3 + k)] = 1.0 / sigma_w;
            r[3 + k] = (mean_g[k] - filter.nav.gyro_bias[k]) / sigma_w;
        }
        let cols = [6, 7, 8, 9, 10, 11];
        let Some(d2) = filter.mahalanobis(&h, &cols, &r) else {
            return false;
        };
        // A deliberately loose gate (four times the 99 % quantile, chosen):
        // the images and the motion sensor already agree on rest, so only a
        // state far from it is refused (and counted towards
        // `still_contradiction_frames`).
        if d2 > chi_square_quantile(6, 0.99) * 4.0 {
            return false;
        }
        filter.update(&h, &cols, &r).is_some()
    }

    /// Builds, gates and applies the update of the candidate features and
    /// the landmark observations; promotes long tracks to landmarks.
    /// Returns the number of features used.
    fn update_features(
        &mut self,
        mut candidates: Vec<(u64, Vec<Observation>, bool)>,
        landmark_obs: Vec<(usize, Observation)>,
        report: &mut FrameReport,
    ) -> usize {
        let probability = self.config.chi_square_probability;
        candidates.retain(|c| {
            let clones: HashSet<u64> = c.1.iter().map(|o| o.clone).collect();
            c.1.len() >= self.config.min_track_views && clones.len() >= 2
        });
        candidates.sort_by_key(|c| (std::cmp::Reverse(c.1.len()), c.0));
        candidates.truncate(self.config.max_features_per_update);
        let mut systems: Vec<(Mat, Vec<usize>, Vec<f64>)> = Vec::new();
        let mut used = 0;
        for (id, observations, long) in candidates {
            let filter = self.filter.as_ref().expect("ready");
            let present: Vec<Observation> = observations
                .iter()
                .filter(|o| filter.clone_position(o.clone).is_some())
                .copied()
                .collect();
            if present.len() < self.config.min_track_views {
                continue;
            }
            let poses: Vec<_> = present
                .iter()
                .map(|o| camera_pose(filter, &self.rig, filter.clone_position(o.clone).expect("present"), o.camera))
                .collect();
            let point = match triangulate(&present, &poses, &self.config.triangulation) {
                Ok(p) => p,
                Err(e) => {
                    let k = match e {
                        TriangulationFailure::TooFewViews | TriangulationFailure::LowParallax => 0,
                        TriangulationFailure::BadDepth => 1,
                        TriangulationFailure::LargeResidual => 2,
                    };
                    report.triangulation_failures[k] += 1;
                    continue;
                }
            };
            let mut sys = linearise(filter, &self.rig, &present, point, None);
            let m = sys.r.len();
            if m <= 3 {
                continue;
            }
            nullspace_project(&mut sys.hf, &mut sys.hx, &mut sys.r);
            let hx_p = sys.hx.block(3, 0, m - 3, sys.hx.cols());
            let r_p = sys.r[3..].to_vec();
            let Some(d2) = filter.mahalanobis(&hx_p, &sys.cols, &r_p) else {
                continue;
            };
            if d2 > chi_square_quantile(m - 3, probability) {
                report.rejected_gate += 1;
                continue;
            }
            used += 1;
            // A long track becomes a landmark if there is room.
            if long && filter.landmarks.len() < self.config.max_landmarks {
                let hf1 = DMat3::from_cols(
                    DVec3::new(sys.hf[(0, 0)], sys.hf[(1, 0)], sys.hf[(2, 0)]),
                    DVec3::new(sys.hf[(0, 1)], sys.hf[(1, 1)], sys.hf[(2, 1)]),
                    DVec3::new(sys.hf[(0, 2)], sys.hf[(1, 2)], sys.hf[(2, 2)]),
                );
                let hx1 = sys.hx.block(0, 0, 3, sys.hx.cols());
                let r1 = DVec3::new(sys.r[0], sys.r[1], sys.r[2]);
                let cols = sys.cols.clone();
                let filter = self.filter.as_mut().expect("ready");
                if filter.add_landmark(id, point, &hf1, &hx1, &cols, r1) {
                    self.features.insert(id, FeatureTrack { last_seen: self.frame_counter, ..FeatureTrack::default() });
                }
            }
            systems.push((hx_p, sys.cols, r_p));
        }
        // Landmark observations.
        let mut by_landmark: std::collections::BTreeMap<usize, Vec<Observation>> = std::collections::BTreeMap::new();
        for (j, o) in landmark_obs {
            by_landmark.entry(j).or_default().push(o);
        }
        let mut failed_landmarks = Vec::new();
        for (j, obs) in by_landmark {
            let filter = self.filter.as_ref().expect("ready");
            let Some(landmark) = filter.landmarks.get(j) else { continue };
            let sys = linearise(filter, &self.rig, &obs, landmark.position, Some(j));
            if sys.r.is_empty() {
                continue;
            }
            let ok = filter
                .mahalanobis(&sys.hx, &sys.cols, &sys.r)
                .is_some_and(|d2| d2 <= chi_square_quantile(sys.r.len(), probability));
            if ok {
                report.landmark_observations += obs.len();
                systems.push((sys.hx, sys.cols, sys.r));
            } else {
                failed_landmarks.push(landmark.id);
            }
        }
        report.features_used = used;
        let landmarks_used = report.landmark_observations > 0;
        self.apply_stacked(systems, report);
        // Landmarks that keep failing the gate (three times, chosen) leave
        // the state (after the update, whose columns refer to the current
        // layout).
        for id in failed_landmarks {
            let track = self.features.entry(id).or_default();
            track.landmark_failures += 1;
            if track.landmark_failures >= 3 {
                let filter = self.filter.as_mut().expect("ready");
                if let Some(j) = filter.landmarks.iter().position(|l| l.id == id) {
                    filter.remove_landmark(j);
                }
                self.features.remove(&id);
            }
        }
        // Any accepted landmark observation counts as a full visual update
        // (the caller compares the count with `min_update_features`).
        if landmarks_used {
            used.max(self.config.min_update_features)
        } else {
            used
        }
    }

    /// Stacks the systems over the union of their columns, compresses and
    /// applies them as one update.
    fn apply_stacked(&mut self, systems: Vec<(Mat, Vec<usize>, Vec<f64>)>, report: &mut FrameReport) {
        if systems.is_empty() {
            return;
        }
        let n = self.filter.as_ref().expect("ready").dim();
        let mut cols: Vec<usize> = systems.iter().flat_map(|s| s.1.iter().copied()).filter(|&c| c < n).collect();
        cols.sort_unstable();
        cols.dedup();
        let rows: usize = systems.iter().map(|s| s.2.len()).sum();
        let mut h = Mat::zeros(rows, cols.len());
        let mut r = Vec::with_capacity(rows);
        let mut at = 0;
        for (hs, cs, rs) in &systems {
            if cs.iter().any(|&c| c >= n) {
                continue;
            }
            let map: Vec<usize> = cs.iter().map(|c| cols.binary_search(c).expect("listed")).collect();
            for i in 0..rs.len() {
                let out = h.row_mut(at + i);
                for (k, &mk) in map.iter().enumerate() {
                    out[mk] = hs[(i, k)];
                }
            }
            r.extend_from_slice(rs);
            at += rs.len();
        }
        let h = h.block(0, 0, at, cols.len());
        let (h, r) = qr_compress(h, r);
        report.update_rows = r.len();
        if let Some(result) = self.filter.as_mut().expect("ready").update(&h, &cols, &r) {
            report.nis = Some((result.nis, result.rows));
        }
    }

    /// Gives the position up (coasting too long, or the filter failed) and
    /// prepares a re-initialisation that keeps the head's last good
    /// position and the current heading.
    fn give_up(&mut self, t: f64) {
        let yaw = self
            .out_nav
            .map_or(0.0, |n| yaw_of(n.orientation * DQuat::from_mat3(&self.rig.body_from_head)));
        let position = self.last_good_head.unwrap_or(DVec3::ZERO);
        self.continuity = Some((position, yaw));
        self.time_offset_carry = self.time_offset();
        self.filter = None;
        self.pending.clear();
        self.features.clear();
        self.confirmed = false;
        self.still_rejected = 0;
        self.resets += 1;
        self.status = TrackingStatus::Lost;
        self.reset_start_t = Some(t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_names() {
        assert_eq!(TrackingStatus::Degraded.name(), "degraded");
    }
}
