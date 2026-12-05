//! Controller rotation tracking on a thread of its own, with prediction, and
//! a stand-in for the controller position.
//!
//! [`ControllerTrackingService`] is the controller sibling of
//! [`TrackingService`](crate::TrackingService): it owns one [`Controller`] on
//! a thread of its own, feeds every motion sample into an
//! [`OrientationFilter`], and publishes the newest orientation, angular
//! velocity, button and axis state and battery level. An application runs one
//! service per controller next to the head's `TrackingService` and asks each
//! [`ControllerTrackingHandle`] for the pose predicted for the moment it
//! renders, passing in the head pose it uses for that moment.
//!
//! # This service does not track position
//!
//! A controller's motion sensor gives its orientation only. In the poses of
//! this service [`ControllerPose::position`] is always a stand-in computed by a
//! [`PlaceholderPosition`] model from the head pose and the controller
//! orientation, and [`ControllerPose::position_tracked`] is `false`.
//! Applications must not treat it as a measurement. Positions measured from the
//! controllers' LEDs come from `codebrix-hmd-constellation`, combined with these
//! orientations by `codebrix-hmd-tracking`'s controller manager (which uses the same
//! [`PlaceholderPosition`] while the LEDs are not seen).
//!
//! # Yaw alignment
//!
//! Each orientation filter starts with yaw zero wherever its device happened
//! to point, so the head's and the controllers' headings are unrelated until
//! they are aligned: have the wearer look and point straight ahead, then call
//! [`TrackingHandle::recenter`](crate::TrackingHandle::recenter) and
//! [`ControllerTrackingHandle::recenter`] for each controller.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use glam::{EulerRot, Quat, Vec3};

use crate::controller::{
    BatteryLevel, Controller, ControllerCalibration, ControllerEvent, ControllerInput, Hand,
};
use crate::error::{HmdError, HmdResult};
use crate::imu::ImuSample;
use crate::orientation::{OrientationFilter, OrientationFilterConfig};
use crate::pose::Pose;
use crate::tracking::{ClockMapping, OrientationPredictor, TrackedState};

/// How the stand-in controller position is formed while the position is not
/// tracked (the LEDs are not seen, or position tracking is off). Offsets are given for the right hand in a frame that follows the
/// head's heading (yaw) but not its pitch or roll (+X right, +Y up, -Z
/// forward, origin at the head pose's position); the left hand mirrors X.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlaceholderPosition {
    /// The controller floats at a fixed offset from the head.
    FixedOffset {
        /// Offset of the right-hand controller, metres.
        right_hand_offset: Vec3,
    },
    /// A simple elbow model: the elbow sits at a fixed offset from the head
    /// (following the head's heading) and the controller is at the end of a
    /// forearm that points the way the controller points (its -Z axis), but
    /// only within `ELBOW_MAX_YAW` of the head's heading and with its
    /// pitch kept between `ELBOW_PITCH_RANGE`: the hand always stays in
    /// front of the body on its own side, at about waist to chest height,
    /// whatever the controller's heading (which may be wrong until it is
    /// aligned with the head's).
    Elbow {
        /// Offset of the right elbow, metres.
        right_elbow_offset: Vec3,
        /// Distance from the elbow to the controller, metres.
        forearm_length: f32,
    },
}

impl Default for PlaceholderPosition {
    /// An elbow model for a seated or standing adult: elbow 19 cm to the
    /// side, 47 cm below and 5 cm in front of the eyes, forearm 38 cm (chosen
    /// as plausible adult proportions; not derived from a measurement).
    fn default() -> Self {
        PlaceholderPosition::Elbow {
            right_elbow_offset: Vec3::new(0.19, -0.47, -0.05),
            forearm_length: 0.38,
        }
    }
}

