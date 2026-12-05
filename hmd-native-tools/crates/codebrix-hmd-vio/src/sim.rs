//! A simulator with exact ground truth, for testing the estimator without
//! images: a world of 3D points (the walls, floor and ceiling of a room
//! and some furniture), a head trajectory, motion samples generated from
//! it (with white noise and drifting biases) and, for every camera
//! exposure, the points each camera sees as pixel tracks (with pixel
//! noise, broken tracks, cross-camera matches, outliers and a camera time
//! offset), turned into rays with the real lens model just as the front
//! end does.
//!
//! It feeds [`Vio`] through [`Vio::add_imu`] and [`Vio::add_features`]
//! (bypassing the image front end) and is used by this crate's
//! `tests/simulation.rs` and by `codebrix-hmd-tracking`'s pipeline test and
//! `hmd-tool track` (which take the head trajectories of [`Motion`]). Its
//! conventions are the crate's: world +Y up, the head at the origin facing
//! -Z at `t = 0`, body = the head frame's axes with the origin at the
//! accelerometer ([`crate::rig`]).

use std::collections::{BTreeMap, BTreeSet};

use glam::{DMat3, DQuat, DVec2, DVec3};
use codebrix_hmd_core::ImuSample;

use crate::frontend::TrackedPoint;
use crate::geometry::log_so3;
use crate::imu::gravity;
use crate::rig::{ImuNoise, Rig};
use crate::vio::{FeatureFrame, Vio};

/// Deterministic pseudo-random numbers (SplitMix64; normal deviates by the
/// Box-Muller transform).
#[derive(Debug, Clone)]
pub struct Random(u64);

impl Random {
    /// A generator with a seed.
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x6a09_e667_f3bc_c909)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    pub fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Standard normal.
    pub fn normal(&mut self) -> f64 {
        let u1 = self.uniform().max(1e-300);
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }

    /// A vector of three standard normals.
    pub fn normal3(&mut self) -> DVec3 {
        DVec3::new(self.normal(), self.normal(), self.normal())
    }
}

/// The kind of head motion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MotionKind {
    /// Not moving (head tilted a little down).
    Still,
    /// Turning the head in all three axes about the neck (the head's
    /// origin moves on a sphere of about 13 cm radius).
    Rotation,
    /// Hand-held: rotations of about 20 degrees and translations of a few
    /// centimetres in all directions.
    Wobble,
    /// Sliding sideways (+X) by the given number of metres in four
    /// seconds, otherwise still.
    Slide(f64),
    /// Walking a circle of 1.5 m radius (turning right) and returning to
    /// the exact start, with head bob and looking around.
    Walk,
}

/// A head trajectory: still for `still_start` seconds, then moving; a
/// [`MotionKind::Walk`] is still again for the last `still_end` seconds,
/// a [`MotionKind::Slide`] moves for four seconds and is still after that
/// (it does not use `still_end`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    /// The kind of motion.
    pub kind: MotionKind,
    /// Total length, seconds.
    pub seconds: f64,
    /// Still time at the start, seconds.
    pub still_start: f64,
    /// Still time at the end (walk only), seconds.
    pub still_end: f64,
    /// Phases of the oscillations.
    pub seed: u64,
}

fn smoothstep(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    // Minimum-jerk profile.
    x * x * x * (10.0 - 15.0 * x + 6.0 * x * x)
}

impl Motion {
    /// A motion of a kind with defaults: 2 s still at the start (none for
    /// hand-held), 2 s at the end of a walk.
    pub fn new(kind: MotionKind, seconds: f64) -> Self {
        let still_start = if kind == MotionKind::Wobble { 0.0 } else { 2.0 };
        Self {
            kind,
            seconds,
            still_start,
            still_end: 2.0,
            seed: 1,
        }
    }

