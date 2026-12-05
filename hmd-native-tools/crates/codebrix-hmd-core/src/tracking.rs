//! Head-rotation tracking on its own thread, with prediction.
//!
//! [`TrackingService`] owns a [`Headset`] on a thread of its own, feeds every
//! motion sample into an [`OrientationFilter`] as it arrives (at the sensor's
//! rate) and publishes the newest orientation together with the angular
//! velocity. A render loop asks a [`TrackingHandle`] for the orientation
//! predicted for a given moment (normally the moment the frame's light leaves
//! the panel); the prediction extrapolates with the current angular
//! velocity. It also keeps what the headset last said about being worn and
//! about its lens separation ([`HeadsetState`]).
//!
//! Device timestamps are mapped onto the host clock with the lower envelope
//! of `host receive time - device timestamp` (transport delays only ever add
//! to it), so a sample's host time is its true time plus the smallest delay
//! seen, not plus each report's random delay. The envelope follows a lower
//! reading at once and creeps up by 0.2 % of the difference towards each
//! higher one, so it can follow a device clock that runs slower than the
//! host's (the private `ClockMapping`).
//!
//! [`SyntheticHeadset`] is a [`Headset`] that plays back a scripted motion
//! in real time, so the whole path (driver thread, filter, prediction,
//! rendering) can be exercised without anyone wearing the headset.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use glam::{EulerRot, Quat, Vec3};

use crate::calibration::HeadsetCalibration;
use crate::error::{HmdError, HmdResult};
use crate::headset::{Headset, HeadsetButton, HeadsetEvent};
use crate::imu::{ImuSample, STANDARD_GRAVITY};
use crate::lens::LensSeparation;
use crate::orientation::{OrientationFilter, OrientationFilterConfig, YawPitchRoll};

/// Something that can say which way the head will be facing at a given
/// moment.
pub trait OrientationPredictor: Send + Sync {
    /// The head orientation (head frame to world) predicted for `at`, or
    /// `None` if nothing is known yet.
    fn predict_orientation(&self, at: Instant) -> Option<Quat>;
}

impl<F> OrientationPredictor for F
where
    F: Fn(Instant) -> Option<Quat> + Send + Sync,
{
    fn predict_orientation(&self, at: Instant) -> Option<Quat> {
        self(at)
    }
}

/// Settings of a [`TrackingService`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackingConfig {
    /// Orientation filter tuning.
    pub filter: OrientationFilterConfig,
    /// Predictions further ahead than this (or further back) are clamped.
    pub max_prediction: Duration,
    /// How long one wait for input may take on the tracking thread (bounds
    /// how quickly commands and stop requests are noticed).
    pub poll_timeout: Duration,
    /// Number of newest gyroscope samples averaged for the angular velocity
    /// used in prediction.
    pub velocity_samples: usize,
    /// How long the wear sensor must have said "not worn" before "worn"
    /// counts as putting the headset on ([`HeadsetState::put_on_count`]), so
    /// a flickering sensor does not count.
    pub put_on_min_off: Duration,
}

impl Default for TrackingConfig {
    fn default() -> Self {
        Self {
            filter: OrientationFilterConfig::default(),
            max_prediction: Duration::from_millis(100),
            poll_timeout: Duration::from_millis(5),
            velocity_samples: 4,
            put_on_min_off: Duration::from_secs(2),
        }
    }
}

/// The newest tracked state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackedState {
    /// Head orientation (head frame to world, world +Y up) at `sample_time`,
    /// with the recentring offset applied.
    pub orientation: Quat,
    /// Angular velocity in the head frame, rad/s (gyroscope bias removed).
    pub angular_velocity: Vec3,
    /// Host time the newest sample was taken.
    pub sample_time: Instant,
    /// The same sample's timestamp on the device's own clock, nanoseconds
    /// (with `sample_time` it relates the two clocks: a device time `t`
    /// is host time `sample_time + (t - sample_timestamp_ns)`).
    pub sample_timestamp_ns: u64,
}

impl TrackedState {
    /// The orientation extrapolated to `at` with the angular velocity, the
    /// time difference clamped to `max` either way.
    pub fn predict(&self, at: Instant, max: Duration) -> Quat {
        let dt = if at >= self.sample_time {
            (at - self.sample_time).min(max).as_secs_f32()
        } else {
            -(self.sample_time - at).min(max).as_secs_f32()
        };
        (self.orientation * Quat::from_scaled_axis(self.angular_velocity * dt)).normalize()
    }

