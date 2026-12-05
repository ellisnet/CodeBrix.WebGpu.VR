//! Inertial propagation: the body's nominal state integrated from motion
//! samples, and the transition matrix and process noise of its error
//! state between two filter updates.
//!
//! The samples are the driver's calibrated ones (1000 per second on the
//! Samsung HMD Odyssey), in the body frame's axes (the head frame's; see
//! [`crate::rig`]): angular velocity in rad/s, specific force (what an
//! accelerometer measures: acceleration minus gravity) in m/s^2. The
//! measurement model is `gyro = omega + bg + ng` and
//! `accel = R^T (a - g) + ba + na`, with `R` the body-to-world rotation,
//! `g` = [`gravity()`] and `ng`, `na` white noise. [`crate::filter`] steps
//! the nominal state on every sample and folds the accumulated transition
//! into the covariance once per camera exposure; `vio.rs` also steps a copy
//! of the state for the per-sample output.
//!
//! # Error state
//!
//! Orientation errors are expressed in the world frame ("global" errors):
//! the true orientation is `exp(dtheta) * estimate`. With this choice the
//! two directions the visual-inertial system cannot observe (a common
//! translation of everything, and a rotation of everything about gravity)
//! have a simple, state-independent form, which is what the first-estimates
//! Jacobians (see [`crate::filter`]) rely on. The error-state order is
//! orientation, position, velocity, gyroscope bias, accelerometer bias.
//!
//! The continuous-time error dynamics (`f` the specific force in world
//! coordinates, `R` the orientation, `n` the noises) are
//!
//! ```text
//! dtheta' = -R dbg - R ng
//! dp'     = dv
//! dv'     = -[f]x dtheta - R dba - R na
//! dbg'    = nwg,   dba' = nwa
//! ```
//!
//! discretised per motion sample to second order in the time step (third
//! order for the position's dependence on the gyroscope bias), with the
//! orientation and specific force of the middle of the step
//! ([`ErrorPropagation::add_step`]). The process noise per step is that of
//! the white noises integrated over the step (orientation `sg^2 dt`,
//! velocity `sa^2 dt`, position `sa^2 dt^3 / 3` and their cross term
//! `sa^2 dt^2 / 2`) and the two bias random walks; the gyroscope noise's
//! effect on velocity and position within one step (third order in `dt`)
//! is left out.

use glam::{DMat3, DQuat, DVec3};

use crate::geometry::{exp_so3, skew};
use crate::rig::ImuNoise;

/// Standard gravity, m/s^2.
pub const GRAVITY: f64 = 9.806_65;

/// Gravity in the world frame (+Y up).
#[inline]
pub fn gravity() -> DVec3 {
    DVec3::new(0.0, -GRAVITY, 0.0)
}

/// One motion sample in the body frame, with its time in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuMeasurement {
    /// Time, seconds (filter time base).
    pub t: f64,
    /// Angular velocity, rad/s.
    pub gyro: DVec3,
    /// Specific force, m/s^2.
    pub accel: DVec3,
}

impl ImuMeasurement {
    /// The measurement linearly interpolated to time `t` between `self`
    /// and `next`.
    pub fn interpolate(&self, next: &ImuMeasurement, t: f64) -> ImuMeasurement {
        let span = next.t - self.t;
        let f = if span > 0.0 { ((t - self.t) / span).clamp(0.0, 1.0) } else { 1.0 };
        ImuMeasurement {
            t,
            gyro: self.gyro.lerp(next.gyro, f),
            accel: self.accel.lerp(next.accel, f),
        }
    }
}

/// The body's nominal state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavState {
    /// Time, seconds.
    pub t: f64,
    /// Body to world rotation.
    pub orientation: DQuat,
    /// Body origin in the world, metres.
    pub position: DVec3,
    /// Body velocity in the world, m/s.
    pub velocity: DVec3,
    /// Gyroscope bias, rad/s.
    pub gyro_bias: DVec3,
    /// Accelerometer bias, m/s^2.
    pub accel_bias: DVec3,
}

/// What one integration step used, for the error-state transition.
#[derive(Debug, Clone, Copy)]
pub struct StepInfo {
    /// Step length, seconds.
    pub dt: f64,
    /// Orientation at the middle of the step.
    pub mid_rotation: DMat3,
    /// Mean specific force over the step, world frame.
    pub specific_force: DVec3,
}