    /// The head's pose (head to world rotation, position) at time `t`
    /// seconds. World: +Y up, the head at the origin facing -Z at `t = 0`.
    pub fn head_pose(&self, t: f64) -> (DQuat, DVec3) {
        use std::f64::consts::TAU;
        let phase = |k: u64| ((self.seed.wrapping_mul(2_654_435_761).wrapping_add(k * 40_503)) % 1000) as f64 / 1000.0 * TAU;
        let tau = (t - self.still_start).max(0.0);
        let ramp = smoothstep(tau / 1.0);
        let ypr = |yaw: f64, pitch: f64, roll: f64| {
            DQuat::from_euler(glam::EulerRot::YXZ, yaw, pitch, roll)
        };
        match self.kind {
            MotionKind::Still => (ypr(0.0, -0.15, 0.03), DVec3::ZERO),
            MotionKind::Rotation => {
                let yaw = ramp * (0.9 * (TAU * 0.23 * tau + phase(1)).sin() - 0.9 * phase(1).sin() + 0.25 * (TAU * 0.61 * tau + phase(2)).sin() - 0.25 * phase(2).sin());
                let pitch = -0.1 + ramp * (0.35 * (TAU * 0.31 * tau + phase(3)).sin() - 0.35 * phase(3).sin());
                let roll = ramp * (0.15 * (TAU * 0.47 * tau + phase(4)).sin() - 0.15 * phase(4).sin());
                let r = ypr(yaw, pitch, roll);
                let start = ypr(0.0, -0.1, 0.0);
                // Neck pivot 10 cm below and 8 cm behind the head origin.
                let pivot = start * DVec3::new(0.0, -0.10, 0.08);
                (r, pivot + r * (start.inverse() * -pivot))
            }
            MotionKind::Wobble => {
                let s = |a: f64, f: f64, k: u64| a * ((TAU * f * tau + phase(k)).sin() - phase(k).sin());
                let yaw = s(0.35, 0.29, 1) + s(0.1, 0.83, 2);
                let pitch = s(0.25, 0.37, 3) + s(0.06, 1.1, 4);
                let roll = s(0.15, 0.43, 5);
                let p = DVec3::new(s(0.08, 0.41, 6) + s(0.02, 1.3, 7), s(0.05, 0.53, 8), s(0.07, 0.33, 9) + s(0.015, 1.7, 10));
                (ypr(yaw, pitch, roll), p)
            }
            MotionKind::Slide(metres) => {
                let move_time = 4.0;
                let x = metres * smoothstep(tau / move_time);
                let jitter = 0.01 * (TAU * 0.7 * tau).sin() * smoothstep(tau) * (1.0 - smoothstep(tau - move_time));
                (ypr(jitter, -0.2 + jitter, 0.0), DVec3::new(x, 0.003 * jitter, 0.0))
            }
            MotionKind::Walk => {
                let walk_time = (self.seconds - self.still_start - self.still_end).max(1.0);
                let phi = TAU * smoothstep(tau / walk_time);
                let radius = 1.5;
                let moving = smoothstep(tau / 0.5) * (1.0 - smoothstep((tau - walk_time + 0.5) / 0.5));
                let bob = moving * 0.02 * (TAU * 1.8 * tau).sin();
                let sway = moving * 0.02 * (TAU * 0.9 * tau).sin();
                let centre_path = DVec3::new(radius * (1.0 - phi.cos()), bob, -radius * phi.sin());
                let heading = -phi;
                let look = moving * (0.4 * (TAU * 0.13 * tau + phase(1)).sin());
                let pitch = moving * 0.15 * (TAU * 0.21 * tau + phase(2)).sin();
                let lateral = DQuat::from_rotation_y(heading) * DVec3::X * sway;
                (ypr(heading + look, pitch, 0.0), centre_path + lateral)
            }
        }
    }
}

/// Settings of a simulation.
#[derive(Debug, Clone, PartialEq)]
pub struct SimConfig {
    /// The head trajectory.
    pub motion: Motion,
    /// Motion sensor noise used to make the samples.
    pub noise: ImuNoise,
    /// Gyroscope bias at the start, rad/s.
    pub gyro_bias: DVec3,
    /// Accelerometer bias at the start, m/s^2.
    pub accel_bias: DVec3,
    /// Motion samples per second.
    pub imu_rate: f64,
    /// Camera exposures per second.
    pub frame_rate: f64,
    /// True exposure time minus recorded exposure time, seconds.
    pub time_offset: f64,
    /// Pixel noise (standard deviation per axis), pixels.
    pub pixel_sigma: f64,
    /// Probability per observation of a gross error (a jump of 5 to 25
    /// pixels).
    pub outlier_probability: f64,
    /// Probability per frame that a track ends early.
    pub break_probability: f64,
    /// Tracks kept per camera.
    pub tracks_per_camera: usize,
    /// Probability that a new point also visible in the other camera is
    /// matched there.
    pub stereo_probability: f64,
    /// Points on the room's surfaces.
    pub room_points: usize,
    /// Points on furniture.
    pub clutter_points: usize,
    /// Time intervals (seconds) in which the cameras see nothing.
    pub blackouts: Vec<(f64, f64)>,
    /// Seed of everything random.
    pub seed: u64,
}

