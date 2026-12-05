//! Estimator correctness on simulated data with exact ground truth (no
//! images: observations are generated directly, see `codebrix_hmd_vio::sim`).
//!
//! The quick tests run in the normal test run; the long Monte Carlo and
//! multi-minute runs are `#[ignore]`d (run them with `cargo test -p
//! codebrix-hmd-vio --release -- --ignored --nocapture`).

mod common;

use common::*;
use codebrix_hmd_vio::TrackingStatus;
use codebrix_hmd_vio::eval::{TrajectoryPoint, TruthModel, score};
use codebrix_hmd_vio::sim::{MotionKind, SimConfig};

fn sim(kind: MotionKind, seconds: f64, seed: u64) -> SimConfig {
    let mut s = SimConfig::new(motion(kind, seconds));
    s.seed = seed;
    s.motion.seed = seed;
    s
}

fn trajectory(summary: &RunSummary) -> Vec<TrajectoryPoint> {
    summary
        .status
        .iter()
        .zip(&summary.positions)
        .map(|((t, status), (_, p))| TrajectoryPoint {
            t: *t,
            status: *status,
            position: *p,
            orientation: None,
        })
        .collect()
}

fn mean_nees(summary: &RunSummary) -> f64 {
    mean(summary.nees.iter().map(|n| n.1))
}

#[test]
fn a_still_headset_stays_put() {
    let s = sim(MotionKind::Still, 10.0, 1);
    let summary = run(&s, sim_vio_config(&s));
    let error = summary.final_head_error.expect("position given").length();
    assert!(error < 0.002, "final error {error} m");
    let zupt = summary.reports.iter().filter(|r| r.zupt).count();
    assert!(zupt > 200, "{zupt} zero-velocity updates");
    let tracking = summary.status.iter().filter(|s| s.1 == TrackingStatus::Tracking).count();
    assert!(tracking as f64 > 0.9 * summary.status.len() as f64);
}

#[test]
fn errors_agree_with_the_reported_covariance() {
    // Static start (rotation about the neck) and dynamic start (hand-held
    // from the first sample).
    for (kind, seed) in [(MotionKind::Rotation, 2), (MotionKind::Wobble, 3)] {
        let s = sim(kind, 20.0, seed);
        let summary = run(&s, sim_vio_config(&s));
        let nees = mean_nees(&summary);
        // Six degrees of freedom: a consistent filter averages about 6.
        assert!((2.0..12.0).contains(&nees), "{kind:?}: mean NEES {nees}");
        let error = summary.final_head_error.expect("position").length();
        assert!(error < 0.06, "{kind:?}: final error {error} m");
    }
}

#[test]
fn the_scale_is_right_on_a_measured_slide() {
    let mut s = sim(MotionKind::Slide(1.0), 10.0, 4);
    // (A slide ignores `still_end`: it moves for four seconds after the
    // still start and is still for the remaining four.)
    s.motion.still_end = 4.0;
    let summary = run(&s, sim_vio_config(&s));
    let scored = score(&trajectory(&summary), TruthModel::Slide(1.0)).expect("positions");
    let error = scored.slide_error.unwrap();
    assert!(error.abs() < 0.02, "travel error {error} m");
    assert!(scored.slide_off_line.unwrap() < 0.03);
}

#[test]
fn the_camera_time_offset_converges() {
    let mut s = sim(MotionKind::Wobble, 15.0, 5);
    s.time_offset = 0.005;
    let summary = run(&s, sim_vio_config(&s));
    let error = summary.time_offset - 0.005;
    assert!(error.abs() < 5e-4, "time offset {} ms", summary.time_offset * 1e3);
    // It starts at zero: half a millisecond of error is reached within
    // five seconds of tracking.
    let t0 = summary.time_offsets.first().expect("frames").0;
    let settled = summary
        .time_offsets
        .iter()
        .find(|(t, td)| *t > t0 && (td - 0.005).abs() < 5e-4)
        .map(|(t, _)| t - t0);
    assert!(settled.is_some_and(|t| t < 5.0), "{settled:?}");
}

