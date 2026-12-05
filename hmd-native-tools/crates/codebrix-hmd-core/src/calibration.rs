//! Factory calibration data, described independently of any headset protocol.

use glam::{Mat3, Vec2, Vec3};

use crate::pose::Pose;

/// Which eye a display (or lens) belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Eye {
    /// The wearer's left eye.
    Left,
    /// The wearer's right eye.
    Right,
}

impl Eye {
    /// Index used for per-eye arrays: 0 for left, 1 for right.
    pub fn index(self) -> usize {
        match self {
            Eye::Left => 0,
            Eye::Right => 1,
        }
    }
}

/// How the lens distorts one colour channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DistortionModel {
    /// Radial polynomial with three coefficients, in panel pixels.
    ///
    /// For a pixel offset `p` from `center` with `r2 = |p|^2`, the distorted
    /// offset is `p * (1 + k1 r2 + k2 r2^2 + k3 r2^3)`.
    Polynomial3K {
        /// Distortion centre in panel pixels.
        center: Vec2,
        /// The coefficients `k1`, `k2`, `k3`.
        k: [f64; 3],
    },
}

/// Calibration of one eye's display and lens.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayCalibration {
    /// The eye this display is seen by.
    pub eye: Eye,
    /// Size of the display panel in pixels, as the headset reports it. Some
    /// headsets (for example all Windows Mixed Reality ones) report the size
    /// of the whole side-by-side panel here, not the size of one eye's half.
    pub display_size: [u32; 2],
    /// Centre of the visible area in panel pixels.
    pub visible_center: Vec2,
    /// Radius of the visible area around `visible_center`, in pixels.
    pub visible_radius: f32,
    /// Projection from normalised image-plane coordinates `(x/z, y/z, 1)` to
    /// (undistorted) panel pixels.
    pub affine: Mat3,
    /// Lens distortion for the red, green and blue channels, in that order.
    pub distortion: [DistortionModel; 3],
    /// Pose of this eye's view relative to the headset reference frame (see
    /// [`HeadsetCalibration`]), in the crate-wide convention.
    pub pose: Pose,
    /// Field of view (horizontal, vertical) as the headset states it, if it
    /// stores one; `None` when it is missing or zero. The unit is not
    /// documented (degrees would be the obvious reading).
    pub stated_fov: Option<[f32; 2]>,
    /// Delay from vertical blanking to light, as the headset states it, if it
    /// stores one; `None` when it is missing or zero. The unit is not
    /// documented.
    pub stated_vblank_to_photon_latency: Option<f32>,
}

/// Why a camera is fitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraPurpose {
    /// Looks at the room for inside-out tracking.
    HeadTracking,
    /// Looks at the displays (factory use).
    DisplayObserver,
}

/// Intrinsic parameters of a camera lens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CameraIntrinsics {
    /// Rational lens model with six radial coefficients and tangential terms,
    /// with focal length and principal point in normalised image units. The 15
    /// stored values are, in order: principal point (2), focal length (2), `k1`
    /// to `k6`, centre of distortion (2), `p2`, `p1`, metric radius (Monado's
    /// `wmr_distortion_6KT`; THIRD-PARTY-NOTICES.txt 1.4 and 1.8). The formula is
    /// in `camera_model.rs`.
    Rational6KT {
        /// Principal point, as fractions of the image width and height (about
        /// 0.5, 0.5 on the Odyssey's tracking cameras).
        principal_point: Vec2,
        /// Focal length, as fractions of the image width and height (pixels =
        /// this times the image size).
        focal_length: Vec2,
        /// Radial coefficients `k1` to `k6`.
        k: [f32; 6],
        /// Centre of distortion, normalised image-plane coordinates (`x/z`,
        /// `y/z`, camera's native axes).
        distortion_center: Vec2,
        /// Tangential coefficient `p2` (stored in this order by the headset).
        p2: f32,
        /// Tangential coefficient `p1`.
        p1: f32,
        /// Radius, in normalised image-plane units from the centre of
        /// distortion, beyond which the model is not valid (about 2.79 on the
        /// Odyssey's tracking cameras, 1.4 on its display-observer cameras).
        metric_radius: f32,
    },
}