    /// The orientation as yaw, pitch and roll.
    pub fn yaw_pitch_roll(&self) -> YawPitchRoll {
        yaw_pitch_roll(self.orientation)
    }
}

/// Yaw, pitch and roll of an orientation (the convention of
/// [`YawPitchRoll`]).
pub fn yaw_pitch_roll(orientation: Quat) -> YawPitchRoll {
    let (yaw, pitch, roll) = orientation.to_euler(EulerRot::YXZ);
    YawPitchRoll { yaw, pitch, roll }
}

/// Counters of a [`TrackingService`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackingStats {
    /// Motion samples received in total.
    pub samples: u64,
    /// Motion samples per second over the last complete second.
    pub sample_rate_hz: f64,
    /// Newest proximity reading (is something close to the sensor?).
    pub proximity: Option<bool>,
    /// The error that stopped the tracking thread, if it stopped.
    pub error: Option<String>,
    /// The clock mapping in use, nanoseconds: the lower envelope of `host receive
    /// time - device timestamp`, host time counted from the start of the tracking
    /// thread (so only differences between readings mean anything). It follows a
    /// lower reading at once and creeps up slowly towards higher ones (see the
    /// module documentation).
    pub clock_offset_ns: Option<i64>,
    /// How many times a headset button has been pressed. On the Samsung HMD Odyssey
    /// the only buttons are the two volume buttons; `codebrix-hmd-runtime` turns their
    /// presses into volume events for the application.
    pub button_presses: u64,
    /// How many of those presses were of the volume-up button.
    pub volume_up_presses: u64,
    /// How many of those presses were of the volume-down button.
    pub volume_down_presses: u64,
}

/// What the headset last reported about being worn and about its lens
/// separation. Headsets report these only when they change, so both are
/// unknown (`None`) until the first change after the start.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HeadsetState {
    /// Whether the wear (proximity) sensor last said the headset is worn.
    pub worn: Option<bool>,
    /// When the wear sensor last changed (host time it was received).
    pub worn_changed: Option<Instant>,
    /// How many times the headset has been put on: the wear sensor said
    /// "worn" after saying "not worn" for at least
    /// [`TrackingConfig::put_on_min_off`]. Before the sensor's first report
    /// the headset counts as not worn since the service started (the sensor
    /// reports only changes, and a session normally starts with the headset
    /// off the head), so the first "worn" also counts if it comes that long
    /// after the start.
    pub put_on_count: u64,
    /// The newest lens-separation reading (where the lenses physically are).
    pub lens_separation: Option<LensSeparation>,
}

/// Turns wear-sensor readings into "put on" moments.
#[derive(Debug)]
struct WearTracker {
    worn: Option<bool>,
    off_since: Instant,
}

impl WearTracker {
    fn new(start: Instant) -> Self {
        Self { worn: None, off_since: start }
    }

    /// Takes a reading; returns whether it counts as putting the headset on.
    fn update(&mut self, worn: bool, at: Instant, min_off: Duration) -> bool {
        let put_on = worn && self.worn != Some(true) && at.saturating_duration_since(self.off_since) >= min_off;
        if !worn && self.worn != Some(false) {
            self.off_since = at;
        }
        self.worn = Some(worn);
        put_on
    }
}

#[derive(Debug)]
struct Shared {
    state: Option<TrackedState>,
    headset: HeadsetState,
    /// Applied on the left of the filter's orientation (recentring).
    yaw_offset: Quat,
    /// Filter orientation without the offset, for recentring.
    raw_orientation: Quat,
    /// A gyroscope bias estimate handed over by
    /// [`TrackingHandle::suggest_gyro_bias`], not yet applied.
    suggested_bias: Option<Vec3>,
    stats: TrackingStats,
    max_prediction: Duration,
}

/// A cheap, clonable view of a running [`TrackingService`].
#[derive(Debug, Clone)]
pub struct TrackingHandle {
    shared: Arc<Mutex<Shared>>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // A panic on the tracking thread cannot leave `Shared` half-updated in a
    // harmful way (every field is replaced whole), so poisoning is ignored.
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

impl TrackingHandle {
    /// The newest tracked state, if any sample has been processed.
    pub fn latest(&self) -> Option<TrackedState> {
        lock(&self.shared).state
    }

