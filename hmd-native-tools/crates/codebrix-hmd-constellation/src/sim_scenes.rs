//! Harder simulated sessions than [`crate::sim::Session`], with ground truth, for
//! judging the tracker as a whole: the phases of the live `hmd-tool led-check` session (both
//! controllers still in front; slow sweeps; reaching out to arm's length; wrists
//! turned; fast motion; hands crossed so that one controller hides the other; one
//! lowered out of view and back; both on the lap), with
//!
//! * LEDs pulsed in step with the short exposures ([`SceneConfig::dark_frames`]: the
//!   share of controller frames in which a controller's pulse misses the exposure, all
//!   its LEDs dark at once; partly lit frames are not modelled),
//! * one controller hiding the other's LEDs (a sphere of [`SceneConfig::body_radius`]
//!   around each ring), and fingers hiding a sector of the ring now and then,
//! * static bright clutter in the room (lamps at fixed places, seen when in view) and
//!   random outliers,
//! * the controllers' motion samples with noise and a gyroscope bias,
//! * the ring hiding its inner LEDs ([`crate::model::LedModel::ring_hides`]).
//!
//! [`run_scene`] runs a [`ConstellationTracker`] over it, with the search inline or
//! behind the frames (its result handed back after as many frames as the search took),
//! and measures per phase and controller.

use glam::{DQuat, DVec2, DVec3};

use crate::blobs::Blob;
use crate::geometry::Isometry;
use crate::model::LedModel;
use crate::rig::CameraRig;
use crate::sim::{self, BlobTruth, ObservationNoise, Rng};
use crate::tracker::{ConstellationTracker, HeadPose, PositionState, SearchMode, TrackerConfig, run_search};

/// The phases of a scene, in order, each [`SceneConfig::phase_seconds`] long.
pub const PHASES: [&str; 8] = ["A still", "B sweeps", "C arm's length", "D wrists", "E fast", "F crossed", "G one away", "H lap"];

/// Settings of a scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneConfig {
    /// Seconds per phase.
    pub phase_seconds: f64,
    /// Share of controller frames in which a controller's LEDs are dark (pulse missed).
    pub dark_frames: f64,
    /// Radius of the sphere around each ring that hides the other's LEDs, metres.
    pub body_radius: f64,
    /// Static lamps in the room.
    pub lamps: usize,
    /// Pixel noise and outliers.
    pub noise: ObservationNoise,
    /// Controller frames per second.
    pub frame_rate: f64,
    /// Random seed.
    pub seed: u64,
}

