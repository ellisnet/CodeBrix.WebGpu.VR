// The lens distortion formula is ported from Monado
// (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, file src/xrt/drivers/wmr/wmr_hmd.c
// (wmr_hmd_camera_project, and the description of the model above
// wmr_hmd_create_stereo_camera_calib). Copyright 2018, Philipp Zabel.
// Copyright 2020-2021, N Madsen. Copyright 2020-2023, Collabora, Ltd.
// Licensed under the Boost Software License 1.0 (BSL-1.0); see
// THIRD-PARTY-NOTICES.txt (section 1.8) in the workspace root.

//! Camera geometry: projecting points to pixels and pixels to rays, and the
//! relative pose of two cameras.

use glam::{DVec2, DVec3, Vec2, Vec3};

use crate::calibration::{CameraCalibration, CameraIntrinsics, CameraPurpose, HeadsetCalibration};
use crate::pose::Pose;

/// The Rational6KT parameters in pixel-independent form, as `f64`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rational6Kt {
    principal_point: DVec2,
    focal_length: DVec2,
    k: [f64; 6],
    distortion_center: DVec2,
    p1: f64,
    p2: f64,
    max_radius_squared: f64,
}

impl Rational6Kt {
    fn from(intrinsics: &CameraIntrinsics) -> Self {
        let CameraIntrinsics::Rational6KT {
            principal_point,
            focal_length,
            k,
            distortion_center,
            p2,
            p1,
            metric_radius,
        } = *intrinsics;
        Self {
            principal_point: principal_point.as_dvec2(),
            focal_length: focal_length.as_dvec2(),
            k: k.map(f64::from),
            distortion_center: distortion_center.as_dvec2(),
            p1: p1 as f64,
            p2: p2 as f64,
            max_radius_squared: (metric_radius as f64).powi(2),
        }
    }

    /// Applies the lens distortion to ideal normalised coordinates
    /// (`x/z`, `y/z` in the camera's native axes). Returns the distorted
    /// normalised coordinates and whether the point lies within the metric
    /// radius.
    ///
    /// Radial: `(1 + k1 r^2 + k2 r^4 + k3 r^6) / (1 + k4 r^2 + k5 r^4 + k6 r^6)`
    /// around the centre of distortion; tangential terms without the factor
    /// 2 that OpenCV's model has (the Azure Kinect variant of the model, as
    /// Monado describes it). Monado's `wmr_hmd_camera_project` leaves the
    /// centre of distortion and the metric radius out; applying them here was
    /// written for this project (THIRD-PARTY-NOTICES.txt 1.8). On the Odyssey's
    /// tracking cameras the centre is within 0.004 normalised units of the
    /// axis, so the difference is small there.
    fn distort(&self, ideal: DVec2) -> (DVec2, bool) {
        let p = ideal - self.distortion_center;
        let r2 = p.length_squared();
        let k = &self.k;
        let numerator = 1.0 + r2 * (k[0] + r2 * (k[1] + r2 * k[2]));
        let denominator = 1.0 + r2 * (k[3] + r2 * (k[4] + r2 * k[5]));
        let radial = numerator / denominator;
        let xy = p.x * p.y;
        let tangential = DVec2::new(
            self.p1 * xy + self.p2 * (r2 + 2.0 * p.x * p.x),
            self.p2 * xy + self.p1 * (r2 + 2.0 * p.y * p.y),
        );
        (
            p * radial + tangential + self.distortion_center,
            r2 <= self.max_radius_squared,
        )
    }

    /// Finds the ideal coordinates that distort to `distorted` (Newton's
    /// method). Returns `None` outside the metric radius, where the model
    /// folds over, or if the iteration does not converge.
    fn undistort(&self, distorted: DVec2) -> Option<DVec2> {
        self.undistort_from(distorted, distorted)
    }