impl SimConfig {
    /// Defaults for a motion: the noise of the synthetic headset (its profile's
    /// `tracking.motionSensorNoise`, `codebrix_hmd_record::synthetic::profile`; the
    /// same figures as the Samsung HMD Odyssey's profile); the gyroscope
    /// bias of the development headset (MEASURED: the mean rate of a
    /// recording of it lying still, (0.0124, -0.0034, 0.0037) rad/s,
    /// which is also what the tracker estimates there); an accelerometer
    /// bias of a few hundredths of m/s^2 (CHOSEN, of the order the tracker
    /// estimated on two head recordings: a few thousandths of m/s^2 lying
    /// still, up to 0.09 m/s^2 turning in place); 1 pixel noise, 0.5 %
    /// outliers, a 2 ms time offset (chosen).
    pub fn new(motion: Motion) -> Self {
        Self {
            motion,
            noise: ImuNoise::from_figures(
                &codebrix_hmd_record::synthetic::profile().tracking.motion_sensor_noise.expect("the synthetic headset states its noise"),
            ),
            gyro_bias: DVec3::new(0.0124, -0.0034, 0.0037),
            accel_bias: DVec3::new(0.03, -0.04, 0.02),
            imu_rate: 1000.0,
            frame_rate: 30.0,
            time_offset: 0.002,
            pixel_sigma: 1.0,
            outlier_probability: 0.005,
            break_probability: 0.03,
            tracks_per_camera: 100,
            stereo_probability: 0.8,
            room_points: 3000,
            clutter_points: 400,
            blackouts: Vec::new(),
            seed: 7,
        }
    }
}

/// The truth at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruthState {
    /// Time, seconds since the start.
    pub t: f64,
    /// Body orientation (body to world).
    pub body_orientation: DQuat,
    /// Body position.
    pub body_position: DVec3,
    /// Body velocity.
    pub body_velocity: DVec3,
    /// Head orientation.
    pub head_orientation: DQuat,
    /// Head position.
    pub head_position: DVec3,
    /// Gyroscope bias.
    pub gyro_bias: DVec3,
    /// Accelerometer bias.
    pub accel_bias: DVec3,
}

impl TruthState {
    /// The truth expressed in the world frame a tracker defines when it
    /// initialises at the moment of `at`: turned about the vertical so that
    /// the head's yaw was zero then, and moved so that the head was at the
    /// origin then (the yaw and the position are the four directions a
    /// visual-inertial system cannot observe, so they are fixed by
    /// convention at its start).
    pub fn aligned(&self, at: &TruthState) -> TruthState {
        let turn = DQuat::from_rotation_y(-crate::geometry::yaw_of(at.head_orientation));
        let origin = at.head_position;
        let rotate = |p: DVec3| turn * (p - origin);
        TruthState {
            t: self.t,
            body_orientation: (turn * self.body_orientation).normalize(),
            body_position: rotate(self.body_position),
            body_velocity: turn * self.body_velocity,
            head_orientation: (turn * self.head_orientation).normalize(),
            head_position: rotate(self.head_position),
            gyro_bias: self.gyro_bias,
            accel_bias: self.accel_bias,
        }
    }
}

/// A simulated recording: motion samples, observation frames and truth.
#[derive(Debug, Clone)]
pub struct SimData {
    /// Sensor time of `t = 0`, nanoseconds.
    pub start_ns: u64,
    /// Motion samples.
    pub imu: Vec<ImuSample>,
    /// Observations per exposure (times as recorded).
    pub frames: Vec<FeatureFrame>,
    /// Bias values at every motion sample (for truth lookups).
    biases: Vec<(DVec3, DVec3)>,
    motion: Motion,
    body_from_head: DMat3,
    head_in_body: DVec3,
    imu_rate: f64,
    /// The world's points.
    pub points: Vec<DVec3>,
}

