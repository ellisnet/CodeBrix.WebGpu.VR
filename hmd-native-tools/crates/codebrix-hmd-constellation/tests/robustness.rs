//! Simulations of the failure modes OBSERVED on a development recording with the LEDs
//! tracked in the normally exposed room frames (the recording is not part of this
//! repository), each with and without its fix. These failures are why the live path
//! tracks in the short, synchronised controller frames (see the crate documentation);
//! the fixes stay in force there.
//!
//! * the head tracker's position stepping when it re-initialises (its
//!   coasting positions had drifted; it restarts from its last good one),
//!   which moved the world of both controller filters at once: rejections,
//!   restarts and jumps of both controllers in the same frame set. Fixed by
//!   [`HeadTrack`] (continuous head positions, honest uncertainty);
//! * single-frame fits of the controller model to bright spots of the room
//!   while the controller is out of view, which restarted the filter at a
//!   place no hand was (5 or 6 "LEDs" a metre ahead at eye height, and no LED
//!   in the frames after). Fixed by the reach limit and by confirming
//!   acquisitions with a candidate filter. (A static pattern that fits the
//!   model at the hand's tilt in frame after frame, while the hand is still,
//!   cannot be told from the controller by any of this; the simulation does
//!   not claim otherwise.)
//! * a static pattern of the room fitting the model in every frame, but only
//!   to 1.5 to 2 pixels per LED (on the recording it held the right controller
//!   23 cm left of and above the eyes at the start): fixed by a chi-square
//!   test of a search result's error with the blob noise of real LEDs.

use glam::{DQuat, DVec3};
use codebrix_hmd_constellation::geometry::Isometry;
use codebrix_hmd_constellation::head::{HeadSample, HeadTrack};
use codebrix_hmd_constellation::sim::{self, BlobTruth, ObservationNoise, Rng, Session};
use codebrix_hmd_constellation::tracker::{ConstellationTracker, HeadPose, TrackerConfig};

/// How the head poses reach the controller tracker.
#[derive(Clone, Copy, PartialEq, Debug)]
enum HeadInput {
    /// The head tracker's position as it comes, or the last one while it gives
    /// none; fixed uncertainties (the failing way).
    Raw,
    /// Through a [`HeadTrack`].
    Continuous,
}

/// What a run produced, per controller.
#[derive(Default, Debug)]
struct Outcome {
    /// Filter (re)starts.
    restarts: usize,
    /// Largest change of the tracked head-relative position between frames, metres.
    largest_step: f64,
    /// Largest error of a tracked position (relative to the head), metres.
    largest_error: f64,
    /// Frames tracked (Tracking or Coasting).
    tracked: usize,
    /// Frames where a tracked position was more than 10 cm off.
    wrong: usize,
}

/// The head tracker's simulated output at `t`: the true head, except that
/// from `loss.0` its positions drift away (coasting, up to 0.25 m over 0.4 s)
/// and from `loss.0 + 0.4` until `loss.1` it gives none; then it restarts from
/// its last good position (where the drift began), counting a reset.
fn head_output(session: &Session, t: f64, loss: (f64, f64)) -> HeadSample {
    let truth = session.head(t);
    let (position, resets, sigma) = if t < loss.0 {
        (Some(truth.translation), 0, 0.003)
    } else if t < loss.0 + 0.4 {
        let s = (t - loss.0) / 0.4;
        (Some(truth.translation + DVec3::new(0.25 * s * s, 0.0, -0.1 * s)), 0, 0.003 + 0.05 * s)
    } else if t < loss.1 {
        (None, 1, 0.0)
    } else {
        // Restarted at the last good position: offset from the truth by how far
        // the head moved while lost.
        let offset = session.head(loss.0).translation - session.head(loss.1).translation;
        (Some(truth.translation + offset), 1, 0.003)
    };
    HeadSample {
        time_ns: (1e9 + t * 1e9) as i64,
        orientation: Some(truth.rotation),
        position,
        velocity: DVec3::ZERO,
        velocity_sigma: 0.01,
        position_sigma: sigma,
        time_offset_ns: 0,
        resets,
        coasting: (loss.0..loss.0 + 0.4).contains(&t),
    }
}

