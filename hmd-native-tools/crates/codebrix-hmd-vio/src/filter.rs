//! The error-state extended Kalman filter: state layout, covariance
//! propagation, stochastic cloning, updates and marginalisation.
//!
//! # State
//!
//! | block | size | meaning |
//! |---|---|---|
//! | core | 15 | body orientation, position, velocity, gyroscope bias, accelerometer bias ([`crate::imu`]) |
//! | time offset | 1 | `t_d`: true exposure midpoint = recorded midpoint + `t_d` |
//! | clones | 6 each | body orientation and position at past camera exposures (oldest first) |
//! | landmarks | 3 each | world positions of long-lived points |
//!
//! Error-state indices: 0-2 orientation (a world-frame rotation vector,
//! radians), 3-5 position (m), 6-8 velocity (m/s), 9-11 gyroscope bias
//! (rad/s), 12-14 accelerometer bias (m/s^2), 15 time offset (s); then each
//! clone's orientation and position (6, same conventions), then each
//! landmark's position (3). The covariance is a dense row-major [`Mat`];
//! clones and landmarks are inserted and removed as whole rows and columns.
//!
//! Only the 15 body errors evolve between updates ([`Filter::commit`]):
//! the time offset is a constant without process noise, and clones and
//! landmarks are fixed in time. Measurements enter whitened (unit noise),
//! as `r = H dx + n` with `H` given over a list of state columns, and are
//! applied by [`Filter::update`]; [`Filter::inject`] folds the error-state
//! correction into the nominal state (orientations as
//! `exp(dtheta) * q`). This file is driven by the tracker in `vio.rs`.
//!
//! # Consistency: first-estimates Jacobians
//!
//! A filter that evaluates its Jacobians at ever-improving estimates gains
//! spurious information along directions that are not observable (yaw
//! about gravity, global translation), becomes overconfident and drifts
//! (G. P. Huang, A. I. Mourikis and S. I. Roumeliotis, "A first-estimates
//! Jacobian EKF for improving SLAM consistency", 2008; M. Li and A. I.
//! Mourikis, "High-precision, consistent EKF-based visual-inertial
//! odometry", IJRR 32(6), 2013). Following Li and Mourikis, the
//! orientation-to-position and orientation-to-velocity blocks of each
//! transition matrix use the position and velocity estimates from before
//! the update at the start of the interval (the "first estimates"), clones
//! keep the position they were created with for their measurement
//! Jacobians, and landmarks keep their initial position. Then the
//! unobservable directions stay exactly in the null space of every
//! measurement Jacobian. With [`Filter::fej`] off the filter uses the
//! current estimates throughout (the standard EKF), for comparison.

use glam::{DMat3, DQuat, DVec3};

use crate::geometry::{exp_so3, skew};
use crate::imu::{BA, BG, ErrorPropagation, ImuMeasurement, NavState, POS, THETA, VEL, gravity};
use crate::linalg::{Mat, dot, solve_lower_in_place, solve_lower_vec};
use crate::rig::ImuNoise;

/// Size of the core block (body state and time offset).
pub const CORE: usize = 16;
/// Index of the time offset in the error state.
pub const TD: usize = 15;

/// A body pose kept in the state from one camera exposure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloneState {
    /// Identifier (increasing).
    pub id: u64,
    /// Estimated time of the exposure when the clone was made, seconds.
    pub time: f64,
    /// Body to world rotation.
    pub orientation: DQuat,
    /// Body origin in the world.
    pub position: DVec3,
    /// The position when the clone was made (first estimate).
    pub position_fej: DVec3,
}

/// A point kept in the state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LandmarkState {
    /// The feature identifier it came from.
    pub id: u64,
    /// World position.
    pub position: DVec3,
    /// Position when it entered the state (first estimate).
    pub position_fej: DVec3,
}

/// Result of a successful update.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UpdateResult {
    /// Normalised innovation squared (chi-square with `rows` degrees of
    /// freedom if the filter is consistent).
    pub nis: f64,
    /// Rows of the (whitened) measurement.
    pub rows: usize,
}

/// The filter.
#[derive(Debug, Clone)]
pub struct Filter {
    /// Body state at [`NavState::t`].
    pub nav: NavState,
    /// Camera time offset estimate, seconds.
    pub time_offset: f64,
    /// Clones, oldest first.
    pub clones: Vec<CloneState>,
    /// Landmarks.
    pub landmarks: Vec<LandmarkState>,
    /// Error-state covariance.
    pub cov: Mat,
    /// Use first-estimates Jacobians.
    pub fej: bool,
    /// Motion sensor noise.
    pub noise: ImuNoise,
    /// The measurement at the state's time.
    last: ImuMeasurement,
    /// Error propagation since the covariance was last brought up to date.
    pending: ErrorPropagation,
    /// First estimates of position and velocity at the start of `pending`.
    start_position: DVec3,
    start_velocity: DVec3,
}

