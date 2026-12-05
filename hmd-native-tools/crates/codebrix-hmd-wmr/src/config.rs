// Ported from Monado (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, files src/xrt/drivers/wmr/wmr_config.c
// and wmr_config.h (Copyright 2021, Jan Schmidt), licensed under the Boost
// Software License 1.0 (BSL-1.0). See THIRD-PARTY-NOTICES.txt in the
// workspace root.

//! Parsing of the JSON calibration stored in Windows Mixed Reality headsets,
//! and conversion into the model-independent types of `codebrix-hmd-core`.
//!
//! The JSON comes out of the headset through `readout.rs` and
//! [`crate::config_key`]. Its `CalibrationInformation` object holds `Displays`
//! (per eye: panel size, visible circle, the Polynomial3K lens distortion per
//! colour channel, an affine transform and extrinsics), `InertialSensors`
//! (accelerometer, gyroscope, magnetometer: extrinsics, temperature models of the
//! mixing matrix and bias, noise figures) and `Cameras` (location, purpose, sensor
//! size, Rational6KT lens model, extrinsics). On the Samsung HMD Odyssey (2017) the
//! stored calibration (the test fixture `tests/fixtures/odyssey-headset-calibration.json`)
//! has two display entries, one per eye, each describing the whole 2880 x 1600
//! panel (the eyes share it: the visible circles, radius 820 px, are centred near
//! x 785 and x 2094), the two 640 x 480 head-tracking cameras HT0 and HT1, and two
//! 2448 x 2048 "display observer" cameras DO0 and DO1 that are not in the headset
//! (presumably the factory's calibration cameras, 66.0 mm apart; they are not in the
//! camera stream).
//!
//! All extrinsics are relative to HT0 in the headset's native axes (+X right,
//! +Y down, +Z forward); [`native_to_core_rotation`] turns them into the core
//! axes (+Y up, -Z forward). The lens optics built from the display entries are
//! in `codebrix_hmd_core::optics`; the camera model in `codebrix_hmd_core::camera_model`.

use glam::{Mat3, Quat, Vec2, Vec3};
use codebrix_hmd_core::{
    CameraCalibration, CameraIntrinsics, CameraPurpose, DisplayCalibration, DistortionModel, Eye,
    HeadsetCalibration, HeadsetIdentity, InertialSensorCalibration, InertialSensorKind, Pose,
};
use serde_json::Value;

/// Extrinsics as stored in the headset: a rotation and translation that map
/// points from the reference frame (the first head-tracking camera, HT0) into
/// the frame of the part being described. The headset's native axes are
/// +X right, +Y down, +Z forward.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extrinsics {
    /// Rotation matrix (stored row by row in the JSON).
    pub rotation: Mat3,
    /// Translation in metres.
    pub translation: Vec3,
    /// The same transform as a pose (maps HT0 coordinates to the part's
    /// coordinates, native axes).
    pub pose: Pose,
}

impl Extrinsics {
    /// The identity transform.
    pub const IDENTITY: Extrinsics = Extrinsics {
        rotation: Mat3::IDENTITY,
        translation: Vec3::ZERO,
        pose: Pose::IDENTITY,
    };

    /// Builds the extrinsics from a row-major rotation and a translation.
    pub fn from_rt(rotation_row_major: [f32; 9], translation: Vec3) -> Self {
        let rotation = Mat3::from_cols_array(&rotation_row_major).transpose();
        Self {
            rotation,
            translation,
            pose: Pose::new(Quat::from_mat3(&rotation).normalize(), translation),
        }
    }

    /// Pose of the part in the reference frame (maps the part's coordinates
    /// to HT0 coordinates), converted to the `codebrix-hmd-core` convention.
    pub fn part_pose_in_reference(&self) -> Pose {
        native_to_core(&self.pose.inverse())
    }

    /// The inverse of [`part_pose_in_reference`](Self::part_pose_in_reference): the
    /// extrinsics as stored, from a part's pose in the core convention (for a calibration
    /// given in the model-independent form).
    pub fn from_part_pose_in_reference(pose: &Pose) -> Self {
        let flip = Pose::new(native_to_core_rotation(), Vec3::ZERO);
        let stored = flip.inverse().mul_pose(pose).mul_pose(&flip).inverse();
        let rotation = Mat3::from_quat(stored.orientation);
        Self { rotation, translation: stored.position, pose: stored }
    }
}

/// Rotation by half a turn about X: converts between the headset's native
/// axes (+Y down, +Z forward) and the `codebrix-hmd-core` axes (+Y up, -Z forward).
pub fn native_to_core_rotation() -> Quat {
    Quat::from_xyzw(1.0, 0.0, 0.0, 0.0)
}

/// Re-expresses a transform between two native frames in core axes.
fn native_to_core(pose: &Pose) -> Pose {
    let flip = Pose::new(native_to_core_rotation(), Vec3::ZERO);
    flip.mul_pose(pose).mul_pose(&flip.inverse())
}