/// A pattern of the room that fits the right controller's model.
#[derive(Clone, Copy)]
struct Clutter {
    /// Its static world pose.
    world: Isometry,
    /// When it is there, seconds.
    window: (f64, f64),
    /// In every how many frame sets (1: every one).
    every: usize,
    /// How far each spot lies from the model's LED, pixels (standard deviation).
    misfit_px: f64,
}

/// Runs both controllers through 12 s, with `clutter` when given.
fn run(head_input: HeadInput, loss: (f64, f64), config: TrackerConfig, clutter: Option<Clutter>, gap: (f64, f64)) -> [Outcome; 2] {
    let session = Session { gap };
    let rig = sim::rig();
    let models = vec![sim::left_model(), sim::right_model()];
    let mut tracker = ConstellationTracker::new(rig.clone(), models.clone(), config);
    let noise = ObservationNoise::default();
    let mut rng = Rng::new(17);
    let mut heads = HeadTrack::default();
    let mut last_raw: Option<DVec3> = None;
    let mut outcome: [Outcome; 2] = Default::default();
    let mut previous: [Option<DVec3>; 2] = [None, None];
    let to_ns = |t: f64| (1e9 + t * 1e9) as i64;
    let (mut next_imu, mut next_head, mut next_frame) = (0.0f64, 0.0f64, 0.02f64);
    let mut frame_index = 0usize;
    while next_frame < 12.0 {
        if next_head <= next_imu.min(next_frame) + 0.01 {
            let h = head_output(&session, next_head, loss);
            heads.add(&h);
            if h.position.is_some() {
                last_raw = h.position;
            }
            next_head += 0.002;
            continue;
        }
        if next_imu <= next_frame {
            for (c, model) in models.iter().enumerate() {
                let traj = |t: f64| session.controller(c, t);
                let mut s = sim::imu_sample(&traj, model.accelerometer, next_imu, to_ns(next_imu) as u64);
                s.gyro += (rng.gaussian3() * 0.02).as_vec3();
                s.accel += (rng.gaussian3() * 0.3).as_vec3();
                tracker.add_imu(c, &s);
            }
            next_imu += 0.005;
            continue;
        }
        let t = next_frame;
        next_frame += 1.0 / 30.0;
        frame_index += 1;
        let truth_head = session.head(t);
        let mut poses: Vec<Option<Isometry>> = (0..2).map(|c| Some(truth_head.inverse().mul(&session.controller(c, t)))).collect();
        let mut models_seen = models.clone();
        // The clutter: a third "controller" with the right model, static in the world.
        if let Some(c) = clutter
            && (c.window.0..c.window.1).contains(&t)
            && frame_index.is_multiple_of(c.every)
        {
            poses.push(Some(truth_head.inverse().mul(&c.world)));
            models_seen.push(sim::right_model());
        }
        let (mut blobs, truth) = sim::observe(&rig, &models_seen, &poses, &noise, &mut rng);
        if let Some(c) = clutter.filter(|c| c.misfit_px > 0.0) {
            for (cam, list) in blobs.iter_mut().enumerate() {
                for (b, blob) in list.iter_mut().enumerate() {
                    if matches!(truth[cam][b], BlobTruth::Led { controller: 2, .. }) {
                        blob.centre += glam::DVec2::new(rng.gaussian(), rng.gaussian()) * c.misfit_px;
                    }
                }
            }
        }
        // Keep at most 6 clutter spots per camera (a partial pattern, as in the room).
        for (cam, list) in blobs.iter_mut().enumerate() {
            let mut kept = 0;
            let mut i = 0;
            list.retain(|_| {
                let keep = match truth[cam][i] {
                    BlobTruth::Led { controller: 2, .. } => {
                        kept += 1;
                        kept <= 6
                    }
                    _ => true,
                };
                i += 1;
                keep
            });
        }
        let head = match head_input {
            HeadInput::Continuous => match heads.at(to_ns(t)) {
                Some(h) => h,
                None => continue,
            },
            HeadInput::Raw => {
                let h = head_output(&session, t, loss);
                HeadPose {
                    world_from_head: Isometry::new(truth_head.rotation, h.position.or(last_raw).unwrap_or(DVec3::ZERO)),
                    position_known: h.position.is_some(),
                    position_sigma: 0.0,
                }
            }
        };
        let reports = tracker.add_frame(to_ns(t), blobs, &head);
        for c in 0..2 {
            let o = &mut outcome[c];
            o.restarts += usize::from(reports[c].restarted);
            let estimate = tracker.estimate(c, to_ns(t), &head).expect("orientation known");
            if !estimate.position_tracked || t < 1.0 {
                previous[c] = None;
                continue;
            }
            // Relative to the head the tracker used (that is what is drawn).
            let relative = head.world_from_head.inverse().transform_point(estimate.position);
            let true_relative = truth_head.inverse().transform_point(session.controller(c, t).translation);
            let error = (relative - true_relative).length();
            o.tracked += 1;
            o.largest_error = o.largest_error.max(error);
            o.wrong += usize::from(error > 0.1);
            if let Some(p) = previous[c] {
                o.largest_step = o.largest_step.max((relative - p).length());
            }
            previous[c] = Some(relative);
        }
    }
    outcome
}

