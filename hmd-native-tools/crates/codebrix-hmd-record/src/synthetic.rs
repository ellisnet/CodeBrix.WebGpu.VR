//! Synthetic recordings with a known camera time offset, for testing the
//! recording pipeline and the [`time_offset`](crate::time_offset)
//! estimator.
//!
//! A made-up headset (two wide-angle cameras, a motion sensor turned
//! against them, a calibration in the headset's own JSON format) turns
//! smoothly in all three axes inside a textured sphere at infinite
//! distance. The motion sensor reports (real report bytes, 1000 samples per
//! second, quantised like the device's) are made from the true angular
//! velocity with noise and a small bias; the camera images are rendered from
//! the true orientation at the middle of each exposure (with motion blur
//! over the exposure and pixel noise), and each frame's recorded time on
//! the sensor clock is the true time *minus* [`SyntheticConfig::time_offset_ns`].
//! So the estimator should find exactly that offset.
//!
//! [`generate_scene`] makes recordings with translation as well: the same
//! headset moves along a given trajectory inside a textured room (images
//! rendered by casting each pixel's ray to the room's walls), with motion
//! samples that include the accelerometer's specific force at its
//! calibrated position; for testing visual-inertial tracking end to end.
//!
//! The made-up headset is a model like any other: it has a headset profile of its own
//! ([`profile`]), validated by the same loader, that its sources carry
//! ([`SourceInfo::profile`]) and its recordings store, so everything downstream treats it
//! exactly as it treats a real headset or a recording of one.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use glam::{DQuat, DVec3, Mat3, Quat, Vec2, Vec3};
use codebrix_hmd_core::{CameraFrame, CameraFrameKind, HeadsetCalibration, HeadsetIdentity, HmdResult};
use codebrix_hmd_profile::HeadsetProfile;
use codebrix_hmd_wmr::camera::{CameraModel, MetadataLayout};
use codebrix_hmd_wmr::config::WmrConfig;
use codebrix_hmd_wmr::protocol::SENSOR_REPORT_SIZE_LONG;
use serde_json::{Value, json};

use crate::event::{FrameSet, ImuPacket, SensorEvent};
use crate::recording::{CameraEntry, SourceInfo};
use crate::source::{Poll, SensorSource};
use crate::time_offset::imu_from_camera;

/// Settings of a synthetic recording.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyntheticConfig {
    /// Length in seconds.
    pub seconds: f64,
    /// Camera frames per second.
    pub frame_rate: u32,
    /// Size of each camera image.
    pub image_size: [u32; 2],
    /// True exposure midpoint minus recorded exposure midpoint, in
    /// nanoseconds (positive: the recorded frame times are early).
    pub time_offset_ns: i64,
    /// Peak angular speed per axis in rad/s.
    pub angular_amplitude: f64,
    /// Gyroscope noise (standard deviation per axis, rad/s).
    pub gyro_noise: f64,
    /// Gyroscope bias added to every sample (rad/s).
    pub gyro_bias: [f64; 3],
    /// Pixel noise (standard deviation, grey levels).
    pub image_noise: f64,
    /// Exposure time in microseconds (motion blur).
    pub exposure_us: f64,
    /// Renders averaged over the exposure.
    pub blur_samples: u32,
    /// Seed of the texture and the noise.
    pub seed: u64,
}

impl Default for SyntheticConfig {
    fn default() -> Self {
        Self {
            seconds: 10.0,
            frame_rate: 30,
            image_size: [640, 480],
            time_offset_ns: 3_000_000,
            angular_amplitude: 1.0,
            gyro_noise: 0.005,
            gyro_bias: [0.002, -0.003, 0.001],
            image_noise: 1.5,
            exposure_us: 2000.0,
            blur_samples: 3,
            seed: 7,
        }
    }
}

/// A synthetic recording held in memory.
#[derive(Debug, Clone)]
pub struct Synthetic {
    /// The made-up calibration, in the headset's JSON format.
    pub calibration_json: Vec<u8>,
    /// The calibration.
    pub calibration: HeadsetCalibration,
    /// Device and capture description.
    pub info: SourceInfo,
    /// The events, in delivery order.
    pub events: Vec<SensorEvent>,
}

/// Sensor-clock time of the first motion sample.
const SENSOR_START_NS: u64 = 5_000_000_000;
/// Host clock minus sensor clock.
const HOST_OFFSET_NS: u64 = 1_000_000_000_000;

fn rt(rotation: Quat, translation: [f32; 3]) -> Value {
    // Stored row by row; maps reference (HT0) coordinates to the part's.
    let m = Mat3::from_quat(rotation).transpose().to_cols_array();
    json!({ "Rt": { "Rotation": m, "Translation": translation } })
}

fn with_rt(mut object: Value, rotation: Quat, translation: [f32; 3]) -> Value {
    object["Rt"] = rt(rotation, translation)["Rt"].clone();
    object
}