impl Filter {
    /// A filter starting from `nav` (at the time of `measurement`) with a
    /// diagonal covariance given by the standard deviations of the core
    /// blocks: orientation (rad, per axis), position (m), velocity (m/s),
    /// gyroscope bias (rad/s), accelerometer bias (m/s^2) and time offset
    /// (s).
    pub fn new(nav: NavState, measurement: ImuMeasurement, time_offset: f64, sigmas: [DVec3; 5], time_offset_sigma: f64, noise: ImuNoise) -> Self {
        let mut cov = Mat::zeros(CORE, CORE);
        for (block, s) in sigmas.iter().enumerate() {
            for k in 0..3 {
                cov[(3 * block + k, 3 * block + k)] = s[k] * s[k];
            }
        }
        cov[(TD, TD)] = time_offset_sigma * time_offset_sigma;
        Self {
            nav,
            time_offset,
            clones: Vec::new(),
            landmarks: Vec::new(),
            cov,
            fej: true,
            noise,
            last: measurement,
            pending: ErrorPropagation::default(),
            start_position: nav.position,
            start_velocity: nav.velocity,
        }
    }

    /// Size of the error state.
    pub fn dim(&self) -> usize {
        self.cov.rows()
    }

    /// Index of clone `i`'s first error-state element.
    #[inline]
    pub fn clone_index(&self, i: usize) -> usize {
        CORE + 6 * i
    }

    /// Index of landmark `j`'s first error-state element.
    #[inline]
    pub fn landmark_index(&self, j: usize) -> usize {
        CORE + 6 * self.clones.len() + 3 * j
    }

    /// Position of the clone with identifier `id` in [`clones`](Self::clones).
    pub fn clone_position(&self, id: u64) -> Option<usize> {
        self.clones.binary_search_by_key(&id, |c| c.id).ok()
    }

    /// The measurement at the state's time (bias not removed).
    pub fn last_measurement(&self) -> &ImuMeasurement {
        &self.last
    }

    /// Integrates the nominal state up to measurement `m` (which must be
    /// newer than the state); the covariance follows at the next
    /// [`commit`](Self::commit).
    pub fn integrate(&mut self, m: &ImuMeasurement) {
        if m.t <= self.nav.t {
            return;
        }
        let from = self.last;
        if let Some(info) = self.nav.step(&from, m) {
            self.pending.add_step(&info, &self.noise);
        }
        self.last = *m;
    }

    /// Integrates up to time `t`, which lies between the state's time and
    /// the measurement `next` (interpolated).
    pub fn integrate_until(&mut self, t: f64, next: &ImuMeasurement) {
        if t <= self.nav.t {
            return;
        }
        let m = self.last.interpolate(next, t);
        self.integrate(&m);
    }

    /// Brings the covariance up to the state's time (applies the
    /// accumulated transition and process noise).
    pub fn commit(&mut self) {
        if self.pending.dt <= 0.0 {
            return;
        }
        let mut prop = std::mem::take(&mut self.pending);
        if self.fej {
            let dt = prop.dt;
            let g = gravity();
            let v_end = self.nav.velocity;
            let p_end = self.nav.position;
            prop.phi[VEL][THETA] = -skew(v_end - self.start_velocity - g * dt);
            prop.phi[POS][THETA] =
                -skew(p_end - self.start_position - self.start_velocity * dt - 0.5 * g * dt * dt);
        }
        let n = self.dim();
        // Rows 0..15: Phi * P[0..15, :].
        let mut top = Mat::zeros(15, n);
        for i in 0..15 {
            let out = top.row_mut(i);
            for k in 0..15 {
                let f = prop.phi_at(i, k);
                if f == 0.0 {
                    continue;
                }
                for (o, p) in out.iter_mut().zip(self.cov.row(k)) {
                    *o += f * p;
                }
            }
        }
        for i in 0..15 {
            self.cov.row_mut(i).copy_from_slice(top.row(i));
        }
        // Columns 0..15: (P Phi^T) row by row.
        let mut buffer = [0.0f64; 15];
        for r in 0..n {
            let row = self.cov.row_mut(r);
            for (i, b) in buffer.iter_mut().enumerate() {
                *b = row[..15].iter().enumerate().map(|(k, r)| prop.phi_at(i, k) * r).sum();
            }
            row[..15].copy_from_slice(&buffer);
        }
        for i in 0..15 {
            for j in 0..15 {
                self.cov[(i, j)] += prop.q_at(i, j);
            }
        }
        self.cov.symmetrize();
        self.start_position = self.nav.position;
        self.start_velocity = self.nav.velocity;
    }

