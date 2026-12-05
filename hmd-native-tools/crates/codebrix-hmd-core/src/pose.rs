//! Rigid transforms.

use glam::{Quat, Vec3};

/// A rigid transform: a rotation followed by a translation.
///
/// Applied to a point `p` it gives `orientation * p + position`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Rotation part (unit quaternion).
    pub orientation: Quat,
    /// Translation part, in metres.
    pub position: Vec3,
}

impl Default for Pose {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Pose {
    /// The transform that changes nothing.
    pub const IDENTITY: Pose = Pose {
        orientation: Quat::IDENTITY,
        position: Vec3::ZERO,
    };

    /// Creates a pose from its parts.
    pub fn new(orientation: Quat, position: Vec3) -> Self {
        Self {
            orientation,
            position,
        }
    }

    /// Transforms a point.
    pub fn transform_point(&self, point: Vec3) -> Vec3 {
        self.orientation * point + self.position
    }

    /// Composition `self * other`: the result applies `other` first, then `self`.
    pub fn mul_pose(&self, other: &Pose) -> Pose {
        Pose {
            orientation: (self.orientation * other.orientation).normalize(),
            position: self.transform_point(other.position),
        }
    }

    /// The inverse transform.
    pub fn inverse(&self) -> Pose {
        let orientation = self.orientation.inverse();
        Pose {
            orientation,
            position: -(orientation * self.position),
        }
    }

    /// Interpolates between two poses: spherical for the rotation, linear for
    /// the translation. `t = 0` gives `self`, `t = 1` gives `other`.
    pub fn interpolate(&self, other: &Pose, t: f32) -> Pose {
        Pose {
            orientation: self.orientation.slerp(other.orientation, t),
            position: self.position.lerp(other.position, t),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_undoes_the_transform() {
        let pose = Pose::new(Quat::from_rotation_y(0.7), Vec3::new(1.0, 2.0, 3.0));
        let point = Vec3::new(-0.5, 0.25, 4.0);
        let back = pose.inverse().transform_point(pose.transform_point(point));
        assert!((back - point).length() < 1e-5);
    }

    #[test]
    fn composition_applies_right_operand_first() {
        let a = Pose::new(Quat::from_rotation_z(0.3), Vec3::X);
        let b = Pose::new(Quat::from_rotation_x(-0.4), Vec3::Y);
        let point = Vec3::new(0.1, 0.2, 0.3);
        let composed = a.mul_pose(&b).transform_point(point);
        let stepwise = a.transform_point(b.transform_point(point));
        assert!((composed - stepwise).length() < 1e-5);
    }
}
