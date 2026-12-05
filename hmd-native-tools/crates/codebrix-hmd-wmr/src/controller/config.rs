// Ported from Monado (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, files src/xrt/drivers/wmr/wmr_config.c
// (wmr_controller_config_parse, wmr_controller_led_config_parse,
// wmr_controller_config_init_defaults, wmr_config_precompute_transforms
// called without eye parameters) and wmr_config.h (struct
// wmr_controller_config, struct wmr_led_config), Copyright 2021, Jan Schmidt,
// licensed under the Boost Software License 1.0 (BSL-1.0). See
// THIRD-PARTY-NOTICES.txt in the workspace root.

//! Parsing of the JSON calibration stored in a motion controller (inertial
//! sensors and tracking LEDs), and conversion into the model-independent
//! types of `codebrix-hmd-core`.
//!
//! The inertial-sensor entries have the same form as the headset's and are
//! parsed by the same code ([`crate::config`]). The JSON is read out of block 2
//! of the controller's firmware ([`super::firmware`]). Besides
//! `InertialSensors` and `ControllerLeds`, the Odyssey controllers store only a
//! `Metadata` object (serial, factory calibration date, version, device name).

use glam::Vec3;
use codebrix_hmd_core::{
    ControllerCalibration, ControllerIdentity, InertialSensorCalibration, InertialSensorKind, Pose,
    TrackingLed,
};
use serde_json::Value;

use crate::config::{Extrinsics, InertialSensorConfig, get_numbers, native_to_core_rotation, parse_inertial_sensor};

/// One tracking LED as stored: position and normal in the controller's
/// native frame (Windows Mixed Reality axes: +X right, +Y down, +Z forward,
/// as for the headset). That the LEDs are stored in the same native frame as
/// the controller's own motion-sensor calibration was first an assumption
/// (Monado keeps the LEDs in native axes and never converts them); it was
/// later OBSERVED: on the development controllers, the rotation fitted between
/// the controller's frame as the cameras found it from the LEDs and its frame as
/// its motion sensor gives it (both converted as this code converts them) was
/// within 1 to 2 degrees of no rotation at all (in the recordings of the guided
/// controller sessions).
///
/// The two development controllers store 32 LEDs each (the fixtures
/// `tests/fixtures/odyssey-controller-*-calibration.json`): a ring in the native X-Y plane,
/// 44.6 to 58.8 mm from the origin, staggered between -9.2 and +6.6 mm along Z,
/// irregularly spaced around the ring; left and right are mirror images in X.
/// Each controller's own calibration is used, never a shared model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LedConfig {
    /// Position, metres.
    pub position: Vec3,
    /// Direction of strongest emission.
    pub normal: Vec3,
}

/// Transforms that take calibrated controller sensor readings into the
/// `codebrix-hmd-core` convention.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControllerSensorTransforms {
    /// Takes accelerometer readings into the controller's core frame.
    pub core_from_accel: Pose,
    /// Takes gyroscope readings into the controller's core frame.
    pub core_from_gyro: Pose,
}

impl Default for ControllerSensorTransforms {
    /// The transforms for identity extrinsics: only the axis flip.
    fn default() -> Self {
        let flip = Pose::new(native_to_core_rotation(), Vec3::ZERO);
        Self { core_from_accel: flip, core_from_gyro: flip }
    }
}

/// The parsed controller calibration.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WmrControllerConfig {
    /// Accelerometer.
    pub accel: Option<InertialSensorConfig>,
    /// Gyroscope.
    pub gyro: Option<InertialSensorConfig>,
    /// Magnetometer.
    pub mag: Option<InertialSensorConfig>,
    /// Tracking LEDs, in stored order (entries that could not be read are
    /// skipped with a warning).
    pub leds: Vec<LedConfig>,
    /// The keys found in the `CalibrationInformation` object, sorted (to see
    /// what else the controller stores).
    pub calibration_keys: Vec<String>,
    /// Problems that did not stop parsing.
    pub warnings: Vec<String>,
    /// Derived sensor transforms.
    pub transforms: ControllerSensorTransforms,
}

