//! End to end on rendered images: a recording of the synthetic headset
//! moving through a textured room (`codebrix_hmd_record::synthetic::generate_scene`:
//! rendered camera images, motion sensor reports), replayed through the
//! whole tracker (front end included), compared with the exact motion.
//!
//! Rendering takes a while: run with `cargo test --release -p codebrix-hmd-vio
//! --test end_to_end -- --ignored --nocapture`.

use glam::DQuat;
use codebrix_hmd_record::synthetic::{MemorySource, SYNTHETIC_SENSOR_START_NS, SceneConfig, generate_scene};
use codebrix_hmd_record::{Poll, SensorSource};
use codebrix_hmd_vio::eval::{TrajectoryPoint, TruthModel, score};
use codebrix_hmd_vio::sim::{Motion, MotionKind};
use codebrix_hmd_vio::{Rig, TrackingStatus, Vio, VioConfig};

/// Runs a motion (of the head) through rendered images; returns the
/// trajectory, the head position errors after aligning yaw and position
/// at the initialisation, the mean front-end and filter times and the
/// final time offset.
fn run(kind: MotionKind, seconds: f64, time_offset_ms: f64) -> (Vec<TrajectoryPoint>, Vec<f64>, f64, f64) {
    let motion = Motion::new(kind, seconds);
    let scene = SceneConfig {
        seconds,
        time_offset_ns: (time_offset_ms * 1e6) as i64,
        ..SceneConfig::default()
    };
    // The rig only to turn the head motion into the reference frame's.
    let json = codebrix_hmd_record::synthetic::calibration_json(scene.image_size);
    let calibration = codebrix_hmd_vio::parse_calibration(&json).expect("parses");
    let rig = Rig::from_calibration(&calibration).expect("rig");
    let (body_rotation, body_position) = rig.body_in_reference;
    let head_rotation = (body_rotation * DQuat::from_mat3(&rig.body_from_head)).normalize();
    let head_position = body_position + body_rotation * rig.head_in_body;
    let reference_in_head = (head_rotation.inverse(), head_rotation.inverse() * -head_position);
    let reference_motion = |t: f64| {
        let (r, p) = motion.head_pose(t);
        ((r * reference_in_head.0).normalize(), p + r * reference_in_head.1)
    };
    let started = std::time::Instant::now();
    let synthetic = generate_scene(&scene, &reference_motion);
    println!("{kind:?}: rendered {seconds} s in {:.1} s", started.elapsed().as_secs_f64());
    let mut source = MemorySource::from(synthetic);
    let config = VioConfig::default().for_headset(source.profile(), source.calibration()).expect("the synthetic headset states its noise");
    let mut vio = Vio::new(source.calibration(), config).expect("tracker");
    let mut points = Vec::new();
    let mut reports = Vec::new();
    while let Poll::Event(event) = source.poll(std::time::Duration::ZERO).expect("poll") {
        for out in vio.handle_event(&event) {
            let t = (out.timestamp_ns - SYNTHETIC_SENSOR_START_NS) as f64 * 1e-9;
            points.push((t, out));
        }
        reports.extend(vio.take_reports());
    }
    let t0 = vio.initialised_at().expect("initialised");
    // The tracker's world: yaw and position of the head zero at t0.
    let (r0, p0) = motion.head_pose(t0);
    let turn = DQuat::from_rotation_y(-r0.to_euler(glam::EulerRot::YXZ).0);
    let errors: Vec<f64> = points
        .iter()
        .filter_map(|(t, o)| {
            let truth = turn * (motion.head_pose(*t).1 - p0);
            o.position.map(|p| (p - truth).length())
        })
        .collect();
    let trajectory = points
        .iter()
        .map(|(t, o)| TrajectoryPoint {
            t: *t,
            status: o.status,
            position: o.position,
            orientation: o.orientation,
        })
        .collect();
    let mean = |f: &dyn Fn(&codebrix_hmd_vio::FrameReport) -> f64| reports.iter().map(f).sum::<f64>() / reports.len().max(1) as f64;
    println!(
        "{kind:?}: {:.0} points per frame set, {:.1} seen by both cameras; front end {:.2} ms, filter {:.2} ms per frame set",
        mean(&|r| r.points as f64),
        mean(&|r| r.stereo_points as f64),
        1e3 * mean(&|r| r.frontend_seconds),
        1e3 * mean(&|r| r.filter_seconds)
    );
    (trajectory, errors, vio.output().time_offset, t0)
}

#[test]
#[ignore]
fn rendered_slide_has_the_right_length() {
    let (trajectory, errors, td, _) = run(MotionKind::Slide(1.0), 10.0, 1.0);
    let s = score(&trajectory, TruthModel::Slide(1.0)).expect("positions");
    let worst = errors.iter().copied().fold(0.0, f64::max);
    println!(
        "slide 1 m on rendered images: measured {:.4} m (error {:+.4} m), off the line {:.4} m, worst position error {worst:.4} m, time offset {:.2} ms (true 1.00)",
        1.0 + s.slide_error.unwrap(),
        s.slide_error.unwrap(),
        s.slide_off_line.unwrap(),
        td * 1e3
    );
    assert!(s.slide_error.unwrap().abs() < 0.05);
    assert!(worst < 0.08);
    assert!(trajectory.iter().filter(|p| p.t > 3.0).all(|p| p.status == TrackingStatus::Tracking));
}

#[test]
#[ignore]
fn rendered_hand_held_motion_is_followed() {
    let (trajectory, errors, td, t0) = run(MotionKind::Wobble, 12.0, 1.0);
    let worst = errors.iter().copied().fold(0.0, f64::max);
    let last = errors.last().copied().unwrap_or(f64::NAN);
    let given = trajectory.iter().filter(|p| p.position.is_some()).count();
    println!(
        "hand-held on rendered images: initialised at {t0:.2} s, position given for {given} of {} samples, worst error {worst:.4} m, final {last:.4} m, time offset {:.2} ms (true 1.00)",
        trajectory.len(),
        td * 1e3
    );
    assert!(worst < 0.1, "worst {worst}");
    assert!((td * 1e3 - 1.0).abs() < 1.0);
}