/// Generates the world's points: the surfaces of a room 8 x 3 x 9 m
/// (floor 1.7 m below the head) and furniture-like clusters near walls.
pub fn world_points(rng: &mut Random, room: usize, clutter: usize) -> Vec<DVec3> {
    let (x0, x1, y0, y1, z0, z1) = (-3.5, 4.5, -1.7, 1.3, -5.5, 3.5);
    let mut points = Vec::with_capacity(room + clutter);
    let areas = [
        (x1 - x0) * (z1 - z0),
        (x1 - x0) * (z1 - z0),
        (y1 - y0) * (z1 - z0),
        (y1 - y0) * (z1 - z0),
        (x1 - x0) * (y1 - y0),
        (x1 - x0) * (y1 - y0),
    ];
    let total: f64 = areas.iter().sum();
    for _ in 0..room {
        let mut pick = rng.uniform() * total;
        let mut face = 0;
        while face < 5 && pick > areas[face] {
            pick -= areas[face];
            face += 1;
        }
        let (u, v) = (rng.uniform(), rng.uniform());
        let lerp = |a: f64, b: f64, f: f64| a + (b - a) * f;
        points.push(match face {
            0 => DVec3::new(lerp(x0, x1, u), y0, lerp(z0, z1, v)),
            1 => DVec3::new(lerp(x0, x1, u), y1, lerp(z0, z1, v)),
            2 => DVec3::new(x0, lerp(y0, y1, u), lerp(z0, z1, v)),
            3 => DVec3::new(x1, lerp(y0, y1, u), lerp(z0, z1, v)),
            4 => DVec3::new(lerp(x0, x1, u), lerp(y0, y1, v), z0),
            _ => DVec3::new(lerp(x0, x1, u), lerp(y0, y1, v), z1),
        });
    }
    // Furniture: boxes of points within 1.2 m of the walls.
    let clusters = (clutter / 40).max(1);
    for c in 0..clusters {
        let along = rng.uniform();
        let wall = c % 4;
        let centre = match wall {
            0 => DVec3::new(x0 + 0.7, -1.0, z0 + along * (z1 - z0)),
            1 => DVec3::new(x1 - 0.7, -1.0, z0 + along * (z1 - z0)),
            2 => DVec3::new(x0 + along * (x1 - x0), -1.0, z0 + 0.7),
            _ => DVec3::new(x0 + along * (x1 - x0), -1.0, z1 - 0.7),
        };
        for _ in 0..clutter / clusters {
            points.push(centre + DVec3::new(rng.uniform() - 0.5, rng.uniform() * 1.2 - 0.6, rng.uniform() - 0.5) * 1.0);
        }
    }
    points
}