/// One colour channel of the display distortion, as stored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Polynomial3K {
    /// Distortion centre in panel pixels.
    pub eye_center: Vec2,
    /// Radial coefficients.
    pub k: [f64; 3],
}

/// Display and lens calibration for one eye.
#[derive(Debug, Clone, PartialEq)]
pub struct EyeConfig {
    /// Which eye.
    pub eye: Eye,
    /// Display extrinsics.
    pub extrinsics: Extrinsics,
    /// Radius of the visible area, in pixels.
    pub visible_radius: f64,
    /// Size of the full panel, in pixels.
    pub display_size: Vec2,
    /// Centre of the visible area, in pixels.
    pub visible_center: Vec2,
    /// Affine transform from normalised image-plane coordinates to pixels
    /// (row-major in the JSON).
    pub affine: Mat3,
    /// Distortion for red, green and blue.
    pub channels: [Polynomial3K; 3],
    /// `HorizontalFieldOfView` and `VerticalFieldOfView` as stored (0 when
    /// missing; the Samsung HMD Odyssey stores 0).
    pub stated_fov: [f64; 2],
    /// `VBlankToPhotonLatency` as stored (0 when missing; the Samsung HMD
    /// Odyssey stores 0).
    pub vblank_to_photon_latency: f64,
}

/// Calibration of one inertial sensor, as stored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InertialSensorConfig {
    /// Sensor extrinsics.
    pub extrinsics: Extrinsics,
    /// Constant coefficient of the bias temperature model.
    pub bias_offsets: Vec3,
    /// Constant coefficients of the mixing matrix temperature model.
    pub mix_matrix: Mat3,
    /// `BiasUncertainty` as stored (Monado's `bias_var`; taken to be a bias
    /// variance, units not documented).
    pub bias_var: Vec3,
    /// The first three values of `Noise` as stored (Monado's `noise_std`; taken to
    /// be the measurement noise standard deviation; the other three are zero on the
    /// Odyssey).
    pub noise_std: Vec3,
}

impl Default for InertialSensorConfig {
    fn default() -> Self {
        Self {
            extrinsics: Extrinsics::IDENTITY,
            bias_offsets: Vec3::ZERO,
            mix_matrix: Mat3::IDENTITY,
            bias_var: Vec3::ZERO,
            noise_std: Vec3::ZERO,
        }
    }
}

impl InertialSensorConfig {
    /// Applies the mixing matrix and bias to a raw reading.
    pub fn apply(&self, raw: Vec3) -> Vec3 {
        self.mix_matrix * raw + self.bias_offsets
    }
}

/// Camera calibration, as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraConfig {
    /// Location name, for example `HT0`.
    pub location: String,
    /// What the camera is for.
    pub purpose: CameraPurpose,
    /// Sensor size in pixels.
    pub sensor_size: [u32; 2],
    /// Camera extrinsics.
    pub extrinsics: Extrinsics,
    /// The 15 parameters of the Rational6KT lens model, in stored order.
    pub rational_6kt: [f32; 15],
}

/// Transforms that take calibrated sensor readings into the `codebrix-hmd-core`
/// convention, computed once after parsing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SensorTransforms {
    /// Takes accelerometer readings into the core frame centred between the
    /// eyes.
    pub core_from_accel: Pose,
    /// Takes gyroscope readings into the core frame centred between the eyes.
    pub core_from_gyro: Pose,
    /// HT0-to-eyes-centre transform, in core axes.
    pub ht0_to_eyes_center: Pose,
    /// Accelerometer-to-eyes-centre transform, in core axes.
    pub imu_to_eyes_center: Pose,
}

impl Default for SensorTransforms {
    fn default() -> Self {
        Self {
            core_from_accel: Pose::IDENTITY,
            core_from_gyro: Pose::IDENTITY,
            ht0_to_eyes_center: Pose::IDENTITY,
            imu_to_eyes_center: Pose::IDENTITY,
        }
    }
}

/// The parsed headset calibration.
#[derive(Debug, Clone, PartialEq)]
pub struct WmrConfig {
    /// Left eye, then right eye.
    pub eyes: [EyeConfig; 2],
    /// Accelerometer.
    pub accel: Option<InertialSensorConfig>,
    /// Gyroscope.
    pub gyro: Option<InertialSensorConfig>,
    /// Magnetometer.
    pub mag: Option<InertialSensorConfig>,
    /// Cameras, in stored order.
    pub cameras: Vec<CameraConfig>,
    /// Problems that did not stop parsing (an unusable inertial sensor entry
    /// is skipped, as Monado does).
    pub warnings: Vec<String>,
    /// Derived sensor transforms.
    pub transforms: SensorTransforms,
}

type ParseResult<T> = Result<T, String>;

fn get<'a>(object: &'a Value, key: &str) -> ParseResult<&'a Value> {
    object.get(key).ok_or_else(|| format!("missing \"{key}\""))
}

fn get_str<'a>(object: &'a Value, key: &str) -> ParseResult<&'a str> {
    get(object, key)?
        .as_str()
        .ok_or_else(|| format!("\"{key}\" is not a string"))
}