    /// The orientation predicted for `at`.
    pub fn predict(&self, at: Instant) -> Option<Quat> {
        let shared = lock(&self.shared);
        shared.state.map(|s| s.predict(at, shared.max_prediction))
    }

    /// Makes the current heading the new "straight ahead": yaw becomes zero,
    /// pitch and roll are kept.
    pub fn recenter(&self) {
        let mut shared = lock(&self.shared);
        let (yaw, _, _) = shared.raw_orientation.to_euler(EulerRot::YXZ);
        let offset = Quat::from_rotation_y(-yaw);
        shared.yaw_offset = offset;
        let raw = shared.raw_orientation;
        if let Some(state) = shared.state.as_mut() {
            state.orientation = (offset * raw).normalize();
        }
    }

    /// Hands over a gyroscope bias estimate from elsewhere (rad/s, in the
    /// headset frame of the motion samples), typically from a
    /// visual-inertial tracker while it tracks well: the orientation filter
    /// takes it over with its next samples (see
    /// [`OrientationFilter::set_gyro_bias`](crate::OrientationFilter::set_gyro_bias)).
    /// Without it, the bias about the vertical axis is only learned while
    /// the headset rests, and the heading drifts by what is left of it.
    pub fn suggest_gyro_bias(&self, bias: Vec3) {
        lock(&self.shared).suggested_bias = Some(bias);
    }

    /// Counters.
    pub fn stats(&self) -> TrackingStats {
        lock(&self.shared).stats.clone()
    }

    /// Wear state and lens separation, as last reported by the headset.
    pub fn headset_state(&self) -> HeadsetState {
        lock(&self.shared).headset
    }
}

impl OrientationPredictor for TrackingHandle {
    fn predict_orientation(&self, at: Instant) -> Option<Quat> {
        self.predict(at)
    }
}

enum Command {
    ScreensOn(bool, Sender<HmdResult<()>>),
}

/// Owns a headset on a thread of its own and tracks its orientation.
///
/// The thread opens the headset, reads its calibration, starts the motion
/// sensors and then processes samples until the service is stopped or
/// dropped.
pub struct TrackingService {
    handle: TrackingHandle,
    commands: Sender<Command>,
    stop: Sender<()>,
    thread: Option<JoinHandle<HmdResult<()>>>,
    calibration: HeadsetCalibration,
    model_name: String,
}

impl TrackingService {
    /// Starts tracking. `open` runs on the tracking thread and returns the
    /// headset; this call returns once the headset is open, its calibration
    /// read and its sensors started.
    pub fn start<H, F>(open: F, config: TrackingConfig) -> HmdResult<Self>
    where
        H: Headset + 'static,
        F: FnOnce() -> HmdResult<H> + Send + 'static,
    {
        let shared = Arc::new(Mutex::new(Shared {
            state: None,
            headset: HeadsetState::default(),
            yaw_offset: Quat::IDENTITY,
            raw_orientation: Quat::IDENTITY,
            suggested_bias: None,
            stats: TrackingStats::default(),
            max_prediction: config.max_prediction,
        }));
        let (ready_tx, ready_rx) = mpsc::channel::<HmdResult<(String, HeadsetCalibration)>>();
        let (command_tx, command_rx) = mpsc::channel::<Command>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread_shared = Arc::clone(&shared);
        // Thread names stay within Linux's 15 bytes (the kernel keeps no more; tools find threads
        // by name in /proc/self/task/*/comm, see codebrix-hmd-tracking's cpu.rs), so the name
        // does not carry the crate's longer prefix.
        let thread = std::thread::Builder::new()
            .name("hmd-tracking".into())
            .spawn(move || {
                let mut headset = match open().and_then(|mut h| {
                    let calibration = h.read_calibration()?;
                    h.start_sensors()?;
                    Ok((h, calibration))
                }) {
                    Ok((h, calibration)) => {
                        let _ = ready_tx.send(Ok((h.model_name().to_string(), calibration)));
                        h
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return Ok(());
                    }
                };
                let result = run(&mut headset, &config, &thread_shared, &command_rx, &stop_rx);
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
                return Err(HmdError::InvalidState("the tracking thread ended during start-up".into()));
            }
        };
        Ok(Self {
            handle: TrackingHandle { shared },
            commands: command_tx,
            stop: stop_tx,
            thread: Some(thread),
            calibration,
            model_name,
        })
    }