impl WmrControllerConfig {
    /// Parses the de-obfuscated JSON text. Text after the first complete
    /// JSON value is ignored.
    pub fn parse(json: &[u8]) -> Result<Self, String> {
        let root: Value = serde_json::Deserializer::from_slice(json)
            .into_iter::<Value>()
            .next()
            .ok_or_else(|| "the calibration holds no JSON value".to_string())?
            .map_err(|e| format!("the calibration is not valid JSON: {e}"))?;
        Self::from_json(&root)
    }

    /// Builds the configuration from an already parsed JSON document.
    ///
    /// Monado refuses a calibration without an `InertialSensors` or a
    /// `ControllerLeds` array; here a missing array is a warning (and the
    /// sensors fall back to identity calibration), so that a controller
    /// that stores less still streams.
    pub fn from_json(root: &Value) -> Result<Self, String> {
        let info = root
            .get("CalibrationInformation")
            .and_then(Value::as_object)
            .ok_or("CalibrationInformation object not found")?;
        let mut config = WmrControllerConfig {
            calibration_keys: info.keys().cloned().collect(),
            ..Default::default()
        };
        config.calibration_keys.sort();

        match info.get("InertialSensors").and_then(Value::as_array) {
            None => config
                .warnings
                .push("InertialSensors: not found or not an array".to_string()),
            Some(sensors) => {
                for (index, sensor) in sensors.iter().enumerate() {
                    let target = match sensor.get("SensorType").and_then(Value::as_str) {
                        Some("CALIBRATION_InertialSensorType_Gyro") => &mut config.gyro,
                        Some("CALIBRATION_InertialSensorType_Accelerometer") => &mut config.accel,
                        Some("CALIBRATION_InertialSensorType_Magnetometer") => &mut config.mag,
                        Some(other) => {
                            config
                                .warnings
                                .push(format!("inertial sensor {index}: unhandled type \"{other}\""));
                            continue;
                        }
                        None => {
                            config.warnings.push(format!("inertial sensor {index}: missing SensorType"));
                            continue;
                        }
                    };
                    match parse_inertial_sensor(sensor) {
                        Ok(parsed) => *target = Some(parsed),
                        Err(e) => config.warnings.push(format!("inertial sensor {index}: {e}")),
                    }
                }
            }
        }

        match info.get("ControllerLeds").and_then(Value::as_array) {
            None => config
                .warnings
                .push("ControllerLeds: not found or not an array".to_string()),
            Some(leds) => {
                for (index, led) in leds.iter().enumerate() {
                    let parsed = get_numbers(led, "Position", 3).and_then(|p| {
                        let n = get_numbers(led, "Normal", 3)?;
                        Ok(LedConfig {
                            position: Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32),
                            normal: Vec3::new(n[0] as f32, n[1] as f32, n[2] as f32),
                        })
                    });
                    match parsed {
                        Ok(entry) => config.leds.push(entry),
                        Err(e) => config.warnings.push(format!("LED {index}: {e}")),
                    }
                }
            }
        }