fn get_f64(object: &Value, key: &str) -> ParseResult<f64> {
    get(object, key)?
        .as_f64()
        .ok_or_else(|| format!("\"{key}\" is not a number"))
}

fn get_i64(object: &Value, key: &str) -> ParseResult<i64> {
    let value = get(object, key)?;
    value
        .as_i64()
        .or_else(|| {
            value
                .as_f64()
                .filter(|f| f.fract() == 0.0)
                .map(|f| f as i64)
        })
        .ok_or_else(|| format!("\"{key}\" is not an integer"))
}

/// Reads the first `count` numbers of a JSON array (longer arrays are
/// accepted, as in Monado).
pub(crate) fn get_numbers(object: &Value, key: &str, count: usize) -> ParseResult<Vec<f64>> {
    let array = get(object, key)?
        .as_array()
        .ok_or_else(|| format!("\"{key}\" is not an array"))?;
    if array.len() < count {
        return Err(format!(
            "\"{key}\" has {} values, expected {count}",
            array.len()
        ));
    }
    array[..count]
        .iter()
        .map(|v| {
            v.as_f64()
                .ok_or_else(|| format!("\"{key}\" holds a non-number"))
        })
        .collect()
}

fn to_f32_array<const N: usize>(values: &[f64]) -> [f32; N] {
    let mut out = [0.0f32; N];
    for (o, v) in out.iter_mut().zip(values) {
        *o = *v as f32;
    }
    out
}

fn parse_extrinsics(object: &Value) -> ParseResult<Extrinsics> {
    let rt = get(object, "Rt")?;
    let rotation = get_numbers(rt, "Rotation", 9)?;
    let translation = get_numbers(rt, "Translation", 3)?;
    Ok(Extrinsics::from_rt(
        to_f32_array::<9>(&rotation),
        Vec3::from_array(to_f32_array::<3>(&translation)),
    ))
}

fn parse_display(display: &Value) -> ParseResult<EyeConfig> {
    let eye = match get_str(display, "AssignedEye")? {
        "CALIBRATION_DisplayEyeLeft" => Eye::Left,
        "CALIBRATION_DisplayEyeRight" => Eye::Right,
        other => return Err(format!("unknown AssignedEye \"{other}\"")),
    };
    let affine =
        Mat3::from_cols_array(&to_f32_array::<9>(&get_numbers(display, "Affine", 9)?)).transpose();
    let display_size = Vec2::new(
        get_f64(display, "DisplayWidth")? as f32,
        get_f64(display, "DisplayHeight")? as f32,
    );
    let center = get(display, "VisibleAreaCenter")?;
    let visible_center = Vec2::new(get_f64(center, "X")? as f32, get_f64(center, "Y")? as f32);
    let visible_radius = get_f64(display, "VisibleAreaRadius")?;
    let extrinsics = parse_extrinsics(display)?;

    let mut channels = [Polynomial3K {
        eye_center: Vec2::ZERO,
        k: [0.0; 3],
    }; 3];
    for (channel, name) in
        channels
            .iter_mut()
            .zip(["DistortionRed", "DistortionGreen", "DistortionBlue"])
    {
        let distortion = get(display, name)?;
        let model = get_str(distortion, "ModelType")?;
        if model != "CALIBRATION_DisplayDistortionModelPolynomial3K" {
            return Err(format!(
                "unknown display distortion model \"{model}\" in {name}"
            ));
        }
        let count = get_i64(distortion, "ModelParameterCount")?;
        if count < 5 {
            return Err(format!(
                "{name}: ModelParameterCount {count}, expected at least 5"
            ));
        }
        let parameters = get_numbers(distortion, "ModelParameters", count as usize)?;
        *channel = Polynomial3K {
            eye_center: Vec2::new(parameters[0] as f32, parameters[1] as f32),
            k: [parameters[2], parameters[3], parameters[4]],
        };
    }

    Ok(EyeConfig {
        eye,
        extrinsics,
        visible_radius,
        display_size,
        visible_center,
        affine,
        channels,
        // Optional fields (Monado does not read them).
        stated_fov: [
            get_f64(display, "HorizontalFieldOfView").unwrap_or(0.0),
            get_f64(display, "VerticalFieldOfView").unwrap_or(0.0),
        ],
        vblank_to_photon_latency: get_f64(display, "VBlankToPhotonLatency").unwrap_or(0.0),
    })
}

pub(crate) fn parse_inertial_sensor(sensor: &Value) -> ParseResult<InertialSensorConfig> {
    let extrinsics = parse_extrinsics(sensor)?;
    // The temperature models have four coefficients per entry; only the
    // constant one is used, as in Monado (the others are zero in the stored
    // calibrations of the development headset and both its controllers).
    let mix = get_numbers(sensor, "MixingMatrixTemperatureModel", 3 * 3 * 4)?;
    let mut mix_row_major = [0.0f32; 9];
    for (i, value) in mix_row_major.iter_mut().enumerate() {
        *value = mix[i * 4] as f32;
    }
    let bias = get_numbers(sensor, "BiasTemperatureModel", 12)?;
    let bias_var = get_numbers(sensor, "BiasUncertainty", 3)?;
    let noise = get_numbers(sensor, "Noise", 3 * 2)?;
    Ok(InertialSensorConfig {
        extrinsics,
        bias_offsets: Vec3::new(bias[0] as f32, bias[4] as f32, bias[8] as f32),
        mix_matrix: Mat3::from_cols_array(&mix_row_major).transpose(),
        bias_var: Vec3::from_array(to_f32_array::<3>(&bias_var)),
        noise_std: Vec3::from_array(to_f32_array::<3>(&noise[..3])),
    })
}

