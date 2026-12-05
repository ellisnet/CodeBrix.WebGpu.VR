//! The live pipeline end to end on synthetic recordings played in real
//! time: one owner of the sensors, the fast orientation path, the tracker's
//! thread, the recorder, the fusion and a render loop.
//!
//! The rendered-image runs take a while: run them with `cargo test
//! --release -p codebrix-hmd-tracking --test pipeline -- --ignored --nocapture`.

use std::time::Duration;

use glam::{DQuat, DVec3};
use codebrix_hmd_core::{HeadsetCalibration, HmdResult};
use codebrix_hmd_record::synthetic::{MemorySource, SYNTHETIC_SENSOR_START_NS, SceneConfig, Synthetic, generate_scene};
use codebrix_hmd_record::{Poll, Replay, ReplayPace, SensorEvent, SensorSource, SourceInfo, WriterOptions};
use codebrix_hmd_tracking::offline::{RenderLoopOptions, RenderedFrame, run_render_loop};
use codebrix_hmd_tracking::{DropFrames, HeadTracker, HeadTrackerConfig, HeadsetSource, PositionMode, RealTime, RecordTarget};
use codebrix_hmd_vio::sim::{Motion, MotionKind};
use codebrix_hmd_vio::{Rig, TrackingStatus};

/// A synthetic recording that can be recorded again (it has a calibration
/// JSON).
struct Recordable {
    inner: RealTime<MemorySource>,
    json: Vec<u8>,
}

impl SensorSource for Recordable {
    fn calibration(&self) -> &HeadsetCalibration {
        self.inner.calibration()
    }

    fn info(&self) -> &SourceInfo {
        self.inner.info()
    }

    fn poll(&mut self, timeout: Duration) -> HmdResult<Poll> {
        self.inner.poll(timeout)
    }
}

impl HeadsetSource for Recordable {
    fn calibration_json(&self) -> Option<Vec<u8>> {
        Some(self.json.clone())
    }
}

/// Renders a head motion into a synthetic recording.
fn scene(kind: MotionKind, seconds: f64, image_size: [u32; 2]) -> (Synthetic, Motion) {
    let motion = Motion::new(kind, seconds);
    let config = SceneConfig { seconds, image_size, ..SceneConfig::default() };
    let json = codebrix_hmd_record::synthetic::calibration_json(config.image_size);
    let rig = Rig::from_calibration(&codebrix_hmd_vio::parse_calibration(&json).expect("parses")).expect("rig");
    let (body_rotation, body_position) = rig.body_in_reference;
    let head_rotation = (body_rotation * DQuat::from_mat3(&rig.body_from_head)).normalize();
    let head_position = body_position + body_rotation * rig.head_in_body;
    let reference_in_head = (head_rotation.inverse(), head_rotation.inverse() * -head_position);
    let reference_motion = |t: f64| {
        let (r, p) = motion.head_pose(t);
        ((r * reference_in_head.0).normalize(), p + r * reference_in_head.1)
    };
    (generate_scene(&config, &reference_motion), motion)
}

fn run(tracker: &HeadTracker, seconds: f64) -> Vec<RenderedFrame> {
    let options = RenderLoopOptions { limit: Duration::from_secs_f64(seconds + 2.0), ..RenderLoopOptions::default() };
    run_render_loop(tracker, &options)
}

