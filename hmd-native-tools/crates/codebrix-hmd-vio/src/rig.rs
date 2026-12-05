//! The sensor rig: where the motion sensor and the cameras sit relative to
//! each other and to the head, the cameras' lens models, and the motion
//! sensor's noise.
//!
//! # Frames
//!
//! * **Reference** (`R`): the calibration's reference frame (the first
//!   head-tracking camera, HT0), crate-wide axes.
//! * **Head** (`H`): halfway between the two eyes, exactly as
//!   [`codebrix_hmd_core::StereoOptics`] defines it; its orientation is the one the
//!   driver's motion samples are expressed in.
//! * **Body** (`I`): the frame the filter tracks. Axes of the head frame
//!   (so calibrated motion samples need no rotation), origin at the
//!   accelerometer (so the measured specific force is that of the body
//!   origin and needs no lever-arm correction).
//! * **Camera** (`C`): each camera's own frame, crate-wide axes (looks down
//!   -Z).
//!
//! Everything here comes from the headset's factory calibration (the JSON
//! stored in the headset and copied into every recording, parsed by
//! `codebrix-hmd-wmr` into a [`HeadsetCalibration`]; [`parse_calibration`]):
//! every camera whose purpose is head tracking (on the Samsung HMD Odyssey
//! two, HT0 and HT1, 640 x 480 pixels, with the lens model the
//! calibration states, [`LensModel`]), the accelerometer's position, and the two
//! displays' poses, from which the head frame follows. The accelerometer's
//! calibrated *orientation* is not used: the driver has already rotated the
//! samples into the head frame's axes. Nothing here is specific to one
//! model of the family beyond what its calibration states; the motion
//! sensor's noise comes from the headset profile ([`ImuNoise`]).
//!
//! [`RigCamera`] adds what the front end needs per pixel: an exact ray
//! ([`RigCamera::bearing`], the lens model inverted from a starting guess
//! read off a precomputed grid of rays every 4 pixels), the lens'
//! pixels-per-radian scale (which turns pixel noise into angular noise),
//! and the mask of pixels the lens model covers.

use glam::{DMat3, DQuat, DVec2, DVec3};
use codebrix_hmd_core::{CameraPurpose, HeadsetCalibration, HmdError, HmdResult, InertialSensorKind, LensModel};
use codebrix_hmd_profile::{HeadsetProfile, ImuNoiseFigures};

/// White noise and bias random walk of the motion sensor, as continuous-
/// time densities: a fact of the headset model, from its profile
/// (`tracking.motionSensorNoise`; [`ImuNoise::for_headset`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuNoise {
    /// Gyroscope white noise, rad/s/sqrt(Hz).
    pub gyro_noise: f64,
    /// Accelerometer white noise, m/s^2/sqrt(Hz).
    pub accel_noise: f64,
    /// Gyroscope bias random walk, rad/s^2/sqrt(Hz).
    pub gyro_bias_walk: f64,
    /// Accelerometer bias random walk, m/s^3/sqrt(Hz).
    pub accel_bias_walk: f64,
}

impl ImuNoise {
    /// The figures of a headset profile's `tracking.motionSensorNoise`.
    ///
    /// For the Samsung HMD Odyssey (its profile's notes have the same): white noise
    /// MEASURED on the development headset lying still (a recording of about 25 s,
    /// 24808 motion samples at about 1000 samples per second): per-sample, per-axis
    /// standard deviations of 0.002 to 0.003 rad/s and 0.014 to 0.016 m/s^2, that is
    /// about 9e-5 rad/s/sqrt(Hz) and 5e-4 m/s^2/sqrt(Hz) (the standard deviation
    /// divided by the square root of the sample rate); the profile rounds these up for
    /// margin (1.2e-4 and 6e-4). The factory calibration's own `Noise` figures (0.00095
    /// and 0.0107 on that headset, read by [`ImuNoise::from_calibration`]) are lower
    /// than this measurement. Its random walks (2e-5 rad/s^2/sqrt(Hz) and 3e-4
    /// m/s^3/sqrt(Hz)) are CHOSEN, not measured: reading the factory calibration's
    /// `BiasUncertainty` (1e-4 for the gyroscope, 1e-2 for the accelerometer on that
    /// headset, units undocumented) as variances gives bias standard deviations of
    /// 0.01 rad/s and 0.1 m/s^2, and the chosen walks let the biases drift by about 1.5
    /// and 2.3 hundredths of those over a minute (walk times the square root of 60 s).
    pub fn from_figures(f: &ImuNoiseFigures) -> Self {
        Self { gyro_noise: f.gyro_noise, accel_noise: f.accel_noise, gyro_bias_walk: f.gyro_bias_walk, accel_bias_walk: f.accel_bias_walk }
    }