#[test]
fn a_head_tracker_reinitialisation_no_longer_moves_the_controllers() {
    // The head tracker drifts from 4.0 s, loses its position at 4.4 s and
    // restarts at 5.2 s; both controllers stay in view.
    let loss = (4.0, 5.2);
    let never = (100.0, 101.0);
    let before = run(HeadInput::Raw, loss, TrackerConfig::default(), None, never);
    let after = run(HeadInput::Continuous, loss, TrackerConfig::default(), None, never);
    for c in 0..2 {
        eprintln!(
            "controller {c}: raw head poses: {} restarts, largest step {:.0} mm, largest error {:.0} mm; continuous: {} restarts, largest step {:.0} mm, largest error {:.0} mm",
            before[c].restarts,
            before[c].largest_step * 1e3,
            before[c].largest_error * 1e3,
            after[c].restarts,
            after[c].largest_step * 1e3,
            after[c].largest_error * 1e3
        );
    }
    // The failure is reproduced: the step of the head world makes both
    // controllers jump by a large fraction of it (or restart).
    assert!(before.iter().all(|o| o.largest_step > 0.04 || o.restarts > 1), "{before:?}");
    // Fixed: each controller acquired once, no step over 3 cm (what is left
    // comes from the head moving while its position is not known), tracked
    // within 5 cm.
    for o in &after {
        assert_eq!(o.restarts, 1, "{o:?}");
        assert!(o.largest_step < 0.03, "{o:?}");
        assert!(o.largest_error < 0.05, "{o:?}");
    }
}

#[test]
fn room_patterns_no_longer_capture_a_lost_controller() {
    // The right controller is lowered out of view from 5 to 8 s; while it is
    // gone, part of its LED pattern appears now and then in single frames,
    // 0.65 m ahead and a little to the right, at chest height (inside an
    // arm's reach).
    let gap = (5.0, 8.0);
    let session = Session { gap };
    let head = session.head(6.0);
    let clutter = Isometry::new(
        (head.rotation * DQuat::from_rotation_x(-0.8)).normalize(),
        head.transform_point(DVec3::new(0.15, -0.25, -0.6)),
    );
    let no_loss = (100.0, 101.0);
    let unconfirmed = TrackerConfig { confirm_after: 0, ..TrackerConfig::default() };
    let moment = Clutter { world: clutter, window: (5.6, 7.6), every: 9, misfit_px: 0.0 };
    let before = run(HeadInput::Continuous, no_loss, unconfirmed, Some(moment), gap);
    let after = run(HeadInput::Continuous, no_loss, TrackerConfig::default(), Some(moment), gap);
    eprintln!(
        "right controller: without confirmation {} frames tracked more than 10 cm off ({} restarts); with confirmation {} ({} restarts)",
        before[1].wrong, before[1].restarts, after[1].wrong, after[1].restarts
    );
    assert!(before[1].wrong >= 5, "the failure is reproduced: {:?}", before[1]);
    assert!(after[1].wrong <= 1, "{:?}", after[1]);
    // The left controller is unaffected either way.
    assert!(after[0].wrong == 0 && after[0].restarts == 1, "{:?}", after[0]);

    // The same pattern 1.3 m ahead at eye height (the recording had one at 1.2 m): out
    // of reach.
    let far = Isometry::new(head.rotation, head.transform_point(DVec3::new(-0.2, 0.15, -1.3)));
    let after = run(HeadInput::Continuous, no_loss, TrackerConfig::default(), Some(Clutter { world: far, ..moment }), gap);
    assert!(after[1].wrong <= 1, "{:?}", after[1]);
}

