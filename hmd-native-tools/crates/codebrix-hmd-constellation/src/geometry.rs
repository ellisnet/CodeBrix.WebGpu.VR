//! Rigid transforms and a small dense matrix type, in double precision, for the whole
//! crate (and for `codebrix-hmd-tracking`'s controller position code, which uses
//! [`exp_so3`] and [`log_so3`]).
//!
//! Rotation vectors (axis times angle, radians) are the crate's small rotations: a pose
//! error is `exp_so3(dtheta) * estimate`, the perturbation applied on the left, so
//! `dtheta` is expressed in the frame the rotation maps into (the head or the world).

use glam::{DMat3, DQuat, DVec3};
use codebrix_hmd_core::Pose;

/// A rigid transform in double precision: `rotation * p + translation`.
///
/// Named `a_from_b`, it maps coordinates in frame `b` to frame `a`; it is
/// then also the pose of frame `b` in frame `a`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Isometry {
    /// Rotation (unit quaternion).
    pub rotation: DQuat,
    /// Translation, metres.
    pub translation: DVec3,
}

impl Default for Isometry {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Isometry {
    /// The transform that changes nothing.
    pub const IDENTITY: Isometry = Isometry { rotation: DQuat::IDENTITY, translation: DVec3::ZERO };

    /// A transform from its parts.
    pub fn new(rotation: DQuat, translation: DVec3) -> Self {
        Self { rotation, translation }
    }

    /// Maps a point.
    pub fn transform_point(&self, p: DVec3) -> DVec3 {
        self.rotation * p + self.translation
    }

    /// Maps a direction (rotation only).
    pub fn transform_vector(&self, v: DVec3) -> DVec3 {
        self.rotation * v
    }

    /// The inverse transform.
    pub fn inverse(&self) -> Isometry {
        let rotation = self.rotation.inverse();
        Isometry { rotation, translation: -(rotation * self.translation) }
    }

    /// `self * other`: applies `other` first.
    pub fn mul(&self, other: &Isometry) -> Isometry {
        Isometry {
            rotation: (self.rotation * other.rotation).normalize(),
            translation: self.transform_point(other.translation),
        }
    }

    /// From a `codebrix-hmd-core` pose.
    pub fn from_pose(pose: &Pose) -> Self {
        Self { rotation: pose.orientation.as_dquat().normalize(), translation: pose.position.as_dvec3() }
    }

    /// As a `codebrix-hmd-core` pose (single precision).
    pub fn to_pose(&self) -> Pose {
        Pose::new(self.rotation.as_quat(), self.translation.as_vec3())
    }
}

/// The rotation by the rotation vector `v` (axis times angle).
pub fn exp_so3(v: DVec3) -> DQuat {
    DQuat::from_scaled_axis(v)
}

/// The rotation vector of `q` (angle at most pi).
pub fn log_so3(q: DQuat) -> DVec3 {
    let q = if q.w < 0.0 { -q } else { q };
    q.to_scaled_axis()
}

/// The cross-product matrix: `skew(a) * b == a.cross(b)`.
pub fn skew(v: DVec3) -> DMat3 {
    DMat3::from_cols(DVec3::new(0.0, v.z, -v.y), DVec3::new(-v.z, 0.0, v.x), DVec3::new(v.y, -v.x, 0.0))
}

/// The angle between two rotations, radians.
pub fn rotation_angle(a: DQuat, b: DQuat) -> f64 {
    log_so3(a * b.inverse()).length()
}

/// Splits a rotation vector (expressed in a gravity-aligned frame whose up
/// direction is `up`) into its part about `up` (heading) and the rest
/// (tilt): returns (|tilt part|, heading part).
pub fn split_tilt_heading(v: DVec3, up: DVec3) -> (f64, f64) {
    let heading = v.dot(up);
    ((v - up * heading).length(), heading)
}

/// A dense row-major matrix of `f64`, for the small filters and solvers of
/// this crate (the filter's 15 x 15 covariance; the pose refinement's Jacobian, two rows
/// per matched LED and camera plus the prior's, by 6 columns).
#[derive(Debug, Clone, PartialEq)]
pub struct Matrix {
    /// Number of rows.
    pub rows: usize,
    /// Number of columns.
    pub cols: usize,
    /// Elements, row by row.
    pub data: Vec<f64>,
}

impl Matrix {
    /// All zeros.
    pub fn zeros(rows: usize, cols: usize) -> Self {
        Self { rows, cols, data: vec![0.0; rows * cols] }
    }