    /// The headset's motion sensor noise: its profile's figures, or, when the profile
    /// gives none, the figures its calibration states (at 1000 samples per second, the
    /// rate of the family's motion sensor).
    pub fn for_headset(profile: &HeadsetProfile, calibration: &HeadsetCalibration) -> HmdResult<Self> {
        match &profile.tracking.motion_sensor_noise {
            Some(f) => Ok(Self::from_figures(f)),
            None => Self::from_calibration(calibration, 1000.0).ok_or_else(|| {
                HmdError::Calibration(format!(
                    "the headset profile \"{}\" gives no motion sensor noise and the calibration states none",
                    profile.id
                ))
            }),
        }
    }

    /// The noise the factory calibration states, read as the Samsung HMD Odyssey's profile
    /// reads it ([`ImuNoise::from_figures`]): the per-axis `Noise` figures as standard
    /// deviations of single samples taken at `sample_rate_hz` (white noise density = that
    /// figure / sqrt(rate)), and the per-axis `BiasUncertainty` figures as VARIANCES of the
    /// bias, so that its standard deviation is their square root; the bias random walk is
    /// then the one that lets the bias drift by [`BIAS_DRIFT_PER_MINUTE`] of that standard
    /// deviation over a minute (walk = fraction x sqrt(BiasUncertainty) / sqrt(60 s)).
    /// Returns `None` if the calibration lacks either sensor.
    ///
    /// The tracker uses it only for a headset whose profile gives no figures
    /// ([`ImuNoise::for_headset`]): a sibling model brought up before its own figures are
    /// measured. On the Odyssey's stored calibration it gives walks of about 2.6e-5
    /// rad/s^2/sqrt(Hz) and 2.6e-4 m/s^3/sqrt(Hz), beside the profile's chosen 2e-5 and
    /// 3e-4. (It used to take `BiasUncertainty` itself as the walk density: 1e-4 and 1e-2
    /// there, 5 and 33 times the Odyssey's chosen walks - inconsistent with the profile's
    /// reading of the same figures.)
    pub fn from_calibration(calibration: &HeadsetCalibration, sample_rate_hz: f64) -> Option<Self> {
        let gyro = calibration.inertial_sensor(InertialSensorKind::Gyroscope)?;
        let accel = calibration.inertial_sensor(InertialSensorKind::Accelerometer)?;
        let per_sample = |v: glam::Vec3| v.max_element() as f64 / sample_rate_hz.sqrt();
        let walk = |variance: glam::Vec3| (variance.max_element().max(0.0) as f64).sqrt() * BIAS_DRIFT_PER_MINUTE / 60f64.sqrt();
        Some(Self {
            gyro_noise: per_sample(gyro.noise_std),
            accel_noise: per_sample(accel.noise_std),
            gyro_bias_walk: walk(gyro.bias_variance),
            accel_bias_walk: walk(accel.bias_variance),
        })
    }
}

/// The share of the bias's stated standard deviation that the calibration-derived random walk
/// lets the bias drift over a minute ([`ImuNoise::from_calibration`]). CHOSEN, 0.02: between
/// the shares the Samsung HMD Odyssey profile's chosen walks give (about 0.015 for the
/// gyroscope, 0.023 for the accelerometer).
pub const BIAS_DRIFT_PER_MINUTE: f64 = 0.02;

/// Grid of rays at every `STEP`-th pixel, for fast and exact unprojection.
const STEP: usize = 4;

/// One camera of the rig.
#[derive(Debug, Clone)]
pub struct RigCamera {
    /// Index in [`HeadsetCalibration::cameras`].
    pub calibration_index: usize,
    /// Location name from the calibration (for example `HT0`).
    pub location: String,
    /// The lens model.
    pub lens: LensModel,
    /// Rotation from camera to body coordinates.
    pub body_from_camera: DMat3,
    /// The camera's optical centre in body coordinates, metres.
    pub position_in_body: DVec3,
    grid_width: usize,
    grid_height: usize,
    grid: Vec<Option<DVec3>>,
    mask: Vec<bool>,
}