impl PlaceholderPosition {
    /// The stand-in position (world frame) of a controller held in `hand`
    /// (centred when unknown) with orientation `controller_orientation`
    /// (controller frame to world), for a head at `head`.
    pub fn position(&self, hand: Option<Hand>, head: &Pose, controller_orientation: Quat) -> Vec3 {
        let side = hand.map_or(0.0, Hand::side);
        let mirror = |v: Vec3| Vec3::new(v.x * side, v.y, v.z);
        let (yaw, _, _) = head.orientation.to_euler(EulerRot::YXZ);
        let heading = Quat::from_rotation_y(yaw);
        match *self {
            PlaceholderPosition::FixedOffset { right_hand_offset } => {
                head.position + heading * mirror(right_hand_offset)
            }
            PlaceholderPosition::Elbow { right_elbow_offset, forearm_length } => {
                let elbow = head.position + heading * mirror(right_elbow_offset);
                // The forearm's direction: the controller's pointing direction
                // relative to the head's heading, its yaw and pitch limited.
                let forward = controller_orientation * Vec3::NEG_Z;
                let local = heading.inverse() * forward;
                let horizontal = (local.x * local.x + local.z * local.z).sqrt();
                let pitch = local.y.atan2(horizontal).clamp(*ELBOW_PITCH_RANGE.start(), *ELBOW_PITCH_RANGE.end());
                // Yaw relative to straight ahead (positive: to the left); a
                // controller pointing nearly straight up or down, or backwards,
                // keeps the arm straight ahead or at the limit.
                let yaw = if horizontal > 0.2 { (-local.x).atan2(-local.z) } else { 0.0 };
                // Outwards (towards the hand's own side) up to ELBOW_MAX_YAW,
                // inwards only up to ELBOW_MAX_INWARD_YAW, so the hand never
                // crosses to the other side.
                let yaw = if side == 0.0 {
                    yaw.clamp(-ELBOW_MAX_INWARD_YAW, ELBOW_MAX_INWARD_YAW)
                } else {
                    -side * (-side * yaw).clamp(-ELBOW_MAX_INWARD_YAW, ELBOW_MAX_YAW)
                };
                let direction = heading * Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0) * Vec3::NEG_Z;
                elbow + direction * forearm_length
            }
        }
    }
}

/// The largest angle between the stand-in forearm and the head's heading,
/// outwards (towards the hand's own side), radians (35 degrees).
pub const ELBOW_MAX_YAW: f32 = 35.0 * std::f32::consts::PI / 180.0;

/// The largest angle between the stand-in forearm and the head's heading,
/// inwards, radians (20 degrees: the hand stays on its own side).
pub const ELBOW_MAX_INWARD_YAW: f32 = 20.0 * std::f32::consts::PI / 180.0;

/// The range of the stand-in forearm's pitch, radians (45 degrees down to
/// 50 degrees up): with the default elbow the hand stays between about 74
/// and 18 cm below the eyes.
pub const ELBOW_PITCH_RANGE: std::ops::RangeInclusive<f32> =
    -45.0 * std::f32::consts::PI / 180.0..=50.0 * std::f32::consts::PI / 180.0;

/// A controller pose for one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControllerPose {
    /// Orientation (controller frame to world, world +Y up), tracked by the
    /// controller's motion sensor and extrapolated to the requested moment.
    pub orientation: Quat,
    /// Position in the world frame, metres. A stand-in unless
    /// `position_tracked` is set.
    pub position: Vec3,
    /// Whether `position` was measured (from the controller's LEDs). Always
    /// `false` in poses from [`ControllerTrackingHandle`], whose positions come
    /// from [`PlaceholderPosition`].
    pub position_tracked: bool,
    /// Angular velocity in the controller frame, rad/s.
    pub angular_velocity: Vec3,
}

/// Settings of a [`ControllerTrackingService`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControllerTrackingConfig {
    /// Orientation filter tuning.
    pub filter: OrientationFilterConfig,
    /// Predictions further ahead than this (or further back) are clamped.
    pub max_prediction: Duration,
    /// How long one wait for input may take on the tracking thread.
    pub poll_timeout: Duration,
    /// Number of newest gyroscope samples averaged for the angular velocity
    /// used in prediction.
    pub velocity_samples: usize,
    /// How the stand-in position is formed.
    pub placeholder: PlaceholderPosition,
}