    /// Adds a clone of the current body pose (call after
    /// [`commit`](Self::commit)). Its error is correlated with the time
    /// offset through the body's angular and linear velocity: the clone
    /// stands for the pose at the true exposure time.
    pub fn add_clone(&mut self, id: u64) {
        let n = self.dim();
        let omega_world = self.nav.orientation * (self.last.gyro - self.nav.gyro_bias);
        let velocity = self.nav.velocity;
        let td_column = [omega_world.x, omega_world.y, omega_world.z, velocity.x, velocity.y, velocity.z];
        // J P (6 x n).
        let mut jp = Mat::zeros(6, n);
        for (r, &t) in td_column.iter().enumerate() {
            let source = if r < 3 { 3 * THETA + r } else { 3 * POS + r - 3 };
            let src = self.cov.row(source).to_vec();
            let td_row = self.cov.row(TD).to_vec();
            let out = jp.row_mut(r);
            for c in 0..n {
                out[c] = src[c] + t * td_row[c];
            }
        }
        let mut jpj = Mat::zeros(6, 6);
        for a in 0..6 {
            for b in 0..6 {
                let col = if b < 3 { 3 * THETA + b } else { 3 * POS + b - 3 };
                jpj[(a, b)] = jp[(a, col)] + jp[(a, TD)] * td_column[b];
            }
        }
        let at = self.clone_index(self.clones.len());
        let mut cov = self.cov.insert_square(at, 6);
        for a in 0..6 {
            for c in 0..n {
                let cc = if c < at { c } else { c + 6 };
                cov[(at + a, cc)] = jp[(a, c)];
                cov[(cc, at + a)] = jp[(a, c)];
            }
            for b in 0..6 {
                cov[(at + a, at + b)] = 0.5 * (jpj[(a, b)] + jpj[(b, a)]);
            }
        }
        self.cov = cov;
        self.clones.push(CloneState {
            id,
            time: self.nav.t,
            orientation: self.nav.orientation,
            position: self.nav.position,
            position_fej: self.start_position,
        });
    }

    /// Removes clone `i` (marginalises it).
    pub fn remove_clone(&mut self, i: usize) {
        let at = self.clone_index(i);
        self.cov = self.cov.remove_square(at, 6);
        self.clones.remove(i);
    }

    /// Removes landmark `j`.
    pub fn remove_landmark(&mut self, j: usize) {
        let at = self.landmark_index(j);
        self.cov = self.cov.remove_square(at, 3);
        self.landmarks.remove(j);
    }

    /// The covariance block of the given state indices.
    pub fn cov_sub(&self, cols: &[usize]) -> Mat {
        let mut out = Mat::zeros(cols.len(), cols.len());
        for (i, &a) in cols.iter().enumerate() {
            for (j, &b) in cols.iter().enumerate() {
                out[(i, j)] = self.cov[(a, b)];
            }
        }
        out
    }

    /// Mahalanobis distance squared of the residual `r` of a whitened
    /// measurement with Jacobian `h` (columns: state indices `cols`):
    /// `r^T (H P H^T + I)^-1 r`. `None` if the innovation covariance is not
    /// positive definite.
    pub fn mahalanobis(&self, h: &Mat, cols: &[usize], r: &[f64]) -> Option<f64> {
        let p = self.cov_sub(cols);
        let mut s = h.mul(&p).mul_transpose(h);
        for i in 0..s.rows() {
            s[(i, i)] += 1.0;
        }
        let l = s.cholesky()?;
        let mut y = r.to_vec();
        solve_lower_vec(&l, &mut y);
        Some(dot(&y, &y))
    }