/// Simulation settings, chosen (not measured): 6 s per phase, 2 % dark frames, a 7 cm
/// body around each ring, 6 lamps, 10 % dropouts and 3 random outliers per image,
/// controller frames at 60 a second (evenly spaced; the real ones come in pairs 11.1 ms
/// apart every 33.3 ms).
impl Default for SceneConfig {
    fn default() -> Self {
        Self {
            phase_seconds: 6.0,
            dark_frames: 0.02,
            body_radius: 0.07,
            lamps: 6,
            noise: ObservationNoise { dropout: 0.1, outliers: 3, ..ObservationNoise::default() },
            frame_rate: 60.0,
            seed: 7,
        }
    }
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The scene's head pose (world from head) at `t`: a slow look around.
pub fn head(t: f64) -> Isometry {
    let yaw = 0.12 * (0.31 * t).sin();
    let pitch = -0.15 + 0.05 * (0.23 * t).sin();
    Isometry::new(DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(pitch), DVec3::new(0.02 * (0.4 * t).sin(), 1.6, 0.0))
}

/// Phase index at `t`.
pub fn phase(t: f64, config: &SceneConfig) -> usize {
    ((t / config.phase_seconds) as usize).min(PHASES.len() - 1)
}

/// Controller `c`'s offset from its base place and its turn in phase `p`, `u` seconds
/// into it (smooth within the phase).
fn phase_motion(c: usize, p: usize, u: f64) -> (DVec3, DQuat) {
    let side = if c == 0 { -1.0 } else { 1.0 };
    let w = |freq: f64, k: f64| (freq * u + k + c as f64 * 1.1).sin();
    match p {
        0 => (DVec3::splat(0.002) * w(3.0, 0.0), DQuat::IDENTITY),
        1 => (DVec3::new(0.15 * w(1.0, 0.0), 0.10 * w(0.7, 1.0), 0.0), DQuat::from_rotation_y(0.3 * w(0.8, 0.5))),
        2 => (DVec3::new(side * 0.05, 0.12, -0.30 * (0.5 - 0.5 * (1.2 * u).cos())), DQuat::IDENTITY),
        3 => (DVec3::ZERO, DQuat::from_rotation_z(1.2 * w(1.1, 0.0)) * DQuat::from_rotation_x(0.6 * w(0.9, 0.7))),
        // Up to about 2.5 m/s and 500 degrees per second.
        4 => (
            DVec3::new(0.30 * w(7.0, 0.0), 0.18 * w(6.0, 1.3), 0.10 * w(5.0, 0.4)),
            DQuat::from_rotation_y(1.0 * w(7.5, 0.0)) * DQuat::from_rotation_x(0.6 * w(6.5, 0.2)),
        ),
        5 => {
            // The hands cross: each goes to the other side, the right one nearer the eyes.
            let x = -side * 0.30 * smooth(u / 2.0) * (1.0 - smooth((u - 4.0) / 1.5));
            (DVec3::new(x, 0.0, if c == 1 { 0.10 } else { -0.05 } * smooth(u / 2.0) * (1.0 - smooth((u - 4.0) / 1.5))), DQuat::IDENTITY)
        }
        6 => {
            // The right one lowered to the side, out of view, and back.
            let s = if c == 1 { smooth((u - 1.0) / 0.6) * (1.0 - smooth((u - 3.5) / 0.6)) } else { 0.0 };
            (DVec3::new(0.25, -0.5, 0.35) * s, DQuat::IDENTITY)
        }
        _ => {
            // Both on the lap (out of view) for the middle of the phase.
            let s = smooth((u - 0.5) / 0.8) * (1.0 - smooth((u - 4.5) / 0.8));
            (DVec3::new(-side * 0.05, -0.45, 0.15) * s, DQuat::from_rotation_x(0.8 * s))
        }
    }
}

/// Controller `c`'s pose (world from controller) at `t`. The motion of one phase is
/// blended into the next over its first 0.6 s (both running), so that position and
/// velocity stay smooth (the motion samples are differences of these poses).
pub fn controller(c: usize, t: f64, config: &SceneConfig) -> Isometry {
    let side = if c == 0 { -1.0 } else { 1.0 };
    let p = phase(t, config);
    let u = t - p as f64 * config.phase_seconds;
    let (mut offset, mut turn) = phase_motion(c, p, u);
    if p > 0 && u < 0.6 {
        let (o0, t0) = phase_motion(c, p - 1, u + config.phase_seconds);
        let k = smooth(u / 0.6);
        offset = o0.lerp(offset, k);
        turn = t0.slerp(turn, k);
    }
    let base = DVec3::new(side * 0.15, -0.30, -0.45);
    let h = head(t);
    let (yaw, _, _) = h.rotation.to_euler(glam::EulerRot::YXZ);
    let heading = DQuat::from_rotation_y(yaw);
    let position = DVec3::new(0.0, 1.6, 0.0) + heading * (base + offset);
    let rotation = heading * DQuat::from_rotation_y(side * 0.25) * DQuat::from_rotation_x(-0.95) * turn;
    Isometry::new(rotation.normalize(), position)
}

/// Lamps of the room (world points), fixed by the seed.
fn lamps(config: &SceneConfig) -> Vec<DVec3> {
    let mut rng = Rng::new(config.seed ^ 0xa5a5);
    (0..config.lamps).map(|_| DVec3::new(rng.range(-1.5, 1.5), rng.range(1.0, 2.6), rng.range(-3.0, -1.2))).collect()
}

/// The blobs of one controller frame set, and what each is.
pub fn observe_scene(rig: &CameraRig, models: &[LedModel], t: f64, config: &SceneConfig, rng: &mut Rng) -> (Vec<Vec<Blob>>, Vec<Vec<BlobTruth>>) {
    let h = head(t);
    let worlds: Vec<Isometry> = (0..models.len()).map(|c| controller(c, t, config)).collect();
    let poses: Vec<Option<Isometry>> = worlds
        .iter()
        .map(|w| (rng.uniform() >= config.dark_frames).then(|| h.inverse().mul(w)))
        .collect();
    let noise = ObservationNoise { outliers: 0, ..config.noise };
    let (mut blobs, mut truth) = sim::observe(rig, models, &poses, &noise, rng);
    // Fingers: now and then a sector of a ring is hidden (a fifth of the time, a third
    // of the ring).
    let finger: Vec<Option<f64>> = (0..models.len()).map(|c| ((t * 0.7 + c as f64 * 0.37).fract() < 0.2).then(|| (t * 1.3).sin() * std::f64::consts::PI)).collect();
    for (ci, camera) in rig.cameras.iter().enumerate() {
        let eye = h.transform_point(camera.head_from_camera.translation);
        let mut keep = vec![true; blobs[ci].len()];
        for (k, tr) in truth[ci].iter().enumerate() {
            let BlobTruth::Led { controller: c, led } = *tr else { continue };
            let p = worlds[c].transform_point(models[c].leds[led].position);
            // Hidden by the other controller: the ray from the eye passes near its ring
            // centre, which is nearer.
            for (o, other) in worlds.iter().enumerate() {
                if o == c {
                    continue;
                }
                let centre = other.translation;
                let d = (p - eye).normalize();
                let along = (centre - eye).dot(d);
                if along > 0.0 && along < (p - eye).length() - 0.02 && (eye + d * along - centre).length() < config.body_radius {
                    keep[k] = false;
                }
            }
            if let Some(angle) = finger[c] {
                let local = models[c].leds[led].position;
                let a = local.y.atan2(local.x);
                let diff = (a - angle + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
                if diff.abs() < std::f64::consts::PI / 3.0 {
                    keep[k] = false;
                }
            }
        }
        let mut i = 0;
        blobs[ci].retain(|_| {
            i += 1;
            keep[i - 1]
        });
        let mut i = 0;
        truth[ci].retain(|_| {
            i += 1;
            keep[i - 1]
        });
        // Lamps and random outliers.
        let camera_from_world = h.mul(&camera.head_from_camera).inverse();
        for lamp in lamps(config) {
            if let Some(px) = camera.project(camera_from_world.transform_point(lamp))
                && camera.in_image(px, 4.0)
            {
                blobs[ci].push(Blob { centre: px + DVec2::new(rng.gaussian(), rng.gaussian()) * 0.3, peak: 255, background: 10.0, pixels: 12, energy: 2000.0, elongation: 1.2, radius: 1.5 });
                truth[ci].push(BlobTruth::Outlier);
            }
        }
        let [w, hgt] = camera.image_size();
        for _ in 0..config.noise.outliers {
            let px = DVec2::new(rng.range(4.0, w as f64 - 4.0), rng.range(4.0, hgt as f64 - 4.0));
            blobs[ci].push(Blob { centre: px, peak: 60, background: 5.0, pixels: 5, energy: 200.0, elongation: 1.3, radius: 1.0 });
            truth[ci].push(BlobTruth::Outlier);
        }
    }
    (blobs, truth)
}

/// Figures of one controller in one phase.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PhaseFigures {
    /// Controller frames in the phase.
    pub frames: u32,
    /// Frames in which at least six of its LEDs were in view (six LED blobs over both
    /// cameras).
    pub in_view: u32,
    /// Of those, frames with a tracked position within 5 cm of the truth.
    pub tracked_in_view: u32,
    /// Frames tracking (not coasting) with a position more than 5 cm off (wrong).
    pub wrong: u32,
    /// Frames coasting.
    pub coasting: u32,
    /// Position error of the tracked frames, RMS, metres.
    pub rms_error: f64,
    /// Frame-to-frame jitter of the tracked position beyond the true motion, RMS, metres
    /// (the RMS change of the error between frames divided by the square root of 2, so
    /// that independent noise of standard deviation `s` per frame reads as `s`).
    pub jitter: f64,
    /// Re-acquisition times: from back in view (six LEDs) to tracked, seconds.
    pub reacquisitions: [f64; 4],
    /// Number of those.
    pub reacquisition_count: usize,
}

/// The outcome of [`run_scene`].
#[derive(Debug, Clone, Default)]
pub struct SceneOutcome {
    /// Per phase, per controller.
    pub phases: Vec<[PhaseFigures; 2]>,
    /// Time in `add_frame` per frame set, seconds (mean, largest).
    pub frame_cost: (f64, f64),
    /// Time of the searches behind the frames, seconds (mean, largest, count).
    pub search_cost: (f64, f64, usize),
}

/// Runs the tracker with `mode` over the scene.
pub fn run_scene(config: &SceneConfig, tracker_config: TrackerConfig, mode: SearchMode) -> SceneOutcome {
    let rig = sim::rig();
    let models = vec![sim::left_model(), sim::right_model()];
    let mut tracker = ConstellationTracker::new(rig.clone(), models.clone(), TrackerConfig { search_mode: mode, ..tracker_config });
    let mut rng = Rng::new(config.seed);
    let biases = [DVec3::new(0.01, -0.005, 0.008), DVec3::new(-0.006, 0.004, 0.01)];
    let start_ns: i64 = 1_000_000_000;
    let to_ns = |t: f64| start_ns + (t * 1e9).round() as i64;
    let seconds = config.phase_seconds * PHASES.len() as f64;
    let frame_period = 1.0 / config.frame_rate;
    let mut next_imu = 0.0f64;
    let mut out = SceneOutcome { phases: vec![[PhaseFigures::default(); 2]; PHASES.len()], ..Default::default() };
    let mut pending: Option<(usize, crate::tracker::SearchResult)> = None;
    let (mut cost_sum, mut cost_max, mut n_frames) = (0.0, 0.0f64, 0usize);
    let (mut search_sum, mut search_max, mut searches) = (0.0, 0.0f64, 0usize);
    let mut last: [Option<(DVec3, DVec3)>; 2] = [None, None];
    let mut sq: Vec<[(f64, usize, f64, usize); 2]> = vec![[(0.0, 0, 0.0, 0); 2]; PHASES.len()];
    let mut back_in_view: [Option<f64>; 2] = [None, None];
    let mut was_in_view = [true; 2];
    let mut frame = 0usize;
    let mut t = 0.05;
    while t < seconds {
        while next_imu <= t {
            for (c, model) in models.iter().enumerate() {
                let traj = |tt: f64| controller(c, tt, config);
                let mut s = sim::imu_sample(&traj, model.accelerometer, next_imu, to_ns(next_imu) as u64);
                s.gyro += (biases[c] + rng.gaussian3() * 0.02).as_vec3();
                s.accel += (rng.gaussian3() * 0.3).as_vec3();
                tracker.add_imu(c, &s);
            }
            next_imu += 0.005;
        }
        // A search result due by now goes in before the frame.
        if pending.as_ref().is_some_and(|(due, _)| *due <= frame) {
            let (_, r) = pending.take().expect("present");
            tracker.add_search_result(&r);
        }
        let (blobs, truth) = observe_scene(&rig, &models, t, config, &mut rng);
        let h = head(t);
        let head_pose = HeadPose { world_from_head: h, position_known: true, position_sigma: 0.0 };
        let started = std::time::Instant::now();
        tracker.add_frame(to_ns(t), blobs, &head_pose);
        let cost = started.elapsed().as_secs_f64();
        cost_sum += cost;
        cost_max = cost_max.max(cost);
        n_frames += 1;
        if mode == SearchMode::Deferred
            && pending.is_none()
            && let Some(request) = tracker.take_search_request()
        {
            let r = run_search(&request, &rig, &models, &tracker.config().search);
            searches += 1;
            search_sum += r.seconds;
            search_max = search_max.max(r.seconds);
            // Handed back after as many frames as it took (at least the next one).
            let due = frame + 1 + (r.seconds / frame_period).floor() as usize;
            pending = Some((due, r));
        }
        let p = phase(t, config);
        for c in 0..2 {
            let fig = &mut out.phases[p][c];
            fig.frames += 1;
            let visible = truth.iter().flatten().filter(|tr| matches!(tr, BlobTruth::Led { controller, .. } if *controller == c)).count();
            let in_view = visible >= 6;
            let truth_pose = controller(c, t, config);
            let estimate = tracker.estimate(c, to_ns(t), &head_pose);
            let tracked = estimate.filter(|e| e.position_tracked);
            if tracked.is_some_and(|e| e.state == PositionState::Coasting) {
                fig.coasting += 1;
            }
            let error = tracked.map(|e| e.position - truth_pose.translation);
            let good = error.is_some_and(|e| e.length() < 0.05);
            if in_view {
                fig.in_view += 1;
                fig.tracked_in_view += u32::from(good);
            }
            if error.is_some() && !good && tracked.is_some_and(|e| e.state == PositionState::Tracking) {
                fig.wrong += 1;
            }
            if let (Some(e), true) = (error, good) {
                sq[p][c].0 += e.length_squared();
                sq[p][c].1 += 1;
                if let Some((le, _)) = last[c] {
                    sq[p][c].2 += (e - le).length_squared();
                    sq[p][c].3 += 1;
                }
                last[c] = Some((e, truth_pose.translation));
            } else {
                last[c] = None;
            }
            // Re-acquisition: back in view (six LED blobs) after any time out of it, even a
            // single frame, until tracked again within 5 cm.
            if in_view && !was_in_view[c] {
                back_in_view[c] = Some(t);
            }
            if !in_view {
                back_in_view[c] = None;
            }
            if let Some(since) = back_in_view[c]
                && good
                && tracked.is_some_and(|e| e.state == PositionState::Tracking)
            {
                if fig.reacquisition_count < 4 {
                    fig.reacquisitions[fig.reacquisition_count] = t - since;
                }
                fig.reacquisition_count += 1;
                back_in_view[c] = None;
            }
            was_in_view[c] = in_view;
        }
        frame += 1;
        t += frame_period;
    }
    for (p, row) in out.phases.iter_mut().enumerate() {
        for (c, fig) in row.iter_mut().enumerate() {
            let (s, n, j, m) = sq[p][c];
            fig.rms_error = if n > 0 { (s / n as f64).sqrt() } else { f64::NAN };
            fig.jitter = if m > 0 { (j / m as f64 / 2.0).sqrt() } else { f64::NAN };
        }
    }
    out.frame_cost = (cost_sum / n_frames.max(1) as f64, cost_max);
    out.search_cost = (search_sum / searches.max(1) as f64, search_max, searches);
    out
}

/// A table of the figures (one line per phase and controller).
pub fn describe(outcome: &SceneOutcome) -> Vec<String> {
    let mut lines = Vec::new();
    for (p, row) in outcome.phases.iter().enumerate() {
        for (c, f) in row.iter().enumerate() {
            let re: Vec<String> = f.reacquisitions.iter().take(f.reacquisition_count.min(4)).map(|s| format!("{:.2}", s)).collect();
            lines.push(format!(
                "{:<15} {}: in view {:4}, tracked {:5.1} %, wrong {:3}, coasting {:3}, error {:5.1} mm, jitter {:5.2} mm, re-acquired in [{}] s",
                PHASES[p],
                if c == 0 { "L" } else { "R" },
                f.in_view,
                100.0 * f.tracked_in_view as f64 / f.in_view.max(1) as f64,
                f.wrong,
                f.coasting,
                f.rms_error * 1e3,
                f.jitter * 1e3,
                re.join(", ")
            ));
        }
    }
    lines.push(format!(
        "cost per frame set {:.2} ms mean, {:.1} ms max; searches behind the frames {} ({:.1} ms mean, {:.1} ms max)",
        outcome.frame_cost.0 * 1e3,
        outcome.frame_cost.1 * 1e3,
        outcome.search_cost.2,
        outcome.search_cost.0 * 1e3,
        outcome.search_cost.1 * 1e3
    ));
    lines
}