impl Default for ControllerTrackingConfig {
    fn default() -> Self {
        Self {
            filter: OrientationFilterConfig::default(),
            max_prediction: Duration::from_millis(100),
            poll_timeout: Duration::from_millis(5),
            velocity_samples: 4,
            placeholder: PlaceholderPosition::default(),
        }
    }
}

/// What a controller last reported.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ControllerState {
    /// Buttons and axes, once the controller has reported them.
    pub input: Option<ControllerInput>,
    /// Host time the input last changed.
    pub input_changed: Option<Instant>,
    /// Newest battery reading.
    pub battery: Option<BatteryLevel>,
    /// Newest orientation, once the filter has one.
    pub motion: Option<TrackedState>,
}

/// Counters of a [`ControllerTrackingService`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ControllerTrackingStats {
    /// Motion samples received in total.
    pub samples: u64,
    /// Motion samples per second over the last complete second.
    pub sample_rate_hz: f64,
    /// Input changes received.
    pub input_changes: u64,
    /// Status reports received.
    pub status_reports: u64,
    /// Reports the driver did not recognise.
    pub unknown_reports: u64,
    /// The clock mapping in use, nanoseconds: the lower envelope of `host receive
    /// time - device timestamp`, host time counted from the start of the tracking
    /// thread; it follows a lower reading at once and creeps up slowly towards
    /// higher ones (as [`TrackingStats::clock_offset_ns`](crate::TrackingStats::clock_offset_ns)).
    pub clock_offset_ns: Option<i64>,
    /// The error that stopped the tracking thread, if it stopped.
    pub error: Option<String>,
}

#[derive(Debug)]
struct Shared {
    hand: Option<Hand>,
    state: ControllerState,
    yaw_offset: Quat,
    raw_orientation: Quat,
    stats: ControllerTrackingStats,
    max_prediction: Duration,
    placeholder: PlaceholderPosition,
    /// The gyroscope bias correction taught from elsewhere (camera poses), in total, rad/s.
    bias_correction: Vec3,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // Every field is replaced whole, so a panic cannot leave it half-updated.
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// A cheap, clonable view of a running [`ControllerTrackingService`].
#[derive(Debug, Clone)]
pub struct ControllerTrackingHandle {
    shared: Arc<Mutex<Shared>>,
}

impl ControllerTrackingHandle {
    /// Which hand the controller is made for, if known.
    pub fn hand(&self) -> Option<Hand> {
        lock(&self.shared).hand
    }

    /// Everything the controller last reported.
    pub fn state(&self) -> ControllerState {
        lock(&self.shared).state
    }

    /// Counters.
    pub fn stats(&self) -> ControllerTrackingStats {
        lock(&self.shared).stats.clone()
    }

    /// The orientation predicted for `at`.
    pub fn predict(&self, at: Instant) -> Option<Quat> {
        let shared = lock(&self.shared);
        shared.state.motion.map(|s| s.predict(at, shared.max_prediction))
    }

    /// The pose predicted for `at`, with the stand-in position for a head at
    /// `head` (the head pose the application uses for the same moment).
    pub fn predict_pose(&self, at: Instant, head: &Pose) -> Option<ControllerPose> {
        let shared = lock(&self.shared);
        let motion = shared.state.motion?;
        let orientation = motion.predict(at, shared.max_prediction);
        Some(ControllerPose {
            orientation,
            position: shared.placeholder.position(shared.hand, head, orientation),
            position_tracked: false,
            angular_velocity: motion.angular_velocity,
        })
    }

    /// Sets the total gyroscope bias correction taught to this controller's orientation
    /// filter from elsewhere (rad/s, controller frame): by its LED poses, which see the
    /// bias about the vertical that the filter learns only at rest. Only the change since
    /// the last call is applied (to the bias, never to the orientation itself): the
    /// heading's rate changes, the heading does not jump.
    pub fn set_gyro_bias_correction(&self, total: Vec3) {
        if total.is_finite() {
            lock(&self.shared).bias_correction = total;
        }
    }