    /// [`undistort`](Self::undistort) starting from the ideal coordinates
    /// `start` (converges in a few steps from a close guess).
    fn undistort_from(&self, distorted: DVec2, start: DVec2) -> Option<DVec2> {
        const STEP: f64 = 1e-7;
        let mut ideal = start;
        for _ in 0..100 {
            let (current, _) = self.distort(ideal);
            let residual = current - distorted;
            if residual.length() < 1e-13 {
                let (_, valid) = self.distort(ideal);
                return (valid && self.jacobian_det(ideal, STEP) > 0.0).then_some(ideal);
            }
            // Central differences. At this step rounding limits the derivative to
            // about 1e-9 relative accuracy; that only slows the last Newton step a
            // little, because the residual itself is evaluated exactly.
            let dx = (self.distort(ideal + DVec2::X * STEP).0
                - self.distort(ideal - DVec2::X * STEP).0)
                / (2.0 * STEP);
            let dy = (self.distort(ideal + DVec2::Y * STEP).0
                - self.distort(ideal - DVec2::Y * STEP).0)
                / (2.0 * STEP);
            let det = dx.x * dy.y - dy.x * dx.y;
            if det.abs() < 1e-12 {
                return None;
            }
            // Solve [dx dy] * delta = residual.
            let delta = DVec2::new(
                (residual.x * dy.y - dy.x * residual.y) / det,
                (dx.x * residual.y - residual.x * dx.y) / det,
            );
            ideal -= delta;
            if !ideal.is_finite() || ideal.length_squared() > 16.0 * self.max_radius_squared {
                return None;
            }
        }
        None
    }

    fn jacobian_det(&self, at: DVec2, step: f64) -> f64 {
        let dx = (self.distort(at + DVec2::X * step).0 - self.distort(at - DVec2::X * step).0)
            / (2.0 * step);
        let dy = (self.distort(at + DVec2::Y * step).0 - self.distort(at - DVec2::Y * step).0)
            / (2.0 * step);
        dx.x * dy.y - dy.x * dx.y
    }

    /// Distorted normalised coordinates to pixels for an image of `size`.
    fn distorted_to_pixel(&self, distorted: DVec2, size: DVec2) -> DVec2 {
        (self.focal_length * distorted + self.principal_point) * size
    }

    /// Pixels to distorted normalised coordinates.
    fn pixel_to_distorted(&self, pixel: DVec2, size: DVec2) -> DVec2 {
        (pixel / size - self.principal_point) / self.focal_length
    }
}

impl CameraIntrinsics {
    /// Projects a point to pixel coordinates in an image of `image_size`
    /// (width, height) pixels.
    ///
    /// The point is given in the camera's own frame in the crate-wide
    /// convention (+X right, +Y up, -Z forward: the camera looks down -Z).
    /// Pixel coordinates have (0, 0) at the top-left of the image, x to the
    /// right and y down; the normalised principal point and focal length
    /// are scaled by the image size, as Monado does.
    ///
    /// Returns `None` for points behind the camera or outside the radius in
    /// which the lens model is valid.
    pub fn project(&self, image_size: [u32; 2], point: Vec3) -> Option<Vec2> {
        let model = Rational6Kt::from(self);
        // Native camera axes: +X right, +Y down, +Z forward.
        let native = point.as_dvec3() * glam::DVec3::new(1.0, -1.0, -1.0);
        if native.z <= 0.0 {
            return None;
        }
        let ideal = DVec2::new(native.x / native.z, native.y / native.z);
        let (distorted, valid) = model.distort(ideal);
        let size = DVec2::new(image_size[0] as f64, image_size[1] as f64);
        valid.then(|| model.distorted_to_pixel(distorted, size).as_vec2())
    }

    /// The direction (unit vector, in the camera's own frame, crate-wide
    /// convention) from which light reaches the given pixel; the inverse of
    /// [`project`](Self::project).
    ///
    /// Returns `None` for pixels that the lens model does not cover.
    pub fn unproject(&self, image_size: [u32; 2], pixel: Vec2) -> Option<Vec3> {
        let model = Rational6Kt::from(self);
        let size = DVec2::new(image_size[0] as f64, image_size[1] as f64);
        let ideal = model.undistort(model.pixel_to_distorted(pixel.as_dvec2(), size))?;
        let native = glam::DVec3::new(ideal.x, ideal.y, 1.0).normalize();
        Some((native * glam::DVec3::new(1.0, -1.0, -1.0)).as_vec3())
    }
}

