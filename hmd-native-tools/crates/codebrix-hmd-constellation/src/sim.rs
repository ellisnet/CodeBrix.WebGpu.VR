//! A simulator with exact ground truth: LED observations of the real LED
//! models of the two development controllers from known poses, with pixel
//! noise, LEDs hidden by their own orientation (an LED is seen only while
//! its normal faces the camera closely enough), random dropouts and
//! outlier blobs, and the controllers' motion samples from the same
//! trajectories.
//!
//! The ring hides its own inner LEDs as the reference's model says
//! ([`LedModel::ring_hides`], with the reference's geometry, described at
//! [`crate::model::RING_FRUSTUM`]); that the real rings do so is not measured. What it
//! does not model here: one controller hiding the other or the hand, motion blur,
//! and rolling exposure (see [`crate::sim_scenes`] for occlusion, clutter, fast motion
//! and pulsed LEDs). Nor does it model LEDs 19, 20 and 31 being seen less often than
//! their normals say (see [`crate::model`]).
//!
//! Used by this crate's tests and by `codebrix-hmd-tracking`'s controller position
//! tests. The development controllers' LEDs are copied in below so that the simulation
//! needs no file.

use glam::{DQuat, DVec2, DVec3, Vec2, Vec3};
use codebrix_hmd_core::{
    CameraCalibration, CameraIntrinsics, CameraPurpose, Hand, HeadsetCalibration, HeadsetIdentity, ImuSample, Pose,
    STANDARD_GRAVITY,
};

use crate::blobs::Blob;
use crate::geometry::{Isometry, log_so3};
use crate::model::{LedModel, ModelLed};
use crate::rig::CameraRig;