    /// Makes the controller's current heading the new "straight ahead": yaw
    /// becomes zero, pitch and roll are kept.
    pub fn recenter(&self) {
        let mut shared = lock(&self.shared);
        let (yaw, _, _) = shared.raw_orientation.to_euler(EulerRot::YXZ);
        let offset = Quat::from_rotation_y(-yaw);
        shared.yaw_offset = offset;
        let raw = shared.raw_orientation;
        if let Some(motion) = shared.state.motion.as_mut() {
            motion.orientation = (offset * raw).normalize();
        }
    }
}

impl OrientationPredictor for ControllerTrackingHandle {
    fn predict_orientation(&self, at: Instant) -> Option<Quat> {
        self.predict(at)
    }
}

/// Owns a controller on a thread of its own and tracks its orientation and
/// input.
///
/// The thread opens the controller, reads its calibration, starts it and then
/// processes its reports until the service is stopped or dropped, when it
/// calls [`Controller::stop`].
pub struct ControllerTrackingService {
    handle: ControllerTrackingHandle,
    stop: Sender<()>,
    thread: Option<JoinHandle<HmdResult<()>>>,
    calibration: ControllerCalibration,
    model_name: String,
}

impl ControllerTrackingService {
    /// Starts tracking. `open` runs on the tracking thread and returns the
    /// controller; this call returns once the controller is open, its
    /// calibration read and its reports started.
    pub fn start<C, F>(open: F, config: ControllerTrackingConfig) -> HmdResult<Self>
    where
        C: Controller + 'static,
        F: FnOnce() -> HmdResult<C> + Send + 'static,
    {
        let shared = Arc::new(Mutex::new(Shared {
            hand: None,
            state: ControllerState::default(),
            yaw_offset: Quat::IDENTITY,
            raw_orientation: Quat::IDENTITY,
            stats: ControllerTrackingStats::default(),
            max_prediction: config.max_prediction,
            placeholder: config.placeholder,
            bias_correction: Vec3::ZERO,
        }));
        let (ready_tx, ready_rx) = mpsc::channel::<HmdResult<(String, ControllerCalibration)>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread_shared = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("hmd-controller".into())
            .spawn(move || {
                let mut controller = match open().and_then(|mut c| {
                    let calibration = c.read_calibration()?;
                    c.start()?;
                    Ok((c, calibration))
                }) {
                    Ok((c, calibration)) => {
                        lock(&thread_shared).hand = c.hand();
                        let _ = ready_tx.send(Ok((c.model_name().to_string(), calibration)));
                        c
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return Ok(());
                    }
                };
                let result = run(&mut controller, &config, &thread_shared, &stop_rx);
                let stopped = controller.stop();
                let result = result.and(stopped);
                if let Err(e) = &result {
                    lock(&thread_shared).stats.error = Some(e.to_string());
                }
                result
            })
            .map_err(HmdError::Io)?;
        let (model_name, calibration) = match ready_rx.recv() {
            Ok(Ok(ready)) => ready,
            Ok(Err(e)) => {
                let _ = thread.join();
                return Err(e);
            }
            Err(_) => {
                let _ = thread.join();
                return Err(HmdError::InvalidState(
                    "the controller thread ended during start-up".into(),
                ));
            }
        };
        Ok(Self {
            handle: ControllerTrackingHandle { shared },
            stop: stop_tx,
            thread: Some(thread),
            calibration,
            model_name,
        })
    }

    /// A clonable handle for asking for poses and input from other threads.
    pub fn handle(&self) -> ControllerTrackingHandle {
        self.handle.clone()
    }

    /// The controller's factory calibration.
    pub fn calibration(&self) -> &ControllerCalibration {
        &self.calibration
    }

    /// The controller's model name.
    pub fn model_name(&self) -> &str {
        &self.model_name
    }

    /// Stops the thread, ends the session with the controller and reports the
    /// error that stopped tracking early, if one did.
    pub fn stop(mut self) -> HmdResult<()> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> HmdResult<()> {
        let _ = self.stop.send(());
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(result)) => result,
            Some(Err(_)) => Err(HmdError::InvalidState("the controller thread panicked".into())),
            None => Ok(()),
        }
    }
}

