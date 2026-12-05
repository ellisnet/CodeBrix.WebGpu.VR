//! [`Aabb`] (axis-aligned bounding boxes) and [`Frustum`] (the six planes of a view), with the
//! culling test the renderer uses.

use glam::{Mat4, Vec3, Vec4};

/// An axis-aligned box. The empty box has `min` above `max`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    /// The minimum corner.
    pub min: Vec3,
    /// The maximum corner.
    pub max: Vec3,
}

impl Aabb {
    /// The empty box (the identity of [`Aabb::union`]).
    pub const EMPTY: Aabb = Aabb { min: Vec3::splat(f32::INFINITY), max: Vec3::splat(f32::NEG_INFINITY) };

    /// A box from two corners.
    pub fn new(min: Vec3, max: Vec3) -> Aabb {
        Aabb { min, max }
    }

    /// True when the box holds nothing.
    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y || self.min.z > self.max.z
    }

    /// The centre.
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Half the size along each axis.
    pub fn half_extents(&self) -> Vec3 {
        (self.max - self.min) * 0.5
    }

    /// The size along each axis.
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    /// The smallest box holding both.
    pub fn union(&self, other: &Aabb) -> Aabb {
        Aabb { min: self.min.min(other.min), max: self.max.max(other.max) }
    }

    /// The box grown to hold a point.
    pub fn including(&self, point: Vec3) -> Aabb {
        Aabb { min: self.min.min(point), max: self.max.max(point) }
    }

    /// The axis-aligned box around this box transformed by `matrix` (an affine transform).
    pub fn transformed(&self, matrix: &Mat4) -> Aabb {
        if self.is_empty() {
            return *self;
        }
        let center = matrix.transform_point3(self.center());
        let half = self.half_extents();
        let x = matrix.x_axis.truncate().abs() * half.x;
        let y = matrix.y_axis.truncate().abs() * half.y;
        let z = matrix.z_axis.truncate().abs() * half.z;
        let extent = x + y + z;
        Aabb { min: center - extent, max: center + extent }
    }

    /// The radius of the sphere around the box's centre that holds it.
    pub fn radius(&self) -> f32 {
        if self.is_empty() { 0.0 } else { self.half_extents().length() }
    }

    /// The distance from a point to the box (0 inside).
    pub fn distance_to(&self, point: Vec3) -> f32 {
        let outside = (self.min - point).max(point - self.max).max(Vec3::ZERO);
        outside.length()
    }
}

/// The six planes of a view volume, each `(normal, distance)` with the inside where
/// `dot(normal, p) + distance >= 0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frustum {
    /// Left, right, bottom, top, near, far.
    pub planes: [Vec4; 6],
}

impl Frustum {
    /// The frustum of a world-to-clip matrix with WebGPU's clip space (depth 0 to 1).
    pub fn from_view_projection(m: &Mat4) -> Frustum {
        let r0 = m.row(0);
        let r1 = m.row(1);
        let r2 = m.row(2);
        let r3 = m.row(3);
        let normalize = |p: Vec4| {
            let length = p.truncate().length();
            if length > 0.0 { p / length } else { p }
        };
        Frustum { planes: [normalize(r3 + r0), normalize(r3 - r0), normalize(r3 + r1), normalize(r3 - r1), normalize(r2), normalize(r3 - r2)] }
    }

    /// True when some of the box may be inside (the usual conservative test: a box is out only
    /// when it is wholly behind one plane).
    pub fn intersects_box(&self, aabb: &Aabb) -> bool {
        if aabb.is_empty() {
            return false;
        }
        let center = aabb.center();
        let half = aabb.half_extents();
        self.planes.iter().all(|plane| {
            let normal = plane.truncate();
            let reach = half.dot(normal.abs());
            normal.dot(center) + plane.w + reach >= 0.0
        })
    }

    /// True when some of the sphere may be inside.
    pub fn intersects_sphere(&self, center: Vec3, radius: f32) -> bool {
        self.planes.iter().all(|plane| plane.truncate().dot(center) + plane.w >= -radius)
    }
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, Vec3};

    use super::{Aabb, Frustum};

    fn view_proj() -> Mat4 {
        // Looking down -Z from the origin, 90 degrees wide, near 0.1, far 100, depth 0..1.
        let (near, far) = (0.1f32, 100.0f32);
        glam::Mat4::from_cols(
            glam::Vec4::new(1.0, 0.0, 0.0, 0.0),
            glam::Vec4::new(0.0, 1.0, 0.0, 0.0),
            glam::Vec4::new(0.0, 0.0, far / (near - far), -1.0),
            glam::Vec4::new(0.0, 0.0, near * far / (near - far), 0.0),
        )
    }

    #[test]
    fn a_box_ahead_is_in_and_one_behind_is_out() {
        let frustum = Frustum::from_view_projection(&view_proj());
        assert!(frustum.intersects_box(&Aabb::new(Vec3::new(-1.0, -1.0, -11.0), Vec3::new(1.0, 1.0, -9.0))));
        assert!(!frustum.intersects_box(&Aabb::new(Vec3::new(-1.0, -1.0, 9.0), Vec3::new(1.0, 1.0, 11.0))));
        // Beside the 45-degree edge at 10 m ahead: x beyond 10 is out.
        assert!(!frustum.intersects_box(&Aabb::new(Vec3::new(10.5, -1.0, -10.0), Vec3::new(11.0, 1.0, -9.9))));
        // Straddling the edge: in.
        assert!(frustum.intersects_box(&Aabb::new(Vec3::new(9.0, -1.0, -10.0), Vec3::new(11.0, 1.0, -9.9))));
        // Beyond the far plane: out.
        assert!(!frustum.intersects_box(&Aabb::new(Vec3::new(-1.0, -1.0, -120.0), Vec3::new(1.0, 1.0, -110.0))));
        assert!(frustum.intersects_sphere(Vec3::new(0.0, 0.0, -50.0), 1.0));
        assert!(!frustum.intersects_sphere(Vec3::new(0.0, 0.0, 5.0), 1.0));
    }

    #[test]
    fn a_transformed_box_holds_the_turned_corners() {
        let unit = Aabb::new(Vec3::splat(-1.0), Vec3::splat(1.0));
        let turned = unit.transformed(&Mat4::from_rotation_y(std::f32::consts::FRAC_PI_4));
        assert!((turned.max.x - std::f32::consts::SQRT_2).abs() < 1e-5);
        assert!((turned.max.y - 1.0).abs() < 1e-5);
        let moved = unit.transformed(&Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0)));
        assert_eq!(moved.center(), Vec3::new(5.0, 0.0, 0.0));
        assert!(Aabb::EMPTY.is_empty());
        assert_eq!(Aabb::EMPTY.union(&unit), unit);
        assert_eq!(unit.distance_to(Vec3::new(4.0, 0.0, 0.0)), 3.0);
    }
}