/// LED positions and normals of the right controller used in development,
/// as stored in its calibration (native axes: +Y down, +Z forward; the values of
/// `codebrix-hmd-wmr`'s right controller test fixture, rounded to 7 decimals).
const RIGHT_LEDS_NATIVE: [[f64; 6]; 32] = [
    [-0.0144872, 0.0534264, -0.0013134, -0.2442074, 0.9107265, -0.3330765],
    [-0.0435518, 0.0293407, -0.0072032, -0.743166, 0.506977, -0.4366677],
    [0.0419025, 0.0405859, 0.0065502, 0.7021448, 0.6841712, -0.1972371],
    [0.0088523, 0.0562037, 0.0024778, 0.1503541, 0.9518492, -0.2671644],
    [0.0095997, -0.0511031, -0.0090914, 0.16532, -0.8677292, -0.4687379],
    [-0.0517424, -0.0026244, -0.0091097, -0.8824011, -0.0393916, -0.4688461],
    [-0.0265262, -0.0499879, 0.0005289, -0.4481146, -0.8414963, -0.3017902],
    [0.0576141, 0.0110463, 0.006388, 0.9614754, 0.1893979, -0.1992323],
    [-0.0418763, -0.0306108, -0.0092317, -0.7142227, -0.5176008, -0.4711425],
    [0.0429131, -0.0369234, 0.000338, 0.7253862, -0.6176733, -0.3038003],
    [-0.0552632, -0.0195972, 0.0062032, -0.9243329, -0.3229099, -0.2033174],
    [0.0529691, -0.0141558, -0.0034838, 0.8989858, -0.234519, -0.3698991],
    [-0.0567862, 0.0137581, 0.0063001, -0.950573, 0.2359401, -0.2018498],
    [0.0459305, 0.0237796, -0.0090022, 0.7838336, 0.4105603, -0.465881],
    [-0.0353579, 0.046318, 0.0064119, -0.5911562, 0.7813937, -0.1998953],
    [0.0268666, -0.0522293, 0.0061619, 0.450984, -0.8689332, -0.2038836],
    [0.0250724, 0.0451223, -0.0088218, 0.4290786, 0.7752974, -0.4634712],
    [-0.0059898, -0.0583841, 0.0064617, -0.0992871, -0.9748628, -0.1994607],
    [0.0455619, -0.0035185, -0.0049543, -0.8889347, 0.062342, 0.4537716],
    [0.0314243, 0.0317136, -0.0082296, -0.6035072, -0.6136863, 0.5090856],
    [-0.0024332, 0.0465302, -0.0007587, 0.0465446, -0.924987, 0.3771374],
    [-0.0418274, -0.0163505, -0.0073743, 0.8092873, 0.3107676, 0.4984752],
    [-0.0122025, -0.0481394, 0.0038725, 0.2358651, 0.9301394, 0.2814399],
    [-0.0493693, 0.0036131, 0.0045419, 0.9601462, -0.0765694, 0.2688054],
    [-0.0248408, 0.0381345, -0.0042182, 0.4855996, -0.7539884, 0.4423738],
    [0.0272821, -0.0362401, -0.0069875, -0.5284196, 0.693839, 0.4892446],
    [0.0119382, -0.0493885, 0.0055171, -0.230498, 0.9414487, 0.2460589],
    [-0.0337749, -0.0365768, 0.0043907, 0.6552492, 0.7050233, 0.271276],
    [0.0463019, 0.0184124, 0.0048903, -0.8954178, -0.3616266, 0.2597176],
    [-0.0429839, 0.0265632, 0.0064103, 0.8248395, -0.5167469, 0.229374],
    [0.0444152, -0.0248999, 0.005846, -0.8499759, 0.4696251, 0.2387326],
    [0.0203689, 0.0461818, 0.0064895, -0.3919608, -0.8914765, 0.2272365],
];
/// LED positions and normals of the left controller used in development,
/// as stored in its calibration (native axes: +Y down, +Z forward; the values of
/// `codebrix-hmd-wmr`'s left controller test fixture, rounded to 7 decimals).
const LEFT_LEDS_NATIVE: [[f64; 6]; 32] = [
    [0.0144784, 0.053287, -0.0013013, 0.2444494, 0.9085751, -0.3387266],
    [0.0435251, 0.0293377, -0.0071573, 0.7416521, 0.505625, -0.4407896],
    [-0.0420562, 0.0404604, 0.0064441, -0.7035096, 0.680696, -0.2042722],
    [-0.0088888, 0.0561161, 0.0024383, -0.1507584, 0.9500046, -0.2734284],
    [-0.0097009, -0.0510213, -0.0090262, -0.166568, -0.8654161, -0.4725569],
    [0.0516091, -0.0027751, -0.0090183, 0.8801321, -0.0423841, -0.4728331],
    [0.0263848, -0.0498079, 0.0003528, 0.4461833, -0.8393293, -0.3105589],
    [-0.0576011, 0.0108919, 0.0065248, -0.9613557, 0.1864686, -0.2025456],
    [0.0416952, -0.0305624, -0.0092199, 0.7111128, -0.5170268, -0.4764472],
    [-0.0429455, -0.0369703, 0.0004017, -0.7239986, -0.617425, -0.3075912],
    [0.055169, -0.0196838, 0.0062861, 0.9227839, -0.3247128, -0.2074401],
    [-0.0530311, -0.0140555, -0.0034627, -0.8976561, -0.232684, -0.3742614],
    [0.056813, 0.0136309, 0.0063986, 0.95045, 0.2331948, -0.2055846],
    [-0.0458699, 0.0236453, -0.0089266, -0.7826199, 0.4078672, -0.4702663],
    [0.0354273, 0.0461778, 0.0064249, 0.5926933, 0.7788273, -0.2052867],
    [-0.0268564, -0.0523533, 0.0061974, -0.4492407, -0.8688096, -0.208213],
    [-0.0250628, 0.0450312, -0.0088323, -0.428255, 0.7725271, -0.4688279],
    [0.0059202, -0.0583334, 0.0063213, 0.0982305, -0.9733637, -0.2071566],
    [-0.0455393, -0.0034202, -0.0048944, 0.8867254, 0.0608112, 0.4582795],
    [-0.0314398, 0.0316027, -0.008331, 0.6019364, -0.6094442, 0.5159945],
    [0.0023887, 0.0466472, -0.0008558, -0.045701, -0.9223128, 0.3837323],
    [0.0419122, -0.0163148, -0.0073322, -0.8077298, 0.3092388, 0.5019402],
    [0.0123614, -0.047984, 0.0038007, -0.2390476, 0.9269754, 0.2890898],
    [0.0494136, 0.0036534, 0.0044925, -0.9582797, -0.0766265, 0.2753696],
    [0.024932, 0.0381529, -0.0041534, -0.486078, -0.7514396, 0.4461689],
    [-0.0271732, -0.0362004, -0.0068813, 0.5256964, 0.6930692, 0.4932529],
    [-0.0118227, -0.0492039, 0.0054166, 0.2283436, 0.9396749, 0.2546965],
    [0.0337901, -0.0365764, 0.0044126, -0.6542623, 0.7038516, 0.2766475],
    [-0.0462643, 0.0183999, 0.0048306, 0.8936778, -0.3605939, 0.2670431],
    [0.0429924, 0.0267288, 0.0063705, -0.8224585, -0.5176898, 0.2357103],
    [-0.0442706, -0.024807, 0.0058199, 0.8482453, 0.4690358, 0.2459378],
    [-0.0202899, 0.0463066, 0.0064592, 0.3891789, -0.8910601, 0.2335632],
];