#[test]
fn gross_outliers_are_rejected() {
    let mut s = sim(MotionKind::Wobble, 15.0, 6);
    s.outlier_probability = 0.05;
    let summary = run(&s, sim_vio_config(&s));
    let rejected: usize = summary.reports.iter().map(|r| r.rejected_gate).sum();
    assert!(rejected > 100, "{rejected} rejected");
    let error = summary.final_head_error.expect("position").length();
    assert!(error < 0.06, "final error {error} m");
    let nees = mean_nees(&summary);
    assert!(nees < 15.0, "mean NEES {nees}");
}

#[test]
fn losing_vision_degrades_then_gives_the_position_up_then_recovers() {
    let mut s = sim(MotionKind::Wobble, 24.0, 7);
    s.blackouts = vec![(8.0, 11.0)];
    let config = sim_vio_config(&s);
    let summary = run(&s, config);
    let at = |t0: f64, t1: f64| summary.status.iter().zip(&summary.positions).filter(move |((t, _), _)| *t >= t0 && *t < t1);
    // Shortly after the cameras go dark: still claimed, degraded.
    assert!(at(8.0 + config.degraded_after + 0.1, 8.0 + config.max_coast - 0.1).all(|((_, s), p)| *s == TrackingStatus::Degraded && p.1.is_some()));
    // After the coasting limit: no position.
    assert!(at(8.0 + config.max_coast + 0.1, 11.0).all(|((_, s), p)| *s == TrackingStatus::Lost && p.1.is_none()));
    // Vision back: tracking again, after one reset.
    assert!(at(16.0, 24.0).all(|((_, s), p)| *s == TrackingStatus::Tracking && p.1.is_some()));
    assert!(summary.reports.last().is_some());
}

#[test]
fn a_walk_returns_to_its_start() {
    let s = sim(MotionKind::Walk, 30.0, 8);
    let summary = run(&s, sim_vio_config(&s));
    let scored = score(&trajectory(&summary), TruthModel::Loop).expect("positions");
    assert!(scored.path_length > 8.0, "path {}", scored.path_length);
    // Loop closure error of a consistent odometry (no loop closing): a
    // few centimetres over a 9.4 m circle.
    assert!(scored.end_distance < 0.1, "start-to-end {} m", scored.end_distance);
    let error = summary.final_head_error.expect("position").length();
    assert!(error < 0.1, "final error {error} m");
}

/// Monte Carlo consistency: the average NEES over twelve one-minute walks
/// and the effect of first-estimates Jacobians (the source of the "about
/// 5.4 with, 10.2 without" figures in the crate documentation; asserts
/// only a mean below 10 with them).
#[test]
#[ignore]
fn monte_carlo_consistency() {
    for fej in [true, false] {
        let mut all = Vec::new();
        let mut yaw = Vec::new();
        for seed in 0..12 {
            let s = sim(MotionKind::Walk, 60.0, 100 + seed);
            let mut config = sim_vio_config(&s);
            config.first_estimates = fej;
            let summary = run(&s, config);
            all.push(mean_nees(&summary));
            let y = (mean(summary.normalised.iter().map(|e| e.1[1] * e.1[1]))).sqrt();
            yaw.push(y);
            println!(
                "fej {fej} seed {seed}: mean NEES {:.2}, yaw error/sigma RMS {y:.2}, final error {:.3} m",
                all.last().unwrap(),
                summary.final_head_error.map_or(f64::NAN, |e| e.length())
            );
        }
        let m = mean(all.iter().copied());
        println!("fej {fej}: mean NEES over runs {m:.2} (6 is consistent); yaw RMS normalised error {:.2}", mean(yaw.iter().copied()));
        if fej {
            assert!(m < 10.0, "mean NEES {m}");
        }
    }
}

/// Four minutes of walking one 9.4 m circle slowly (with head bob and
/// looking around): no divergence and never lost.
#[test]
#[ignore]
fn minutes_of_walking_do_not_diverge() {
    let mut s = sim(MotionKind::Walk, 240.0, 21);
    s.motion.still_start = 2.0;
    let summary = run(&s, sim_vio_config(&s));
    let worst = summary.errors.iter().map(|e| e.1).fold(0.0, f64::max);
    let error = summary.final_head_error.expect("position").length();
    println!("4 minutes, one 9.4 m circle: worst position error {worst:.3} m, final {error:.3} m, mean NEES {:.2}", mean_nees(&summary));
    assert!(worst < 0.5 && error < 0.5);
    assert!(summary.status.iter().all(|s| s.1 != TrackingStatus::Lost));
}