/// A camera's lens model with its parameters converted once, for repeated
/// use in `f64` (the per-call conversions of [`CameraIntrinsics::project`]
/// and [`CameraIntrinsics::unproject`] are avoided). Same conventions as
/// those: points and rays in the camera's frame in the crate-wide
/// convention, pixels from the top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensModel {
    model: Rational6Kt,
    size: DVec2,
    image_size: [u32; 2],
}

impl LensModel {
    /// The lens model of `intrinsics` for images of `image_size` pixels.
    pub fn new(intrinsics: &CameraIntrinsics, image_size: [u32; 2]) -> Self {
        Self {
            model: Rational6Kt::from(intrinsics),
            size: DVec2::new(image_size[0] as f64, image_size[1] as f64),
            image_size,
        }
    }

    /// The lens model of a calibrated camera at its sensor size.
    pub fn of_camera(camera: &CameraCalibration) -> Self {
        Self::new(&camera.intrinsics, camera.sensor_size)
    }

    /// Image size in pixels (width, height).
    pub fn image_size(&self) -> [u32; 2] {
        self.image_size
    }

    /// Projects a point to pixel coordinates; `None` behind the camera or
    /// outside the radius in which the model is valid.
    pub fn project(&self, point: DVec3) -> Option<DVec2> {
        let native = point * DVec3::new(1.0, -1.0, -1.0);
        if native.z <= 0.0 {
            return None;
        }
        let ideal = DVec2::new(native.x / native.z, native.y / native.z);
        let (distorted, valid) = self.model.distort(ideal);
        valid.then(|| self.model.distorted_to_pixel(distorted, self.size))
    }

    /// The unit ray through a pixel; `None` where the model does not cover
    /// the pixel.
    pub fn unproject(&self, pixel: DVec2) -> Option<DVec3> {
        let ideal = self.model.undistort(self.model.pixel_to_distorted(pixel, self.size))?;
        Some(Self::ray(ideal))
    }

    /// [`unproject`](Self::unproject), with the search started from the
    /// ray `near` (a ray close to the answer, such as the ray of a nearby
    /// pixel): the same result in fewer steps.
    pub fn unproject_near(&self, pixel: DVec2, near: DVec3) -> Option<DVec3> {
        let native = near * DVec3::new(1.0, -1.0, -1.0);
        let start = if native.z > 1e-6 {
            DVec2::new(native.x / native.z, native.y / native.z)
        } else {
            self.model.pixel_to_distorted(pixel, self.size)
        };
        let ideal = self
            .model
            .undistort_from(self.model.pixel_to_distorted(pixel, self.size), start)?;
        Some(Self::ray(ideal))
    }

    fn ray(ideal: DVec2) -> DVec3 {
        DVec3::new(ideal.x, ideal.y, 1.0).normalize() * DVec3::new(1.0, -1.0, -1.0)
    }
}

impl CameraCalibration {
    /// Projects a point in this camera's frame to pixels; see
    /// [`CameraIntrinsics::project`].
    pub fn project(&self, point: Vec3) -> Option<Vec2> {
        self.intrinsics.project(self.sensor_size, point)
    }

    /// The direction a pixel looks at; see [`CameraIntrinsics::unproject`].
    pub fn unproject(&self, pixel: Vec2) -> Option<Vec3> {
        self.intrinsics.unproject(self.sensor_size, pixel)
    }
}

/// Two head-tracking cameras used as a stereo pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StereoPair {
    /// Index of the first camera in [`HeadsetCalibration::cameras`].
    pub first: usize,
    /// Index of the second camera.
    pub second: usize,
    /// Pose of the second camera in the first camera's frame: maps points
    /// in the second camera's frame to the first camera's frame.
    pub second_in_first: Pose,
}

impl StereoPair {
    /// Distance between the two cameras' optical centres, in metres.
    pub fn baseline(&self) -> f32 {
        self.second_in_first.position.length()
    }