        config.precompute_transforms();
        Ok(config)
    }

    /// Port of Monado's `wmr_config_precompute_transforms` without eye
    /// parameters (as Monado calls it for controllers): the reference frame
    /// is the calibration's own origin, so a sensor's readings are rotated by
    /// the inverse of its extrinsic rotation and then into core axes.
    fn precompute_transforms(&mut self) {
        let flip = Pose::new(native_to_core_rotation(), Vec3::ZERO);
        let core_from = |sensor: &Option<InertialSensorConfig>| {
            flip.mul_pose(&sensor.unwrap_or_default().extrinsics.pose.inverse())
        };
        if self.gyro.is_some_and(|g| g.extrinsics.pose.position != Vec3::ZERO) {
            self.warnings.push("the gyroscope has a non-zero translation".to_string());
        }
        self.transforms = ControllerSensorTransforms {
            core_from_accel: core_from(&self.accel),
            core_from_gyro: core_from(&self.gyro),
        };
    }

    /// Calibrates a raw accelerometer reading (m/s^2, sensor axes) and turns
    /// it into the controller's core frame: mixing matrix, then bias, then
    /// rotation (Monado's order).
    pub fn calibrate_accel(&self, raw: Vec3) -> Vec3 {
        let calibrated = self.accel.map_or(raw, |c| c.apply(raw));
        self.transforms.core_from_accel.orientation * calibrated
    }

    /// Calibrates a raw gyroscope reading (rad/s, sensor axes) and turns it
    /// into the controller's core frame.
    pub fn calibrate_gyro(&self, raw: Vec3) -> Vec3 {
        let calibrated = self.gyro.map_or(raw, |c| c.apply(raw));
        self.transforms.core_from_gyro.orientation * calibrated
    }

    /// Converts into the model-independent calibration. LED positions and
    /// normals are turned into core axes with the same axis flip as the
    /// motion sensor (Monado keeps them in native axes; that the flip is right
    /// was checked against the motion sensor, see [`LedConfig`]).
    pub fn to_core(&self, identity: ControllerIdentity) -> ControllerCalibration {
        let flip = native_to_core_rotation();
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
        ControllerCalibration {
            identity,
            inertial_sensors,
            leds: self
                .leds
                .iter()
                .map(|l| TrackingLed { position: flip * l.position, normal: flip * l.normal })
                .collect(),
        }
    }
}