impl SimData {
    /// Generates a simulated recording for a rig.
    pub fn generate(rig: &Rig, config: &SimConfig) -> Self {
        let mut rng = Random::new(config.seed);
        let points = world_points(&mut rng, config.room_points, config.clutter_points);
        let start_ns = 2_000_000_000u64;
        let motion = config.motion;
        let mut data = Self {
            start_ns,
            imu: Vec::new(),
            frames: Vec::new(),
            biases: Vec::new(),
            motion,
            body_from_head: rig.body_from_head,
            head_in_body: rig.head_in_body,
            imu_rate: config.imu_rate,
            points,
        };
        // Motion samples.
        let dt = 1.0 / config.imu_rate;
        let n = (motion.seconds * config.imu_rate) as usize + 1;
        let mut bg = config.gyro_bias;
        let mut ba = config.accel_bias;
        let gyro_sigma = config.noise.gyro_noise / dt.sqrt();
        let accel_sigma = config.noise.accel_noise / dt.sqrt();
        for i in 0..n {
            let t = i as f64 * dt;
            let (omega, accel_world) = data.body_motion(t);
            let truth = data.body_pose(t);
            let specific = truth.0.inverse() * (accel_world - gravity());
            let gyro = omega + bg + rng.normal3() * gyro_sigma;
            let accel = specific + ba + rng.normal3() * accel_sigma;
            data.imu.push(ImuSample {
                timestamp_ns: start_ns + (t * 1e9).round() as u64,
                accel: accel.as_vec3(),
                gyro: gyro.as_vec3(),
            });
            data.biases.push((bg, ba));
            bg += rng.normal3() * (config.noise.gyro_bias_walk * dt.sqrt());
            ba += rng.normal3() * (config.noise.accel_bias_walk * dt.sqrt());
        }
        // Camera observations.
        let mut active: Vec<BTreeMap<usize, u64>> = vec![BTreeMap::new(); rig.cameras.len()];
        let mut ages: BTreeMap<(u64, usize), u32> = BTreeMap::new();
        let mut next_id = 1u64;
        let mut k = 0;
        loop {
            let t = 0.05 + k as f64 / config.frame_rate;
            if t + 0.05 > motion.seconds {
                break;
            }
            k += 1;
            let recorded = t - config.time_offset;
            let dark = config.blackouts.iter().any(|&(a, b)| t >= a && t <= b);
            let (r_wi, p_wi) = data.body_pose(t);
            let mut frame_points = Vec::new();
            // Visible points per camera, with their exact pixels.
            let visible: Vec<BTreeMap<usize, DVec2>> = rig
                .cameras
                .iter()
                .map(|cam| {
                    let mut out = BTreeMap::new();
                    if dark {
                        return out;
                    }
                    let r_ci = cam.body_from_camera.transpose();
                    let r_iw = DMat3::from_quat(r_wi.inverse());
                    for (pi, p) in data.points.iter().enumerate() {
                        let pc = r_ci * (r_iw * (*p - p_wi) - cam.position_in_body);
                        let d = pc.length();
                        if !(0.2..=12.0).contains(&d) {
                            continue;
                        }
                        if let Some(px) = cam.project(pc)
                            && cam.in_view(px, 10.0)
                        {
                            out.insert(pi, px);
                        }
                    }
                    out
                })
                .collect();
            // Continue or end tracks.
            for (c, act) in active.iter_mut().enumerate() {
                act.retain(|pi, _| visible[c].contains_key(pi) && rng.uniform() >= config.break_probability);
            }
            // New tracks.
            for c in 0..rig.cameras.len() {
                let want = config.tracks_per_camera.saturating_sub(active[c].len());
                if want == 0 {
                    continue;
                }
                let mut candidates: Vec<usize> = visible[c].keys().filter(|pi| !active[c].contains_key(pi)).copied().collect();
                candidates.sort_unstable();
                // Shuffle (Fisher-Yates).
                for i in (1..candidates.len()).rev() {
                    let j = (rng.next_u64() % (i as u64 + 1)) as usize;
                    candidates.swap(i, j);
                }
                for &pi in candidates.iter().take(want) {
                    let id = next_id;
                    next_id += 1;
                    active[c].insert(pi, id);
                    for other in 0..rig.cameras.len() {
                        if other != c
                            && visible[other].contains_key(&pi)
                            && !active[other].contains_key(&pi)
                            && rng.uniform() < config.stereo_probability
                        {
                            active[other].insert(pi, id);
                        }
                    }
                }
            }
            let mut emitted = BTreeSet::new();
            for (c, act) in active.iter().enumerate() {
                let cam = &rig.cameras[c];
                let mut ids: Vec<(&usize, &u64)> = act.iter().collect();
                ids.sort_unstable();
                for (pi, id) in ids {
                    let exact = visible[c][pi];
                    let mut px = exact + DVec2::new(rng.normal(), rng.normal()) * config.pixel_sigma;
                    if rng.uniform() < config.outlier_probability {
                        let angle = rng.uniform() * std::f64::consts::TAU;
                        let size = 5.0 + 20.0 * rng.uniform();
                        px += DVec2::new(angle.cos(), angle.sin()) * size;
                    }
                    let (Some(bearing), Some(ppr)) = (cam.bearing(px), cam.pixels_per_radian(px)) else {
                        continue;
                    };
                    let age = ages.entry((*id, c)).or_insert(0);
                    frame_points.push(TrackedPoint {
                        id: *id,
                        camera: c,
                        pixel: px,
                        bearing,
                        sigma: config.pixel_sigma / ppr,
                        age: *age,
                    });
                    *age += 1;
                    emitted.insert((*id, c));
                }
            }
            ages.retain(|key, _| emitted.contains(key));
            data.frames.push(FeatureFrame {
                time_ns: (start_ns as f64 + recorded * 1e9).round() as u64,
                points: frame_points,
            });
        }
        data
    }