impl RigCamera {
    fn new(calibration: &HeadsetCalibration, index: usize, body_in_reference: (DQuat, DVec3)) -> Self {
        let camera = &calibration.cameras[index];
        let lens = LensModel::of_camera(camera);
        let [w, h] = camera.sensor_size;
        let (w, h) = (w as usize, h as usize);
        let grid_width = w / STEP + 2;
        let grid_height = h / STEP + 2;
        let mut grid = Vec::with_capacity(grid_width * grid_height);
        let mut previous_row: Vec<Option<DVec3>> = vec![None; grid_width];
        for gy in 0..grid_height {
            let mut left: Option<DVec3> = None;
            for (gx, above) in previous_row.iter_mut().enumerate() {
                let pixel = DVec2::new((gx * STEP) as f64, (gy * STEP) as f64);
                let near = left.or(*above);
                let ray = match near {
                    Some(near) => lens.unproject_near(pixel, near),
                    None => lens.unproject(pixel),
                };
                grid.push(ray);
                *above = ray;
                left = ray;
            }
        }
        let mut mask = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                let (gx, gy) = (x / STEP, y / STEP);
                let i = gy * grid_width + gx;
                mask[y * w + x] = grid[i].is_some()
                    && grid[i + 1].is_some()
                    && grid[i + grid_width].is_some()
                    && grid[i + grid_width + 1].is_some();
            }
        }
        let (body_rotation, body_position) = body_in_reference;
        let reference_to_body = body_rotation.inverse();
        let camera_rotation = camera.pose.orientation.as_dquat();
        let camera_position = camera.pose.position.as_dvec3();
        Self {
            calibration_index: index,
            location: camera.location.clone(),
            lens,
            body_from_camera: DMat3::from_quat((reference_to_body * camera_rotation).normalize()),
            position_in_body: reference_to_body * (camera_position - body_position),
            grid_width,
            grid_height,
            grid,
            mask,
        }
    }

    /// Image width and height in pixels.
    pub fn image_size(&self) -> [u32; 2] {
        self.lens.image_size()
    }

    /// One flag per pixel (row by row): whether the lens model covers it.
    pub fn valid_mask(&self) -> &[bool] {
        &self.mask
    }

    fn grid_guess(&self, pixel: DVec2) -> Option<DVec3> {
        if !(pixel.x >= 0.0 && pixel.y >= 0.0) {
            return None;
        }
        let gx = (pixel.x / STEP as f64) as usize;
        let gy = (pixel.y / STEP as f64) as usize;
        if gx + 1 >= self.grid_width || gy + 1 >= self.grid_height {
            return None;
        }
        let i = gy * self.grid_width + gx;
        let fx = pixel.x / STEP as f64 - gx as f64;
        let fy = pixel.y / STEP as f64 - gy as f64;
        let a = self.grid[i]?;
        let b = self.grid[i + 1]?;
        let c = self.grid[i + self.grid_width]?;
        let d = self.grid[i + self.grid_width + 1]?;
        Some(((a * (1.0 - fx) + b * fx) * (1.0 - fy) + (c * (1.0 - fx) + d * fx) * fy).normalize())
    }

    /// The unit ray (camera frame) through a pixel, exactly; `None` where
    /// the lens model does not cover it.
    pub fn bearing(&self, pixel: DVec2) -> Option<DVec3> {
        let guess = self.grid_guess(pixel)?;
        self.lens.unproject_near(pixel, guess)
    }

    /// How many pixels one radian of viewing direction spans around a
    /// pixel (geometric mean of the two image directions).
    pub fn pixels_per_radian(&self, pixel: DVec2) -> Option<f64> {
        let s = STEP as f64;
        let here = self.grid_guess(pixel)?;
        let right = self.grid_guess(pixel + DVec2::new(s, 0.0)).or_else(|| self.grid_guess(pixel - DVec2::new(s, 0.0)))?;
        let down = self.grid_guess(pixel + DVec2::new(0.0, s)).or_else(|| self.grid_guess(pixel - DVec2::new(0.0, s)))?;
        let ax = here.angle_between(right);
        let ay = here.angle_between(down);
        (ax > 0.0 && ay > 0.0).then(|| s / (ax * ay).sqrt())
    }

    /// Projects a point given in this camera's frame to pixels.
    pub fn project(&self, point: DVec3) -> Option<DVec2> {
        self.lens.project(point)
    }

    /// Whether a pixel lies inside the image, at least `border` pixels from
    /// its edge, where the lens model is valid.
    pub fn in_view(&self, pixel: DVec2, border: f64) -> bool {
        let [w, h] = self.image_size();
        pixel.x >= border
            && pixel.y >= border
            && pixel.x <= w as f64 - 1.0 - border
            && pixel.y <= h as f64 - 1.0 - border
            && self.mask[pixel.y as usize * w as usize + pixel.x as usize]
    }
}