fn parse_camera(camera: &Value, index: usize) -> ParseResult<CameraConfig> {
    let context = |e: String| format!("camera {index}: {e}");
    let purpose = match get_str(camera, "Purpose").map_err(context)? {
        "CALIBRATION_CameraPurposeHeadTracking" => CameraPurpose::HeadTracking,
        "CALIBRATION_CameraPurposeDisplayObserver" => CameraPurpose::DisplayObserver,
        other => return Err(context(format!("unknown purpose \"{other}\""))),
    };
    let location_name = get_str(camera, "Location").map_err(context)?;
    let location = match location_name {
        "CALIBRATION_CameraLocationHT0" => "HT0",
        "CALIBRATION_CameraLocationHT1" => "HT1",
        "CALIBRATION_CameraLocationHT2" => "HT2",
        "CALIBRATION_CameraLocationHT3" => "HT3",
        "CALIBRATION_CameraLocationDO0" => "DO0",
        "CALIBRATION_CameraLocationDO1" => "DO1",
        other => return Err(context(format!("unknown location \"{other}\""))),
    };
    let extrinsics = parse_extrinsics(camera).map_err(context)?;
    let width = get_i64(camera, "SensorWidth").map_err(context)?;
    let height = get_i64(camera, "SensorHeight").map_err(context)?;
    let intrinsics = get(camera, "Intrinsics").map_err(context)?;
    let model = get_str(intrinsics, "ModelType").map_err(context)?;
    if model != "CALIBRATION_LensDistortionModelRational6KT" {
        return Err(context(format!("unknown lens model \"{model}\"")));
    }
    let count = get_i64(intrinsics, "ModelParameterCount").map_err(context)?;
    if count != 15 {
        return Err(context(format!("ModelParameterCount {count}, expected 15")));
    }
    let parameters = get_numbers(intrinsics, "ModelParameters", 15).map_err(context)?;
    Ok(CameraConfig {
        location: location.to_string(),
        purpose,
        sensor_size: [width.max(0) as u32, height.max(0) as u32],
        extrinsics,
        rational_6kt: to_f32_array::<15>(&parameters),
    })
}

impl WmrConfig {
    /// Parses the de-obfuscated JSON text. Text after the first complete JSON
    /// value is ignored, as the C parser Monado uses does.
    pub fn parse(json: &[u8]) -> Result<Self, String> {
        let root: Value = serde_json::Deserializer::from_slice(json)
            .into_iter::<Value>()
            .next()
            .ok_or_else(|| "the configuration holds no JSON value".to_string())?
            .map_err(|e| format!("the configuration is not valid JSON: {e}"))?;
        Self::from_json(&root)
    }

    /// Builds the configuration from an already parsed JSON document.
    pub fn from_json(root: &Value) -> Result<Self, String> {
        let info = root
            .get("CalibrationInformation")
            .filter(|v| v.is_object())
            .ok_or("CalibrationInformation object not found")?;

        let displays = info
            .get("Displays")
            .and_then(Value::as_array)
            .ok_or("Displays: not found or not an array")?;
        let mut left = None;
        let mut right = None;
        for display in displays {
            let eye = parse_display(display).map_err(|e| format!("display: {e}"))?;
            match eye.eye {
                Eye::Left => left = Some(eye),
                Eye::Right => right = Some(eye),
            }
        }
        let (Some(left), Some(right)) = (left, right) else {
            return Err("the configuration does not describe both displays".to_string());
        };

        let sensors = info
            .get("InertialSensors")
            .and_then(Value::as_array)
            .ok_or("InertialSensors: not found or not an array")?;
        let mut accel = None;
        let mut gyro = None;
        let mut mag = None;
        let mut warnings = Vec::new();
        for (index, sensor) in sensors.iter().enumerate() {
            let target = match sensor.get("SensorType").and_then(Value::as_str) {
                Some("CALIBRATION_InertialSensorType_Gyro") => &mut gyro,
                Some("CALIBRATION_InertialSensorType_Accelerometer") => &mut accel,
                Some("CALIBRATION_InertialSensorType_Magnetometer") => &mut mag,
                Some(other) => {
                    warnings.push(format!(
                        "inertial sensor {index}: unhandled type \"{other}\""
                    ));
                    continue;
                }
                None => {
                    warnings.push(format!("inertial sensor {index}: missing SensorType"));
                    continue;
                }
            };
            match parse_inertial_sensor(sensor) {
                Ok(config) => *target = Some(config),
                Err(e) => warnings.push(format!("inertial sensor {index}: {e}")),
            }
        }

        let cameras = info
            .get("Cameras")
            .and_then(Value::as_array)
            .ok_or("Cameras: not found or not an array")?
            .iter()
            .enumerate()
            .map(|(index, camera)| parse_camera(camera, index))
            .collect::<Result<Vec<_>, _>>()?;

        let mut config = WmrConfig {
            eyes: [left, right],
            accel,
            gyro,
            mag,
            cameras,
            warnings,
            transforms: SensorTransforms::default(),
        };
        config.precompute_transforms();
        Ok(config)
    }