    /// A clonable handle for asking for orientations from other threads.
    pub fn handle(&self) -> TrackingHandle {
        self.handle.clone()
    }

    /// The headset's factory calibration.
    pub fn calibration(&self) -> &HeadsetCalibration {
        &self.calibration
    }

    /// The headset's model name.
    pub fn model_name(&self) -> &str {
        &self.model_name
    }

    /// Asks the headset (on the tracking thread) to switch its screens on or
    /// off, and waits up to five seconds for the answer. Whether the command
    /// does anything depends on the model (see [`Headset::set_screens_on`]).
    pub fn set_screens_on(&self, on: bool) -> HmdResult<()> {
        let (tx, rx) = mpsc::channel();
        self.commands
            .send(Command::ScreensOn(on, tx))
            .map_err(|_| HmdError::InvalidState("the tracking thread has stopped".into()))?;
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(result) => result,
            Err(_) => Err(HmdError::Timeout("the screen command got no answer from the tracking thread".into())),
        }
    }

    /// Stops the thread, closes the headset and reports the error that
    /// stopped tracking early, if one did.
    pub fn stop(mut self) -> HmdResult<()> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> HmdResult<()> {
        let _ = self.stop.send(());
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(result)) => result,
            Some(Err(_)) => Err(HmdError::InvalidState("the tracking thread panicked".into())),
            None => Ok(()),
        }
    }
}

impl Drop for TrackingService {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Lower envelope of `host - device` time offsets, slowly creeping upwards so
/// it follows a drift between the two clocks.
#[derive(Debug, Default)]
pub(crate) struct ClockMapping {
    offset_ns: Option<i64>,
}

impl ClockMapping {
    /// Fraction of a positive residual taken per update (chosen; not derived from
    /// a measurement): one delivery 1 ms late moves the envelope by 2 us, while many
    /// updates a second still follow a drift of a few parts per million.
    const CREEP: f64 = 0.002;

    pub(crate) fn update(&mut self, host_ns: i64, device_ns: i64) -> i64 {
        let measured = host_ns - device_ns;
        let offset = match self.offset_ns {
            None => measured,
            Some(o) if measured < o => measured,
            Some(o) => o + ((measured - o) as f64 * Self::CREEP) as i64,
        };
        self.offset_ns = Some(offset);
        offset
    }
}

fn run<H: Headset>(
    headset: &mut H,
    config: &TrackingConfig,
    shared: &Mutex<Shared>,
    commands: &Receiver<Command>,
    stop: &Receiver<()>,
) -> HmdResult<()> {
    let epoch = Instant::now();
    let mut filter = OrientationFilter::new(config.filter);
    let mut clock = ClockMapping::default();
    let mut events = Vec::new();
    let mut recent_gyro: Vec<Vec3> = Vec::with_capacity(config.velocity_samples.max(1));
    let mut rate_window_start = Instant::now();
    let mut rate_window_samples = 0u64;
    let lens_scale = headset.lens_separation_scale();
    let mut wear = WearTracker::new(epoch);
    loop {
        match stop.try_recv() {
            Ok(()) | Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::ScreensOn(on, reply) => {
                    let _ = reply.send(headset.set_screens_on(on));
                }
            }
        }
        events.clear();
        headset.poll_events(config.poll_timeout, &mut events)?;
        let received = Instant::now();
        let mut newest: Option<ImuSample> = None;
        let mut proximity = None;
        let mut put_ons = 0u64;
        let mut lens_separation = None;
        let mut presses = 0u64;
        let mut volume = [0u64; 2];
        let mut count = 0u64;
        for event in &events {
            match event {
                HeadsetEvent::Imu(sample) => {
                    filter.update(sample);
                    count += 1;
                    if recent_gyro.len() == config.velocity_samples.max(1) {
                        recent_gyro.remove(0);
                    }
                    recent_gyro.push(sample.gyro);
                    newest = Some(*sample);
                }
                HeadsetEvent::Proximity { near, .. } => {
                    proximity = Some(*near);
                    put_ons += u64::from(wear.update(*near, received, config.put_on_min_off));
                }
                HeadsetEvent::Ipd { raw } => {
                    lens_separation = Some(LensSeparation {
                        raw: *raw,
                        metres: lens_scale.map(|s| s.metres(*raw)),
                        received,
                    })
                }
                HeadsetEvent::Button { pressed: true, button } => {
                    presses += 1;
                    volume[usize::from(*button == HeadsetButton::VolumeDown)] += 1;
                }
                _ => {}
            }
        }
        rate_window_samples += count;
        let mut shared = lock(shared);
        if let Some(bias) = shared.suggested_bias.take() {
            filter.set_gyro_bias(bias);
        }
        shared.stats.samples += count;
        shared.stats.button_presses += presses;
        shared.stats.volume_up_presses += volume[0];
        shared.stats.volume_down_presses += volume[1];
        if proximity.is_some() {
            if shared.headset.worn != proximity {
                shared.headset.worn_changed = Some(received);
            }
            shared.stats.proximity = proximity;
            shared.headset.worn = proximity;
        }
        shared.headset.put_on_count += put_ons;
        if lens_separation.is_some() {
            shared.headset.lens_separation = lens_separation;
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
        shared.state = Some(TrackedState {
            orientation: (shared.yaw_offset * raw).normalize(),
            angular_velocity: mean_gyro - filter.gyro_bias(),
            sample_time,
            sample_timestamp_ns: sample.timestamp_ns,
        });
    }
}

/// A scripted head motion: the orientation (head to world) at a time in
/// seconds since the motion started.
pub type MotionScript = Box<dyn Fn(f64) -> Quat + Send>;

/// A [`Headset`] that plays a scripted motion back in real time, producing
/// the gyroscope and accelerometer samples a real headset following that
/// motion would produce (at 1000 Hz, in reports of four samples).
pub struct SyntheticHeadset {
    script: MotionScript,
    calibration: HeadsetCalibration,
    started: Option<Instant>,
    next_sample: u64,
    rate_hz: f64,
    samples_per_report: u64,
}

impl SyntheticHeadset {
    /// A synthetic headset with the given calibration that follows `script`
    /// from the moment its sensors are started.
    pub fn new(calibration: HeadsetCalibration, script: MotionScript) -> Self {
        Self { script, calibration, started: None, next_sample: 0, rate_hz: 1000.0, samples_per_report: 4 }
    }

