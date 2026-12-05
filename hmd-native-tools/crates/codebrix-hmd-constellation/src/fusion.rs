//! An error-state Kalman filter for one controller: its motion sensor
//! (about 200 samples per second, see `codebrix_hmd_wmr::controller::protocol`) propagates
//! position, velocity, orientation and the two sensor biases; poses from its
//! LEDs ([`crate::search`]) correct them. [`crate::tracker`] owns one filter per
//! controller (and a candidate filter while a new lock is confirmed);
//! [`NominalState`] is the cheap copy used to predict between updates
//! (`codebrix-hmd-tracking`'s `controller_position` carries it forward through the
//! motion samples that arrive after the newest frame set and predicts it to the
//! display's photon time). All times are on the headset motion sensor's clock, the
//! controller's samples already mapped onto it.
//!
//! # Frames and state
//!
//! * **World**: the head tracker's world (gravity-aligned, +Y up).
//! * **Body**: the controller frame's axes (the frame of the calibrated
//!   motion samples and of the LED model) with its origin at the
//!   accelerometer, so the measured specific force needs no lever-arm
//!   correction.
//!
//! The nominal state is the body's position `p` and velocity `v` in the
//! world, its orientation `q` (world from body) and the gyroscope and
//! accelerometer biases. The error state has 15 elements: position,
//! velocity, orientation (a rotation vector in the world frame, applied on
//! the left: true = exp(dtheta) * estimate), gyroscope bias, accelerometer
//! bias. This is the usual error-state formulation (see J. Sola,
//! "Quaternion kinematics for the error-state Kalman filter", 2017, with
//! the global orientation error).
//!
//! # Measurements
//!
//! A pose of the controller frame in the world (from an LED solution and
//! the head pose at the frame's time) is turned into a pose of the body
//! and applied as a 6-dimensional measurement (position, then orientation)
//! with the solution's covariance plus the head pose's uncertainty. A
//! measurement whose normalised innovation exceeds
//! [`FusionConfig::gate`] is rejected.

use glam::{DMat3, DQuat, DVec3};
use codebrix_hmd_core::STANDARD_GRAVITY;

use crate::geometry::{Isometry, Matrix, exp_so3, log_so3, skew};

/// Noise model and gate of a [`ControllerFilter`].
///
/// Provenance of the defaults: the four noise densities and the three initial standard
/// deviations were CHOSEN; they were not derived from a measurement of these
/// controllers' sensors (the calibration's own noise figures are not used). The gate is
/// the textbook chi-square point; the accelerometer bias bound is chosen with the reason
/// given on [`FusionConfig::max_accel_bias`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FusionConfig {
    /// Gyroscope white noise density, rad/s per square root of Hz (chosen, 0.002).
    pub gyro_noise: f64,
    /// Accelerometer white noise density, m/s^2 per square root of Hz (chosen, 0.04).
    pub accel_noise: f64,
    /// Gyroscope bias random walk, rad/s^2 per square root of Hz (chosen, 1e-4).
    pub gyro_bias_walk: f64,
    /// Accelerometer bias random walk, m/s^3 per square root of Hz (chosen, 0.002).
    pub accel_bias_walk: f64,
    /// Initial standard deviation of the gyroscope bias, rad/s (chosen, 0.02).
    pub initial_gyro_bias: f64,
    /// Initial standard deviation of the accelerometer bias, m/s^2 (chosen, 0.3).
    pub initial_accel_bias: f64,
    /// Initial standard deviation of the velocity, m/s (chosen, 0.5).
    pub initial_velocity: f64,
    /// Chi-square gate on the normalised innovation squared (6 degrees of
    /// freedom; 22.46 is the 99.9 % point).
    pub gate: f64,
    /// Largest accelerometer bias the filter may estimate (length), m/s^2 (CHOSEN, 0.6).
    /// The motion samples are calibrated already (the controller's own bias and mixing
    /// matrix): a larger estimate is the filter explaining a wrong orientation (gravity
    /// not cancelled) as bias, which then flies the estimate off whenever LED poses pause.
    /// OBSERVED without the bound: wrongly identified few-LED poses, in recordings with
    /// synchronised LEDs, made the filter learn biases of the order of metres per second
    /// squared (their size was not measured precisely; a tilt 11 to 24 degrees off leaves
    /// 1.9 to 4.1 m/s^2 of gravity uncancelled); see `TrackerConfig::sensor_tilt_below_leds`
    /// in [`crate::tracker`]. The length is clamped after every update.
    pub max_accel_bias: f64,
}