    /// Computes [`SensorTransforms`] (port of Monado's
    /// `wmr_config_precompute_transforms`). Naming: `p_a_b` maps coordinates
    /// in frame `b` to coordinates in frame `a`; "me" is the middle of the
    /// eyes; "oxr" is the core convention.
    fn precompute_transforms(&mut self) {
        let p_oxr_wmr = Pose::new(native_to_core_rotation(), Vec3::ZERO);
        let p_wmr_oxr = p_oxr_wmr.inverse();
        let p_acc_ht0 = self.accel.unwrap_or_default().extrinsics.pose;
        let p_gyr_ht0 = self.gyro.unwrap_or_default().extrinsics.pose;
        if p_gyr_ht0.position != Vec3::ZERO {
            // Monado asserts a zero translation (its comment: "All of the observed
            // headsets have reported a zero translation for its gyro"); the Odyssey's
            // stored gyroscope translation is zero too (the accelerometer's is not).
            self.warnings
                .push("the gyroscope has a non-zero translation".to_string());
        }
        let p_ht0_acc = p_acc_ht0.inverse();
        let p_ht0_gyr = p_gyr_ht0.inverse();
        let p_me_ht0 = self.eyes[0]
            .extrinsics
            .pose
            .interpolate(&self.eyes[1].extrinsics.pose, 0.5);
        let p_me_acc = p_me_ht0.mul_pose(&p_ht0_acc);
        let p_me_gyr = p_me_ht0.mul_pose(&p_ht0_gyr);
        let p_ht0_me = p_me_ht0.inverse();
        let p_acc_me = p_me_acc.inverse();

        let p_oxr_acc_me = p_oxr_wmr.mul_pose(&p_acc_me.mul_pose(&p_wmr_oxr));
        let p_oxr_ht0_me = p_oxr_wmr.mul_pose(&p_ht0_me.mul_pose(&p_wmr_oxr));

        self.transforms = SensorTransforms {
            core_from_accel: p_oxr_wmr.mul_pose(&p_me_acc),
            core_from_gyro: p_oxr_wmr.mul_pose(&p_me_gyr),
            ht0_to_eyes_center: p_oxr_ht0_me,
            imu_to_eyes_center: p_oxr_acc_me,
        };
    }

    /// Calibrates a raw accelerometer reading and turns it into core axes.
    pub fn calibrate_accel(&self, raw: Vec3) -> Vec3 {
        let calibrated = self.accel.map_or(raw, |c| c.apply(raw));
        self.transforms.core_from_accel.orientation * calibrated
    }

    /// Calibrates a raw gyroscope reading and turns it into core axes.
    pub fn calibrate_gyro(&self, raw: Vec3) -> Vec3 {
        let calibrated = self.gyro.map_or(raw, |c| c.apply(raw));
        self.transforms.core_from_gyro.orientation * calibrated
    }