    /// Kalman update with a whitened measurement (unit noise): residual
    /// `r`, Jacobian `h` whose columns are the state indices `cols`.
    /// Returns `None` (and changes nothing) if the innovation covariance is
    /// not positive definite.
    pub fn update(&mut self, h: &Mat, cols: &[usize], r: &[f64]) -> Option<UpdateResult> {
        let n = self.dim();
        let m = h.rows();
        if m == 0 {
            return None;
        }
        assert_eq!(h.cols(), cols.len());
        // P H^T (n x m) through the columns involved.
        let mut pc = Mat::zeros(n, cols.len());
        for i in 0..n {
            let row = self.cov.row(i);
            let out = pc.row_mut(i);
            for (o, &c) in out.iter_mut().zip(cols) {
                *o = row[c];
            }
        }
        let pht = pc.mul_transpose(h);
        // S = H (P H^T)[cols, :] + I.
        let mut pht_cols = Mat::zeros(cols.len(), m);
        for (k, &c) in cols.iter().enumerate() {
            pht_cols.row_mut(k).copy_from_slice(pht.row(c));
        }
        let mut s = h.mul(&pht_cols);
        for i in 0..m {
            s[(i, i)] += 1.0;
        }
        s.symmetrize();
        let l = s.cholesky()?;
        // W = L^-1 (P H^T)^T (m x n); dx = W^T L^-1 r; P -= W^T W.
        let mut w = pht.transpose();
        solve_lower_in_place(&l, &mut w);
        let mut y = r.to_vec();
        solve_lower_vec(&l, &mut y);
        let nis = dot(&y, &y);
        let mut dx = vec![0.0; n];
        for (k, &yk) in y.iter().enumerate() {
            for (d, wv) in dx.iter_mut().zip(w.row(k)) {
                *d += yk * wv;
            }
        }
        let wt = w.transpose();
        let reduction = wt.mul_transpose(&wt);
        for i in 0..n {
            let row = self.cov.row_mut(i);
            for (p, q) in row.iter_mut().zip(reduction.row(i)) {
                *p -= q;
            }
        }
        self.cov.symmetrize();
        for i in 0..n {
            if self.cov[(i, i)] < 1e-18 {
                self.cov[(i, i)] = 1e-18;
            }
        }
        self.inject(&dx);
        Some(UpdateResult { nis, rows: m })
    }

    /// Applies an error-state correction to the nominal state.
    pub fn inject(&mut self, dx: &[f64]) {
        let v3 = |i: usize| DVec3::new(dx[i], dx[i + 1], dx[i + 2]);
        self.nav.orientation = (exp_so3(v3(3 * THETA)) * self.nav.orientation).normalize();
        self.nav.position += v3(3 * POS);
        self.nav.velocity += v3(3 * VEL);
        self.nav.gyro_bias += v3(3 * BG);
        self.nav.accel_bias += v3(3 * BA);
        self.time_offset += dx[TD];
        for i in 0..self.clones.len() {
            let k = self.clone_index(i);
            let c = &mut self.clones[i];
            c.orientation = (exp_so3(v3(k)) * c.orientation).normalize();
            c.position += v3(k + 3);
        }
        for j in 0..self.landmarks.len() {
            let k = self.landmark_index(j);
            self.landmarks[j].position += v3(k);
        }
    }

    /// Adds a landmark at `position` whose error is related to the state
    /// by the whitened linear system `r1 = hx1 dx + hf1 df` (3 rows, from
    /// the null-space projection's first rows): `df = hf1^-1 (r1 - hx1
    /// dx - n)`. `cols` are the state indices of `hx1`'s columns.
    pub fn add_landmark(&mut self, id: u64, position: DVec3, hf1: &DMat3, hx1: &Mat, cols: &[usize], r1: DVec3) -> bool {
        let det = hf1.determinant();
        if !det.is_finite() || det.abs() < 1e-12 {
            return false;
        }
        let inv = hf1.inverse();
        let n = self.dim();
        // A = -hf1^-1 hx1 (3 x k): the landmark error's dependence on the
        // state; it also gets hf1^-1 (r1 - n): mean correction and noise.
        let mut a = Mat::zeros(3, cols.len());
        for i in 0..3 {
            for (k, _) in cols.iter().enumerate() {
                let mut s = 0.0;
                for j in 0..3 {
                    s -= inv.col(j)[i] * hx1[(j, k)];
                }
                a[(i, k)] = s;
            }
        }
        // P_fx = A P[cols, :] (3 x n), P_ff = A P[cols, cols] A^T + inv inv^T.
        let mut pcols = Mat::zeros(cols.len(), n);
        for (k, &c) in cols.iter().enumerate() {
            pcols.row_mut(k).copy_from_slice(self.cov.row(c));
        }
        let pfx = a.mul(&pcols);
        let mut pcc = Mat::zeros(cols.len(), cols.len());
        for (k, &c) in cols.iter().enumerate() {
            for (l, &d) in cols.iter().enumerate() {
                pcc[(k, l)] = self.cov[(c, d)];
            }
        }
        let mut pff = a.mul(&pcc).mul_transpose(&a);
        let noise = inv * inv.transpose();
        for i in 0..3 {
            for j in 0..3 {
                pff[(i, j)] += noise.col(j)[i];
            }
        }
        let correction = inv * r1;
        let at = n;
        let mut cov = self.cov.insert_square(at, 3);
        for i in 0..3 {
            for c in 0..n {
                cov[(at + i, c)] = pfx[(i, c)];
                cov[(c, at + i)] = pfx[(i, c)];
            }
            for j in 0..3 {
                cov[(at + i, at + j)] = 0.5 * (pff[(i, j)] + pff[(j, i)]);
            }
        }
        self.cov = cov;
        let position = position + correction;
        self.landmarks.push(LandmarkState {
            id,
            position,
            position_fej: position,
        });
        true
    }

