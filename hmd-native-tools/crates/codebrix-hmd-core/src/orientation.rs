//! Three-degrees-of-freedom orientation from gyroscope and accelerometer.
//!
//! The filter integrates the gyroscope and continuously nudges the result so
//! that the "up" direction it predicts agrees with the direction of gravity
//! measured by the accelerometer (a non-linear complementary filter in the
//! style described by Mahony et al.). Gravity only says where "up" is, so
//! pitch and roll are corrected, while yaw (heading) is not: yaw drift is kept
//! small by estimating the gyroscope bias whenever the headset is at rest.

use glam::{EulerRot, Quat, Vec3};

use crate::imu::{ImuSample, STANDARD_GRAVITY};

/// Tuning of an [`OrientationFilter`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrientationFilterConfig {
    /// How strongly a tilt error measured by the accelerometer is fed back
    /// into the rotation rate, in rad/s per unit error. Larger values follow
    /// gravity faster but let more accelerometer noise and motion through.
    pub proportional_gain: f32,
    /// Integral feedback of the tilt error (slowly learns a gyroscope bias
    /// about the horizontal axes), in rad/s^2 per unit error.
    pub integral_gain: f32,
    /// The accelerometer is only trusted while its magnitude is within this
    /// fraction of standard gravity (0.1 means 10 %).
    pub gravity_tolerance: f32,
    /// Largest time step that is integrated, in seconds. Longer gaps (lost
    /// packets, a paused stream) are clamped to this.
    pub max_time_step: f32,
    /// Rotation rate below which the headset may be at rest, in rad/s
    /// (measured after the current bias estimate is removed). At rest also
    /// needs the accelerometer's magnitude within 5 % of standard gravity (a
    /// fixed figure, not part of this configuration).
    pub rest_gyro_threshold: f32,
    /// The headset must look at rest for this long, in seconds, before the
    /// gyroscope bias is learned.
    pub rest_min_duration: f32,
    /// Time constant, in seconds, of the gyroscope bias learning at rest.
    /// Until this much rest has been seen in total, the bias estimate is the
    /// plain average of all rest samples. Zero switches bias learning off.
    pub bias_time_constant: f32,
    /// Every gyroscope reading is multiplied by this before use (1: as calibrated). For
    /// offline checks of the gyroscope's scale against camera poses.
    pub gyro_scale: f32,
}

impl Default for OrientationFilterConfig {
    /// The values used for the headset and the motion controllers. They are
    /// CHOSEN (usual magnitudes for a complementary filter of this kind, checked
    /// by the tests below and in use on the Samsung HMD Odyssey and its
    /// controllers), not fitted to measurements.
    fn default() -> Self {
        Self {
            proportional_gain: 1.0,
            integral_gain: 0.02,
            gravity_tolerance: 0.1,
            max_time_step: 0.05,
            rest_gyro_threshold: 0.03,
            rest_min_duration: 0.5,
            bias_time_constant: 2.0,
            gyro_scale: 1.0,
        }
    }
}

/// Yaw, pitch and roll angles in radians.
///
/// Yaw turns about +Y (up), pitch about +X (right), roll about +Z (back);
/// the orientation equals `yaw * pitch * roll` applied in that order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct YawPitchRoll {
    /// Rotation about the vertical axis.
    pub yaw: f32,
    /// Rotation about the right axis (positive looks up).
    pub pitch: f32,
    /// Rotation about the backward axis (positive tilts the head to the left).
    pub roll: f32,
}

/// Estimates the headset orientation from a stream of [`ImuSample`]s.
#[derive(Debug, Clone)]
pub struct OrientationFilter {
    config: OrientationFilterConfig,
    /// Rotation from the headset frame into the world frame.
    orientation: Quat,
    /// Integral feedback term (rad/s).
    integral: Vec3,
    /// Gyroscope bias learned at rest (rad/s).
    gyro_bias: Vec3,
    /// How long the headset has looked at rest, in seconds.
    rest_time: f32,
    /// Total time spent learning the bias, in seconds.
    bias_learning_time: f32,
    last_timestamp_ns: Option<u64>,
    sample_count: u64,
}

impl Default for OrientationFilter {
    fn default() -> Self {
        Self::new(OrientationFilterConfig::default())
    }
}