#[test]
fn a_still_headset_tracks_through_the_whole_pipeline_and_is_recorded() {
    // Small images: quick to render even unoptimised; still, so the tracker
    // confirms its state with zero-velocity updates.
    let (synthetic, _) = scene(MotionKind::Still, 3.0, [64, 48]);
    let json = synthetic.calibration_json.clone();
    let events = synthetic.events.len();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pipeline-record-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let config = HeadTrackerConfig {
        record: Some(RecordTarget { dir: dir.clone(), options: WriterOptions::default() }),
        ..HeadTrackerConfig::default()
    };
    let source = Recordable { inner: RealTime::new(MemorySource::from(synthetic), 1.0), json };
    let tracker = HeadTracker::start(move || Ok(source), config).expect("starts");
    assert!(tracker.position_enabled());
    let frames = run(&tracker, 3.0);
    let stats = tracker.pipeline_stats().expect("pipeline");
    let report = tracker.stop().expect("stops");
    // The fast path delivered orientations at the render rate.
    assert!(frames.len() > 200, "{}", frames.len());
    assert!(frames.iter().skip(30).all(|f| f.orientation.is_some()));
    // The tracker confirmed its state and the shown position followed it,
    // at the origin.
    let last = frames.last().expect("frames");
    assert_eq!(last.status, Some(TrackingStatus::Tracking));
    assert_eq!(last.mode, PositionMode::Tracking);
    assert!(frames.iter().all(|f| f.position.length() < 2e-3), "{}", last.position);
    assert!(stats.frame_sets > 50 && stats.frames_skipped == 0, "{stats:?}");
    // Everything was recorded, and reads back intact.
    // (Besides the source's events, the head tracker's outputs as notes: see
    // codebrix_hmd_tracking::controller_position::head_note.)
    let written = report.recording.expect("recorded").expect("no error");
    let mut replay = Replay::open(&dir, ReplayPace::AsFastAsPossible, None).expect("opens");
    let (mut read, mut head_notes) = (0, 0);
    while let Poll::Event(e) = replay.poll(Duration::ZERO).expect("reads") {
        read += 1;
        if let SensorEvent::Note(n) = &e
            && codebrix_hmd_tracking::controller_position::parse_head_note(&n.text).is_some()
        {
            head_notes += 1;
        }
    }
    assert!(head_notes > 10, "{head_notes}");
    assert_eq!(read - head_notes, events);
    assert_eq!(written.events_written as usize, read);
    assert_eq!(replay.read_stats().intact(), Some(true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore]
fn rendered_slide_with_a_dropout_follows_the_truth_and_never_jumps() {
    let seconds = 10.0;
    let (synthetic, motion) = scene(MotionKind::Slide(1.0), seconds, [640, 480]);
    let source = DropFrames::new(RealTime::new(MemorySource::from(synthetic), 1.0), 3.5, 5.0);
    let tracker = HeadTracker::start(move || Ok(source), HeadTrackerConfig::default()).expect("starts");
    let frames = run(&tracker, seconds);
    let fusion = tracker.fusion_stats();
    tracker.stop().expect("stops");
    let truth = |f: &RenderedFrame| motion.head_pose((f.photon_device_ns.expect("mapped") as f64 - SYNTHETIC_SENSOR_START_NS as f64) * 1e-9);
    // Lost during the dropout, followed again afterwards.
    assert!(frames.iter().any(|f| f.mode == PositionMode::Lost));
    assert_eq!(frames.last().expect("frames").mode, PositionMode::Tracking);
    assert_eq!(fusion.losses, 1);
    // Per frame the shown position moves by no more than the slide's
    // speed allows (peak 0.47 m/s: 5.2 mm per frame) plus a millimetre.
    let steps = frames.windows(2).filter(|w| !w[1].recentred).map(|w| (w[1].position - w[0].position).length());
    assert!(steps.fold(0.0f32, f32::max) < 0.0065);
    // Within each followed stretch the shown displacement matches the true
    // one (heading aligned per frame) to within 2 cm.
    let mut anchor: Option<(DVec3, DVec3)> = None;
    let mut worst: f64 = 0.0;
    for f in frames.iter().skip_while(|f| !f.recentred) {
        let followed = matches!(f.mode, PositionMode::Tracking | PositionMode::Degraded);
        if !followed {
            anchor = None;
            continue;
        }
        let (q_t, p_t) = truth(f);
        let q = f.orientation.expect("orientation").as_dquat();
        let d = q * q_t.inverse();
        let here = DQuat::from_xyzw(0.0, d.y, 0.0, d.w).normalize();
        let (s0, t0) = *anchor.get_or_insert((f.position.as_dvec3(), p_t));
        worst = worst.max(((f.position.as_dvec3() - s0) - here * (p_t - t0)).length());
    }
    println!("slide with a dropout: worst displacement error {:.1} mm, fusion {fusion:?}", worst * 1e3);
    assert!(worst < 0.02, "{worst}");
}