    /// The motion sample a perfect sensor would report at `t` seconds.
    pub fn sample_at(script: &dyn Fn(f64) -> Quat, t: f64) -> ImuSample {
        let h = 1e-4;
        let q0 = script(t);
        let q1 = script(t + h);
        let gyro = (q0.inverse() * q1).normalize().to_scaled_axis() / h as f32;
        let accel = q0.inverse() * Vec3::new(0.0, STANDARD_GRAVITY, 0.0);
        ImuSample { timestamp_ns: (t * 1e9).round() as u64, accel, gyro }
    }
}

impl Headset for SyntheticHeadset {
    fn model_name(&self) -> &str {
        "synthetic headset"
    }

    fn read_calibration(&mut self) -> HmdResult<HeadsetCalibration> {
        Ok(self.calibration.clone())
    }

    fn start_sensors(&mut self) -> HmdResult<()> {
        self.started = Some(Instant::now());
        self.next_sample = 0;
        Ok(())
    }

    fn poll_events(&mut self, timeout: Duration, events: &mut Vec<HeadsetEvent>) -> HmdResult<usize> {
        let Some(started) = self.started else {
            return Err(HmdError::InvalidState("sensors not started".into()));
        };
        let period = 1.0 / self.rate_hz;
        // The next report is complete when its last sample is due.
        let report_end = (self.next_sample + self.samples_per_report - 1) as f64 * period;
        let due = started + Duration::from_secs_f64(report_end);
        let now = Instant::now();
        if due > now {
            let wait = due - now;
            if wait > timeout {
                std::thread::sleep(timeout);
                return Ok(0);
            }
            std::thread::sleep(wait);
        }
        let elapsed = started.elapsed().as_secs_f64();
        let mut added = 0;
        while (self.next_sample + self.samples_per_report - 1) as f64 * period <= elapsed {
            for _ in 0..self.samples_per_report {
                let t = self.next_sample as f64 * period;
                events.push(HeadsetEvent::Imu(Self::sample_at(&*self.script, t)));
                self.next_sample += 1;
                added += 1;
            }
        }
        Ok(added)
    }

    fn set_screens_on(&mut self, _on: bool) -> HmdResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lens::LensSeparationScale;
    use std::f32::consts::FRAC_PI_2;

    fn empty_calibration() -> HeadsetCalibration {
        HeadsetCalibration { identity: Default::default(), displays: vec![], inertial_sensors: vec![], cameras: vec![] }
    }