    /// Builds the configuration from a calibration in the model-independent form (a
    /// headset profile's inline calibration), the inverse of [`to_core`](Self::to_core):
    /// the motion samples are then calibrated and the sensor transforms derived exactly
    /// as for a stored calibration. Parts the model-independent form does not carry
    /// (cameras other than Rational6KT ones) cannot occur: it has no other lens model.
    pub fn from_core(c: &HeadsetCalibration) -> Self {
        let eye = |d: &DisplayCalibration| EyeConfig {
            eye: d.eye,
            extrinsics: Extrinsics::from_part_pose_in_reference(&d.pose),
            visible_radius: f64::from(d.visible_radius),
            display_size: Vec2::new(d.display_size[0] as f32, d.display_size[1] as f32),
            visible_center: d.visible_center,
            affine: d.affine,
            channels: d.distortion.map(|m| match m {
                DistortionModel::Polynomial3K { center, k } => Polynomial3K { eye_center: center, k },
            }),
            stated_fov: d.stated_fov.map_or([0.0; 2], |f| f.map(f64::from)),
            vblank_to_photon_latency: d.stated_vblank_to_photon_latency.map_or(0.0, f64::from),
        };
        let sensor = |kind: InertialSensorKind| {
            c.inertial_sensor(kind).map(|s| InertialSensorConfig {
                extrinsics: Extrinsics::from_part_pose_in_reference(&s.pose),
                bias_offsets: s.bias,
                mix_matrix: s.mix_matrix,
                bias_var: s.bias_variance,
                noise_std: s.noise_std,
            })
        };
        let display = |e: Eye| c.display(e).map(eye);
        let (left, right) = match (display(Eye::Left), display(Eye::Right)) {
            (Some(l), Some(r)) => (l, r),
            // A profile's inline calibration always has both (the loader checks it);
            // anything else gets neutral eyes so that nothing panics.
            (l, r) => (
                l.unwrap_or_else(|| neutral_eye(Eye::Left)),
                r.unwrap_or_else(|| neutral_eye(Eye::Right)),
            ),
        };
        let mut config = WmrConfig {
            eyes: [left, right],
            accel: sensor(InertialSensorKind::Accelerometer),
            gyro: sensor(InertialSensorKind::Gyroscope),
            mag: sensor(InertialSensorKind::Magnetometer),
            cameras: c
                .cameras
                .iter()
                .map(|cam| {
                    let CameraIntrinsics::Rational6KT { principal_point, focal_length, k, distortion_center, p2, p1, metric_radius } = cam.intrinsics;
                    CameraConfig {
                        location: cam.location.clone(),
                        purpose: cam.purpose,
                        sensor_size: cam.sensor_size,
                        extrinsics: Extrinsics::from_part_pose_in_reference(&cam.pose),
                        rational_6kt: [
                            principal_point.x,
                            principal_point.y,
                            focal_length.x,
                            focal_length.y,
                            k[0],
                            k[1],
                            k[2],
                            k[3],
                            k[4],
                            k[5],
                            distortion_center.x,
                            distortion_center.y,
                            p2,
                            p1,
                            metric_radius,
                        ],
                    }
                })
                .collect(),
            warnings: Vec::new(),
            transforms: SensorTransforms::default(),
        };
        config.precompute_transforms();
        config
    }

    /// Converts into the model-independent calibration description.
    pub fn to_core(&self, identity: HeadsetIdentity) -> HeadsetCalibration {
        let displays = self
            .eyes
            .iter()
            .map(|eye| DisplayCalibration {
                eye: eye.eye,
                display_size: [eye.display_size.x as u32, eye.display_size.y as u32],
                visible_center: eye.visible_center,
                visible_radius: eye.visible_radius as f32,
                affine: eye.affine,
                distortion: eye.channels.map(|c| DistortionModel::Polynomial3K {
                    center: c.eye_center,
                    k: c.k,
                }),
                pose: eye.extrinsics.part_pose_in_reference(),
                stated_fov: (eye.stated_fov != [0.0; 2])
                    .then(|| eye.stated_fov.map(|v| v as f32)),
                stated_vblank_to_photon_latency: (eye.vblank_to_photon_latency != 0.0)
                    .then_some(eye.vblank_to_photon_latency as f32),
            })
            .collect();

        let inertial_sensors = [
            (InertialSensorKind::Accelerometer, &self.accel),
            (InertialSensorKind::Gyroscope, &self.gyro),
            (InertialSensorKind::Magnetometer, &self.mag),
        ]
        .into_iter()
        .filter_map(|(kind, config)| {
            config.as_ref().map(|c| InertialSensorCalibration {
                kind,
                pose: c.extrinsics.part_pose_in_reference(),
                mix_matrix: c.mix_matrix,
                bias: c.bias_offsets,
                bias_variance: c.bias_var,
                noise_std: c.noise_std,
            })
        })
        .collect();

        let cameras = self
            .cameras
            .iter()
            .map(|c| {
                let v = &c.rational_6kt;
                CameraCalibration {
                    location: c.location.clone(),
                    purpose: c.purpose,
                    sensor_size: c.sensor_size,
                    pose: c.extrinsics.part_pose_in_reference(),
                    intrinsics: CameraIntrinsics::Rational6KT {
                        principal_point: Vec2::new(v[0], v[1]),
                        focal_length: Vec2::new(v[2], v[3]),
                        k: [v[4], v[5], v[6], v[7], v[8], v[9]],
                        distortion_center: Vec2::new(v[10], v[11]),
                        p2: v[12],
                        p1: v[13],
                        metric_radius: v[14],
                    },
                }
            })
            .collect();

        HeadsetCalibration {
            identity,
            displays,
            inertial_sensors,
            cameras,
        }
    }
}