/// A calibration in the headset's JSON format for cameras of `size`
/// pixels: two wide-angle head-tracking cameras (the second turned 35
/// degrees outwards and 10 cm to the right), the displays tilted a little,
/// and the motion sensor turned about all three axes.
pub fn calibration_json(size: [u32; 2]) -> Vec<u8> {
    let distortion = |k1: f64| {
        json!({
            "ModelType": "CALIBRATION_DisplayDistortionModelPolynomial3K",
            "ModelParameterCount": 5,
            "ModelParameters": [1100.0, 1100.0, k1, 1.0e-12, 0.0]
        })
    };
    let display = |eye: &str, x: f32| {
        with_rt(
            json!({
                "AssignedEye": eye,
                "Affine": [1100.0, 0.0, 1100.0, 0.0, 1100.0, 1100.0, 0.0, 0.0, 1.0],
                "DisplayWidth": 2880.0,
                "DisplayHeight": 1600.0,
                "VisibleAreaCenter": { "X": 720.0, "Y": 800.0 },
                "VisibleAreaRadius": 800.0,
                "DistortionRed": distortion(1.0e-7),
                "DistortionGreen": distortion(1.1e-7),
                "DistortionBlue": distortion(1.2e-7),
            }),
            Quat::from_rotation_x(0.12),
            [x, 0.02, 0.01],
        )
    };
    let inertial = |kind: &str, rotation: Quat| {
        let mut mix = vec![0.0; 36];
        for i in 0..3 {
            mix[(i * 3 + i) * 4] = 1.0;
        }
        with_rt(
            json!({
                "SensorType": kind,
                "MixingMatrixTemperatureModel": mix,
                "BiasTemperatureModel": vec![0.0; 12],
                "BiasUncertainty": [1e-4, 1e-4, 1e-4],
                "Noise": [1e-3, 1e-3, 1e-3, 0.0, 0.0, 0.0],
            }),
            rotation,
            [0.03, 0.01, -0.02],
        )
    };
    let imu_rotation = Quat::from_rotation_z(1.3) * Quat::from_rotation_x(-0.4) * Quat::from_rotation_y(0.2);
    let camera = |location: &str, rotation: Quat, translation: [f32; 3]| {
        with_rt(
            json!({
                "Purpose": "CALIBRATION_CameraPurposeHeadTracking",
                "Location": location,
                "SensorWidth": size[0],
                "SensorHeight": size[1],
                "Intrinsics": {
                    "ModelType": "CALIBRATION_LensDistortionModelRational6KT",
                    "ModelParameterCount": 15,
                    "ModelParameters": [
                        0.501, 0.488, 0.42, 0.56, 0.66, 0.41, 0.004, 0.93, 0.49, 0.06,
                        0.0006, -0.0012, 0.00013, 0.00009, 2.8
                    ]
                }
            }),
            rotation,
            translation,
        )
    };
    let root = json!({
        "CalibrationInformation": {
            "Displays": [display("CALIBRATION_DisplayEyeLeft", 0.032), display("CALIBRATION_DisplayEyeRight", -0.032)],
            "InertialSensors": [
                with_rt(inertial("CALIBRATION_InertialSensorType_Gyro", imu_rotation), imu_rotation, [0.0, 0.0, 0.0]),
                inertial("CALIBRATION_InertialSensorType_Accelerometer", imu_rotation),
            ],
            "Cameras": [
                camera("CALIBRATION_CameraLocationHT0", Quat::IDENTITY, [0.0, 0.0, 0.0]),
                camera("CALIBRATION_CameraLocationHT1", Quat::from_rotation_y(-0.6), [-0.1, 0.0, 0.0]),
            ]
        }
    });
    serde_json::to_vec_pretty(&root).expect("serialisable")
}

/// Deterministic pseudo-random numbers.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn uniform(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Approximately normal (sum of four uniforms), unit variance.
    fn normal(&mut self) -> f64 {
        let sum: f64 = (0..4).map(|_| self.uniform()).sum();
        (sum - 2.0) * 3f64.sqrt()
    }
}

fn hash3(x: i64, y: i64, z: i64, seed: u64) -> f32 {
    let mut h = seed ^ 0x51_7cc1_b727_220a;
    for v in [x, y, z] {
        h ^= v as u64;
        h = h.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        h ^= h >> 29;
    }
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 32;
    (h & 0xffff) as f32 / 65535.0
}

/// Texture of the surrounding sphere: blocks of random grey of two sizes.
fn texture(direction: Vec3, seed: u64) -> f32 {
    let coarse = direction * 14.0;
    let fine = direction * 37.0;
    0.6 * hash3(coarse.x.floor() as i64, coarse.y.floor() as i64, coarse.z.floor() as i64, seed)
        + 0.4 * hash3(fine.x.floor() as i64, fine.y.floor() as i64, fine.z.floor() as i64, seed ^ 0xabc)
}

/// The motion: body angular velocity (rad/s, in the motion sensor's
/// calibrated frame) at time `t` seconds.
fn angular_velocity(t: f64, amplitude: f64) -> DVec3 {
    use std::f64::consts::TAU;
    let axis = |f1: f64, p1: f64, f2: f64, p2: f64| {
        amplitude * (0.75 * (TAU * f1 * t + p1).sin() + 0.25 * (TAU * f2 * t + p2).sin())
    };
    DVec3::new(
        axis(0.53, 0.3, 2.1, 1.0),
        axis(0.41, 1.7, 1.7, 2.2),
        axis(0.67, 2.9, 2.6, 0.4),
    )
}

/// Orientation (body to world) sampled every 0.1 ms by integrating the
/// angular velocity.
struct Trajectory {
    step: f64,
    orientations: Vec<DQuat>,
}