/// Parses a calibration in the Windows Mixed Reality headsets' JSON format
/// (as stored in the headset and in recordings) into the model-independent
/// description.
pub fn parse_calibration(json: &[u8]) -> HmdResult<HeadsetCalibration> {
    let config = codebrix_hmd_wmr::config::WmrConfig::parse(json).map_err(HmdError::Calibration)?;
    Ok(config.to_core(codebrix_hmd_core::HeadsetIdentity::default()))
}

/// The whole rig.
#[derive(Debug, Clone)]
pub struct Rig {
    /// The head-tracking cameras, in calibration order.
    pub cameras: Vec<RigCamera>,
    /// Rotation from head to body coordinates (the identity for drivers
    /// that deliver motion samples in the head frame).
    pub body_from_head: DMat3,
    /// The head frame's origin in body coordinates, metres.
    pub head_in_body: DVec3,
    /// Pose of the body frame in the reference frame (rotation, origin).
    pub body_in_reference: (DQuat, DVec3),
}

impl Rig {
    /// Builds the rig from a headset calibration: every head-tracking
    /// camera, the accelerometer's position and the head frame of the
    /// display calibration (the reference frame if there are no displays).
    pub fn from_calibration(calibration: &HeadsetCalibration) -> HmdResult<Self> {
        let accel = calibration
            .inertial_sensor(InertialSensorKind::Accelerometer)
            .ok_or_else(|| HmdError::Calibration("no accelerometer calibration".into()))?;
        // The head frame, as codebrix_hmd_core::StereoOptics defines it.
        let head_in_reference = match calibration.displays.as_slice() {
            [a, b, ..] => {
                let reference_to_head = a.pose.inverse().interpolate(&b.pose.inverse(), 0.5);
                let head = reference_to_head.inverse();
                (head.orientation.as_dquat().normalize(), head.position.as_dvec3())
            }
            _ => (DQuat::IDENTITY, DVec3::ZERO),
        };
        let body_in_reference = (head_in_reference.0, accel.pose.position.as_dvec3());
        let cameras: Vec<RigCamera> = calibration
            .cameras
            .iter()
            .enumerate()
            .filter(|(_, c)| c.purpose == CameraPurpose::HeadTracking)
            .map(|(i, _)| RigCamera::new(calibration, i, body_in_reference))
            .collect();
        if cameras.is_empty() {
            return Err(HmdError::Calibration("no head-tracking camera".into()));
        }
        let reference_to_body = body_in_reference.0.inverse();
        Ok(Self {
            cameras,
            body_from_head: DMat3::from_quat((reference_to_body * head_in_reference.0).normalize()),
            head_in_body: reference_to_body * (head_in_reference.1 - body_in_reference.1),
            body_in_reference,
        })
    }

    /// The rig camera for a calibration camera index.
    pub fn camera_by_calibration_index(&self, index: usize) -> Option<usize> {
        self.cameras.iter().position(|c| c.calibration_index == index)
    }