impl WmrControllerConfig {
    /// Builds the configuration from a calibration in the model-independent form (a
    /// headset profile's inline controller calibration), the inverse of
    /// [`to_core`](Self::to_core): motion samples are then calibrated exactly as with a
    /// stored calibration.
    pub fn from_core(c: &ControllerCalibration) -> Self {
        // The axis flip is a half turn: its own inverse.
        let flip = native_to_core_rotation();
        let sensor = |kind: InertialSensorKind| {
            c.inertial_sensors.iter().find(|s| s.kind == kind).map(|s| InertialSensorConfig {
                extrinsics: Extrinsics::from_part_pose_in_reference(&s.pose),
                bias_offsets: s.bias,
                mix_matrix: s.mix_matrix,
                bias_var: s.bias_variance,
                noise_std: s.noise_std,
            })
        };
        let mut config = WmrControllerConfig {
            accel: sensor(InertialSensorKind::Accelerometer),
            gyro: sensor(InertialSensorKind::Gyroscope),
            mag: sensor(InertialSensorKind::Magnetometer),
            leds: c.leds.iter().map(|l| LedConfig { position: flip.inverse() * l.position, normal: flip.inverse() * l.normal }).collect(),
            ..Default::default()
        };
        config.precompute_transforms();
        config
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use glam::Mat3;

    pub(crate) fn inertial(kind: &str, rotation: [f64; 9], bias: f64) -> Value {
        let mut mix = vec![0.0; 36];
        for i in 0..3 {
            mix[(i * 3 + i) * 4] = 1.0;
        }
        serde_json::json!({
            "SensorType": kind,
            "Rt": { "Rotation": rotation, "Translation": [0.0, 0.0, 0.0] },
            "MixingMatrixTemperatureModel": mix,
            "BiasTemperatureModel": [bias, 0, 0, 0, 2.0 * bias, 0, 0, 0, 3.0 * bias, 0, 0, 0],
            "BiasUncertainty": [1e-4, 2e-4, 3e-4],
            "Noise": [0.01, 0.02, 0.03, 0.0, 0.0, 0.0]
        })
    }

    /// A synthetic controller calibration: sensors rotated a quarter turn
    /// about Z, three LEDs (one malformed).
    pub(crate) fn synthetic_json() -> Value {
        let quarter_z = [0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        serde_json::json!({
            "CalibrationInformation": {
                "InertialSensors": [
                    inertial("CALIBRATION_InertialSensorType_Accelerometer", quarter_z, 0.1),
                    inertial("CALIBRATION_InertialSensorType_Gyro", quarter_z, 0.001),
                    { "SensorType": "CALIBRATION_InertialSensorType_Magnetometer" }
                ],
                "ControllerLeds": [
                    { "Position": [0.01, 0.02, 0.03], "Normal": [0.0, 0.0, 1.0] },
                    { "Position": [-0.01, 0.02, 0.05], "Normal": [0.0, -1.0, 0.0] },
                    { "Position": [0.0, 0.0] }
                ],
                "SomethingElse": 1
            }
        })
    }

    #[test]
    fn synthetic_calibration_is_parsed() {
        let text = serde_json::to_vec(&synthetic_json()).unwrap();
        let config = WmrControllerConfig::parse(&text).unwrap();
        assert_eq!(config.accel.unwrap().bias_offsets, Vec3::new(0.1, 0.2, 0.3));
        assert!(config.gyro.is_some());
        assert!(config.mag.is_none());
        assert_eq!(config.leds.len(), 2);
        assert_eq!(config.leds[0].position, Vec3::new(0.01, 0.02, 0.03));
        assert_eq!(config.leds[1].normal, Vec3::new(0.0, -1.0, 0.0));
        // The magnetometer and the third LED are skipped with warnings.
        assert_eq!(config.warnings.len(), 2, "{:?}", config.warnings);
        assert_eq!(
            config.calibration_keys,
            vec!["ControllerLeds", "InertialSensors", "SomethingElse"]
        );
    }

    #[test]
    fn readings_and_leds_end_up_in_core_axes() {
        let mut config = WmrControllerConfig::from_json(&synthetic_json()).unwrap();
        for sensor in [config.accel.as_mut().unwrap(), config.gyro.as_mut().unwrap()] {
            sensor.bias_offsets = Vec3::ZERO;
            sensor.mix_matrix = Mat3::IDENTITY;
        }
        // As for the headset: Rt maps reference axes into sensor axes, so
        // reference +X is sensor +Y; native "up" (-Y) is sensor +X, and
        // gravity reaction along sensor +X must come out as core +Y.
        let up = config.calibrate_accel(Vec3::new(9.8, 0.0, 0.0));
        assert!((up - Vec3::new(0.0, 9.8, 0.0)).length() < 1e-4, "{up}");
        let rate = config.calibrate_gyro(Vec3::new(0.0, 0.0, 1.0));
        assert!((rate - Vec3::new(0.0, 0.0, -1.0)).length() < 1e-4, "{rate}");

        let core = config.to_core(ControllerIdentity::default());
        assert_eq!(core.leds.len(), 2);
        assert!((core.leds[0].position - Vec3::new(0.01, -0.02, -0.03)).length() < 1e-6);
        assert!((core.leds[1].normal - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6);
        assert_eq!(core.inertial_sensors.len(), 2);
        assert!(core.inertial_sensor(InertialSensorKind::Gyroscope).is_some());
    }

    #[test]
    fn missing_sections_are_warnings_not_errors() {
        let config = WmrControllerConfig::parse(br#"{"CalibrationInformation":{}}"#).unwrap();
        assert_eq!(config.warnings.len(), 2);
        assert!(config.leds.is_empty());
        // Identity calibration: only the axis flip remains.
        let up = config.calibrate_accel(Vec3::new(0.0, -9.8, 0.0));
        assert!((up - Vec3::new(0.0, 9.8, 0.0)).length() < 1e-5, "{up}");
        assert!(WmrControllerConfig::parse(b"{}").is_err());
        assert!(WmrControllerConfig::parse(b"not json").is_err());
        // Trailing bytes after the JSON value are ignored.
        assert!(WmrControllerConfig::parse(b"{\"CalibrationInformation\":{}}\n\x7f").is_ok());
    }
}