impl NavState {
    /// Integrates from measurement `m0` (at the state's time) to `m1`
    /// (trapezoidal in the measurements, exact rotation for the mean rate).
    pub fn step(&mut self, m0: &ImuMeasurement, m1: &ImuMeasurement) -> Option<StepInfo> {
        let dt = m1.t - m0.t;
        if dt <= 0.0 {
            return None;
        }
        let w = 0.5 * (m0.gyro + m1.gyro) - self.gyro_bias;
        let r0 = self.orientation;
        let r1 = (r0 * exp_so3(w * dt)).normalize();
        let f0 = r0 * (m0.accel - self.accel_bias);
        let f1 = r1 * (m1.accel - self.accel_bias);
        let f = 0.5 * (f0 + f1);
        let a = f + gravity();
        self.position += self.velocity * dt + 0.5 * a * dt * dt;
        self.velocity += a * dt;
        self.orientation = r1;
        self.t = m1.t;
        Some(StepInfo {
            dt,
            mid_rotation: DMat3::from_quat((r0 * exp_so3(w * (0.5 * dt))).normalize()),
            specific_force: f,
        })
    }
}

/// Block indices of the error state.
pub const THETA: usize = 0;
/// Position block.
pub const POS: usize = 1;
/// Velocity block.
pub const VEL: usize = 2;
/// Gyroscope bias block.
pub const BG: usize = 3;
/// Accelerometer bias block.
pub const BA: usize = 4;

/// A 15 x 15 matrix as 5 x 5 blocks of 3 x 3.
pub type Blocks = [[DMat3; 5]; 5];

/// The error-state transition and process noise accumulated over a span
/// of motion samples.
#[derive(Debug, Clone)]
pub struct ErrorPropagation {
    /// Transition matrix.
    pub phi: Blocks,
    /// Process noise covariance.
    pub q: Blocks,
    /// Total time, seconds.
    pub dt: f64,
}

impl Default for ErrorPropagation {
    fn default() -> Self {
        let mut phi = [[DMat3::ZERO; 5]; 5];
        for (i, row) in phi.iter_mut().enumerate() {
            row[i] = DMat3::IDENTITY;
        }
        Self {
            phi,
            q: [[DMat3::ZERO; 5]; 5],
            dt: 0.0,
        }
    }
}

impl ErrorPropagation {
    /// Adds one integration step.
    pub fn add_step(&mut self, step: &StepInfo, noise: &ImuNoise) {
        let dt = step.dt;
        let r = step.mid_rotation;
        let fx = skew(step.specific_force);
        // Phi_step = I + E, E sparse.
        let mut e = [[DMat3::ZERO; 5]; 5];
        e[THETA][BG] = r * -dt;
        e[VEL][THETA] = fx * -dt;
        e[VEL][BA] = r * -dt;
        e[VEL][BG] = fx * r * (0.5 * dt * dt);
        e[POS][THETA] = fx * (-0.5 * dt * dt);
        e[POS][VEL] = DMat3::IDENTITY * dt;
        e[POS][BA] = r * (-0.5 * dt * dt);
        e[POS][BG] = fx * r * (dt * dt * dt / 6.0);
        let nonzero = |i: usize, k: usize| e[i][k] != DMat3::ZERO;
        // phi <- (I + E) phi
        let old = self.phi;
        for i in 0..5 {
            for j in 0..5 {
                let mut sum = old[i][j];
                for k in 0..5 {
                    if nonzero(i, k) {
                        sum += e[i][k] * old[k][j];
                    }
                }
                self.phi[i][j] = sum;
            }
        }
        // q <- (I + E) q (I + E)^T + Qd
        let q = self.q;
        let mut a = q;
        for i in 0..5 {
            for j in 0..5 {
                for k in 0..5 {
                    if nonzero(i, k) {
                        a[i][j] += e[i][k] * q[k][j];
                    }
                }
            }
        }
        let mut out = a;
        for i in 0..5 {
            for j in 0..5 {
                for k in 0..5 {
                    if nonzero(j, k) {
                        out[i][j] += a[i][k] * e[j][k].transpose();
                    }
                }
            }
        }
        let g2 = noise.gyro_noise * noise.gyro_noise;
        let a2 = noise.accel_noise * noise.accel_noise;
        let i3 = DMat3::IDENTITY;
        out[THETA][THETA] += i3 * (g2 * dt);
        out[VEL][VEL] += i3 * (a2 * dt);
        out[POS][POS] += i3 * (a2 * dt * dt * dt / 3.0);
        out[POS][VEL] += i3 * (a2 * dt * dt / 2.0);
        out[VEL][POS] += i3 * (a2 * dt * dt / 2.0);
        out[BG][BG] += i3 * (noise.gyro_bias_walk * noise.gyro_bias_walk * dt);
        out[BA][BA] += i3 * (noise.accel_bias_walk * noise.accel_bias_walk * dt);
        self.q = out;
        self.dt += dt;
    }