    /// Body pose (body to world rotation, position) at `t`.
    pub fn body_pose(&self, t: f64) -> (DQuat, DVec3) {
        let (r_wh, p_wh) = self.motion.head_pose(t);
        let r_wi = (r_wh * DQuat::from_mat3(&self.body_from_head.transpose())).normalize();
        (r_wi, p_wh - r_wi * self.head_in_body)
    }

    /// Body angular velocity (body frame) and acceleration (world) at `t`,
    /// by central differences of the exact trajectory.
    fn body_motion(&self, t: f64) -> (DVec3, DVec3) {
        let h = 1e-3;
        let (r0, p0) = self.body_pose(t - h);
        let (_, p1) = self.body_pose(t);
        let (r2, p2) = self.body_pose(t + h);
        let omega = log_so3(r0.inverse() * r2) / (2.0 * h);
        let accel = (p2 - 2.0 * p1 + p0) / (h * h);
        // The rotation over [t-h, t+h] is centred at t: its mean rate is
        // the rate at t to second order.
        (omega, accel)
    }

    /// The truth at `t` seconds.
    pub fn truth(&self, t: f64) -> TruthState {
        let (r_wi, p_wi) = self.body_pose(t);
        let h = 1e-4;
        let v = (self.body_pose(t + h).1 - self.body_pose(t - h).1) / (2.0 * h);
        let (r_wh, p_wh) = self.motion.head_pose(t);
        let i = ((t * self.imu_rate).round().max(0.0) as usize).min(self.biases.len().saturating_sub(1));
        let (gyro_bias, accel_bias) = self.biases.get(i).copied().unwrap_or((DVec3::ZERO, DVec3::ZERO));
        TruthState {
            t,
            body_orientation: r_wi,
            body_position: p_wi,
            body_velocity: v,
            head_orientation: r_wh,
            head_position: p_wh,
            gyro_bias,
            accel_bias,
        }
    }

    /// The time (seconds since the start) of a sensor time.
    pub fn time_of(&self, ns: u64) -> f64 {
        (ns as f64 - self.start_ns as f64) * 1e-9
    }

    /// Feeds everything to a tracker in delivery order (frames 30 ms after
    /// their exposure), calling `each_frame` after every processed frame
    /// and `each_sample` after every motion sample.
    pub fn run(&self, vio: &mut Vio, mut each_sample: impl FnMut(&Vio, f64), mut each_frame: impl FnMut(&Vio)) {
        let mut next_frame = 0;
        for s in &self.imu {
            let before = vio.reports_pending();
            vio.add_imu(s);
            let t = self.time_of(s.timestamp_ns);
            each_sample(vio, t);
            while next_frame < self.frames.len() && self.time_of(self.frames[next_frame].time_ns) + 0.03 <= t {
                vio.add_features(self.frames[next_frame].clone());
                next_frame += 1;
            }
            if vio.reports_pending() > before {
                each_frame(vio);
            }
        }
    }
}

/// Error of an estimated body state against the truth: orientation error
/// (world frame, radians), position error, velocity error.
pub fn body_errors(vio: &Vio, truth: &TruthState) -> Option<(DVec3, DVec3, DVec3)> {
    let f = vio.filter()?;
    let dtheta = log_so3(truth.body_orientation * f.nav.orientation.inverse());
    Some((dtheta, truth.body_position - f.nav.position, truth.body_velocity - f.nav.velocity))
}

/// Normalised estimation error squared of the body pose (orientation and
/// position, 6 degrees of freedom) at the filter's time.
pub fn pose_nees(vio: &Vio, truth: &TruthState) -> Option<f64> {
    let (dtheta, dp, _) = body_errors(vio, truth)?;
    let p = vio.filter()?.pose_covariance();
    let l = p.cholesky()?;
    let mut e = vec![dtheta.x, dtheta.y, dtheta.z, dp.x, dp.y, dp.z];
    crate::linalg::solve_lower_vec(&l, &mut e);
    Some(e.iter().map(|v| v * v).sum())
}
