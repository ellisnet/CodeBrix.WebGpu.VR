//! The inline calibration form: `codebrix_hmd_core`'s model-independent calibration
//! (headset and controllers) written as JSON, for a model that cannot supply its own
//! calibration. [`headset_calibration_json`] and [`controller_calibration_json`] write
//! it and the loader reads it back: every `f32` value exactly, the lens distortion's
//! `f64` coefficients to their last digit (the JSON reader may round the last bit of a
//! 17-digit number differently).
//!
//! Conventions, as in `codebrix_hmd_core`: poses are relative to the headset's reference
//! frame (a controller's own frame for its parts), axes +X right, +Y up, -Z forward,
//! metres; a pose is `{"orientation": [x, y, z, w], "position": [x, y, z]}` (unit
//! quaternion); 3 x 3 matrices are nine numbers, row by row.

use codebrix_hmd_core::glam::{Mat3, Quat, Vec2, Vec3};
use codebrix_hmd_core::{
    CameraCalibration, CameraIntrinsics, CameraPurpose, ControllerCalibration, ControllerIdentity, DisplayCalibration,
    DistortionModel, Eye, Hand, HeadsetCalibration, HeadsetIdentity, InertialSensorCalibration, InertialSensorKind, Pose,
    TrackingLed,
};
use serde_json::{Value, json};

use crate::error::{ProfileError, ProfileErrorKind as K, ProfileResult};
use crate::read::{Obj, list_at, numbers_at};

/// Largest magnitude accepted for a calibration number (rules out nonsense, nothing more).
const BIG: f64 = 1e12;

fn f32s<const N: usize>(o: &Obj, key: &str) -> ProfileResult<[f32; N]> {
    let values = numbers_at::<N>(o.req(key)?, &o.at(key), -BIG, BIG)?;
    Ok(values.map(|v| v as f32))
}

fn vec2(o: &Obj, key: &str) -> ProfileResult<Vec2> {
    Ok(Vec2::from_array(f32s::<2>(o, key)?))
}

fn vec3(o: &Obj, key: &str) -> ProfileResult<Vec3> {
    Ok(Vec3::from_array(f32s::<3>(o, key)?))
}

fn mat3(o: &Obj, key: &str) -> ProfileResult<Mat3> {
    Ok(Mat3::from_cols_array(&f32s::<9>(o, key)?).transpose())
}

fn pose(o: &Obj, key: &str) -> ProfileResult<Pose> {
    let p = o.obj(key)?;
    let q = f32s::<4>(&p, "orientation")?;
    let orientation = Quat::from_xyzw(q[0], q[1], q[2], q[3]);
    if (orientation.length() - 1.0).abs() > 1e-3 {
        return Err(ProfileError::new(&p.at("orientation"), K::Invalid, format!("not a unit quaternion (length {})", orientation.length())));
    }
    let position = vec3(&p, "position")?;
    p.done();
    Ok(Pose { orientation, position })
}

fn list_of<'a, T>(o: &Obj<'a>, key: &str, mut read: impl FnMut(&Obj<'a>) -> ProfileResult<T>) -> ProfileResult<Vec<T>> {
    let path = o.at(key);
    list_at(o.req(key)?, &path)?
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let item = Obj::new(v, &format!("{path}[{i}]"), o.warnings())?;
            let t = read(&item)?;
            item.done();
            Ok(t)
        })
        .collect()
}

fn inertial_sensor(s: &Obj) -> ProfileResult<InertialSensorCalibration> {
    Ok(InertialSensorCalibration {
        kind: s.name(
            "kind",
            &[
                ("accelerometer", InertialSensorKind::Accelerometer),
                ("gyroscope", InertialSensorKind::Gyroscope),
                ("magnetometer", InertialSensorKind::Magnetometer),
            ],
            K::UnknownValue,
        )?,
        pose: pose(s, "pose")?,
        mix_matrix: mat3(s, "mixMatrix")?,
        bias: vec3(s, "bias")?,
        bias_variance: vec3(s, "biasVariance")?,
        noise_std: vec3(s, "noiseStd")?,
    })
}

fn identity(o: &Obj) -> ProfileResult<HeadsetIdentity> {
    let Some(i) = o.opt_obj("identity")? else { return Ok(HeadsetIdentity::default()) };
    let id = HeadsetIdentity {
        manufacturer: i.opt_string("manufacturer")?.unwrap_or_default(),
        device: i.opt_string("device")?.unwrap_or_default(),
        name: i.opt_string("name")?.unwrap_or_default(),
        revision: i.opt_string("revision")?.unwrap_or_default(),
        revision_date: i.opt_string("revisionDate")?.unwrap_or_default(),
        // A profile describes a model, never one device: no serial number, no unique id.
        serial: String::new(),
        uid: String::new(),
    };
    i.done();
    Ok(id)
}