impl OrientationFilter {
    /// Creates a filter. Its orientation is set from the first sample whose
    /// accelerometer reading is usable (yaw starts at zero).
    pub fn new(config: OrientationFilterConfig) -> Self {
        Self {
            config,
            orientation: Quat::IDENTITY,
            integral: Vec3::ZERO,
            gyro_bias: Vec3::ZERO,
            rest_time: 0.0,
            bias_learning_time: 0.0,
            last_timestamp_ns: None,
            sample_count: 0,
        }
    }

    /// The tuning in use.
    pub fn config(&self) -> &OrientationFilterConfig {
        &self.config
    }

    /// Current orientation: rotates headset-frame vectors into the world frame
    /// (world +Y is up).
    pub fn orientation(&self) -> Quat {
        self.orientation
    }

    /// Current orientation as yaw, pitch and roll.
    pub fn yaw_pitch_roll(&self) -> YawPitchRoll {
        let (yaw, pitch, roll) = self.orientation.to_euler(EulerRot::YXZ);
        YawPitchRoll { yaw, pitch, roll }
    }

    /// The gyroscope bias the filter has learned so far (rad/s), including
    /// the integral feedback term.
    pub fn gyro_bias(&self) -> Vec3 {
        self.gyro_bias - self.integral
    }

    /// Number of samples processed.
    pub fn sample_count(&self) -> u64 {
        self.sample_count
    }

    /// Whether the filter has an orientation yet.
    pub fn is_initialized(&self) -> bool {
        self.last_timestamp_ns.is_some()
    }

    /// Replaces the gyroscope bias estimate (the learned bias and the
    /// integral feedback together) with one found elsewhere, for instance
    /// by a visual-inertial tracker, which can see the bias about the
    /// vertical axis that this filter can only learn at rest. Learning at
    /// rest continues from it.
    pub fn set_gyro_bias(&mut self, bias: Vec3) {
        if bias.is_finite() {
            self.gyro_bias = bias;
            self.integral = Vec3::ZERO;
        }
    }

    /// Adds `delta` (rad/s) to the gyroscope bias estimate, keeping the integral feedback:
    /// a correction taught from elsewhere (for a motion controller, by camera poses: the
    /// bias about the vertical, which gravity cannot show and which is learned here only at
    /// rest). The orientation does not change; only the rate it integrates from now on.
    pub fn add_gyro_bias(&mut self, delta: Vec3) {
        if delta.is_finite() {
            self.gyro_bias += delta;
        }
    }

    /// Forgets everything learned so far.
    pub fn reset(&mut self) {
        *self = Self::new(self.config);
    }

    /// Feeds one sample. Samples must arrive in timestamp order; a sample
    /// that is not newer than the previous one is counted
    /// ([`sample_count`](Self::sample_count)) and otherwise ignored, and so is
    /// every sample before the first one with a usable accelerometer reading.
    pub fn update(&mut self, sample: &ImuSample) {
        let scaled;
        let sample = if self.config.gyro_scale == 1.0 {
            sample
        } else {
            scaled = ImuSample { gyro: sample.gyro * self.config.gyro_scale, ..*sample };
            &scaled
        };
        self.sample_count += 1;
        let accel_magnitude = sample.accel.length();
        let accel_usable = self.accel_is_usable(accel_magnitude);

        let Some(last) = self.last_timestamp_ns else {
            if accel_usable {
                self.orientation = level_from_gravity(sample.accel / accel_magnitude);
                self.last_timestamp_ns = Some(sample.timestamp_ns);
            }
            return;
        };

        if sample.timestamp_ns <= last {
            return;
        }
        let dt = ((sample.timestamp_ns - last) as f64 * 1e-9).min(self.config.max_time_step as f64)
            as f32;
        self.last_timestamp_ns = Some(sample.timestamp_ns);

        self.learn_bias_at_rest(sample, accel_magnitude, dt);

        let mut rate = sample.gyro - self.gyro_bias;
        if accel_usable {
            // Where the filter thinks "up" is, seen from the headset, against
            // where the accelerometer says it is. Their cross product is the
            // axis (scaled by the sine of the angle) that turns the estimate
            // towards the measurement.
            let measured_up = sample.accel / accel_magnitude;
            let estimated_up = self.orientation.inverse() * Vec3::Y;
            let error = measured_up.cross(estimated_up);
            self.integral += error * (self.config.integral_gain * dt);
            rate += error * self.config.proportional_gain;
        }
        rate += self.integral;

        self.orientation = (self.orientation * Quat::from_scaled_axis(rate * dt)).normalize();
    }