#[test]
fn a_static_room_pattern_that_fits_only_roughly_is_not_taken_for_the_controller() {
    // While the right controller is out of view (5 to 8 s), a static pattern fitting its
    // model to 1.7 px per LED is in every frame, 0.65 m ahead at chest height.
    let gap = (5.0, 8.0);
    let session = Session { gap };
    let head = session.head(6.0);
    let world = Isometry::new(
        (head.rotation * DQuat::from_rotation_x(-0.8)).normalize(),
        head.transform_point(DVec3::new(0.15, -0.25, -0.6)),
    );
    let pattern = Clutter { world, window: (5.6, 7.6), every: 1, misfit_px: 1.7 };
    let no_loss = (100.0, 101.0);
    let mut ungated = TrackerConfig::default();
    ungated.search.search_gate_z = 1e6;
    let before = run(HeadInput::Continuous, no_loss, ungated, Some(pattern), gap);
    let after = run(HeadInput::Continuous, no_loss, TrackerConfig::default(), Some(pattern), gap);
    eprintln!(
        "right controller: without the error test {} frames tracked more than 10 cm off; with it {}",
        before[1].wrong, after[1].wrong
    );
    assert!(before[1].wrong >= 10, "the failure is reproduced: {:?}", before[1]);
    assert!(after[1].wrong <= 1, "{:?}", after[1]);
    // The test costs the controllers nothing when they are in view.
    assert!(after[0].wrong == 0 && after[0].tracked as f64 >= 0.95 * before[0].tracked as f64, "{:?}", after[0]);
}

#[test]
fn an_outstretched_arm_is_within_reach() {
    // The right controller held straight out, 1.05 m from the eyes, turning slowly: it
    // must be followed (an earlier 0.95 m limit discarded such poses on a room-frame
    // recording of the wearer reaching out).
    let rig = sim::rig();
    let models = vec![sim::left_model(), sim::right_model()];
    let mut tracker = ConstellationTracker::new(rig.clone(), models.clone(), TrackerConfig::default());
    let noise = ObservationNoise::default();
    let mut rng = Rng::new(5);
    let head = Isometry::new(DQuat::IDENTITY, DVec3::new(0.0, 1.6, 0.0));
    let pose_at = |t: f64| {
        Isometry::new(
            (DQuat::from_rotation_y(0.2 * (0.5 * t).sin()) * DQuat::from_rotation_x(-0.25)).normalize(),
            head.transform_point(DVec3::new(0.25, -0.2, -1.0)),
        )
    };
    assert!((head.inverse().transform_point(pose_at(0.0).translation).length() - 1.05).abs() < 0.01);
    let to_ns = |t: f64| (1e9 + t * 1e9) as i64;
    let (mut next_imu, mut next_frame) = (0.0f64, 0.02f64);
    let mut tracked = 0;
    let mut frames = 0;
    while next_frame < 4.0 {
        if next_imu <= next_frame {
            let traj = |t: f64| pose_at(t);
            let s = sim::imu_sample(&traj, models[1].accelerometer, next_imu, to_ns(next_imu) as u64);
            tracker.add_imu(1, &s);
            next_imu += 0.005;
            continue;
        }
        let t = next_frame;
        next_frame += 1.0 / 30.0;
        let (blobs, _) = sim::observe(&rig, &models, &[None, Some(head.inverse().mul(&pose_at(t)))], &noise, &mut rng);
        let pose = HeadPose { world_from_head: head, position_known: true, position_sigma: 0.0 };
        let reports = tracker.add_frame(to_ns(t), blobs, &pose);
        if t > 1.0 {
            frames += 1;
            tracked += usize::from(reports[1].state == codebrix_hmd_constellation::tracker::PositionState::Tracking);
        }
    }
    eprintln!("outstretched arm (1.05 m): tracking in {tracked} of {frames} frame sets");
    assert!(tracked as f64 >= 0.9 * frames as f64);
}