    /// The identity.
    pub fn identity(n: usize) -> Self {
        let mut m = Self::zeros(n, n);
        for i in 0..n {
            m.data[i * n + i] = 1.0;
        }
        m
    }

    /// Element `(r, c)`.
    pub fn get(&self, r: usize, c: usize) -> f64 {
        self.data[r * self.cols + c]
    }

    /// Sets element `(r, c)`.
    pub fn set(&mut self, r: usize, c: usize, v: f64) {
        self.data[r * self.cols + c] = v;
    }

    /// Adds `v` to element `(r, c)`.
    pub fn add_at(&mut self, r: usize, c: usize, v: f64) {
        self.data[r * self.cols + c] += v;
    }

    /// Writes a 3 x 3 block with its top-left corner at `(r, c)`.
    pub fn set_block3(&mut self, r: usize, c: usize, m: &DMat3) {
        for i in 0..3 {
            for j in 0..3 {
                self.set(r + i, c + j, m.col(j)[i]);
            }
        }
    }

    /// The 3 x 3 block with its top-left corner at `(r, c)`.
    pub fn block3(&self, r: usize, c: usize) -> DMat3 {
        DMat3::from_cols_array(&[
            self.get(r, c),
            self.get(r + 1, c),
            self.get(r + 2, c),
            self.get(r, c + 1),
            self.get(r + 1, c + 1),
            self.get(r + 2, c + 1),
            self.get(r, c + 2),
            self.get(r + 1, c + 2),
            self.get(r + 2, c + 2),
        ])
    }

    /// The transpose.
    pub fn transpose(&self) -> Matrix {
        let mut t = Matrix::zeros(self.cols, self.rows);
        for r in 0..self.rows {
            for c in 0..self.cols {
                t.data[c * self.rows + r] = self.data[r * self.cols + c];
            }
        }
        t
    }

    /// The product `self * other`.
    ///
    /// # Panics
    ///
    /// If the sizes do not fit.
    pub fn mul(&self, other: &Matrix) -> Matrix {
        assert_eq!(self.cols, other.rows, "matrix sizes do not fit");
        let mut out = Matrix::zeros(self.rows, other.cols);
        for r in 0..self.rows {
            for k in 0..self.cols {
                let a = self.data[r * self.cols + k];
                if a == 0.0 {
                    continue;
                }
                let row = &other.data[k * other.cols..(k + 1) * other.cols];
                let dst = &mut out.data[r * other.cols..(r + 1) * other.cols];
                for (d, b) in dst.iter_mut().zip(row) {
                    *d += a * b;
                }
            }
        }
        out
    }

    /// `self + other`.
    pub fn add(&self, other: &Matrix) -> Matrix {
        assert_eq!((self.rows, self.cols), (other.rows, other.cols));
        Matrix { rows: self.rows, cols: self.cols, data: self.data.iter().zip(&other.data).map(|(a, b)| a + b).collect() }
    }

    /// `self - other`.
    pub fn sub(&self, other: &Matrix) -> Matrix {
        assert_eq!((self.rows, self.cols), (other.rows, other.cols));
        Matrix { rows: self.rows, cols: self.cols, data: self.data.iter().zip(&other.data).map(|(a, b)| a - b).collect() }
    }

    /// Makes a square matrix exactly symmetric (mean of it and its transpose).
    pub fn symmetrise(&mut self) {
        let n = self.rows;
        for r in 0..n {
            for c in r + 1..n {
                let v = 0.5 * (self.get(r, c) + self.get(c, r));
                self.set(r, c, v);
                self.set(c, r, v);
            }
        }
    }

    /// The Cholesky factor `L` (lower triangular, `L L^T = self`) of a
    /// symmetric positive definite matrix; `None` if it is not.
    pub fn cholesky(&self) -> Option<Matrix> {
        let n = self.rows;
        let mut l = Matrix::zeros(n, n);
        for i in 0..n {
            for j in 0..=i {
                let mut sum = self.get(i, j);
                for k in 0..j {
                    sum -= l.get(i, k) * l.get(j, k);
                }
                if i == j {
                    if sum <= 0.0 || !sum.is_finite() {
                        return None;
                    }
                    l.set(i, i, sum.sqrt());
                } else {
                    l.set(i, j, sum / l.get(j, j));
                }
            }
        }
        Some(l)
    }