    fn accel_is_usable(&self, magnitude: f32) -> bool {
        magnitude.is_finite()
            && (magnitude - STANDARD_GRAVITY).abs()
                <= self.config.gravity_tolerance * STANDARD_GRAVITY
    }

    fn learn_bias_at_rest(&mut self, sample: &ImuSample, accel_magnitude: f32, dt: f32) {
        if self.config.bias_time_constant <= 0.0 {
            return;
        }
        // The whole bias estimate in use: the learned bias and the integral
        // feedback together (the rate integrated is gyro - this).
        let estimate = self.gyro_bias - self.integral;
        let still = (sample.gyro - estimate).length() < self.config.rest_gyro_threshold
            && (accel_magnitude - STANDARD_GRAVITY).abs() < 0.05 * STANDARD_GRAVITY;
        if !still {
            self.rest_time = 0.0;
            return;
        }
        self.rest_time += dt;
        if self.rest_time >= self.config.rest_min_duration {
            // At rest the gyroscope reads its whole bias. The integral
            // feedback is an estimate of the same bias (about the axes that
            // were horizontal while it was learned), so it is folded into
            // the learned bias here rather than kept on top of it: kept, its
            // part along the axis that is now vertical, which gravity cannot
            // correct, would be counted twice and turn into a steady yaw
            // drift (seen on recordings as several degrees per minute after
            // the headset was put down in another orientation).
            self.gyro_bias = estimate;
            self.integral = Vec3::ZERO;
            // A plain running average at first, so the first estimate
            // arrives quickly; an exponential average once enough rest has
            // been seen.
            self.bias_learning_time += dt;
            let window = self.bias_learning_time.min(self.config.bias_time_constant);
            let blend = (dt / window).min(1.0);
            self.gyro_bias = self.gyro_bias.lerp(sample.gyro, blend);
        }
    }
}