impl Default for FusionConfig {
    fn default() -> Self {
        Self {
            gyro_noise: 2e-3,
            accel_noise: 4e-2,
            gyro_bias_walk: 1e-4,
            accel_bias_walk: 2e-3,
            initial_gyro_bias: 0.02,
            initial_accel_bias: 0.3,
            initial_velocity: 0.5,
            gate: 22.46,
            max_accel_bias: 0.6,
        }
    }
}

/// The result of offering a measurement to the filter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UpdateOutcome {
    /// Whether it was applied.
    pub accepted: bool,
    /// Its normalised innovation squared.
    pub nis: f64,
}

/// The filter of one controller.
#[derive(Debug, Clone)]
pub struct ControllerFilter {
    config: FusionConfig,
    /// Accelerometer position in the controller frame.
    lever: DVec3,
    /// Time of the state, nanoseconds (headset motion sensor clock).
    pub time_ns: i64,
    /// Body position in the world, metres.
    pub position: DVec3,
    /// Body velocity in the world, m/s.
    pub velocity: DVec3,
    /// World from body (= world from controller) rotation.
    pub orientation: DQuat,
    /// Gyroscope bias, rad/s.
    pub gyro_bias: DVec3,
    /// Accelerometer bias, m/s^2.
    pub accel_bias: DVec3,
    /// Error-state covariance, 15 x 15.
    pub covariance: Matrix,
    last_gyro: DVec3,
    last_accel: DVec3,
}

/// World gravity (specific force at rest points up: gravity points down).
fn gravity() -> DVec3 {
    DVec3::new(0.0, -STANDARD_GRAVITY as f64, 0.0)
}

impl ControllerFilter {
    /// Starts the filter at a measured controller pose (world from
    /// controller) with its 6 x 6 covariance (rotation vector, then
    /// position, world frame), at rest, with the given bias estimates.
    pub fn new(
        config: FusionConfig,
        accelerometer: DVec3,
        time_ns: i64,
        world_from_controller: &Isometry,
        covariance: &Matrix,
        biases: (DVec3, DVec3),
    ) -> Self {
        let mut p = Matrix::zeros(15, 15);
        for i in 0..3 {
            p.set(i, i, covariance.get(3 + i, 3 + i).max(1e-6));
            p.set(3 + i, 3 + i, config.initial_velocity.powi(2));
            p.set(6 + i, 6 + i, covariance.get(i, i).max(1e-6));
            p.set(9 + i, 9 + i, config.initial_gyro_bias.powi(2));
            p.set(12 + i, 12 + i, config.initial_accel_bias.powi(2));
        }
        let orientation = world_from_controller.rotation;
        Self {
            config,
            lever: accelerometer,
            time_ns,
            position: world_from_controller.translation + orientation * accelerometer,
            velocity: DVec3::ZERO,
            orientation,
            gyro_bias: biases.0,
            accel_bias: biases.1,
            covariance: p,
            last_gyro: DVec3::ZERO,
            last_accel: orientation.inverse() * -gravity(),
        }
    }

    /// The controller frame's pose in the world (world from controller).
    pub fn controller_pose(&self) -> Isometry {
        Isometry::new(self.orientation, self.position - self.orientation * self.lever)
    }

    /// The controller frame's velocity in the world, m/s.
    pub fn controller_velocity(&self) -> DVec3 {
        let omega_world = self.orientation * (self.last_gyro - self.gyro_bias);
        self.velocity - omega_world.cross(self.orientation * self.lever)
    }

    /// Angular velocity in the controller frame (bias removed), rad/s.
    pub fn angular_velocity(&self) -> DVec3 {
        self.last_gyro - self.gyro_bias
    }

    /// Standard deviation of the position (largest axis), metres.
    pub fn position_sigma(&self) -> f64 {
        (0..3).map(|i| self.covariance.get(i, i)).fold(0.0, f64::max).sqrt()
    }

    /// Integrates one motion sample taken at `time_ns`: the interval since
    /// the state's time is covered with the mean of this sample's readings
    /// and the previous ones (the trapezoidal rule, so the readings are not
    /// delayed by half a sample period).
    pub fn add_imu(&mut self, time_ns: i64, gyro: DVec3, accel: DVec3) {
        let (previous_gyro, previous_accel) = (self.last_gyro, self.last_accel);
        self.last_gyro = (gyro + previous_gyro) * 0.5;
        self.last_accel = (accel + previous_accel) * 0.5;
        self.propagate_to(time_ns);
        self.last_gyro = gyro;
        self.last_accel = accel;
    }