    #[test]
    fn prediction_extrapolates_with_the_angular_velocity() {
        let now = Instant::now();
        let state = TrackedState {
            orientation: Quat::IDENTITY,
            angular_velocity: Vec3::new(0.0, 1.0, 0.0),
            sample_time: now,
            sample_timestamp_ns: 0,
        };
        let ahead = state.predict(now + Duration::from_millis(20), Duration::from_millis(100));
        assert!((yaw_pitch_roll(ahead).yaw - 0.02).abs() < 1e-5);
        // Clamped to the maximum.
        let far = state.predict(now + Duration::from_secs(1), Duration::from_millis(100));
        assert!((yaw_pitch_roll(far).yaw - 0.1).abs() < 1e-5);
        let behind = state.predict(now - Duration::from_millis(10), Duration::from_millis(100));
        assert!((yaw_pitch_roll(behind).yaw + 0.01).abs() < 1e-5);
    }

    #[test]
    fn body_rates_are_used_in_the_head_frame() {
        // The gyroscope measures in the head frame, so the extrapolated turn
        // is applied on the right of the orientation.
        let now = Instant::now();
        let pitched = Quat::from_rotation_x(FRAC_PI_2);
        let state = TrackedState { orientation: pitched, angular_velocity: Vec3::Y, sample_time: now, sample_timestamp_ns: 0 };
        let q = state.predict(now + Duration::from_millis(50), Duration::from_millis(100));
        let expected = pitched * Quat::from_rotation_y(0.05);
        assert!(q.angle_between(expected) < 1e-5);
    }

    #[test]
    fn clock_mapping_follows_the_lower_envelope() {
        let mut clock = ClockMapping::default();
        assert_eq!(clock.update(1_000_500, 0), 1_000_500);
        assert_eq!(clock.update(1_001_200, 1_000), 1_000_200);
        // A slower delivery barely moves the estimate.
        let o = clock.update(1_005_000, 2_000);
        assert!((1_000_200..1_000_200 + 10).contains(&o), "{o}");
    }

    #[test]
    fn putting_on_counts_only_after_a_while_off() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let min_off = Duration::from_secs(2);
        let mut wear = WearTracker::new(start);
        // Unknown counts as off since the start: worn within 2 s does not count.
        assert!(!wear.update(true, at(1500), min_off));
        // A flicker (off for 300 ms) does not count.
        assert!(!wear.update(false, at(5000), min_off));
        assert!(!wear.update(true, at(5300), min_off));
        // Repeated "worn" readings do not count again.
        assert!(!wear.update(true, at(9000), min_off));
        // Off for 2.5 s, then on: counts once.
        assert!(!wear.update(false, at(10_000), min_off));
        assert!(!wear.update(false, at(11_000), min_off));
        assert!(wear.update(true, at(12_500), min_off));
        assert!(!wear.update(true, at(12_600), min_off));
        // A first reading of "worn" long after the start counts.
        let mut late = WearTracker::new(start);
        assert!(late.update(true, at(3000), min_off));
    }

    /// A headset that only reports wear and lens-separation changes, at
    /// scripted times.
    struct DialHeadset {
        started: Option<Instant>,
        script: Vec<(Duration, HeadsetEvent)>,
    }

    impl Headset for DialHeadset {
        fn model_name(&self) -> &str {
            "dial headset"
        }

        fn read_calibration(&mut self) -> HmdResult<HeadsetCalibration> {
            Ok(empty_calibration())
        }

        fn start_sensors(&mut self) -> HmdResult<()> {
            self.started = Some(Instant::now());
            Ok(())
        }

        fn poll_events(&mut self, timeout: Duration, events: &mut Vec<HeadsetEvent>) -> HmdResult<usize> {
            std::thread::sleep(timeout);
            let elapsed = self.started.map_or(Duration::ZERO, |s| s.elapsed());
            let before = events.len();
            while self.script.first().is_some_and(|(t, _)| *t <= elapsed) {
                events.push(self.script.remove(0).1);
            }
            Ok(events.len() - before)
        }

        fn set_screens_on(&mut self, _on: bool) -> HmdResult<()> {
            Ok(())
        }

        fn lens_separation_scale(&self) -> Option<LensSeparationScale> {
            Some(LensSeparationScale { raw_min: 0, raw_max: 1000, min_metres: 0.060, max_metres: 0.070 })
        }
    }