impl Trajectory {
    fn new(seconds: f64, amplitude: f64) -> Self {
        let step = 1e-4;
        let n = (seconds / step).ceil() as usize + 2;
        let mut orientations = Vec::with_capacity(n);
        let mut q = DQuat::IDENTITY;
        for i in 0..n {
            orientations.push(q);
            // Midpoint rule.
            let w = angular_velocity((i as f64 + 0.5) * step, amplitude);
            q = (q * DQuat::from_scaled_axis(w * step)).normalize();
        }
        Self { step, orientations }
    }

    fn at(&self, t: f64) -> DQuat {
        let x = (t / self.step).clamp(0.0, (self.orientations.len() - 2) as f64);
        let i = x as usize;
        self.orientations[i].slerp(self.orientations[i + 1], x - i as f64)
    }
}

/// Renders camera images of the textured sphere.
struct Renderer {
    size: [u32; 2],
    rays: Vec<Option<Vec3>>,
    body_from_camera: Quat,
}

impl Renderer {
    fn new(calibration: &HeadsetCalibration, camera: usize) -> Self {
        let c = &calibration.cameras[camera];
        let [w, h] = c.sensor_size;
        let mut rays = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                rays.push(c.unproject(Vec2::new(x as f32 + 0.5, y as f32 + 0.5)));
            }
        }
        Self {
            size: [w, h],
            rays,
            body_from_camera: imu_from_camera(calibration, camera).as_quat(),
        }
    }

    /// Renders the view at the body orientations given (averaged: motion
    /// blur), then smooths with a 3 x 3 box (the lens), adds noise, and
    /// writes the image into `out` (rows `stride` apart).
    fn render(&self, orientations: &[Quat], seed: u64, noise: f64, rng: &mut Random, out: &mut [u8], stride: usize) {
        let [w, h] = [self.size[0] as usize, self.size[1] as usize];
        let world_from_camera: Vec<Mat3> = orientations
            .iter()
            .map(|q| Mat3::from_quat(*q * self.body_from_camera))
            .collect();
        let mut image = vec![0f32; w * h];
        for (value, ray) in image.iter_mut().zip(&self.rays) {
            if let Some(ray) = ray {
                let sum: f32 = world_from_camera.iter().map(|m| texture(*m * *ray, seed)).sum();
                *value = sum / world_from_camera.len() as f32;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let (mut sum, mut n) = (0.0, 0.0);
                for yy in y.saturating_sub(1)..(y + 2).min(h) {
                    for xx in x.saturating_sub(1)..(x + 2).min(w) {
                        sum += image[yy * w + xx];
                        n += 1.0;
                    }
                }
                let value = 30.0 + 170.0 * sum / n + (noise * rng.normal()) as f32;
                out[y * stride + x] = value.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// The synthetic headset's headset profile: a WMR-family model with no devices (its
/// identifiers are zero and never looked for), a calibration the generator supplies in
/// the family's stored form ([`calibration_json`]), two cameras at 30 frames per second
/// with a metadata row laid out and timed as the Samsung HMD Odyssey's (862 lines per
/// frame of 1856 pixel clocks at 48 MHz: 33.3 ms), and the motion sensor noise figures
/// the visual-inertial tracker's tests were written for (those of the development
/// Odyssey). Its status is "untested": it describes no hardware.
pub fn profile() -> Arc<HeadsetProfile> {
    let text = serde_json::to_string_pretty(&json!({
        "schemaVersion": 1,
        "id": "synthetic-test-headset",
        "name": "Synthetic headset",
        "model": "A made-up headset rendered by codebrix-hmd-record's synthetic recordings; no hardware",
        "protocolFamily": "wmr",
        "status": "untested",
        "statusText": "Synthetic: for tests and offline checks only; it has no devices.",
        "headset": {
            "sensorDevice": { "bus": "usb", "vendorId": "0000", "productId": "0000", "description": "none (synthetic)" },
            "controlDevice": { "bus": "usb", "vendorId": "0000", "productId": "0001", "description": "none (synthetic)" },
            "motionSensor": { "procedure": "wmr-hololens-sensors" }
        },
        "display": {
            "nativeMode": { "width": 2880, "height": 1600 },
            "eyeLayout": "sideBySideLeftEyeLeft",
            "scanout": "global"
        },
        "calibration": { "source": "device", "procedure": "wmr-stored-calibration" },
        "cameras": {
            "frameTransport": "uvc",
            "commandChannel": { "interface": 3, "endpoint": 5 },
            "frameLayout": "wmr-side-by-side",
            "metadataRow": { "size": 90, "gain": 3, "exposure": 6, "width": 15, "height": 17, "frameLines": 19, "lineLength": 21, "sequence": 89 },
            "pixelClockHz": 48_000_000,
            "firstPayloadImageBytes": 0x6000 - 34,
            "frameRates": [30]
        },
        "tracking": {
            "motionSensorNoise": { "gyroNoise": 1.2e-4, "accelNoise": 6.0e-4, "gyroBiasWalk": 2.0e-5, "accelBiasWalk": 3.0e-4 }
        }
    }))
    .expect("serialisable");
    HeadsetProfile::parse_shared(&text).expect("the synthetic headset's profile is valid")
}

/// The synthetic headset's metadata row layout (from its [`profile`]).
fn metadata_layout() -> MetadataLayout {
    CameraModel::from_profile(&profile()).expect("the synthetic headset has cameras").metadata
}

/// The frame length in lines and line length in pixel clocks the synthetic sensor
/// reports: 33.3 ms per frame with its profile's 48 MHz clock.
const FRAME_LINES: u16 = 862;
const LINE_LENGTH: u16 = 1856;

/// A metadata row as the synthetic headset writes it (its profile's layout): gain,
/// exposure in lines, image size, frame and line length, frame counter.
fn metadata_row(layout: &MetadataLayout, row: &mut [u8], gain: u8, exposure_lines: u16, size: [u32; 2], sequence: u64) {
    if row.len() < layout.size {
        // Too narrow to hold the metadata.
        return;
    }
    let be = |row: &mut [u8], at: usize, v: u16| row[at..at + 2].copy_from_slice(&v.to_be_bytes());
    row[layout.gain] = gain;
    be(row, layout.exposure, exposure_lines);
    be(row, layout.width, size[0] as u16);
    be(row, layout.height, size[1] as u16);
    be(row, layout.frame_lines, FRAME_LINES);
    be(row, layout.line_length, LINE_LENGTH);
    row[layout.sequence] = sequence as u8;
}

/// Builds a motion sensor report (the long form) carrying four samples.
fn sensor_report(ticks: [u64; 4], gyro: [[i16; 32]; 3], accel: [[i32; 4]; 3]) -> Vec<u8> {
    let mut r = Vec::with_capacity(SENSOR_REPORT_SIZE_LONG);
    r.push(0x01);
    for _ in 0..4 {
        r.extend_from_slice(&3000u16.to_le_bytes());
    }
    for t in ticks {
        r.extend_from_slice(&t.to_le_bytes());
    }
    for axis in &gyro {
        for v in axis {
            r.extend_from_slice(&v.to_le_bytes());
        }
    }
    for t in ticks {
        r.extend_from_slice(&t.to_le_bytes());
    }
    for axis in &accel {
        for v in axis {
            r.extend_from_slice(&v.to_le_bytes());
        }
    }
    for _ in 0..4 {
        r.extend_from_slice(&0u64.to_le_bytes());
    }
    r.resize(SENSOR_REPORT_SIZE_LONG, 0);
    r
}

/// Splits a value into eight 16-bit parts whose sum is `total`.
fn eight_parts(total: i64) -> [i16; 8] {
    let base = total.div_euclid(8);
    let rest = total.rem_euclid(8);
    let mut out = [0i16; 8];
    for (i, v) in out.iter_mut().enumerate() {
        *v = (base + ((i as i64) < rest) as i64).clamp(i16::MIN as i64, i16::MAX as i64) as i16;
    }
    out
}

/// Generates a synthetic recording.
pub fn generate(config: &SyntheticConfig) -> Synthetic {
    let calibration_json = calibration_json(config.image_size);
    let wmr = WmrConfig::parse(&calibration_json).expect("the synthetic calibration parses");
    let identity = HeadsetIdentity {
        manufacturer: "Synthetic".to_string(),
        device: "Synthetic headset".to_string(),
        serial: "SYNTHETIC".to_string(),
        name: "synthetic".to_string(),
        ..HeadsetIdentity::default()
    };
    let calibration = wmr.to_core(identity.clone());
    let [w, h] = config.image_size;
    let combined_width = 2 * w as usize;
    let profile = profile();
    let layout = metadata_layout();
    let info = SourceInfo {
        model: profile.name.clone(),
        profile,
        identity,
        frame_rate: config.frame_rate,
        controller_frames: false,
        combined_width: combined_width as u32,
        combined_height: h + 1,
        cameras: (0..2)
            .map(|i| CameraEntry {
                index: i,
                location: calibration.cameras[i].location.clone(),
                camera_id: i as u16,
                x: i as u32 * w,
                width: w,
                height: h,
            })
            .collect(),
        exposure: json!({ "mode": "fixed", "exposure_us": config.exposure_us, "gain": 64 }),
        clock: json!({
            "synthetic": true,
            "true_time_offset_ns": config.time_offset_ns,
            "note": "recorded sensor midpoint = true midpoint - true_time_offset_ns",
        }),
    };
    let trajectory = Trajectory::new(config.seconds + 0.2, config.angular_amplitude);
    let mut rng = Random(config.seed);
    let mut events: Vec<(u64, u64, SensorEvent)> = Vec::new();
    let mut order = 0u64;

    // Motion sensor: 1000 samples per second, four per report.
    let gyro_to_raw = wmr.transforms.core_from_gyro.orientation.inverse().as_dquat();
    let accel_to_raw = wmr.transforms.core_from_accel.orientation.inverse().as_dquat();
    let bias = DVec3::from_array(config.gyro_bias);
    let samples = (config.seconds * 1000.0) as u64;
    let mut k = 0;
    while k + 4 <= samples {
        let mut ticks = [0u64; 4];
        let mut gyro = [[0i16; 32]; 3];
        let mut accel = [[0i32; 4]; 3];
        for i in 0..4 {
            let t = (k + i as u64) as f64 * 1e-3;
            ticks[i] = (SENSOR_START_NS + (k + i as u64) * 1_000_000) / 100;
            let noise = DVec3::new(rng.normal(), rng.normal(), rng.normal()) * config.gyro_noise;
            let w_body = angular_velocity(t, config.angular_amplitude) + bias + noise;
            let raw = gyro_to_raw * w_body;
            for (axis, value) in raw.to_array().iter().enumerate() {
                let parts = eight_parts((value / 1.25e-4).round() as i64);
                gyro[axis][8 * i..8 * i + 8].copy_from_slice(&parts);
            }
            let up = trajectory.at(t).inverse() * DVec3::new(0.0, 9.80665, 0.0);
            let raw = accel_to_raw * up;
            for (axis, value) in raw.to_array().iter().enumerate() {
                accel[axis][i] = (value / 1e-3).round() as i32;
            }
        }
        let last_ns = ticks[3] * 100;
        let host = last_ns + HOST_OFFSET_NS + 250_000 + (rng.uniform() * 500_000.0) as u64;
        let report = sensor_report(ticks, gyro, accel);
        let packet = ImuPacket::decode(host, &report, &wmr).expect("the synthetic report decodes");
        order += 1;
        events.push((host, order, SensorEvent::Imu(packet)));
        k += 4;
    }

    // Cameras.
    let renderers: Vec<Renderer> = (0..2).map(|c| Renderer::new(&calibration, c)).collect();
    let period = 1.0 / config.frame_rate as f64;
    let line_us = f64::from(LINE_LENGTH) * 1e6 / layout.pixel_clock_hz as f64;
    let lines = (config.exposure_us / line_us).round() as u16;
    let exposure_us = (lines as f64 * line_us) as f32;
    let mut i = 0u64;
    loop {
        let t = 0.1 + i as f64 * period;
        if t + 0.05 > config.seconds {
            break;
        }
        let blur = config.blur_samples.max(1);
        let orientations: Vec<Quat> = (0..blur)
            .map(|j| {
                let f = if blur == 1 { 0.0 } else { j as f64 / (blur - 1) as f64 - 0.5 };
                trajectory.at(t + f * exposure_us as f64 * 1e-6).as_quat()
            })
            .collect();
        let mut buffer = vec![0u8; combined_width * (h as usize + 1)];
        let sequence = 1000 + i;
        for (c, renderer) in renderers.iter().enumerate() {
            let x = c * w as usize;
            metadata_row(&layout, &mut buffer[x..x + w as usize], 64, lines, config.image_size, sequence);
            let offset = combined_width + x;
            renderer.render(&orientations, config.seed, config.image_noise, &mut rng, &mut buffer[offset..], combined_width);
        }
        let buffer: Arc<[u8]> = buffer.into();
        let true_ns = SENSOR_START_NS as f64 + t * 1e9;
        let recorded = (true_ns - config.time_offset_ns as f64).round() as u64;
        let host_mid = recorded + HOST_OFFSET_NS;
        let arrival = host_mid + 4_500_000;
        let delivered = arrival + 17_800_000 + (rng.uniform() * 300_000.0) as u64;
        let frames = (0..2)
            .map(|c| {
                let mut f = CameraFrame::new(buffer.clone(), combined_width + c * w as usize, combined_width, w, h);
                f.camera = c;
                f.kind = CameraFrameKind::RoomTracking;
                f.sequence = sequence;
                f.host_arrival_ns = arrival;
                f.host_exposure_midpoint_ns = host_mid;
                f.sensor_exposure_midpoint_ns = Some(recorded);
                f.exposure_us = exposure_us;
                f.gain = 64;
                f
            })
            .collect();
        order += 1;
        events.push((
            delivered,
            order,
            SensorEvent::Frames(FrameSet {
                sequence,
                host_delivered_ns: delivered,
                frames,
            }),
        ));
        i += 1;
    }
    events.sort_by_key(|e| (e.0, e.1));
    Synthetic {
        calibration_json,
        calibration,
        info,
        events: events.into_iter().map(|e| e.2).collect(),
    }
}

/// Settings of a synthetic recording of a moving headset in a room
/// ([`generate_scene`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneConfig {
    /// Length in seconds.
    pub seconds: f64,
    /// Camera frames per second.
    pub frame_rate: u32,
    /// Size of each camera image (the synthetic calibration's lens model is
    /// scaled to it).
    pub image_size: [u32; 2],
    /// True exposure midpoint minus recorded exposure midpoint, in
    /// nanoseconds.
    pub time_offset_ns: i64,
    /// Gyroscope noise (standard deviation per sample and axis, rad/s).
    pub gyro_noise: f64,
    /// Accelerometer noise (standard deviation per sample and axis, m/s^2).
    pub accel_noise: f64,
    /// Gyroscope bias (rad/s, motion-sample axes).
    pub gyro_bias: [f64; 3],
    /// Accelerometer bias (m/s^2, motion-sample axes).
    pub accel_bias: [f64; 3],
    /// Pixel noise (standard deviation, grey levels).
    pub image_noise: f64,
    /// Exposure time in microseconds (motion blur).
    pub exposure_us: f64,
    /// Renders averaged over the exposure.
    pub blur_samples: u32,
    /// The room: an axis-aligned box `[x0, x1, y0, y1, z0, z1]` in metres,
    /// world frame (+Y up), with the reference camera inside.
    pub room: [f64; 6],
    /// Seed of the texture and the noise.
    pub seed: u64,
}

impl Default for SceneConfig {
    fn default() -> Self {
        Self {
            seconds: 10.0,
            frame_rate: 30,
            image_size: [640, 480],
            time_offset_ns: 1_000_000,
            gyro_noise: 0.003,
            accel_noise: 0.015,
            gyro_bias: [0.012, -0.003, 0.004],
            accel_bias: [0.03, -0.02, 0.02],
            image_noise: 2.0,
            exposure_us: 2000.0,
            blur_samples: 2,
            room: [-2.5, 3.0, -1.6, 1.2, -3.5, 2.5],
            seed: 11,
        }
    }
}

/// Texture of the room's walls: blocks of random grey of two sizes on the
/// wall's own two coordinates.
fn wall_texture(u: f64, v: f64, wall: u64, seed: u64) -> f32 {
    let coarse = (u / 0.13, v / 0.13);
    let fine = (u / 0.047, v / 0.047);
    0.55 * hash3(coarse.0.floor() as i64, coarse.1.floor() as i64, wall as i64, seed)
        + 0.45 * hash3(fine.0.floor() as i64, fine.1.floor() as i64, wall as i64 + 17, seed ^ 0x5bd1)
}

/// Where a ray from inside an axis-aligned box leaves it: the grey value
/// of the wall there.
fn room_texture(origin: DVec3, direction: DVec3, room: &[f64; 6], seed: u64) -> f32 {
    let mut best = f64::INFINITY;
    let mut axis = 0;
    for a in 0..3 {
        let d = direction[a];
        if d.abs() < 1e-12 {
            continue;
        }
        let bound = if d > 0.0 { room[2 * a + 1] } else { room[2 * a] };
        let t = (bound - origin[a]) / d;
        if t > 0.0 && t < best {
            best = t;
            axis = a;
        }
    }
    if !best.is_finite() {
        return 0.5;
    }
    let hit = origin + direction * best;
    let wall = 2 * axis as u64 + (direction[axis] > 0.0) as u64;
    let (u, v) = match axis {
        0 => (hit.y, hit.z),
        1 => (hit.x, hit.z),
        _ => (hit.x, hit.y),
    };
    wall_texture(u, v, wall, seed)
}

/// Generates a recording of the synthetic headset moving through a
/// textured room: `motion(t)` is the pose of the calibration's reference
/// frame (the first head-tracking camera, crate-wide axes) in the world
/// (+Y up) at `t` seconds, as (rotation, position). The motion samples
/// are those of the calibrated sensors: angular velocity in the frame the
/// driver delivers motion samples in (the middle between the eyes) and
/// the specific force at the accelerometer's calibrated position, with
/// noise and biases; the camera images are rendered from each camera's
/// calibrated pose at the middle of the exposure (motion blur over it,
/// pixel noise), and the recorded frame times are the true ones minus
/// [`SceneConfig::time_offset_ns`].
pub fn generate_scene(config: &SceneConfig, motion: &dyn Fn(f64) -> (DQuat, DVec3)) -> Synthetic {
    let calibration_json = calibration_json(config.image_size);
    let wmr = WmrConfig::parse(&calibration_json).expect("the synthetic calibration parses");
    let identity = HeadsetIdentity {
        manufacturer: "Synthetic".to_string(),
        device: "Synthetic headset".to_string(),
        serial: "SYNTHETIC-SCENE".to_string(),
        name: "synthetic".to_string(),
        ..HeadsetIdentity::default()
    };
    let calibration = wmr.to_core(identity.clone());
    let [w, h] = config.image_size;
    let combined_width = 2 * w as usize;
    let profile = profile();
    let layout = metadata_layout();
    let info = SourceInfo {
        model: profile.name.clone(),
        profile,
        identity,
        frame_rate: config.frame_rate,
        controller_frames: false,
        combined_width: combined_width as u32,
        combined_height: h + 1,
        cameras: (0..2)
            .map(|i| CameraEntry {
                index: i,
                location: calibration.cameras[i].location.clone(),
                camera_id: i as u16,
                x: i as u32 * w,
                width: w,
                height: h,
            })
            .collect(),
        exposure: json!({ "mode": "fixed", "exposure_us": config.exposure_us, "gain": 64 }),
        clock: json!({
            "synthetic": true,
            "true_time_offset_ns": config.time_offset_ns,
            "note": "recorded sensor midpoint = true midpoint - true_time_offset_ns",
        }),
    };
    // Where the motion samples come from, relative to the reference frame:
    // their axes are those of imu_from_camera(.., 0)^-1 applied to HT0 (the
    // middle between the eyes), their specific force is the accelerometer's.
    let imu_in_reference = imu_from_camera(&calibration, 0).inverse();
    let accel_position = calibration
        .inertial_sensor(codebrix_hmd_core::InertialSensorKind::Accelerometer)
        .map_or(DVec3::ZERO, |a| a.pose.position.as_dvec3());
    let body = |t: f64| -> (DQuat, DVec3) {
        let (r, p) = motion(t);
        ((r * imu_in_reference).normalize(), p + r * accel_position)
    };
    let mut rng = Random(config.seed);
    let mut events: Vec<(u64, u64, SensorEvent)> = Vec::new();
    let mut order = 0u64;
    let gyro_to_raw = wmr.transforms.core_from_gyro.orientation.inverse().as_dquat();
    let accel_to_raw = wmr.transforms.core_from_accel.orientation.inverse().as_dquat();
    let gravity = DVec3::new(0.0, -9.80665, 0.0);
    let samples = (config.seconds * 1000.0) as u64;
    let hd = 1e-3;
    let mut k = 0;
    while k + 4 <= samples {
        let mut ticks = [0u64; 4];
        let mut gyro = [[0i16; 32]; 3];
        let mut accel = [[0i32; 4]; 3];
        for i in 0..4 {
            let t = (k + i as u64) as f64 * 1e-3;
            ticks[i] = (SENSOR_START_NS + (k + i as u64) * 1_000_000) / 100;
            let (r0, p0) = body(t - hd);
            let (r1, p1) = body(t);
            let (r2, p2) = body(t + hd);
            let omega = {
                let d = r0.inverse() * r2;
                let d = if d.w < 0.0 { -d } else { d };
                d.to_scaled_axis() / (2.0 * hd)
            };
            let acceleration = (p2 - 2.0 * p1 + p0) / (hd * hd);
            let specific = r1.inverse() * (acceleration - gravity);
            let noise_g = DVec3::new(rng.normal(), rng.normal(), rng.normal()) * config.gyro_noise;
            let noise_a = DVec3::new(rng.normal(), rng.normal(), rng.normal()) * config.accel_noise;
            let w_body = omega + DVec3::from_array(config.gyro_bias) + noise_g;
            let a_body = specific + DVec3::from_array(config.accel_bias) + noise_a;
            let raw = gyro_to_raw * w_body;
            for (axis, value) in raw.to_array().iter().enumerate() {
                let parts = eight_parts((value / 1.25e-4).round() as i64);
                gyro[axis][8 * i..8 * i + 8].copy_from_slice(&parts);
            }
            let raw = accel_to_raw * a_body;
            for (axis, value) in raw.to_array().iter().enumerate() {
                accel[axis][i] = (value / 1e-3).round() as i32;
            }
        }
        let last_ns = ticks[3] * 100;
        let host = last_ns + HOST_OFFSET_NS + 250_000 + (rng.uniform() * 500_000.0) as u64;
        let report = sensor_report(ticks, gyro, accel);
        let packet = ImuPacket::decode(host, &report, &wmr).expect("the synthetic report decodes");
        order += 1;
        events.push((host, order, SensorEvent::Imu(packet)));
        k += 4;
    }
    // Cameras.
    let rays: Vec<Vec<Option<DVec3>>> = (0..2)
        .map(|c| {
            let cam = &calibration.cameras[c];
            let mut out = Vec::with_capacity((w * h) as usize);
            for y in 0..h {
                for x in 0..w {
                    out.push(cam.unproject(Vec2::new(x as f32 + 0.5, y as f32 + 0.5)).map(|r| r.as_dvec3()));
                }
            }
            out
        })
        .collect();
    let period = 1.0 / config.frame_rate as f64;
    let line_us = f64::from(LINE_LENGTH) * 1e6 / layout.pixel_clock_hz as f64;
    let lines = (config.exposure_us / line_us).round() as u16;
    let exposure_us = (lines as f64 * line_us) as f32;
    let mut frame = 0u64;
    loop {
        let t = 0.1 + frame as f64 * period;
        if t + 0.05 > config.seconds {
            break;
        }
        let blur = config.blur_samples.max(1);
        let mut buffer = vec![0u8; combined_width * (h as usize + 1)];
        let sequence = 1000 + frame;
        for c in 0..2 {
            let cam = &calibration.cameras[c];
            let x0 = c * w as usize;
            metadata_row(&layout, &mut buffer[x0..x0 + w as usize], 64, lines, config.image_size, sequence);
            let poses: Vec<(DQuat, DVec3)> = (0..blur)
                .map(|j| {
                    let f = if blur == 1 { 0.0 } else { j as f64 / (blur - 1) as f64 - 0.5 };
                    let (r, p) = motion(t + f * exposure_us as f64 * 1e-6);
                    let rc = (r * cam.pose.orientation.as_dquat()).normalize();
                    (rc, p + r * cam.pose.position.as_dvec3())
                })
                .collect();
            for y in 0..h as usize {
                for x in 0..w as usize {
                    let value = match rays[c][y * w as usize + x] {
                        Some(ray) => {
                            let sum: f32 = poses.iter().map(|(r, o)| room_texture(*o, *r * ray, &config.room, config.seed)).sum();
                            30.0 + 170.0 * sum / poses.len() as f32
                        }
                        None => 20.0,
                    };
                    let noisy = value + (config.image_noise * rng.normal()) as f32;
                    buffer[combined_width * (y + 1) + x0 + x] = noisy.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        let buffer: Arc<[u8]> = buffer.into();
        let true_ns = SENSOR_START_NS as f64 + t * 1e9;
        let recorded = (true_ns - config.time_offset_ns as f64).round() as u64;
        let host_mid = recorded + HOST_OFFSET_NS;
        let arrival = host_mid + 4_500_000;
        let delivered = arrival + 17_800_000 + (rng.uniform() * 300_000.0) as u64;
        let frames = (0..2)
            .map(|c| {
                let mut f = CameraFrame::new(buffer.clone(), combined_width + c * w as usize, combined_width, w, h);
                f.camera = c;
                f.kind = CameraFrameKind::RoomTracking;
                f.sequence = sequence;
                f.host_arrival_ns = arrival;
                f.host_exposure_midpoint_ns = host_mid;
                f.sensor_exposure_midpoint_ns = Some(recorded);
                f.exposure_us = exposure_us;
                f.gain = 64;
                f
            })
            .collect();
        order += 1;
        events.push((
            delivered,
            order,
            SensorEvent::Frames(FrameSet {
                sequence,
                host_delivered_ns: delivered,
                frames,
            }),
        ));
        frame += 1;
    }
    events.sort_by_key(|e| (e.0, e.1));
    Synthetic {
        calibration_json,
        calibration,
        info,
        events: events.into_iter().map(|e| e.2).collect(),
    }
}

/// Sensor-clock time (nanoseconds) of `t = 0` in synthetic recordings.
pub const SYNTHETIC_SENSOR_START_NS: u64 = SENSOR_START_NS;

/// A [`SensorSource`] over events held in memory (for tests and synthetic
/// data).
#[derive(Debug, Clone)]
pub struct MemorySource {
    calibration: HeadsetCalibration,
    info: SourceInfo,
    events: VecDeque<SensorEvent>,
}

impl MemorySource {
    /// A source delivering `events` in order.
    pub fn new(calibration: HeadsetCalibration, info: SourceInfo, events: Vec<SensorEvent>) -> Self {
        Self {
            calibration,
            info,
            events: events.into(),
        }
    }
}

impl From<Synthetic> for MemorySource {
    fn from(s: Synthetic) -> Self {
        Self::new(s.calibration, s.info, s.events)
    }
}

impl SensorSource for MemorySource {
    fn calibration(&self) -> &HeadsetCalibration {
        &self.calibration
    }

    fn info(&self) -> &SourceInfo {
        &self.info
    }

    fn poll(&mut self, _timeout: Duration) -> HmdResult<Poll> {
        Ok(self.events.pop_front().map_or(Poll::End, Poll::Event))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_recording_measures_gravity_and_motion() {
        // Small images keep the test quick; the motion is a slow slide
        // along x with a turn.
        let config = SceneConfig {
            seconds: 0.4,
            image_size: [64, 48],
            gyro_noise: 0.0,
            accel_noise: 0.0,
            gyro_bias: [0.0; 3],
            accel_bias: [0.0; 3],
            blur_samples: 1,
            ..SceneConfig::default()
        };
        let motion = |t: f64| (DQuat::from_rotation_y(0.5 * t), DVec3::new(0.3 * t * t, 0.0, 0.0));
        let s = generate_scene(&config, &motion);
        let mut checked = 0;
        for event in &s.events {
            if let SensorEvent::Imu(p) = event {
                for r in &p.samples {
                    // Angular speed 0.5 rad/s; specific force: gravity plus
                    // 0.6 m/s^2 (and a little centripetal from the lever
                    // arm).
                    assert!((r.sample.gyro.length() - 0.5).abs() < 2e-3, "{}", r.sample.gyro);
                    let f = r.sample.accel.length();
                    let expected = (9.80665f32.powi(2) + 0.6f32.powi(2)).sqrt();
                    assert!((f - expected).abs() < 0.03, "{f} vs {expected}");
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 400);
        let frames: Vec<&FrameSet> = s
            .events
            .iter()
            .filter_map(|e| if let SensorEvent::Frames(f) = e { Some(f) } else { None })
            .collect();
        assert_eq!(frames.len(), 8);
        // Textured: the image is not flat.
        let stats = frames[0].frames[0].statistics(1);
        assert!(stats.std_dev() > 10.0, "{}", stats.std_dev());
    }

    #[test]
    fn eight_parts_sum_up() {
        for total in [-1000i64, -9, -1, 0, 1, 7, 8, 9, 12345] {
            let parts = eight_parts(total);
            assert_eq!(parts.iter().map(|&p| p as i64).sum::<i64>(), total);
        }
    }

    #[test]
    fn synthetic_motion_samples_match_the_trajectory() {
        let s = generate(&SyntheticConfig {
            seconds: 0.5,
            image_size: [64, 48],
            gyro_noise: 0.0,
            gyro_bias: [0.0; 3],
            ..SyntheticConfig::default()
        });
        let mut checked = 0;
        for event in &s.events {
            if let SensorEvent::Imu(p) = event {
                for r in &p.samples {
                    let t = (r.sample.timestamp_ns - SENSOR_START_NS) as f64 * 1e-9;
                    let truth = angular_velocity(t, 1.0).as_vec3();
                    assert!((r.sample.gyro - truth).length() < 2e-3, "{} vs {truth}", r.sample.gyro);
                    assert!((r.sample.accel.length() - 9.80665).abs() < 0.01);
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 500);
        let frames = s.events.iter().filter(|e| matches!(e, SensorEvent::Frames(_))).count();
        assert_eq!(frames, 11);
        // Delivery order.
        assert!(s.events.windows(2).all(|w| w[0].host_ns() <= w[1].host_ns()));
    }
}