fn model_from_native(hand: Hand, native: &[[f64; 6]], accelerometer: DVec3) -> LedModel {
    // Native axes to crate axes: half a turn about X.
    let flip = |x: f64, y: f64, z: f64| DVec3::new(x, -y, -z);
    let leds = native
        .iter()
        .map(|l| ModelLed { position: flip(l[0], l[1], l[2]), normal: flip(l[3], l[4], l[5]).normalize() })
        .collect();
    LedModel::new(hand, leds, accelerometer)
}

/// The LED model of the right development controller (accelerometer
/// position as its calibration gives it, crate axes).
pub fn right_model() -> LedModel {
    model_from_native(Hand::Right, &RIGHT_LEDS_NATIVE, DVec3::new(-0.0150, 0.0024, 0.0941))
}

/// The LED model of the left development controller.
pub fn left_model() -> LedModel {
    model_from_native(Hand::Left, &LEFT_LEDS_NATIVE, DVec3::new(0.0265, 0.0024, 0.0876))
}

/// A headset calibration with two head-tracking cameras like the
/// development headset's (its lens parameters and camera poses, rounded).
pub fn headset_calibration() -> HeadsetCalibration {
    let camera = |location: &str, pose: Pose, pp: [f32; 2], f: [f32; 2], k: [f32; 6]| CameraCalibration {
        location: location.to_string(),
        purpose: CameraPurpose::HeadTracking,
        sensor_size: [640, 480],
        pose,
        intrinsics: CameraIntrinsics::Rational6KT {
            principal_point: Vec2::from(pp),
            focal_length: Vec2::from(f),
            k,
            distortion_center: Vec2::ZERO,
            p2: 0.0,
            p1: 0.0,
            metric_radius: 2.79,
        },
    };
    HeadsetCalibration {
        identity: HeadsetIdentity::default(),
        displays: Vec::new(),
        inertial_sensors: Vec::new(),
        cameras: vec![
            camera("HT0", Pose::IDENTITY, [0.502, 0.487], [0.4205, 0.5613], [0.6556, 0.4118, 0.0041, 0.9291, 0.4867, 0.0598]),
            camera(
                "HT1",
                Pose::new(
                    glam::Quat::from_xyzw(-0.000655, -0.401876, 0.001186, 0.915693).normalize(),
                    Vec3::new(0.1104, -0.0005, 0.0485),
                ),
                [0.500, 0.506],
                [0.4185, 0.5584],
                [0.4754, 0.6328, 0.0073, 0.7346, 0.7019, 0.0922],
            ),
        ],
    }
}

/// The rig of [`headset_calibration`].
pub fn rig() -> CameraRig {
    CameraRig::from_calibration(&headset_calibration()).expect("two head-tracking cameras")
}