    /// Pose of camera `b` in camera `a`'s frame: rotation `a_from_b` and
    /// `b`'s centre in `a`'s coordinates.
    pub fn relative(&self, a: usize, b: usize) -> (DMat3, DVec3) {
        let ca = &self.cameras[a];
        let cb = &self.cameras[b];
        let a_from_body = ca.body_from_camera.transpose();
        (
            a_from_body * cb.body_from_camera,
            a_from_body * (cb.position_in_body - ca.position_in_body),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_record::synthetic::calibration_json;

    fn parse(json: &[u8]) -> HeadsetCalibration {
        parse_calibration(json).expect("parses")
    }

    #[test]
    fn rig_geometry_matches_the_calibration() {
        let calibration = parse(&calibration_json([640, 480]));
        let rig = Rig::from_calibration(&calibration).unwrap();
        assert_eq!(rig.cameras.len(), 2);
        // Camera 1 relative to camera 0 agrees with the calibration's own
        // relative pose.
        let (r01, t01) = rig.relative(0, 1);
        let pose = calibration.camera_relative_pose(0, 1).unwrap();
        assert!((t01 - pose.position.as_dvec3()).length() < 1e-6);
        let q = DQuat::from_mat3(&r01);
        assert!(q.angle_between(pose.orientation.as_dquat()) < 1e-6);
        // Exact unprojection through the grid.
        let camera = &rig.cameras[0];
        for i in 0..40 {
            let pixel = DVec2::new(37.3 + 14.1 * i as f64, 25.9 + 10.7 * i as f64);
            let ray = camera.bearing(pixel).unwrap();
            assert!((camera.project(ray).unwrap() - pixel).length() < 1e-6);
            let ppr = camera.pixels_per_radian(pixel).unwrap();
            assert!((100.0..400.0).contains(&ppr), "{ppr}");
        }
        assert!(camera.valid_mask()[240 * 640 + 320]);
    }

    fn odyssey_calibration() -> HeadsetCalibration {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../codebrix-hmd-wmr/tests/fixtures/odyssey-headset-calibration.json");
        parse(&std::fs::read(path).expect("the headset calibration fixture"))
    }

    #[test]
    fn the_odyssey_takes_its_profiles_figures_bit_for_bit() {
        let profile = codebrix_hmd_profile::testing::odyssey();
        let noise = ImuNoise::for_headset(&profile, &odyssey_calibration()).unwrap();
        // The profile's numbers exactly (the calibration fallback is not taken).
        assert_eq!(noise.gyro_noise.to_bits(), 1.2e-4f64.to_bits());
        assert_eq!(noise.accel_noise.to_bits(), 6.0e-4f64.to_bits());
        assert_eq!(noise.gyro_bias_walk.to_bits(), 2.0e-5f64.to_bits());
        assert_eq!(noise.accel_bias_walk.to_bits(), 3.0e-4f64.to_bits());
        assert_eq!(noise, tests_support::odyssey_noise());
    }

    #[test]
    fn the_calibration_fallback_reads_bias_uncertainty_as_a_variance_like_the_profile() {
        let calibration = odyssey_calibration();
        let noise = ImuNoise::from_calibration(&calibration, 1000.0).unwrap();
        let chosen = tests_support::odyssey_noise();
        // The walks agree with the profile's chosen ones within a factor of 1.5 (they were 5
        // and 33 times them when BiasUncertainty was taken as the walk itself).
        for (got, want) in [(noise.gyro_bias_walk, chosen.gyro_bias_walk), (noise.accel_bias_walk, chosen.accel_bias_walk)] {
            let ratio = got / want;
            assert!((1.0 / 1.5..1.5).contains(&ratio), "walk {got} against the profile's {want}");
        }
        // The rule itself: sqrt(variance) x the share / sqrt(60 s).
        let gyro = calibration.inertial_sensor(InertialSensorKind::Gyroscope).unwrap();
        let expected = (gyro.bias_variance.max_element() as f64).sqrt() * BIAS_DRIFT_PER_MINUTE / 60f64.sqrt();
        assert_eq!(noise.gyro_bias_walk, expected);
        // White noise as before: the stored Noise figure over sqrt(rate).
        assert_eq!(noise.gyro_noise, gyro.noise_std.max_element() as f64 / 1000f64.sqrt());
    }
}

/// Test support: the Samsung HMD Odyssey's noise figures, from its profile.
#[cfg(test)]
pub(crate) mod tests_support {
    use super::ImuNoise;

    /// The Odyssey profile's motion sensor noise.
    pub(crate) fn odyssey_noise() -> ImuNoise {
        ImuNoise::from_figures(&codebrix_hmd_profile::testing::odyssey().tracking.motion_sensor_noise.expect("stated"))
    }
}