/// The orientation with zero yaw whose "up" matches a measured gravity
/// direction (`up_in_headset` is the unit vector, in headset coordinates,
/// that points up).
fn level_from_gravity(up_in_headset: Vec3) -> Quat {
    // Rotation taking the measured up direction onto world +Y. It is the
    // shortest such rotation, which may contain some yaw; remove that so the
    // filter starts facing yaw zero.
    let tilt = Quat::from_rotation_arc(up_in_headset, Vec3::Y);
    let (_yaw, pitch, roll) = tilt.to_euler(EulerRot::YXZ);
    Quat::from_euler(EulerRot::YXZ, 0.0, pitch, roll)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    const STEP_NS: u64 = 1_000_000; // 1 kHz

    /// Accelerometer reading of a headset at rest with the given orientation.
    fn gravity_seen_by(orientation: Quat) -> Vec3 {
        orientation.inverse() * Vec3::new(0.0, STANDARD_GRAVITY, 0.0)
    }

    fn sample(index: u64, accel: Vec3, gyro: Vec3) -> ImuSample {
        ImuSample {
            timestamp_ns: 1_000_000_000 + index * STEP_NS,
            accel,
            gyro,
        }
    }

    fn angle_between(a: Quat, b: Quat) -> f32 {
        a.angle_between(b)
    }

    #[test]
    fn first_sample_sets_pitch_and_roll_from_gravity() {
        let truth = Quat::from_euler(EulerRot::YXZ, 0.0, 0.3, -0.2);
        let mut filter = OrientationFilter::default();
        filter.update(&sample(0, gravity_seen_by(truth), Vec3::ZERO));
        assert!(filter.is_initialized());
        let ypr = filter.yaw_pitch_roll();
        assert!(ypr.yaw.abs() < 1e-4);
        assert!((ypr.pitch - 0.3).abs() < 1e-4, "pitch {}", ypr.pitch);
        assert!((ypr.roll + 0.2).abs() < 1e-4, "roll {}", ypr.roll);
    }

    #[test]
    fn unusable_accelerometer_does_not_initialise() {
        let mut filter = OrientationFilter::default();
        filter.update(&sample(0, Vec3::new(0.0, 30.0, 0.0), Vec3::ZERO));
        assert!(!filter.is_initialized());
    }

    #[test]
    fn gyroscope_rotation_is_integrated() {
        let mut filter = OrientationFilter::default();
        let level = Vec3::new(0.0, STANDARD_GRAVITY, 0.0);
        filter.update(&sample(0, level, Vec3::ZERO));
        // A quarter turn about the vertical axis in one second. Gravity stays
        // on +Y in the headset frame throughout.
        let rate = Vec3::new(0.0, FRAC_PI_2, 0.0);
        for i in 1..=1000 {
            filter.update(&sample(i, level, rate));
        }
        let ypr = filter.yaw_pitch_roll();
        assert!((ypr.yaw - FRAC_PI_2).abs() < 1e-3, "yaw {}", ypr.yaw);
        assert!(ypr.pitch.abs() < 1e-3 && ypr.roll.abs() < 1e-3);
    }

    #[test]
    fn rotation_about_a_tilted_axis_matches_the_true_orientation() {
        // Spin about headset +X (pitching up) by 60 degrees while the
        // accelerometer reports the matching gravity direction.
        let mut filter = OrientationFilter::default();
        let rate = Vec3::new(PI / 3.0, 0.0, 0.0);
        let mut truth = Quat::IDENTITY;
        filter.update(&sample(0, gravity_seen_by(truth), Vec3::ZERO));
        for i in 1..=1000 {
            truth = (truth * Quat::from_scaled_axis(rate * 0.001)).normalize();
            filter.update(&sample(i, gravity_seen_by(truth), rate));
        }
        assert!(angle_between(filter.orientation(), truth) < 0.002);
        assert!((filter.yaw_pitch_roll().pitch - PI / 3.0).abs() < 0.002);
    }

    #[test]
    fn tilt_error_is_corrected_from_gravity() {
        let mut filter = OrientationFilter::default();
        filter.update(&sample(0, gravity_seen_by(Quat::IDENTITY), Vec3::ZERO));
        // The headset is now really tilted (without the gyroscope noticing):
        // the filter must follow gravity.
        let truth = Quat::from_euler(EulerRot::YXZ, 0.0, -0.4, 0.25);
        for i in 1..=10_000 {
            filter.update(&sample(i, gravity_seen_by(truth), Vec3::ZERO));
        }
        let ypr = filter.yaw_pitch_roll();
        assert!((ypr.pitch + 0.4).abs() < 0.01, "pitch {}", ypr.pitch);
        assert!((ypr.roll - 0.25).abs() < 0.01, "roll {}", ypr.roll);
    }

    #[test]
    fn gyroscope_bias_does_not_cause_drift_at_rest() {
        let mut filter = OrientationFilter::default();
        let bias = Vec3::new(0.01, -0.015, 0.008);
        let level = gravity_seen_by(Quat::IDENTITY);
        for i in 0..60_000 {
            filter.update(&sample(i, level, bias));
        }
        let ypr = filter.yaw_pitch_roll();
        let one_degree = 1.0f32.to_radians();
        assert!(ypr.pitch.abs() < 0.2 * one_degree, "pitch {}", ypr.pitch);
        assert!(ypr.roll.abs() < 0.2 * one_degree, "roll {}", ypr.roll);
        // Without bias learning the yaw would have drifted by
        // 0.015 rad/s * 60 s = 52 degrees. With it, only the drift before
        // the bias is learned (about half a second's worth) remains.
        assert!(ypr.yaw.abs() < 0.6 * one_degree, "yaw {}", ypr.yaw);
        assert!((filter.gyro_bias() - bias).length() < 1e-3);
    }

    #[test]
    fn bias_learned_while_moving_does_not_turn_into_yaw_drift_at_rest() {
        // The gyroscope has a bias about headset +X. Upright and turning
        // slowly (never at rest), the filter learns it through the
        // accelerometer's integral feedback (+X is horizontal). Then the
        // headset is laid down on its side (+X now vertical) and left still:
        // the bias learned at rest must replace the integral feedback, not be
        // added to it, or the old estimate along the now vertical +X would
        // make the yaw drift.
        let bias = Vec3::new(0.012, 0.0, 0.0);
        let turn = Vec3::new(0.0, 0.1, 0.0);
        let mut filter = OrientationFilter::default();
        let mut truth = Quat::IDENTITY;
        let mut i = 0;
        filter.update(&sample(i, gravity_seen_by(truth), bias));
        for _ in 0..120_000 {
            i += 1;
            truth = (truth * Quat::from_scaled_axis(turn * 0.001)).normalize();
            filter.update(&sample(i, gravity_seen_by(truth), turn + bias));
        }
        assert!((filter.gyro_bias().x - bias.x).abs() < 0.004, "learned while moving: {:?}", filter.gyro_bias());
        // Lay it on its side within a second, then leave it.
        let roll = Vec3::new(0.0, 0.0, FRAC_PI_2);
        for _ in 0..1000 {
            i += 1;
            truth = (truth * Quat::from_scaled_axis(roll * 0.001)).normalize();
            filter.update(&sample(i, gravity_seen_by(truth), roll + bias));
        }
        for _ in 0..5_000 {
            i += 1;
            filter.update(&sample(i, gravity_seen_by(truth), bias));
        }
        let settled = filter.orientation();
        for _ in 0..60_000 {
            i += 1;
            filter.update(&sample(i, gravity_seen_by(truth), bias));
        }
        let drift = angle_between(filter.orientation(), settled).to_degrees();
        assert!(drift < 0.3, "drifted {drift} degrees in a minute at rest");
        assert!((filter.gyro_bias() - bias).length() < 1e-3);
    }

    #[test]
    fn a_bias_from_elsewhere_stops_the_yaw_drift() {
        // Turning slowly, never at rest: the bias about the vertical axis
        // cannot be learned from gravity, so the yaw drifts until a bias
        // estimate from elsewhere is handed over.
        let bias = Vec3::new(0.0, 0.01, 0.0);
        let turn = Vec3::new(0.0, 0.1, 0.0);
        let mut filter = OrientationFilter::default();
        let mut truth = Quat::IDENTITY;
        filter.update(&sample(0, gravity_seen_by(truth), bias));
        let mut run = |filter: &mut OrientationFilter, from: u64, n: u64| {
            let start = angle_between(filter.orientation(), truth);
            for i in from..from + n {
                truth = (truth * Quat::from_scaled_axis(turn * 0.001)).normalize();
                filter.update(&sample(i, gravity_seen_by(truth), turn + bias));
            }
            (angle_between(filter.orientation(), truth) - start).abs().to_degrees()
        };
        let before = run(&mut filter, 1, 10_000);
        assert!(before > 5.0, "{before}");
        filter.set_gyro_bias(bias);
        let after = run(&mut filter, 10_001, 10_000);
        assert!(after < 0.05, "{after}");
    }

    #[test]
    fn strong_linear_acceleration_is_ignored() {
        let mut filter = OrientationFilter::default();
        filter.update(&sample(0, gravity_seen_by(Quat::IDENTITY), Vec3::ZERO));
        // A hard sideways push: the accelerometer magnitude is far from 1 g.
        let pushed = Vec3::new(15.0, STANDARD_GRAVITY, 0.0);
        for i in 1..=500 {
            filter.update(&sample(i, pushed, Vec3::ZERO));
        }
        assert!(angle_between(filter.orientation(), Quat::IDENTITY) < 1e-4);
    }

    #[test]
    fn large_gaps_and_repeated_timestamps_are_tolerated() {
        let mut filter = OrientationFilter::default();
        let level = gravity_seen_by(Quat::IDENTITY);
        filter.update(&sample(0, level, Vec3::ZERO));
        filter.update(&sample(0, level, Vec3::new(0.0, 5.0, 0.0)));
        assert!(angle_between(filter.orientation(), Quat::IDENTITY) < 1e-6);
        // A ten second gap is clamped to max_time_step.
        filter.update(&sample(10_000, level, Vec3::new(0.0, 1.0, 0.0)));
        let yaw = filter.yaw_pitch_roll().yaw;
        assert!(
            (yaw - filter.config().max_time_step).abs() < 1e-3,
            "yaw {yaw}"
        );
    }
}