/// A small, fast, reproducible random number generator (SplitMix64).
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// A generator from a seed.
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    /// A uniform number in [0, 1).
    pub fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A uniform number in [a, b).
    pub fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.uniform()
    }

    /// A standard normal number (Box-Muller).
    pub fn gaussian(&mut self) -> f64 {
        let u1 = self.uniform().max(1e-300);
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }

    /// A vector of independent standard normal numbers.
    pub fn gaussian3(&mut self) -> DVec3 {
        DVec3::new(self.gaussian(), self.gaussian(), self.gaussian())
    }
}

/// How observations are corrupted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObservationNoise {
    /// Standard deviation of a blob centre, pixels.
    pub pixel_sigma: f64,
    /// Least cosine between an LED's normal and the direction to the
    /// camera for the LED to be seen.
    pub min_facing: f64,
    /// Probability that a visible LED is missed.
    pub dropout: f64,
    /// Outlier blobs per camera image (uniform over the image).
    pub outliers: usize,
    /// Least distance in pixels between two blobs (closer LEDs merge into
    /// the first one).
    pub merge_px: f64,
    /// The ring hides inner LEDs seen across it ([`LedModel::ring_hides`]).
    pub ring_occlusion: bool,
}

/// Simulation settings, chosen (not measured): blob noise 0.5 px, LEDs seen down to a
/// facing cosine of 0.25, 15 % dropouts, 4 outliers per image, blobs closer than
/// 2.5 px merged, the ring's self-occlusion on.
impl Default for ObservationNoise {
    fn default() -> Self {
        Self { pixel_sigma: 0.5, min_facing: 0.25, dropout: 0.15, outliers: 4, merge_px: 2.5, ring_occlusion: true }
    }
}

/// What a simulated blob was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobTruth {
    /// LED `led` of controller `controller`.
    Led {
        /// Controller index.
        controller: usize,
        /// LED index.
        led: usize,
    },
    /// An outlier (a reflection, a lamp).
    Outlier,
}

fn blob_at(centre: DVec2) -> Blob {
    Blob { centre, peak: 200, background: 20.0, pixels: 7, energy: 600.0, elongation: 1.1, radius: 1.1 }
}

/// Renders the blobs every rig camera sees of controllers at the given
/// head-from-controller poses (`None`: not present). Returns per camera
/// the blobs and what each one is.
pub fn observe(
    rig: &CameraRig,
    models: &[LedModel],
    poses: &[Option<Isometry>],
    noise: &ObservationNoise,
    rng: &mut Rng,
) -> (Vec<Vec<Blob>>, Vec<Vec<BlobTruth>>) {
    let mut all_blobs = Vec::new();
    let mut all_truth = Vec::new();
    for camera in &rig.cameras {
        let camera_from_head = camera.head_from_camera.inverse();
        let mut blobs: Vec<Blob> = Vec::new();
        let mut truth = Vec::new();
        for (c, (model, pose)) in models.iter().zip(poses).enumerate() {
            let Some(pose) = pose else { continue };
            let viewpoint = pose.inverse().transform_point(camera.head_from_camera.translation);
            for led in 0..model.leds.len() {
                if model.facing(led, viewpoint) < noise.min_facing || rng.uniform() < noise.dropout {
                    continue;
                }
                if noise.ring_occlusion && model.ring_hides(led, viewpoint) {
                    continue;
                }
                let p = camera_from_head.transform_point(pose.transform_point(model.leds[led].position));
                let Some(pixel) = camera.project(p) else { continue };
                let pixel = pixel + DVec2::new(rng.gaussian(), rng.gaussian()) * noise.pixel_sigma;
                if !camera.in_image(pixel, 2.0) {
                    continue;
                }
                if blobs.iter().any(|b| (b.centre - pixel).length() < noise.merge_px) {
                    continue;
                }
                blobs.push(blob_at(pixel));
                truth.push(BlobTruth::Led { controller: c, led });
            }
        }
        let [w, h] = camera.image_size();
        for _ in 0..noise.outliers {
            let pixel = DVec2::new(rng.range(4.0, w as f64 - 4.0), rng.range(4.0, h as f64 - 4.0));
            blobs.push(blob_at(pixel));
            truth.push(BlobTruth::Outlier);
        }
        // Shuffle, so the order says nothing.
        for i in (1..blobs.len()).rev() {
            let j = (rng.uniform() * (i + 1) as f64) as usize;
            blobs.swap(i, j);
            truth.swap(i, j);
        }
        all_blobs.push(blobs);
        all_truth.push(truth);
    }
    (all_blobs, all_truth)
}