    /// Element (`row`, `col`) of the 15 x 15 transition matrix.
    #[inline]
    pub fn phi_at(&self, row: usize, col: usize) -> f64 {
        self.phi[row / 3][col / 3].col(col % 3)[row % 3]
    }

    /// Element (`row`, `col`) of the 15 x 15 process noise.
    #[inline]
    pub fn q_at(&self, row: usize, col: usize) -> f64 {
        self.q[row / 3][col / 3].col(col % 3)[row % 3]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> NavState {
        NavState {
            t: 0.0,
            orientation: DQuat::from_rotation_x(0.3) * DQuat::from_rotation_y(-0.5),
            position: DVec3::new(0.1, 1.0, -0.4),
            velocity: DVec3::new(0.3, -0.2, 0.5),
            gyro_bias: DVec3::new(0.01, -0.02, 0.005),
            accel_bias: DVec3::new(0.05, 0.02, -0.03),
        }
    }

    fn measurements(n: usize) -> Vec<ImuMeasurement> {
        (0..=n)
            .map(|i| {
                let t = i as f64 * 1e-3;
                ImuMeasurement {
                    t,
                    gyro: DVec3::new((3.0 * t).sin(), 0.5 * (2.0 * t).cos(), -0.7),
                    accel: DVec3::new(1.0 + t, 9.0, -2.0 * (5.0 * t).sin()),
                }
            })
            .collect()
    }

    /// Integrates a perturbed start state and compares the end difference
    /// with the transition matrix's prediction.
    #[test]
    fn transition_matrix_matches_finite_differences() {
        let ms = measurements(100);
        let noise = crate::rig::tests_support::odyssey_noise();
        let run = |s: &mut NavState, prop: Option<&mut ErrorPropagation>| {
            let mut prop = prop;
            for w in ms.windows(2) {
                let info = s.step(&w[0], &w[1]).unwrap();
                if let Some(p) = prop.as_deref_mut() {
                    p.add_step(&info, &noise);
                }
            }
        };
        let base = state();
        let mut nominal = base;
        let mut prop = ErrorPropagation::default();
        run(&mut nominal, Some(&mut prop));
        assert!((prop.dt - 0.1).abs() < 1e-12);
        let eps = 1e-6;
        for col in 0..15 {
            let mut perturbed = base;
            let d = eps;
            let v = DVec3::new(
                if col % 3 == 0 { d } else { 0.0 },
                if col % 3 == 1 { d } else { 0.0 },
                if col % 3 == 2 { d } else { 0.0 },
            );
            match col / 3 {
                THETA => perturbed.orientation = (exp_so3(v) * perturbed.orientation).normalize(),
                POS => perturbed.position += v,
                VEL => perturbed.velocity += v,
                BG => perturbed.gyro_bias += v,
                _ => perturbed.accel_bias += v,
            }
            run(&mut perturbed, None);
            let dtheta = crate::geometry::log_so3(perturbed.orientation * nominal.orientation.inverse());
            let diff = [
                dtheta,
                perturbed.position - nominal.position,
                perturbed.velocity - nominal.velocity,
                perturbed.gyro_bias - nominal.gyro_bias,
                perturbed.accel_bias - nominal.accel_bias,
            ];
            for row in 0..15 {
                let numeric = diff[row / 3][row % 3] / d;
                let analytic = prop.phi_at(row, col);
                assert!(
                    (numeric - analytic).abs() < 2e-4,
                    "phi[{row}][{col}]: numeric {numeric} analytic {analytic}"
                );
            }
        }
        // The process noise is symmetric and grows with time.
        for i in 0..15 {
            assert!(prop.q_at(i, i) > 0.0);
            for j in 0..15 {
                assert!((prop.q_at(i, j) - prop.q_at(j, i)).abs() < 1e-18);
            }
        }
    }

    #[test]
    fn a_body_at_rest_stays_at_rest() {
        let up = DQuat::from_rotation_z(0.4);
        let mut s = NavState {
            t: 0.0,
            orientation: up,
            position: DVec3::ZERO,
            velocity: DVec3::ZERO,
            gyro_bias: DVec3::ZERO,
            accel_bias: DVec3::ZERO,
        };
        let accel = up.inverse() * DVec3::new(0.0, GRAVITY, 0.0);
        let m: Vec<ImuMeasurement> = (0..=1000)
            .map(|i| ImuMeasurement {
                t: i as f64 * 1e-3,
                gyro: DVec3::ZERO,
                accel,
            })
            .collect();
        for w in m.windows(2) {
            s.step(&w[0], &w[1]);
        }
        assert!(s.position.length() < 1e-9 && s.velocity.length() < 1e-9);
        let half = m[0].interpolate(&m[1], 0.0005);
        assert_eq!(half.t, 0.0005);
    }
}