    /// Propagates the state to `time_ns` with the last readings (does
    /// nothing for times not after the state's).
    pub fn propagate_to(&mut self, time_ns: i64) {
        let dt = (time_ns - self.time_ns) as f64 * 1e-9;
        if dt <= 0.0 {
            return;
        }
        // Long gaps are integrated in steps of at most 5 ms.
        let steps = (dt / 0.005).ceil().max(1.0) as usize;
        let h = dt / steps as f64;
        for _ in 0..steps {
            self.step(h);
        }
        self.time_ns = time_ns;
    }

    fn step(&mut self, dt: f64) {
        let omega = self.last_gyro - self.gyro_bias;
        let a_body = self.last_accel - self.accel_bias;
        let r = DMat3::from_quat(self.orientation);
        let a_world = r * a_body + gravity();
        self.position += self.velocity * dt + a_world * (0.5 * dt * dt);
        self.velocity += a_world * dt;
        self.orientation = (self.orientation * exp_so3(omega * dt)).normalize();
        // Error-state transition F = I + A dt.
        let mut f = Matrix::identity(15);
        let i3dt = DMat3::IDENTITY * dt;
        f.set_block3(0, 3, &i3dt);
        f.set_block3(3, 6, &(-skew(r * a_body) * dt));
        f.set_block3(3, 12, &(-r * dt));
        f.set_block3(6, 9, &(-r * dt));
        let mut q = Matrix::zeros(15, 15);
        let c = &self.config;
        for i in 0..3 {
            q.set(3 + i, 3 + i, c.accel_noise.powi(2) * dt);
            q.set(6 + i, 6 + i, c.gyro_noise.powi(2) * dt);
            q.set(9 + i, 9 + i, c.gyro_bias_walk.powi(2) * dt);
            q.set(12 + i, 12 + i, c.accel_bias_walk.powi(2) * dt);
        }
        let mut p = f.mul(&self.covariance).mul(&f.transpose()).add(&q);
        p.symmetrise();
        self.covariance = p;
    }

    /// Offers a measured controller pose (world from controller) with its
    /// covariance (rotation vector, then position; world frame; 6 x 6).
    pub fn update_pose(&mut self, measured: &Isometry, covariance: &Matrix) -> UpdateOutcome {
        // Measured body position and its covariance.
        let lever_world = measured.rotation * self.lever;
        let body = measured.translation + lever_world;
        // (dtheta, dt) -> (dp_body, dtheta): dp_body = dt - [lever_world]x dtheta.
        let mut g = Matrix::zeros(6, 6);
        g.set_block3(0, 0, &(-skew(lever_world)));
        g.set_block3(0, 3, &DMat3::IDENTITY);
        g.set_block3(3, 0, &DMat3::IDENTITY);
        let mut r_cov = g.mul(covariance).mul(&g.transpose());
        r_cov.symmetrise();
        let dp = body - self.position;
        let dtheta = log_so3(measured.rotation * self.orientation.inverse());
        let residual = [dp.x, dp.y, dp.z, dtheta.x, dtheta.y, dtheta.z];
        // H selects position (0..3) and orientation (6..9).
        let mut h = Matrix::zeros(6, 15);
        for i in 0..3 {
            h.set(i, i, 1.0);
            h.set(3 + i, 6 + i, 1.0);
        }
        let ph_t = self.covariance.mul(&h.transpose());
        let mut s = h.mul(&ph_t).add(&r_cov);
        s.symmetrise();
        let Some(s_inv) = s.inverse_spd() else {
            return UpdateOutcome { accepted: false, nis: f64::INFINITY };
        };
        let nis: f64 = residual.iter().enumerate().map(|(i, a)| a * s_inv.mul_vec(&residual)[i]).sum();
        if nis.is_nan() || nis > self.config.gate {
            return UpdateOutcome { accepted: false, nis };
        }
        let k = ph_t.mul(&s_inv);
        let dx = k.mul_vec(&residual);
        self.inject(&dx);
        // Joseph form for stability.
        let ikh = Matrix::identity(15).sub(&k.mul(&h));
        let mut p = ikh.mul(&self.covariance).mul(&ikh.transpose()).add(&k.mul(&r_cov).mul(&k.transpose()));
        p.symmetrise();
        self.covariance = p;
        UpdateOutcome { accepted: true, nis }
    }