/// The motion sample a perfect sensor at `accelerometer` (controller
/// frame) on a body moving as `world_from_controller(t)` would give at
/// time `t` (seconds; derivatives by central differences).
pub fn imu_sample(world_from_controller: &dyn Fn(f64) -> Isometry, accelerometer: DVec3, t: f64, timestamp_ns: u64) -> ImuSample {
    let h = 1e-3;
    let a = world_from_controller(t - h);
    let b = world_from_controller(t);
    let c = world_from_controller(t + h);
    // Angular velocity in the body frame.
    let omega = log_so3(a.rotation.inverse() * c.rotation) / (2.0 * h);
    let point = |p: &Isometry| p.transform_point(accelerometer);
    let accel_world = (point(&c) - 2.0 * point(&b) + point(&a)) / (h * h);
    let specific = b.rotation.inverse() * (accel_world + DVec3::new(0.0, STANDARD_GRAVITY as f64, 0.0));
    ImuSample { timestamp_ns, accel: specific.as_vec3(), gyro: omega.as_vec3() }
}

/// A scripted session: a head that sways a little and two controllers
/// held 30 to 60 cm in front of it, moving in slow loops and turning; the
/// right controller is lowered out of view between `gap.0` and `gap.1`
/// seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Session {
    /// Time the right controller leaves the view, seconds, and returns.
    pub gap: (f64, f64),
}

impl Session {
    /// The head pose (world from head) at `t`.
    pub fn head(&self, t: f64) -> Isometry {
        let yaw = 0.15 * (0.4 * t).sin();
        let pitch = -0.1 + 0.05 * (0.3 * t).sin();
        Isometry::new(
            DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(pitch),
            DVec3::new(0.03 * (0.5 * t).sin(), 1.6 + 0.01 * (0.7 * t).sin(), 0.02 * (0.35 * t).cos()),
        )
    }

    /// The pose of controller `index` (0 left, 1 right), world from
    /// controller, at `t`.
    pub fn controller(&self, index: usize, t: f64) -> Isometry {
        let side = if index == 0 { -1.0 } else { 1.0 };
        let phase = index as f64 * 1.3;
        let head = self.head(t);
        // In front of the head, in a heading-only frame.
        let mut local = DVec3::new(
            side * (0.14 + 0.05 * (0.9 * t + phase).sin()),
            -0.28 + 0.06 * (1.3 * t + phase).cos(),
            -0.42 + 0.08 * (0.7 * t + phase).sin(),
        );
        if index == 1 {
            // Lowered to the side and back, out of view, during the gap
            // (smoothly, over 0.4 s each way).
            let s = smooth_step((t - self.gap.0) / 0.4) * (1.0 - smooth_step((t - self.gap.1 + 0.4) / 0.4));
            local += DVec3::new(0.25, -0.45, 0.35) * s;
        }
        let (yaw, _, _) = head.rotation.to_euler(glam::EulerRot::YXZ);
        let heading = DQuat::from_rotation_y(yaw);
        let position = head.translation + heading * local;
        // The ring faces up and back towards the eyes, turning.
        let rotation = heading
            * DQuat::from_rotation_y(side * 0.3 + 0.4 * (0.8 * t + phase).sin())
            * DQuat::from_rotation_x(-0.9 + 0.35 * (1.1 * t + phase).cos())
            * DQuat::from_rotation_z(0.3 * (0.6 * t).sin());
        Isometry::new(rotation, position)
    }
}

fn smooth_step(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