/// Reads the inline headset calibration.
pub(crate) fn headset_calibration(obj: Obj) -> ProfileResult<HeadsetCalibration> {
    let h = &obj;
    let displays = list_of(h, "displays", |d| {
        let eye = d.name("eye", &[("left", Eye::Left), ("right", Eye::Right)], K::UnknownValue)?;
        let size = numbers_at::<2>(d.req("displaySize")?, &d.at("displaySize"), 1.0, 65535.0)?;
        let path = d.at("distortion");
        let channels = list_at(d.req("distortion")?, &path)?;
        if channels.len() != 3 {
            return Err(ProfileError::new(&path, K::OutOfRange, "one distortion per colour channel: red, green, blue"));
        }
        let mut distortion = [DistortionModel::Polynomial3K { center: Vec2::ZERO, k: [0.0; 3] }; 3];
        for (i, (out, v)) in distortion.iter_mut().zip(channels).enumerate() {
            let c = Obj::new(v, &format!("{path}[{i}]"), d.warnings())?;
            #[derive(Clone, Copy)]
            enum Model {
                Polynomial3K,
            }
            match c.name("model", &[("polynomial3K", Model::Polynomial3K)], K::UnknownValue)? {
                Model::Polynomial3K => {
                    *out = DistortionModel::Polynomial3K {
                        center: vec2(&c, "center")?,
                        k: numbers_at::<3>(c.req("k")?, &c.at("k"), -BIG, BIG)?,
                    }
                }
            }
            c.done();
        }
        Ok(DisplayCalibration {
            eye,
            display_size: [size[0] as u32, size[1] as u32],
            visible_center: vec2(d, "visibleCenter")?,
            visible_radius: d.number("visibleRadius", 0.0, BIG)? as f32,
            affine: mat3(d, "affine")?,
            distortion,
            pose: pose(d, "pose")?,
            stated_fov: d.opt("statedFov").map(|v| numbers_at::<2>(v, &d.at("statedFov"), 0.0, 360.0).map(|a| a.map(|x| x as f32))).transpose()?,
            stated_vblank_to_photon_latency: d.opt_number("statedVblankToPhotonLatency", -BIG, BIG)?.map(|x| x as f32),
        })
    })?;
    for eye in [Eye::Left, Eye::Right] {
        if displays.iter().filter(|d| d.eye == eye).count() != 1 {
            return Err(ProfileError::new(&h.at("displays"), K::Invalid, format!("exactly one display per eye is needed ({eye:?})")));
        }
    }
    let inertial_sensors = list_of(h, "inertialSensors", inertial_sensor)?;
    for kind in [InertialSensorKind::Accelerometer, InertialSensorKind::Gyroscope] {
        if !inertial_sensors.iter().any(|s| s.kind == kind) {
            return Err(ProfileError::new(&h.at("inertialSensors"), K::Missing, format!("the {kind:?} is needed")));
        }
    }
    let cameras = list_of(h, "cameras", |c| {
        let size = numbers_at::<2>(c.req("sensorSize")?, &c.at("sensorSize"), 1.0, 65535.0)?;
        let location = c.string("location")?;
        let i = c.obj("intrinsics")?;
        #[derive(Clone, Copy)]
        enum Model {
            Rational6KT,
        }
        let intrinsics = match i.name("model", &[("rational6KT", Model::Rational6KT)], K::UnknownValue)? {
            Model::Rational6KT => CameraIntrinsics::Rational6KT {
                principal_point: vec2(&i, "principalPoint")?,
                focal_length: vec2(&i, "focalLength")?,
                k: f32s::<6>(&i, "k")?,
                distortion_center: vec2(&i, "distortionCenter")?,
                p2: i.number("p2", -BIG, BIG)? as f32,
                p1: i.number("p1", -BIG, BIG)? as f32,
                metric_radius: i.number("metricRadius", 0.0, BIG)? as f32,
            },
        };
        i.done();
        Ok(CameraCalibration {
            location,
            purpose: c.name("purpose", &[("headTracking", CameraPurpose::HeadTracking), ("displayObserver", CameraPurpose::DisplayObserver)], K::UnknownValue)?,
            sensor_size: [size[0] as u32, size[1] as u32],
            pose: pose(c, "pose")?,
            intrinsics,
        })
    })?;
    let calibration = HeadsetCalibration { identity: identity(h)?, displays, inertial_sensors, cameras };
    obj.done();
    Ok(calibration)
}