    /// The inverse of a symmetric positive definite matrix.
    #[allow(clippy::needless_range_loop)]
    pub fn inverse_spd(&self) -> Option<Matrix> {
        let n = self.rows;
        let l = self.cholesky()?;
        let mut inv = Matrix::zeros(n, n);
        for col in 0..n {
            // Solve L y = e_col, then L^T x = y.
            let mut y = vec![0.0; n];
            for i in 0..n {
                let mut sum = if i == col { 1.0 } else { 0.0 };
                for k in 0..i {
                    sum -= l.get(i, k) * y[k];
                }
                y[i] = sum / l.get(i, i);
            }
            for i in (0..n).rev() {
                let mut sum = y[i];
                for k in i + 1..n {
                    sum -= l.get(k, i) * inv.get(k, col);
                }
                inv.set(i, col, sum / l.get(i, i));
            }
        }
        Some(inv)
    }

    /// Solves `self * x = b` for a symmetric positive definite `self`.
    #[allow(clippy::needless_range_loop)]
    pub fn solve_spd(&self, b: &[f64]) -> Option<Vec<f64>> {
        let n = self.rows;
        let l = self.cholesky()?;
        let mut y = vec![0.0; n];
        for i in 0..n {
            let mut sum = b[i];
            for k in 0..i {
                sum -= l.get(i, k) * y[k];
            }
            y[i] = sum / l.get(i, i);
        }
        let mut x = vec![0.0; n];
        for i in (0..n).rev() {
            let mut sum = y[i];
            for k in i + 1..n {
                sum -= l.get(k, i) * x[k];
            }
            x[i] = sum / l.get(i, i);
        }
        Some(x)
    }

    /// `self * v`.
    pub fn mul_vec(&self, v: &[f64]) -> Vec<f64> {
        (0..self.rows).map(|r| (0..self.cols).map(|c| self.get(r, c) * v[c]).sum()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isometries_compose_and_invert() {
        let a = Isometry::new(DQuat::from_rotation_y(0.4), DVec3::new(1.0, 2.0, 3.0));
        let b = Isometry::new(DQuat::from_rotation_x(-0.3), DVec3::new(-0.5, 0.0, 0.2));
        let p = DVec3::new(0.1, -0.2, 0.3);
        assert!((a.mul(&b).transform_point(p) - a.transform_point(b.transform_point(p))).length() < 1e-12);
        assert!((a.inverse().transform_point(a.transform_point(p)) - p).length() < 1e-12);
        let v = DVec3::new(0.2, -0.1, 0.3);
        assert!((log_so3(exp_so3(v)) - v).length() < 1e-12);
        assert!((skew(v) * p - v.cross(p)).length() < 1e-15);
    }

    #[test]
    #[allow(clippy::needless_range_loop)]
    fn spd_matrices_are_solved_and_inverted() {
        let mut m = Matrix::zeros(3, 3);
        let a = [[4.0, 1.0, 0.5], [1.0, 3.0, 0.2], [0.5, 0.2, 2.0]];
        for r in 0..3 {
            for c in 0..3 {
                m.set(r, c, a[r][c]);
            }
        }
        let inv = m.inverse_spd().unwrap();
        let id = m.mul(&inv);
        for r in 0..3 {
            for c in 0..3 {
                assert!((id.get(r, c) - if r == c { 1.0 } else { 0.0 }).abs() < 1e-12);
            }
        }
        let x = m.solve_spd(&[1.0, 2.0, 3.0]).unwrap();
        let back = m.mul_vec(&x);
        assert!((back[0] - 1.0).abs() + (back[1] - 2.0).abs() + (back[2] - 3.0).abs() < 1e-12);
        let mut bad = Matrix::identity(2);
        bad.set(1, 1, -1.0);
        assert!(bad.cholesky().is_none());
        let block = DMat3::from_cols_array(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        let mut big = Matrix::zeros(5, 5);
        big.set_block3(1, 2, &block);
        assert_eq!(big.block3(1, 2), block);
        assert_eq!(big.transpose().get(2, 1), big.get(1, 2));
    }
}