    fn inject(&mut self, dx: &[f64]) {
        let v = |i: usize| DVec3::new(dx[i], dx[i + 1], dx[i + 2]);
        self.position += v(0);
        self.velocity += v(3);
        self.orientation = (exp_so3(v(6)) * self.orientation).normalize();
        self.gyro_bias += v(9);
        self.accel_bias += v(12);
        let length = self.accel_bias.length();
        if length > self.config.max_accel_bias {
            self.accel_bias *= self.config.max_accel_bias / length;
        }
    }

    /// The nominal state (no covariance): cheap to copy and to carry forward
    /// with motion samples, for predicting the pose between updates.
    pub fn nominal(&self) -> NominalState {
        NominalState {
            lever: self.lever,
            time_ns: self.time_ns,
            position: self.position,
            velocity: self.velocity,
            orientation: self.orientation,
            gyro_bias: self.gyro_bias,
            accel_bias: self.accel_bias,
            last_gyro: self.last_gyro,
            last_accel: self.last_accel,
        }
    }

    /// Restarts position and velocity at a measured pose (after the
    /// controller was out of view), keeping the biases; the orientation is
    /// taken from the measurement too.
    pub fn restart(&mut self, time_ns: i64, measured: &Isometry, covariance: &Matrix) {
        let biases = (self.gyro_bias, self.accel_bias);
        let (gyro, accel) = (self.last_gyro, self.last_accel);
        let mut bias_cov = Vec::new();
        for r in 9..15 {
            bias_cov.push(self.covariance.get(r, r));
        }
        *self = ControllerFilter::new(self.config, self.lever, time_ns, measured, covariance, biases);
        for (i, r) in (9..15).enumerate() {
            self.covariance.set(r, r, bias_cov[i]);
        }
        self.last_gyro = gyro;
        self.last_accel = accel;
    }
}

/// The nominal part of a [`ControllerFilter`]'s state ([`ControllerFilter::nominal`]):
/// position, velocity, orientation and biases, propagated by motion samples exactly as
/// the filter propagates its own, without the covariance. Used to carry the newest
/// estimate forward through motion samples that the filter has not taken yet and to
/// predict it to a display's photon time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NominalState {
    /// Accelerometer position in the controller frame.
    pub lever: DVec3,
    /// Time of the state, nanoseconds.
    pub time_ns: i64,
    /// Body (accelerometer) position in the world, metres.
    pub position: DVec3,
    /// Body velocity in the world, m/s.
    pub velocity: DVec3,
    /// World from controller rotation.
    pub orientation: DQuat,
    /// Gyroscope bias, rad/s.
    pub gyro_bias: DVec3,
    /// Accelerometer bias, m/s^2.
    pub accel_bias: DVec3,
    /// The last gyroscope reading, rad/s.
    pub last_gyro: DVec3,
    /// The last accelerometer reading, m/s^2.
    pub last_accel: DVec3,
}

impl NominalState {
    /// Integrates one motion sample taken at `time_ns` (as
    /// [`ControllerFilter::add_imu`]; samples not after the state's time only
    /// replace the last readings).
    pub fn add_imu(&mut self, time_ns: i64, gyro: DVec3, accel: DVec3) {
        let (previous_gyro, previous_accel) = (self.last_gyro, self.last_accel);
        self.last_gyro = (gyro + previous_gyro) * 0.5;
        self.last_accel = (accel + previous_accel) * 0.5;
        self.propagate_to(time_ns);
        self.last_gyro = gyro;
        self.last_accel = accel;
    }

    /// Propagates with the last readings to `time_ns` (nothing for earlier
    /// times), in steps of at most 5 ms.
    pub fn propagate_to(&mut self, time_ns: i64) {
        let dt = (time_ns - self.time_ns) as f64 * 1e-9;
        if dt <= 0.0 {
            return;
        }
        let steps = (dt / 0.005).ceil().max(1.0) as usize;
        let h = dt / steps as f64;
        for _ in 0..steps {
            let omega = self.last_gyro - self.gyro_bias;
            let a_world = self.orientation * (self.last_accel - self.accel_bias) + gravity();
            self.position += self.velocity * h + a_world * (0.5 * h * h);
            self.velocity += a_world * h;
            self.orientation = (self.orientation * exp_so3(omega * h)).normalize();
        }
        self.time_ns = time_ns;
    }