    #[test]
    fn service_publishes_wear_and_lens_separation() {
        let ms = Duration::from_millis;
        let script = vec![
            (ms(20), HeadsetEvent::Proximity { near: false, raw: 0 }),
            (ms(20), HeadsetEvent::Ipd { raw: 500 }),
            (ms(150), HeadsetEvent::Proximity { near: true, raw: 1 }),
            (ms(150), HeadsetEvent::Ipd { raw: 250 }),
        ];
        let config = TrackingConfig { put_on_min_off: ms(100), ..Default::default() };
        let service = TrackingService::start(move || Ok(DialHeadset { started: None, script }), config).unwrap();
        let handle = service.handle();
        assert_eq!(handle.headset_state().lens_separation, None);
        std::thread::sleep(ms(80));
        let state = handle.headset_state();
        assert_eq!(state.worn, Some(false));
        let lens = state.lens_separation.unwrap();
        assert_eq!(lens.raw, 500);
        assert!((lens.metres.unwrap() - 0.065).abs() < 1e-12);
        std::thread::sleep(ms(150));
        let state = handle.headset_state();
        assert_eq!(state.worn, Some(true));
        assert_eq!(state.put_on_count, 1);
        assert!((state.lens_separation.unwrap().metres.unwrap() - 0.0625).abs() < 1e-12);
        assert_eq!(handle.stats().proximity, Some(true));
        service.stop().unwrap();
    }

    #[test]
    fn synthetic_samples_describe_the_scripted_motion() {
        let script = |t: f64| Quat::from_rotation_y(0.5 * t as f32);
        let s = SyntheticHeadset::sample_at(&script, 1.0);
        assert!((s.gyro - Vec3::new(0.0, 0.5, 0.0)).length() < 1e-3, "{}", s.gyro);
        assert!((s.accel - Vec3::new(0.0, STANDARD_GRAVITY, 0.0)).length() < 1e-4);
        let tilted = |_t: f64| Quat::from_rotation_x(0.3);
        let s = SyntheticHeadset::sample_at(&tilted, 0.0);
        assert!(s.gyro.length() < 1e-4);
        assert!((s.accel - Quat::from_rotation_x(-0.3) * Vec3::Y * STANDARD_GRAVITY).length() < 1e-4);
    }

    /// Runs a scripted yaw sweep through the full service (thread, filter,
    /// clock mapping, prediction) in real time.
    #[test]
    fn service_tracks_a_scripted_yaw_sweep() {
        // At rest for 0.3 s, then turning left at 90 degrees per second.
        let script: MotionScript = Box::new(|t: f64| {
            let turning = (t - 0.3).max(0.0);
            Quat::from_rotation_y(FRAC_PI_2 * turning as f32)
        });
        let service = TrackingService::start(
            move || Ok(SyntheticHeadset::new(empty_calibration(), script)),
            TrackingConfig::default(),
        )
        .unwrap();
        assert_eq!(service.model_name(), "synthetic headset");
        let handle = service.handle();
        std::thread::sleep(Duration::from_millis(800));
        let state = handle.latest().unwrap();
        let elapsed_at_sample = state.sample_time;
        let yaw = state.yaw_pitch_roll().yaw;
        assert!((state.angular_velocity.y - FRAC_PI_2).abs() < 0.01, "{}", state.angular_velocity);
        // Predicting 30 ms ahead adds 30 ms worth of turning.
        let ahead = handle.predict(elapsed_at_sample + Duration::from_millis(30)).unwrap();
        let added = yaw_pitch_roll(ahead).yaw - yaw;
        assert!((added - FRAC_PI_2 * 0.03).abs() < 0.002, "{added}");
        // The mapped sample time is close to the real host time (the
        // synthetic device delivers each report when its last sample is due).
        let age = Instant::now().saturating_duration_since(state.sample_time);
        assert!(age < Duration::from_millis(50), "{age:?}");
        // Recentring makes the current heading zero (the sweep goes on, so
        // allow for a few milliseconds of turning since).
        handle.recenter();
        assert!(handle.latest().unwrap().yaw_pitch_roll().yaw.abs() < 0.03);
        let stats = handle.stats();
        assert!(stats.samples > 500, "{stats:?}");
        assert!(service.set_screens_on(true).is_ok());
        service.stop().unwrap();
    }
}
