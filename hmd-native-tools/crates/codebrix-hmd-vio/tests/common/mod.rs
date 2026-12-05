//! Shared helpers of the simulation tests.

#![allow(dead_code)]

use glam::DVec3;
use codebrix_hmd_vio::sim::{Motion, MotionKind, SimConfig, SimData, body_errors, pose_nees};
use codebrix_hmd_vio::{Rig, TrackingStatus, Vio, VioConfig, parse_calibration};

/// The synthetic headset's rig (made-up calibration of `codebrix-hmd-record`).
pub fn synthetic_rig() -> Rig {
    let json = codebrix_hmd_record::synthetic::calibration_json([640, 480]);
    Rig::from_calibration(&parse_calibration(&json).expect("parses")).expect("rig")
}

/// What a run produced.
#[derive(Debug, Clone, Default)]
pub struct RunSummary {
    /// (time, NEES of the 6-dof body pose) after each frame with a filter.
    pub nees: Vec<(f64, f64)>,
    /// (time, position error norm, orientation error norm in rad) after
    /// each frame.
    pub errors: Vec<(f64, f64, f64)>,
    /// (time, status) after each motion sample.
    pub status: Vec<(f64, TrackingStatus)>,
    /// (time, position given?) after each motion sample.
    pub positions: Vec<(f64, Option<DVec3>)>,
    /// Final head position error (estimate - truth).
    pub final_head_error: Option<DVec3>,
    /// Final time offset estimate.
    pub time_offset: f64,
    /// (time, time offset estimate).
    pub time_offsets: Vec<(f64, f64)>,
    /// (time, yaw error rad).
    pub yaw_errors: Vec<(f64, f64)>,
    /// Frame reports.
    pub reports: Vec<codebrix_hmd_vio::FrameReport>,
    /// (time, error / sigma per core axis: theta, p, v, bg, ba) after each frame.
    pub normalised: Vec<(f64, [f64; 15])>,
    /// Truth head positions (time, position) at every frame.
    pub truth_head: Vec<(f64, DVec3)>,
    /// Estimated head positions at every frame.
    pub est_head: Vec<(f64, Option<DVec3>)>,
}

/// The tracker settings for simulated data: as the defaults, except that
/// stillness is judged against the simulation's frame-to-frame pixel
/// jitter (independent noise of `pixel_sigma` per frame gives a median
/// apparent motion of about 1.7 times it; real tracks of a still scene
/// jitter far less) and the noise model is the simulation's.
pub fn sim_vio_config(sim: &SimConfig) -> VioConfig {
    let mut config = VioConfig {
        still_flow_pixels: 2.5 * sim.pixel_sigma,
        noise: Some(sim.noise),
        ..VioConfig::default()
    };
    config.frontend.pixel_sigma = sim.pixel_sigma;
    config
}

/// Runs a simulation with a tracker using the simulation's own noise.
pub fn run(sim: &SimConfig, config: VioConfig) -> RunSummary {
    let rig = synthetic_rig();
    let data = SimData::generate(&rig, sim);
    run_data(&rig, &data, config)
}

/// Runs a generated recording.
pub fn run_data(rig: &Rig, data: &SimData, config: VioConfig) -> RunSummary {
    let mut vio = Vio::with_rig(rig.clone(), config).expect("the configuration has the noise");
    let mut summary = RunSummary::default();
    let mut last_t = 0.0;
    data.run(
        &mut vio,
        |v, t| {
            last_t = t;
            summary.status.push((t, v.status()));
            summary.positions.push((t, v.output().position));
        },
        |v| {
            let Some(f) = v.filter() else { return };
            let t = f.nav.t;
            let at = data.truth(v.initialised_at().expect("filter"));
            let truth = data.truth(t).aligned(&at);
            if let Some(n) = pose_nees(v, &truth) {
                summary.nees.push((t, n));
            }
            if let Some((dtheta, dp, _)) = body_errors(v, &truth) {
                summary.errors.push((t, dp.length(), dtheta.length()));
                summary.yaw_errors.push((t, dtheta.y));
            }
            summary.time_offsets.push((t, f.time_offset));
            if let Some((dtheta, dp, dv)) = body_errors(v, &truth) {
                let sig = f.core_sigmas();
                let dbg = truth.gyro_bias - f.nav.gyro_bias;
                let dba = truth.accel_bias - f.nav.accel_bias;
                let mut e = [0.0; 15];
                for (k, vec) in [dtheta, dp, dv, dbg, dba].iter().enumerate() {
                    for a in 0..3 {
                        e[3 * k + a] = vec[a] / sig[3 * k + a];
                    }
                }
                summary.normalised.push((t, e));
            }
        },
    );
    summary.reports = vio.take_reports();
    summary.time_offset = vio.output().time_offset;
    let truth = match vio.initialised_at() {
        Some(t0) => data.truth(last_t).aligned(&data.truth(t0)),
        None => data.truth(last_t),
    };
    summary.final_head_error = vio.output().position.map(|p| p - truth.head_position);
    summary
}

/// A motion of `kind` lasting `seconds`.
pub fn motion(kind: MotionKind, seconds: f64) -> Motion {
    Motion::new(kind, seconds)
}

/// Mean of the values.
pub fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (s, n) = values.fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    if n == 0 { f64::NAN } else { s / n as f64 }
}