    /// The pose predicted `dt` seconds after the state's time with constant
    /// angular velocity and constant velocity (no acceleration: over the tens of
    /// milliseconds of a display's prediction the measured acceleration's noise
    /// would do more harm than good). `dt` is clamped to -0.1..0.1 s and the
    /// velocity to `max_speed`.
    pub fn predict(&self, dt: f64, max_speed: f64) -> Isometry {
        let dt = dt.clamp(-0.1, 0.1);
        let omega = self.last_gyro - self.gyro_bias;
        let v = self.velocity;
        let v = if v.length() > max_speed { v * (max_speed / v.length()) } else { v };
        let orientation = (self.orientation * exp_so3(omega * dt)).normalize();
        let position = self.position + v * dt;
        Isometry::new(orientation, position - orientation * self.lever)
    }

    /// The controller frame's pose (world from controller) at the state's time.
    pub fn controller_pose(&self) -> Isometry {
        Isometry::new(self.orientation, self.position - self.orientation * self.lever)
    }

    /// Angular velocity in the controller frame (bias removed), rad/s.
    pub fn angular_velocity(&self) -> DVec3 {
        self.last_gyro - self.gyro_bias
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small_cov(rot: f64, pos: f64) -> Matrix {
        let mut c = Matrix::zeros(6, 6);
        for i in 0..3 {
            c.set(i, i, rot * rot);
            c.set(3 + i, 3 + i, pos * pos);
        }
        c
    }

    #[test]
    fn the_nominal_state_moves_exactly_as_the_filter() {
        let lever = DVec3::new(0.01, 0.0, 0.09);
        let start = Isometry::new(DQuat::from_rotation_x(0.3), DVec3::new(0.1, 1.2, -0.4));
        let mut f = ControllerFilter::new(FusionConfig::default(), lever, 0, &start, &small_cov(0.01, 0.002), (DVec3::new(0.01, 0.0, 0.0), DVec3::ZERO));
        let mut n = f.nominal();
        for i in 1..=100 {
            let t = i as f64 * 0.005;
            let gyro = DVec3::new(0.5 * t.sin(), 1.0, -0.3);
            let accel = DVec3::new(0.2, 9.9, 0.4 * t.cos());
            f.add_imu(i * 5_000_000, gyro, accel);
            n.add_imu(i * 5_000_000, gyro, accel);
        }
        let (a, b) = (f.controller_pose(), n.controller_pose());
        assert!((a.translation - b.translation).length() < 1e-12 && a.rotation.angle_between(b.rotation) < 1e-12);
        // Prediction: constant rates.
        let p = n.predict(0.02, 10.0);
        let expected = (n.orientation * exp_so3(n.angular_velocity() * 0.02)).normalize();
        assert!(p.rotation.angle_between(expected) < 1e-12);
    }

    #[test]
    fn a_resting_controller_stays_put_and_measurements_pull_it() {
        let lever = DVec3::new(0.0, 0.0, 0.09);
        let start = Isometry::new(DQuat::from_rotation_x(0.3), DVec3::new(0.1, 1.2, -0.4));
        let mut f = ControllerFilter::new(FusionConfig::default(), lever, 0, &start, &small_cov(0.01, 0.002), (DVec3::ZERO, DVec3::ZERO));
        let accel = start.rotation.inverse() * DVec3::new(0.0, STANDARD_GRAVITY as f64, 0.0);
        for i in 1..=200 {
            f.add_imu(i * 5_000_000, DVec3::ZERO, accel);
        }
        let pose = f.controller_pose();
        assert!((pose.translation - start.translation).length() < 1e-6, "{pose:?}");
        // A measurement 1 cm away moves the estimate towards it.
        let moved = Isometry::new(start.rotation, start.translation + DVec3::new(0.01, 0.0, 0.0));
        let outcome = f.update_pose(&moved, &small_cov(0.01, 0.001));
        assert!(outcome.accepted, "{outcome:?}");
        let x = f.controller_pose().translation.x;
        assert!(x > 0.105 && x < 0.1101, "{x}");
        // A measurement a metre away is rejected.
        let far = Isometry::new(start.rotation, start.translation + DVec3::new(1.0, 0.0, 0.0));
        assert!(!f.update_pose(&far, &small_cov(0.01, 0.001)).accepted);
    }
}