    /// Standard deviations of the core error state's diagonal.
    pub fn core_sigmas(&self) -> [f64; CORE] {
        let mut out = [0.0; CORE];
        for (i, o) in out.iter_mut().enumerate() {
            *o = self.cov[(i, i)].max(0.0).sqrt();
        }
        out
    }

    /// The 6 x 6 covariance of the body's orientation and position.
    pub fn pose_covariance(&self) -> Mat {
        self.cov_sub(&[0, 1, 2, 3, 4, 5])
    }

    /// Whether the covariance is still sane (finite, positive diagonal).
    pub fn healthy(&self) -> bool {
        (0..self.dim()).all(|i| {
            let d = self.cov[(i, i)];
            d.is_finite() && d >= 0.0
        }) && self.nav.position.is_finite()
            && self.nav.velocity.is_finite()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter() -> Filter {
        let nav = NavState {
            t: 0.0,
            orientation: DQuat::from_rotation_y(0.4),
            position: DVec3::new(0.1, 0.2, 0.3),
            velocity: DVec3::new(0.5, 0.0, -0.2),
            gyro_bias: DVec3::ZERO,
            accel_bias: DVec3::ZERO,
        };
        let m = ImuMeasurement {
            t: 0.0,
            gyro: DVec3::new(0.2, -0.1, 0.3),
            accel: DVec3::new(0.0, 9.8, 0.0),
        };
        Filter::new(nav, m, 0.0, [DVec3::splat(0.01), DVec3::splat(0.02), DVec3::splat(0.1), DVec3::splat(0.003), DVec3::splat(0.05)], 0.003, crate::rig::tests_support::odyssey_noise())
    }

    #[test]
    fn cloning_and_marginalising_keep_the_covariance_consistent() {
        let mut f = filter();
        for i in 1..=30 {
            let m = ImuMeasurement {
                t: i as f64 * 1e-3,
                gyro: DVec3::new(0.2, -0.1, 0.3),
                accel: DVec3::new(0.1, 9.8, 0.0),
            };
            f.integrate(&m);
        }
        f.commit();
        let before = f.cov.clone();
        f.add_clone(1);
        assert_eq!(f.dim(), CORE + 6);
        // The clone's covariance equals the body pose covariance plus the
        // time-offset contribution, and it is positive semi-definite.
        let omega = f.nav.orientation * (f.last_measurement().gyro - f.nav.gyro_bias);
        let expected = before[(0, 0)] + 2.0 * omega.x * before[(0, TD)] + omega.x * omega.x * before[(TD, TD)];
        assert!((f.cov[(CORE, CORE)] - expected).abs() < 1e-15);
        let mut shifted = f.cov.clone();
        for i in 0..shifted.rows() {
            shifted[(i, i)] += 1e-12;
        }
        assert!(shifted.cholesky().is_some());
        f.remove_clone(0);
        assert!(f.cov.max_abs_diff(&before) < 1e-18);
    }

    #[test]
    fn an_update_on_position_shrinks_its_uncertainty_and_moves_it() {
        let mut f = filter();
        let before = f.cov[(3, 3)];
        // Measure position x with sigma 1 cm: whitened.
        let sigma = 0.01;
        let truth_x = 0.15;
        let mut h = Mat::zeros(1, 1);
        h[(0, 0)] = 1.0 / sigma;
        let r = [(truth_x - f.nav.position.x) / sigma];
        let result = f.update(&h, &[3], &r).unwrap();
        assert_eq!(result.rows, 1);
        let after = f.cov[(3, 3)];
        let expected = 1.0 / (1.0 / before + 1.0 / (sigma * sigma));
        assert!((after - expected).abs() < 1e-12);
        let k = before / (before + sigma * sigma);
        assert!((f.nav.position.x - (0.1 + k * 0.05)).abs() < 1e-12);
    }
}