/// Reads one controller's inline calibration.
pub(crate) fn controller_calibration(obj: Obj, hand: Hand) -> ProfileResult<ControllerCalibration> {
    let c = &obj;
    let inertial_sensors = list_of(c, "inertialSensors", inertial_sensor)?;
    let leds = list_of(c, "leds", |l| Ok(TrackingLed { position: vec3(l, "position")?, normal: vec3(l, "normal")? }))?;
    let model_name = c.opt_string("modelName")?.unwrap_or_default();
    obj.done();
    Ok(ControllerCalibration {
        identity: ControllerIdentity { hand: Some(hand), model_name, device_name: String::new(), serial: String::new(), firmware_revision: None },
        inertial_sensors,
        leds,
    })
}

fn pose_json(p: &Pose) -> Value {
    json!({ "orientation": p.orientation.to_array(), "position": p.position.to_array() })
}

fn rows(m: &Mat3) -> Value {
    json!(m.transpose().to_cols_array())
}

fn inertial_json(s: &InertialSensorCalibration) -> Value {
    json!({
        "kind": match s.kind {
            InertialSensorKind::Accelerometer => "accelerometer",
            InertialSensorKind::Gyroscope => "gyroscope",
            InertialSensorKind::Magnetometer => "magnetometer",
        },
        "pose": pose_json(&s.pose),
        "mixMatrix": rows(&s.mix_matrix),
        "bias": s.bias.to_array(),
        "biasVariance": s.bias_variance.to_array(),
        "noiseStd": s.noise_std.to_array(),
    })
}

/// Writes a headset calibration in the inline form (the value of `calibration.headset`).
/// The identity's serial number and unique id are left out: a profile describes a model.
pub fn headset_calibration_json(c: &HeadsetCalibration) -> Value {
    let id = &c.identity;
    // Empty strings are left out (the reader refuses an empty string).
    let identity: serde_json::Map<String, Value> = [
        ("manufacturer", &id.manufacturer),
        ("device", &id.device),
        ("name", &id.name),
        ("revision", &id.revision),
        ("revisionDate", &id.revision_date),
    ]
    .into_iter()
    .filter(|(_, v)| !v.trim().is_empty())
    .map(|(k, v)| (k.to_string(), json!(v)))
    .collect();
    json!({
        "identity": identity,
        "displays": c.displays.iter().map(|d| {
            let mut v = json!({
                "eye": match d.eye { Eye::Left => "left", Eye::Right => "right" },
                "displaySize": d.display_size,
                "visibleCenter": d.visible_center.to_array(),
                "visibleRadius": d.visible_radius,
                "affine": rows(&d.affine),
                "distortion": d.distortion.iter().map(|m| match m {
                    DistortionModel::Polynomial3K { center, k } => json!({ "model": "polynomial3K", "center": center.to_array(), "k": k }),
                }).collect::<Vec<_>>(),
                "pose": pose_json(&d.pose),
            });
            if let Some(fov) = d.stated_fov {
                v["statedFov"] = json!(fov);
            }
            if let Some(latency) = d.stated_vblank_to_photon_latency {
                v["statedVblankToPhotonLatency"] = json!(latency);
            }
            v
        }).collect::<Vec<_>>(),
        "inertialSensors": c.inertial_sensors.iter().map(inertial_json).collect::<Vec<_>>(),
        "cameras": c.cameras.iter().map(|cam| {
            let CameraIntrinsics::Rational6KT { principal_point, focal_length, k, distortion_center, p2, p1, metric_radius } = cam.intrinsics;
            json!({
                "location": cam.location,
                "purpose": match cam.purpose { CameraPurpose::HeadTracking => "headTracking", CameraPurpose::DisplayObserver => "displayObserver" },
                "sensorSize": cam.sensor_size,
                "pose": pose_json(&cam.pose),
                "intrinsics": {
                    "model": "rational6KT",
                    "principalPoint": principal_point.to_array(),
                    "focalLength": focal_length.to_array(),
                    "k": k,
                    "distortionCenter": distortion_center.to_array(),
                    "p2": p2,
                    "p1": p1,
                    "metricRadius": metric_radius,
                },
            })
        }).collect::<Vec<_>>(),
    })
}

/// Writes one controller's calibration in the inline form (the value of
/// `controllers.calibration.left` or `.right`). Serial number and firmware revision are
/// left out.
pub fn controller_calibration_json(c: &ControllerCalibration) -> Value {
    let mut v = json!({
        "inertialSensors": c.inertial_sensors.iter().map(inertial_json).collect::<Vec<_>>(),
        "leds": c.leds.iter().map(|l| json!({ "position": l.position.to_array(), "normal": l.normal.to_array() })).collect::<Vec<_>>(),
    });
    if !c.identity.model_name.trim().is_empty() {
        v["modelName"] = json!(c.identity.model_name);
    }
    v
}