/// Calibration of one camera.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraCalibration {
    /// Location name as given by the headset (for example `HT0`).
    pub location: String,
    /// What the camera is for.
    pub purpose: CameraPurpose,
    /// Sensor size in pixels.
    pub sensor_size: [u32; 2],
    /// Pose relative to the headset reference frame (see
    /// [`HeadsetCalibration`]), in the crate-wide convention.
    pub pose: Pose,
    /// Lens model.
    pub intrinsics: CameraIntrinsics,
}

/// The kind of an inertial sensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InertialSensorKind {
    /// Accelerometer.
    Accelerometer,
    /// Gyroscope.
    Gyroscope,
    /// Magnetometer.
    Magnetometer,
}

/// Calibration of one inertial sensor.
///
/// A raw reading `r` is calibrated as `mix_matrix * r + bias`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InertialSensorCalibration {
    /// Which sensor this is.
    pub kind: InertialSensorKind,
    /// Pose relative to the headset reference frame (see
    /// [`HeadsetCalibration`]), in the crate-wide convention.
    pub pose: Pose,
    /// Scale and axis-misalignment correction.
    pub mix_matrix: Mat3,
    /// Offset added after the mixing matrix.
    pub bias: Vec3,
    /// The stored bias uncertainty per axis (Windows Mixed Reality: `BiasUncertainty`),
    /// read as a variance as Monado reads it; the headsets do not document its meaning or
    /// unit.
    pub bias_variance: Vec3,
    /// The stored measurement noise per axis (Windows Mixed Reality: the first three
    /// values of `Noise`), read as a standard deviation as Monado reads it; not
    /// documented by the headsets. On the development Odyssey it is lower than the noise
    /// measured with the headset lying still.
    pub noise_std: Vec3,
}

impl InertialSensorCalibration {
    /// A calibration that changes nothing.
    pub fn identity(kind: InertialSensorKind) -> Self {
        Self {
            kind,
            pose: Pose::IDENTITY,
            mix_matrix: Mat3::IDENTITY,
            bias: Vec3::ZERO,
            bias_variance: Vec3::ZERO,
            noise_std: Vec3::ZERO,
        }
    }

    /// Applies the mixing matrix and bias to a raw reading.
    pub fn apply(&self, raw: Vec3) -> Vec3 {
        self.mix_matrix * raw + self.bias
    }
}

/// Identification strings stored in the headset.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeadsetIdentity {
    /// Manufacturer name.
    pub manufacturer: String,
    /// Device (product) name.
    pub device: String,
    /// Serial number.
    pub serial: String,
    /// Unique identifier, if the headset has one.
    pub uid: String,
    /// Model name.
    pub name: String,
    /// Hardware or calibration revision.
    pub revision: String,
    /// Date of that revision.
    pub revision_date: String,
}

/// Everything the headset knows about itself from the factory.
///
/// Poses are relative to a headset-specific reference frame (for Windows Mixed
/// Reality headsets, the first head-tracking camera), converted into the
/// crate-wide convention (+X right, +Y up, -Z forward). The mixing matrices
/// and biases of the inertial sensors apply to raw readings in the sensor's
/// own axes.
#[derive(Debug, Clone, PartialEq)]
pub struct HeadsetCalibration {
    /// Identification strings.
    pub identity: HeadsetIdentity,
    /// One entry per eye, left first.
    pub displays: Vec<DisplayCalibration>,
    /// Calibrated inertial sensors.
    pub inertial_sensors: Vec<InertialSensorCalibration>,
    /// Cameras.
    pub cameras: Vec<CameraCalibration>,
}

impl HeadsetCalibration {
    /// The display calibration for one eye, if present.
    pub fn display(&self, eye: Eye) -> Option<&DisplayCalibration> {
        self.displays.iter().find(|d| d.eye == eye)
    }

    /// The calibration of one inertial sensor, if present.
    pub fn inertial_sensor(&self, kind: InertialSensorKind) -> Option<&InertialSensorCalibration> {
        self.inertial_sensors.iter().find(|s| s.kind == kind)
    }
}
