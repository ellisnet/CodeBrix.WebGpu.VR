//! A development aid, not a check: runs one simulation chosen by
//! environment variables (KIND=still|rotation|wobble|slide|walk, SECONDS,
//! SEED, FEJ=0, LANDMARKS=0, TD=0) and prints error statistics:
//! `cargo test -p codebrix-hmd-vio --test explore -- --ignored --nocapture`.

mod common;

use common::*;
use codebrix_hmd_vio::VioConfig;
use codebrix_hmd_vio::sim::{MotionKind, SimConfig};

#[test]
#[ignore]
fn explore() {
    let kind = match std::env::var("KIND").as_deref() {
        Ok("still") => MotionKind::Still,
        Ok("rotation") => MotionKind::Rotation,
        Ok("slide") => MotionKind::Slide(1.0),
        Ok("walk") => MotionKind::Walk,
        _ => MotionKind::Wobble,
    };
    let seconds: f64 = std::env::var("SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(20.0);
    let mut sim = SimConfig::new(motion(kind, seconds));
    sim.seed = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(7);
    let started = std::time::Instant::now();
    // Simulated pixel noise is independent from frame to frame (about 1.7
    // pixels of median jitter at 1 pixel noise).
    let mut config = VioConfig {
        still_flow_pixels: 2.5,
        noise: Some(sim.noise),
        ..VioConfig::default()
    };
    if std::env::var("FEJ").as_deref() == Ok("0") {
        config.first_estimates = false;
    }
    if std::env::var("LANDMARKS").as_deref() == Ok("0") {
        config.max_landmarks = 0;
    }
    if std::env::var("TD").as_deref() == Ok("0") {
        config.estimate_time_offset = false;
        sim.time_offset = 0.0;
    }
    let s = run(&sim, config);
    println!("wall {:.2} s", started.elapsed().as_secs_f64());
    for (i, ((t, n), e)) in s.nees.iter().zip(&s.errors).enumerate() {
        if i % 30 == 0 {
            let ny = s.normalised[i].1;
            println!("t {t:6.2} nees {n:8.2} pos err {:.4} rot err {:.5} td {:.5} yaw err {:+.5} (n {:+.2}) tilt n {:+.2} {:+.2} bg n {:+.2} {:+.2} {:+.2}", e.1, e.2, s.time_offsets[i].1, s.yaw_errors[i].1, ny[1], ny[0], ny[2], ny[9], ny[10], ny[11]);
        }
    }
    let rms = |k: usize| (mean(s.normalised.iter().map(|e| e.1[k] * e.1[k]))).sqrt();
    println!("normalised RMS errors (should be ~1):");
    for (name, b) in [("theta", 0), ("p", 3), ("v", 6), ("bg", 9), ("ba", 12)] {
        println!("  {name:5} {:.2} {:.2} {:.2}", rms(b), rms(b + 1), rms(b + 2));
    }
    let used: usize = s.reports.iter().map(|r| r.features_used).sum();
    let gate: usize = s.reports.iter().map(|r| r.rejected_gate).sum();
    let tri: [usize; 3] = s.reports.iter().fold([0; 3], |a, r| [a[0] + r.triangulation_failures[0], a[1] + r.triangulation_failures[1], a[2] + r.triangulation_failures[2]]);
    let lm: usize = s.reports.iter().map(|r| r.landmark_observations).sum();
    let zupt = s.reports.iter().filter(|r| r.zupt).count();
    println!("features used {used} gate-rejected {gate} triangulation {tri:?} landmark obs {lm} zupt frames {zupt}");
    let nis: Vec<f64> = s.reports.iter().filter_map(|r| r.nis.map(|(n, d)| n / d as f64)).collect();
    println!("mean NIS/dof {:.3}", mean(nis.iter().copied()));
    println!("mean NEES {:.2}", mean(s.nees.iter().map(|n| n.1)));
    println!("final head error {:?} td {:.5}", s.final_head_error, s.time_offset);
    let mut statuses = std::collections::BTreeMap::new();
    for (_, st) in &s.status {
        *statuses.entry(st.name()).or_insert(0) += 1;
    }
    println!("{statuses:?}");
}