impl Drop for ControllerTrackingService {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

fn run<C: Controller>(
    controller: &mut C,
    config: &ControllerTrackingConfig,
    shared: &Mutex<Shared>,
    stop: &Receiver<()>,
) -> HmdResult<()> {
    let epoch = Instant::now();
    let mut filter = OrientationFilter::new(config.filter);
    let mut clock = ClockMapping::default();
    let mut events = Vec::new();
    let velocity_samples = config.velocity_samples.max(1);
    let mut recent_gyro: Vec<Vec3> = Vec::with_capacity(velocity_samples);
    let mut rate_window_start = Instant::now();
    let mut rate_window_samples = 0u64;
    let mut bias_applied = Vec3::ZERO;
    loop {
        match stop.try_recv() {
            Ok(()) | Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        events.clear();
        controller.poll_events(config.poll_timeout, &mut events)?;
        let taught = lock(shared).bias_correction;
        if taught != bias_applied {
            filter.add_gyro_bias(taught - bias_applied);
            bias_applied = taught;
        }
        let received = Instant::now();
        let mut newest: Option<ImuSample> = None;
        let mut input = None;
        let mut battery = None;
        let (mut samples, mut changes, mut status, mut unknown) = (0u64, 0u64, 0u64, 0u64);
        for event in &events {
            match event {
                ControllerEvent::Imu(sample) => {
                    filter.update(sample);
                    samples += 1;
                    if recent_gyro.len() == velocity_samples {
                        recent_gyro.remove(0);
                    }
                    recent_gyro.push(sample.gyro);
                    newest = Some(*sample);
                }
                ControllerEvent::Input(state) => {
                    input = Some(*state);
                    changes += 1;
                }
                ControllerEvent::Battery(level) => battery = Some(*level),
                ControllerEvent::Status { .. } => status += 1,
                ControllerEvent::Unknown { .. } => unknown += 1,
            }
        }
        rate_window_samples += samples;
        let mut shared = lock(shared);
        shared.stats.samples += samples;
        shared.stats.input_changes += changes;
        shared.stats.status_reports += status;
        shared.stats.unknown_reports += unknown;
        if input.is_some() {
            shared.state.input = input;
            shared.state.input_changed = Some(received);
        }
        if battery.is_some() {
            shared.state.battery = battery;
        }
        let window = rate_window_start.elapsed();
        if window >= Duration::from_secs(1) {
            shared.stats.sample_rate_hz = rate_window_samples as f64 / window.as_secs_f64();
            rate_window_samples = 0;
            rate_window_start = Instant::now();
        }
        let Some(sample) = newest else { continue };
        if !filter.is_initialized() {
            continue;
        }
        let host_ns = (received - epoch).as_nanos() as i64;
        let offset = clock.update(host_ns, sample.timestamp_ns as i64);
        shared.stats.clock_offset_ns = Some(offset);
        let sample_host_ns = sample.timestamp_ns as i64 + offset;
        let sample_time = if sample_host_ns >= 0 {
            epoch + Duration::from_nanos(sample_host_ns as u64)
        } else {
            epoch
        };
        let mean_gyro = recent_gyro.iter().copied().sum::<Vec3>() / recent_gyro.len() as f32;
        let raw = filter.orientation();
        shared.raw_orientation = raw;
        shared.state.motion = Some(TrackedState {
            orientation: (shared.yaw_offset * raw).normalize(),
            angular_velocity: mean_gyro - filter.gyro_bias(),
            sample_time,
            sample_timestamp_ns: sample.timestamp_ns,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{ButtonSet, ControllerButton};
    use crate::tracking::{SyntheticHeadset, yaw_pitch_roll};
    use glam::Vec2;
    use std::f32::consts::FRAC_PI_2;
    use std::sync::atomic::{AtomicBool, Ordering};

    type Motion = Box<dyn Fn(f64) -> Quat + Send>;

    /// A controller that plays back a scripted motion at 500 Hz in real time
    /// and scripted input and battery events.
    struct ScriptedController {
        motion: Motion,
        script: Vec<(Duration, ControllerEvent)>,
        started: Option<Instant>,
        next_sample: u64,
        stopped: Arc<AtomicBool>,
    }

    impl Controller for ScriptedController {
        fn model_name(&self) -> &str {
            "scripted controller"
        }

        fn hand(&self) -> Option<Hand> {
            Some(Hand::Left)
        }

        fn read_calibration(&mut self) -> HmdResult<ControllerCalibration> {
            Ok(ControllerCalibration::default())
        }

        fn start(&mut self) -> HmdResult<()> {
            self.started = Some(Instant::now());
            Ok(())
        }

        fn poll_events(&mut self, timeout: Duration, events: &mut Vec<ControllerEvent>) -> HmdResult<usize> {
            std::thread::sleep(timeout.min(Duration::from_millis(2)));
            let elapsed = self.started.map_or(Duration::ZERO, |s| s.elapsed());
            let before = events.len();
            while self.script.first().is_some_and(|(t, _)| *t <= elapsed) {
                events.push(self.script.remove(0).1);
            }
            while self.next_sample as f64 * 0.002 <= elapsed.as_secs_f64() {
                let t = self.next_sample as f64 * 0.002;
                events.push(ControllerEvent::Imu(SyntheticHeadset::sample_at(&*self.motion, t)));
                self.next_sample += 1;
            }
            Ok(events.len() - before)
        }

        fn stop(&mut self) -> HmdResult<()> {
            self.stopped.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn placeholder_positions_follow_the_head_heading() {
        let head = Pose::new(Quat::from_rotation_y(FRAC_PI_2), Vec3::new(0.0, 1.6, 0.0));
        let fixed = PlaceholderPosition::FixedOffset { right_hand_offset: Vec3::new(0.2, -0.5, -0.4) };
        // The head turned left by 90 degrees: "right" is now -Z, "forward" -X.
        let right = fixed.position(Some(Hand::Right), &head, Quat::IDENTITY);
        assert!((right - Vec3::new(-0.4, 1.1, -0.2)).length() < 1e-5, "{right}");
        let left = fixed.position(Some(Hand::Left), &head, Quat::IDENTITY);
        assert!((left - Vec3::new(-0.4, 1.1, 0.2)).length() < 1e-5, "{left}");
        // Head pitch does not move the hands.
        let nodding = Pose::new(Quat::from_rotation_y(FRAC_PI_2) * Quat::from_rotation_x(-0.5), head.position);
        assert!((fixed.position(Some(Hand::Right), &nodding, Quat::IDENTITY) - right).length() < 1e-5);

        // Elbow model: pointing the controller up raises the hand, up to the pitch limit.
        let elbow = PlaceholderPosition::Elbow { right_elbow_offset: Vec3::new(0.2, -0.5, 0.0), forearm_length: 0.4 };
        let level = Pose::new(Quat::IDENTITY, Vec3::ZERO);
        let forward = elbow.position(Some(Hand::Right), &level, Quat::IDENTITY);
        assert!((forward - Vec3::new(0.2, -0.5, -0.4)).length() < 1e-5, "{forward}");
        let up = elbow.position(Some(Hand::Right), &level, Quat::from_rotation_x(FRAC_PI_2));
        let limit = *ELBOW_PITCH_RANGE.end();
        assert!((up - Vec3::new(0.2, -0.5 + 0.4 * limit.sin(), -0.4 * limit.cos())).length() < 1e-5, "{up}");
        // An unknown hand is centred.
        assert!(elbow.position(None, &level, Quat::IDENTITY).x.abs() < 1e-6);
    }

    #[test]
    fn the_stand_in_hand_stays_in_front_whatever_the_controller_heading() {
        // The live bug: a controller whose (unaligned) heading points backwards was drawn
        // behind the wearer's knees. Every heading and pitch must keep the hand in front,
        // on its own side, between waist and chest height.
        let model = PlaceholderPosition::default();
        for head_yaw in [0.0f32, 1.3, -2.5] {
            let head = Pose::new(Quat::from_rotation_y(head_yaw) * Quat::from_rotation_x(-0.3), Vec3::new(0.1, 1.6, -0.2));
            let to_body = Quat::from_rotation_y(-head_yaw);
            for yaw_deg in (-180..180).step_by(15) {
                for pitch_deg in (-90..=90).step_by(15) {
                    let q = Quat::from_euler(EulerRot::YXZ, (yaw_deg as f32).to_radians(), (pitch_deg as f32).to_radians(), 0.4);
                    for hand in [Hand::Left, Hand::Right] {
                        let p = to_body * (model.position(Some(hand), &head, q) - head.position);
                        assert!(p.z < -0.15, "{hand:?} at yaw {yaw_deg} pitch {pitch_deg}: {p} not in front");
                        assert!(p.x * hand.side() > 0.0, "{hand:?} at yaw {yaw_deg} pitch {pitch_deg}: {p} on the wrong side");
                        assert!(p.y > -0.8 && p.y < -0.15, "{hand:?} at yaw {yaw_deg} pitch {pitch_deg}: {p} at a bad height");
                    }
                }
            }
        }
    }

    #[test]
    fn service_tracks_orientation_and_input() {
        // At rest for 0.3 s, then turning about +Y at 90 degrees per second.
        let motion: Motion = Box::new(|t: f64| Quat::from_rotation_y(FRAC_PI_2 * (t - 0.3).max(0.0) as f32));
        let pressed = ControllerInput {
            buttons: ButtonSet::EMPTY.with(ControllerButton::Menu, true),
            trigger: 0.75,
            thumbstick: Vec2::new(0.0, 1.0),
            ..Default::default()
        };
        let ms = Duration::from_millis;
        let script = vec![
            (ms(50), ControllerEvent::Battery(BatteryLevel { raw: 80, percent: Some(80) })),
            (ms(100), ControllerEvent::Input(pressed)),
            (ms(120), ControllerEvent::Unknown { report: vec![0x99, 1, 2] }),
        ];
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stopped);
        let service = ControllerTrackingService::start(
            move || Ok(ScriptedController { motion, script, started: None, next_sample: 0, stopped: flag }),
            ControllerTrackingConfig::default(),
        )
        .unwrap();
        assert_eq!(service.model_name(), "scripted controller");
        let handle = service.handle();
        std::thread::sleep(ms(700));
        assert_eq!(handle.hand(), Some(Hand::Left));
        let state = handle.state();
        assert_eq!(state.input, Some(pressed));
        assert_eq!(state.battery.unwrap().percent, Some(80));
        let motion = state.motion.unwrap();
        assert!((motion.angular_velocity.y - FRAC_PI_2).abs() < 0.02, "{}", motion.angular_velocity);
        let stats = handle.stats();
        assert_eq!((stats.input_changes, stats.unknown_reports), (1, 1));
        assert!(stats.samples > 250, "{stats:?}");

        // Prediction extrapolates the turn.
        let yaw = yaw_pitch_roll(motion.orientation).yaw;
        let ahead = handle.predict(motion.sample_time + ms(20)).unwrap();
        assert!((yaw_pitch_roll(ahead).yaw - yaw - FRAC_PI_2 * 0.02).abs() < 0.003);

        // The pose has a stand-in position, flagged as not tracked.
        let pose = handle.predict_pose(motion.sample_time, &Pose::IDENTITY).unwrap();
        assert!(!pose.position_tracked);
        assert!(pose.position.x < 0.0, "left hand on the left: {}", pose.position);

        handle.recenter();
        assert!(yaw_pitch_roll(handle.state().motion.unwrap().orientation).yaw.abs() < 0.03);
        service.stop().unwrap();
        assert!(stopped.load(Ordering::SeqCst), "the controller was stopped");
    }

    #[test]
    fn start_up_errors_are_reported() {
        let result = ControllerTrackingService::start(
            || -> HmdResult<ScriptedController> { Err(HmdError::NotFound("no controller".into())) },
            ControllerTrackingConfig::default(),
        );
        assert!(matches!(result, Err(HmdError::NotFound(_))));
    }
}
