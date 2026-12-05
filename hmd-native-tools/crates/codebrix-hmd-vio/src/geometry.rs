//! Rotation helpers in `f64`.
//!
//! Quaternions are `glam`'s (Hamilton convention, `q * v` rotates `v`);
//! the exponential and logarithm map between rotations and rotation vectors
//! (axis times angle, radians). Yaw is measured about world +Y as the first
//! angle of the Y-X-Z Euler decomposition, which is how the crate fixes the
//! heading at initialisation ([`level_from_up`], [`yaw_of`]).

use glam::{DMat3, DQuat, DVec3};

/// The cross-product matrix: `skew(a) * b == a.cross(b)`.
#[inline]
pub fn skew(a: DVec3) -> DMat3 {
    DMat3::from_cols(
        DVec3::new(0.0, a.z, -a.y),
        DVec3::new(-a.z, 0.0, a.x),
        DVec3::new(a.y, -a.x, 0.0),
    )
}

/// The rotation by the rotation vector `v` (axis times angle).
#[inline]
pub fn exp_so3(v: DVec3) -> DQuat {
    DQuat::from_scaled_axis(v)
}

/// The rotation vector of a rotation (axis times angle, angle in `[0, pi]`).
#[inline]
pub fn log_so3(q: DQuat) -> DVec3 {
    let q = if q.w < 0.0 { -q } else { q };
    q.to_scaled_axis()
}

/// Two unit vectors that, with the unit vector `b`, form a right-handed
/// orthonormal basis: the tangent plane of the unit sphere at `b`.
#[inline]
pub fn tangent_basis(b: DVec3) -> (DVec3, DVec3) {
    let helper = if b.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
    let e1 = helper.cross(b).normalize();
    let e2 = b.cross(e1);
    (e1, e2)
}

/// The orientation with zero yaw (in the crate-wide sense: the head's -Z
/// axis projected onto the horizontal plane points along world -Z) whose
/// "up" agrees with `up_in_body` (unit vector, body coordinates).
pub fn level_from_up(up_in_body: DVec3) -> DQuat {
    let tilt = DQuat::from_rotation_arc(up_in_body.normalize(), DVec3::Y);
    remove_yaw(tilt)
}

/// `q` with its yaw (rotation about world +Y, Euler order Y-X-Z) removed.
pub fn remove_yaw(q: DQuat) -> DQuat {
    let (_yaw, pitch, roll) = q.to_euler(glam::EulerRot::YXZ);
    DQuat::from_euler(glam::EulerRot::YXZ, 0.0, pitch, roll)
}

/// Yaw of `q` (rotation about world +Y, Euler order Y-X-Z), radians.
pub fn yaw_of(q: DQuat) -> f64 {
    q.to_euler(glam::EulerRot::YXZ).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skew_is_the_cross_product() {
        let a = DVec3::new(0.3, -1.2, 2.0);
        let b = DVec3::new(-0.7, 0.4, 0.1);
        assert!((skew(a) * b - a.cross(b)).length() < 1e-15);
    }

    #[test]
    fn exp_and_log_round_trip() {
        let v = DVec3::new(0.4, -0.2, 1.1);
        assert!((log_so3(exp_so3(v)) - v).length() < 1e-12);
        assert!((log_so3(-exp_so3(v)) - v).length() < 1e-12);
    }

    #[test]
    fn tangent_basis_is_orthonormal() {
        for b in [DVec3::X, DVec3::NEG_Z, DVec3::new(0.3, 0.4, -0.2).normalize()] {
            let (e1, e2) = tangent_basis(b);
            assert!(e1.dot(b).abs() < 1e-12 && e2.dot(b).abs() < 1e-12 && e1.dot(e2).abs() < 1e-12);
            assert!((e1.cross(e2) - b).length() < 1e-12);
        }
    }

    #[test]
    fn levelling_keeps_pitch_and_roll_only() {
        let truth = DQuat::from_euler(glam::EulerRot::YXZ, 0.0, 0.3, -0.2);
        let up = truth.inverse() * DVec3::Y;
        let level = level_from_up(up);
        assert!(level.angle_between(truth) < 1e-9);
        let turned = DQuat::from_rotation_y(1.0) * truth;
        assert!((yaw_of(turned) - 1.0).abs() < 1e-9);
        assert!(remove_yaw(turned).angle_between(truth) < 1e-9);
    }
}