/// An eye with an identity transform (only for a calibration that lacks one).
fn neutral_eye(eye: Eye) -> EyeConfig {
    EyeConfig {
        eye,
        extrinsics: Extrinsics::IDENTITY,
        visible_radius: 0.0,
        display_size: Vec2::ZERO,
        visible_center: Vec2::ZERO,
        affine: Mat3::IDENTITY,
        channels: [Polynomial3K { eye_center: Vec2::ZERO, k: [0.0; 3] }; 3],
        stated_fov: [0.0; 2],
        vblank_to_photon_latency: 0.0,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn rt(rotation: [f64; 9], translation: [f64; 3]) -> Value {
        serde_json::json!({ "Rotation": rotation, "Translation": translation })
    }

    const IDENTITY_ROTATION: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    fn display(eye: &str, x: f64) -> Value {
        let channel = |k1: f64| {
            serde_json::json!({
                "ModelType": "CALIBRATION_DisplayDistortionModelPolynomial3K",
                "ModelParameterCount": 5,
                "ModelParameters": [720.5, 800.25, k1, 2.0e-12, -3.0e-18]
            })
        };
        serde_json::json!({
            "AssignedEye": eye,
            "Affine": [1000.0, 0.0, 720.0, 0.0, 1000.0, 800.0, 0.0, 0.0, 1.0],
            "DisplayWidth": 2880,
            "DisplayHeight": 1600,
            "VisibleAreaCenter": { "X": 720.0, "Y": 800.0 },
            "VisibleAreaRadius": 760.5,
            "Rt": rt(IDENTITY_ROTATION, [x, 0.0, 0.0]),
            "DistortionRed": channel(1.0e-6),
            "DistortionGreen": channel(1.1e-6),
            "DistortionBlue": channel(1.2e-6)
        })
    }

    fn inertial(kind: &str, rotation: [f64; 9], bias: f64) -> Value {
        let mut mix = vec![0.0; 36];
        for i in 0..3 {
            mix[(i * 3 + i) * 4] = 1.0 + 0.01 * i as f64;
        }
        serde_json::json!({
            "SensorType": kind,
            "Rt": rt(rotation, [0.0, 0.0, 0.0]),
            "MixingMatrixTemperatureModel": mix,
            "BiasTemperatureModel": [bias, 0, 0, 0, 2.0 * bias, 0, 0, 0, 3.0 * bias, 0, 0, 0],
            "BiasUncertainty": [1e-4, 2e-4, 3e-4],
            "Noise": [0.01, 0.02, 0.03, 0.0, 0.0, 0.0]
        })
    }

    /// A small but complete synthetic calibration document.
    pub(crate) fn synthetic_json() -> Value {
        // The sensors are mounted rotated by a quarter turn about Z
        // (sensor X along headset Y).
        let quarter_z = [0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        serde_json::json!({
            "CalibrationInformation": {
                "Displays": [display("CALIBRATION_DisplayEyeLeft", 0.03),
                             display("CALIBRATION_DisplayEyeRight", -0.03)],
                "InertialSensors": [
                    inertial("CALIBRATION_InertialSensorType_Accelerometer", quarter_z, 0.1),
                    inertial("CALIBRATION_InertialSensorType_Gyro", quarter_z, 0.001),
                    { "SensorType": "CALIBRATION_InertialSensorType_Magnetometer" }
                ],
                "Cameras": [{
                    "Purpose": "CALIBRATION_CameraPurposeHeadTracking",
                    "Location": "CALIBRATION_CameraLocationHT0",
                    "Rt": rt(IDENTITY_ROTATION, [0.0, 0.0, 0.0]),
                    "SensorWidth": 640,
                    "SensorHeight": 480,
                    "Intrinsics": {
                        "ModelType": "CALIBRATION_LensDistortionModelRational6KT",
                        "ModelParameterCount": 15,
                        "ModelParameters": [0.5, 0.5, 0.4, 0.5, 1, 2, 3, 4, 5, 6, 0, 0, 0.001, 0.002, 1.5]
                    }
                }]
            }
        })
    }

    #[test]
    fn synthetic_calibration_is_parsed() {
        let text = serde_json::to_vec(&synthetic_json()).unwrap();
        let config = WmrConfig::parse(&text).unwrap();

        let left = &config.eyes[0];
        assert_eq!(left.eye, Eye::Left);
        assert_eq!(left.display_size, Vec2::new(2880.0, 1600.0));
        assert_eq!(left.visible_center, Vec2::new(720.0, 800.0));
        assert_eq!(left.visible_radius, 760.5);
        assert_eq!(left.channels[0].eye_center, Vec2::new(720.5, 800.25));
        assert_eq!(left.channels[2].k, [1.2e-6, 2.0e-12, -3.0e-18]);
        // Row-major affine: the translation part is in the last column.
        assert_eq!(left.affine.z_axis, Vec3::new(720.0, 800.0, 1.0));
        assert_eq!(
            config.eyes[1].extrinsics.translation,
            Vec3::new(-0.03, 0.0, 0.0)
        );

        let accel = config.accel.unwrap();
        assert_eq!(accel.bias_offsets, Vec3::new(0.1, 0.2, 0.3));
        assert_eq!(accel.mix_matrix.y_axis.y, 1.01);
        assert_eq!(accel.noise_std, Vec3::new(0.01, 0.02, 0.03));
        assert!(config.gyro.is_some());
        // The incomplete magnetometer entry is skipped with a warning.
        assert!(config.mag.is_none());
        assert_eq!(config.warnings.len(), 1, "{:?}", config.warnings);

        assert_eq!(config.cameras.len(), 1);
        assert_eq!(config.cameras[0].location, "HT0");
        assert_eq!(config.cameras[0].sensor_size, [640, 480]);
        assert_eq!(config.cameras[0].rational_6kt[14], 1.5);
    }

    #[test]
    fn trailing_bytes_after_the_json_are_ignored() {
        let mut text = serde_json::to_vec(&synthetic_json()).unwrap();
        text.extend_from_slice(b"\n\x7fgarbage");
        assert!(WmrConfig::parse(&text).is_ok());
    }

    #[test]
    fn missing_or_wrong_sections_are_reported() {
        assert!(WmrConfig::parse(b"not json").is_err());
        assert!(WmrConfig::parse(b"{}").is_err());

        let mut json = synthetic_json();
        json["CalibrationInformation"]["Displays"][0]["DistortionRed"]["ModelType"] =
            Value::from("CALIBRATION_Something");
        let error = WmrConfig::from_json(&json).unwrap_err();
        assert!(error.contains("CALIBRATION_Something"), "{error}");

        let mut json = synthetic_json();
        json["CalibrationInformation"]["Displays"]
            .as_array_mut()
            .unwrap()
            .pop();
        assert!(WmrConfig::from_json(&json).is_err());
    }

    #[test]
    fn sensor_readings_end_up_in_core_axes() {
        let config = WmrConfig::from_json(&synthetic_json()).unwrap();
        // Remove the bias and scale so only the axis conversion is tested.
        let mut config = config;
        for sensor in [
            config.accel.as_mut().unwrap(),
            config.gyro.as_mut().unwrap(),
        ] {
            sensor.bias_offsets = Vec3::ZERO;
            sensor.mix_matrix = Mat3::IDENTITY;
        }
        // The Rt rotation maps HT0 axes into sensor axes: HT0 +X is sensor +Y.
        // Native HT0 "down" (+Y) is therefore sensor -X. Gravity reaction
        // points up = native -Y = sensor +X; in core axes that must be +Y.
        let up = config.calibrate_accel(Vec3::new(9.8, 0.0, 0.0));
        assert!((up - Vec3::new(0.0, 9.8, 0.0)).length() < 1e-4, "{up}");
        // A turn about native +Z (forward) is a turn about core -Z.
        let native_forward_in_sensor = Vec3::new(0.0, 0.0, 1.0);
        let rate = config.calibrate_gyro(native_forward_in_sensor);
        assert!((rate - Vec3::new(0.0, 0.0, -1.0)).length() < 1e-4, "{rate}");
    }

    #[test]
    fn stereo_pose_agrees_with_the_stored_extrinsics() {
        // A second camera turned 47 degrees about the vertical axis and
        // 11 cm to the side, stored the way headsets store it: Rt maps HT0
        // native coordinates (+Y down, +Z forward) into HT1's.
        let (sin, cos) = 47f64.to_radians().sin_cos();
        let rotation = [cos, 0.0, -sin, 0.0, 1.0, 0.0, sin, 0.0, cos];
        let translation = [-0.11, -0.001, -0.048];
        let mut json = synthetic_json();
        let mut second = json["CalibrationInformation"]["Cameras"][0].clone();
        second["Location"] = Value::from("CALIBRATION_CameraLocationHT1");
        second["Rt"] = rt(rotation, translation);
        json["CalibrationInformation"]["Cameras"]
            .as_array_mut()
            .unwrap()
            .push(second);
        let calibration = WmrConfig::from_json(&json)
            .unwrap()
            .to_core(HeadsetIdentity::default());
        let pair = calibration.head_tracking_stereo_pair().unwrap();
        assert!((pair.baseline() - 0.11 * (1.0 + (0.048f32 / 0.11).powi(2)).sqrt()).abs() < 1e-3);
        assert!((pair.convergence_angle().to_degrees() - 47.0).abs() < 1e-3);
        let native_to_core = |v: Vec3| Vec3::new(v.x, -v.y, -v.z);
        let ht1_from_ht0 = pair.second_in_first.inverse();
        for p in [Vec3::new(0.3, -0.2, 2.0), Vec3::new(-1.0, 0.5, 0.7)] {
            let r = Mat3::from_cols_array(&rotation.map(|v| v as f32)).transpose();
            let expected = r * p + Vec3::from_array(translation.map(|v| v as f32));
            let got = ht1_from_ht0.transform_point(native_to_core(p));
            assert!((got - native_to_core(expected)).length() < 1e-5, "{got} vs {expected}");
        }
    }

    #[test]
    fn core_calibration_has_eye_poses_in_core_axes() {
        let config = WmrConfig::from_json(&synthetic_json()).unwrap();
        let calibration = config.to_core(HeadsetIdentity::default());
        assert_eq!(calibration.displays.len(), 2);
        // Rt maps HT0 into the eye frame, so the left eye with translation
        // +0.03 sits at -0.03 along X in the HT0 frame.
        let left = calibration.display(Eye::Left).unwrap();
        assert!((left.pose.position - Vec3::new(-0.03, 0.0, 0.0)).length() < 1e-6);
        assert_eq!(calibration.inertial_sensors.len(), 2);
        assert!(matches!(
            calibration.cameras[0].intrinsics,
            CameraIntrinsics::Rational6KT { metric_radius, .. } if metric_radius == 1.5
        ));
    }
}