    /// Angle between the two cameras' viewing directions, in radians.
    pub fn convergence_angle(&self) -> f32 {
        let forward = Vec3::NEG_Z;
        forward.angle_between(self.second_in_first.orientation * forward)
    }
}

impl HeadsetCalibration {
    /// Pose of camera `to` in the frame of camera `from` (maps points in
    /// `to`'s frame to `from`'s frame). `None` if an index is out of range.
    pub fn camera_relative_pose(&self, from: usize, to: usize) -> Option<Pose> {
        let from = self.cameras.get(from)?;
        let to = self.cameras.get(to)?;
        Some(from.pose.inverse().mul_pose(&to.pose))
    }

    /// The first two head-tracking cameras as a stereo pair.
    pub fn head_tracking_stereo_pair(&self) -> Option<StereoPair> {
        let mut tracking = self
            .cameras
            .iter()
            .enumerate()
            .filter(|(_, c)| c.purpose == CameraPurpose::HeadTracking)
            .map(|(i, _)| i);
        let first = tracking.next()?;
        let second = tracking.next()?;
        Some(StereoPair {
            first,
            second,
            second_in_first: self.camera_relative_pose(first, second)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;

    /// Parameters of the same order as those of a real head-tracking camera
    /// (wide angle, strong rational distortion), but made up.
    fn wide_angle() -> CameraIntrinsics {
        CameraIntrinsics::Rational6KT {
            principal_point: Vec2::new(0.501, 0.488),
            focal_length: Vec2::new(0.42, 0.56),
            k: [0.66, 0.41, 0.004, 0.93, 0.49, 0.06],
            distortion_center: Vec2::new(0.0006, -0.0012),
            p2: 0.00013,
            p1: 0.00009,
            metric_radius: 2.8,
        }
    }

    const SIZE: [u32; 2] = [640, 480];

    #[test]
    fn pixels_round_trip_through_rays() {
        let camera = wide_angle();
        let mut covered = 0;
        let mut total = 0;
        for y in (0..=480).step_by(16) {
            for x in (0..=640).step_by(16) {
                total += 1;
                let pixel = Vec2::new(x as f32, y as f32);
                let Some(ray) = camera.unproject(SIZE, pixel) else {
                    continue;
                };
                covered += 1;
                assert!((ray.length() - 1.0).abs() < 1e-5);
                assert!(ray.z < 0.0, "rays point forward (-Z)");
                let back = camera.project(SIZE, ray * 3.0).unwrap();
                assert!(
                    (back - pixel).length() < 1e-3,
                    "{pixel} -> {ray} -> {back}"
                );
            }
        }
        // The model covers most of the sensor, centre included.
        assert!(covered * 10 >= total * 9, "{covered} of {total} pixels");
        assert!(camera.unproject(SIZE, Vec2::new(320.0, 240.0)).is_some());
    }

    #[test]
    fn points_round_trip_through_pixels() {
        let camera = wide_angle();
        for i in 0..200 {
            // Directions up to about 54 degrees (0.95 rad) off axis, all around.
            let azimuth = i as f32 * 0.7;
            let off_axis = (i % 20) as f32 * 0.05;
            let direction = Quat::from_rotation_z(azimuth)
                * Quat::from_rotation_x(off_axis)
                * Vec3::NEG_Z;
            let point = direction * (0.5 + (i % 7) as f32);
            let pixel = camera.project(SIZE, point).unwrap();
            let ray = camera.unproject(SIZE, pixel).unwrap();
            assert!(
                (ray - direction.normalize()).length() < 1e-5,
                "{direction} -> {pixel} -> {ray}"
            );
        }
    }

    #[test]
    fn prepared_lens_model_agrees_with_the_intrinsics() {
        let camera = wide_angle();
        let lens = LensModel::new(&camera, SIZE);
        assert_eq!(lens.image_size(), SIZE);
        for i in 0..50 {
            let pixel = DVec2::new(30.0 + 11.7 * i as f64, 20.0 + 8.9 * i as f64);
            let ray = lens.unproject(pixel).unwrap();
            let reference = camera.unproject(SIZE, pixel.as_vec2()).unwrap().as_dvec3();
            assert!((ray - reference).length() < 1e-6);
            let near = lens.unproject(pixel + DVec2::new(3.0, -2.0)).unwrap();
            assert!((lens.unproject_near(pixel, near).unwrap() - ray).length() < 1e-12);
            let back = lens.project(ray * 2.5).unwrap();
            assert!((back - pixel).length() < 1e-8, "{pixel} -> {back}");
        }
        assert!(lens.project(DVec3::Z).is_none());
    }

    #[test]
    fn axes_follow_the_crate_convention() {
        let camera = wide_angle();
        let centre = camera.project(SIZE, Vec3::NEG_Z).unwrap();
        // Straight ahead lands near the principal point (offset only by the
        // small distortion-centre and tangential terms).
        assert!((centre - Vec2::new(320.64, 234.24)).length() < 1.0, "{centre}");
        // Up (+Y) is towards smaller pixel rows, right (+X) to larger columns.
        let up = camera.project(SIZE, Vec3::new(0.0, 0.2, -1.0)).unwrap();
        let right = camera.project(SIZE, Vec3::new(0.2, 0.0, -1.0)).unwrap();
        assert!(up.y < centre.y - 20.0);
        assert!(right.x > centre.x + 20.0);
        // Behind the camera and far outside the metric radius: nothing.
        assert!(camera.project(SIZE, Vec3::Z).is_none());
        assert!(camera.project(SIZE, Vec3::new(10.0, 0.0, -1.0)).is_none());
        assert!(camera.unproject(SIZE, Vec2::new(5000.0, 240.0)).is_none());
    }

    #[test]
    fn without_distortion_the_model_is_a_pinhole() {
        let camera = CameraIntrinsics::Rational6KT {
            principal_point: Vec2::new(0.5, 0.5),
            focal_length: Vec2::new(0.5, 0.5),
            k: [0.0; 6],
            distortion_center: Vec2::ZERO,
            p2: 0.0,
            p1: 0.0,
            metric_radius: 10.0,
        };
        let pixel = camera.project([100, 100], Vec3::new(1.0, -1.0, -2.0)).unwrap();
        // x/z = 0.5 -> 0.5 * 0.5 + 0.5 = 0.75 of the width; y down.
        assert!((pixel - Vec2::new(75.0, 75.0)).length() < 1e-4, "{pixel}");
    }

    #[test]
    fn stereo_pair_relative_pose() {
        use crate::calibration::HeadsetIdentity;
        let camera = |location: &str, pose: Pose| CameraCalibration {
            location: location.to_string(),
            purpose: CameraPurpose::HeadTracking,
            sensor_size: SIZE,
            pose,
            intrinsics: wide_angle(),
        };
        // Second camera 10 cm to the right, turned 45 degrees to the right.
        let turned = Pose::new(
            Quat::from_rotation_y(-std::f32::consts::FRAC_PI_4),
            Vec3::new(0.1, 0.0, 0.0),
        );
        let calibration = HeadsetCalibration {
            identity: HeadsetIdentity::default(),
            displays: Vec::new(),
            inertial_sensors: Vec::new(),
            cameras: vec![camera("HT0", Pose::IDENTITY), camera("HT1", turned)],
        };
        let pair = calibration.head_tracking_stereo_pair().unwrap();
        assert_eq!((pair.first, pair.second), (0, 1));
        assert!((pair.baseline() - 0.1).abs() < 1e-6);
        assert!((pair.convergence_angle().to_degrees() - 45.0).abs() < 1e-3);
        // A point straight ahead of the second camera is ahead and to the
        // right of the first.
        let p = pair.second_in_first.transform_point(Vec3::NEG_Z);
        assert!(p.x > 0.1 && p.z < 0.0);
        let back = calibration.camera_relative_pose(1, 0).unwrap();
        assert!((back.transform_point(p) - Vec3::NEG_Z).length() < 1e-5);
        assert!(calibration.camera_relative_pose(0, 2).is_none());
    }
}
