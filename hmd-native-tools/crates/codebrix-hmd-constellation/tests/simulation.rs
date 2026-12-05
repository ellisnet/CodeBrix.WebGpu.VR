//! Simulations with exact ground truth (see `codebrix_hmd_constellation::sim`):
//! identification and pose from single frames, left and right told apart,
//! the whole tracker with its filter over a session with the controller
//! leaving the view, and the time offset estimate.

use glam::{DQuat, DVec3};
use codebrix_hmd_constellation::geometry::{Isometry, exp_so3, log_so3};
use codebrix_hmd_constellation::search::{ControllerPrior, FrameBlobs, SearchConfig, solve_frame};
use codebrix_hmd_constellation::sim::{self, BlobTruth, ObservationNoise, Rng, Session};
use codebrix_hmd_constellation::time_offset::{GyroSample, OrientationSample, estimate_time_offset};
use codebrix_hmd_constellation::tracker::{ConstellationTracker, HeadPose, PositionState, TrackerConfig};

fn random_pose(rng: &mut Rng) -> Isometry {
    let position = DVec3::new(rng.range(-0.25, 0.4), rng.range(-0.35, 0.1), -rng.range(0.25, 0.75));
    let rotation = DQuat::from_rotation_y(rng.range(-3.1, 3.1))
        * DQuat::from_rotation_x(rng.range(-1.5, 0.6))
        * DQuat::from_rotation_z(rng.range(-0.8, 0.8));
    Isometry::new(rotation.normalize(), position)
}

fn random_head(rng: &mut Rng) -> DQuat {
    (DQuat::from_rotation_y(rng.range(-3.0, 3.0)) * DQuat::from_rotation_x(rng.range(-0.4, 0.3)) * DQuat::from_rotation_z(rng.range(-0.15, 0.15))).normalize()
}

/// The motion sensor's view: the true world rotation with a tilt error of
/// about `tilt_sigma` and an unknown heading.
fn sensor_prior(rng: &mut Rng, world_from_controller: DQuat, tilt_sigma: f64) -> DQuat {
    let tilt = DVec3::new(rng.gaussian(), 0.0, rng.gaussian()) * tilt_sigma;
    (DQuat::from_rotation_y(rng.range(-3.1, 3.1)) * exp_so3(tilt) * world_from_controller).normalize()
}

fn visible(truth: &[Vec<BlobTruth>], controller: usize) -> usize {
    truth.iter().flatten().filter(|t| matches!(t, BlobTruth::Led { controller: c, .. } if *c == controller)).count()
}

#[test]
fn single_frames_identify_the_controller_and_give_its_pose() {
    let rig = sim::rig();
    let models = vec![sim::left_model(), sim::right_model()];
    let config = SearchConfig::default();
    let noise = ObservationNoise::default();
    let mut rng = Rng::new(7);
    let (mut eligible, mut correct, mut wrong, mut missed) = (0, 0, 0, 0);
    let (mut rot_err, mut pos_err) = (Vec::new(), Vec::new());
    for _ in 0..300 {
        let pose = random_pose(&mut rng);
        let world_from_head = random_head(&mut rng);
        let (blobs, truth) = sim::observe(&rig, &models, &[None, Some(pose)], &noise, &mut rng);
        let seen = visible(&truth, 1);
        let prior = ControllerPrior {
            world_from_controller: sensor_prior(&mut rng, world_from_head * pose.rotation, 1.5f64.to_radians()),
            heading_window: None,
            predicted: None,
            rotation_sigma: None,
        };
        let frame = FrameBlobs::new(&rig, blobs);
        let solutions = solve_frame(&rig, &models, &frame, &[None, Some(prior)], world_from_head, &config);
        let solution = &solutions[1];
        let good = |s: &codebrix_hmd_constellation::PoseSolution| {
            log_so3(s.pose.rotation * pose.rotation.inverse()).length() < 8f64.to_radians()
                && (s.pose.translation - pose.translation).length() < 0.03
        };
        let identified = |s: &codebrix_hmd_constellation::PoseSolution| {
            2 * s.matches.iter().filter(|m| truth[m.camera][m.blob] == BlobTruth::Led { controller: 1, led: m.led }).count() > s.matches.len()
        };
        if let Some(s) = solution
            && !identified(s)
        {
            wrong += 1;
            eprintln!(
                "wrong: {} LEDs seen, {} matched ({} true), rms {:.2}, rotation off {:.1} deg, position off {:.0} mm, distance {:.2} m, {:?}",
                seen,
                s.matches.len(),
                s.matches.iter().filter(|m| frame.blobs[m.camera].get(m.blob).is_some() && truth[m.camera][m.blob] == BlobTruth::Led { controller: 1, led: m.led }).count(),
                s.rms_px,
                log_so3(s.pose.rotation * pose.rotation.inverse()).length().to_degrees(),
                (s.pose.translation - pose.translation).length() * 1000.0,
                pose.translation.length(),
                s.method
            );
        }
        if seen < 6 {
            continue;
        }
        eligible += 1;
        match solution {
            Some(s) if good(s) => {
                correct += 1;
                rot_err.push(log_so3(s.pose.rotation * pose.rotation.inverse()).length().to_degrees());
                pos_err.push((s.pose.translation - pose.translation).length() * 1000.0);
            }
            Some(_) => {}
            None => missed += 1,
        }
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    eprintln!(
        "frames with >= 6 LEDs seen: {eligible}; correct {correct}, missed {missed}; wrong identifications (any frame) {wrong}; median error {:.2} deg, {:.1} mm",
        median(&mut rot_err),
        median(&mut pos_err)
    );
    assert!(eligible >= 100);
    assert!(correct as f64 >= 0.9 * eligible as f64, "{correct} of {eligible}");
    assert!(wrong as f64 <= 0.01 * 300.0, "{wrong} wrong identifications");
}

#[test]
fn left_and_right_are_told_apart() {
    let rig = sim::rig();
    let models = vec![sim::left_model(), sim::right_model()];
    let config = SearchConfig::default();
    let noise = ObservationNoise::default();
    let mut rng = Rng::new(11);
    let (mut both, mut swapped, mut found, mut accurate) = (0, 0, 0, 0);
    for _ in 0..120 {
        let world_from_head = random_head(&mut rng);
        // Both held in front, mirror-symmetric orientations.
        let base = DQuat::from_rotation_x(rng.range(-1.3, -0.4)) * DQuat::from_rotation_y(rng.range(-0.5, 0.5));
        let left = Isometry::new(
            (DQuat::from_rotation_y(0.3) * base).normalize(),
            DVec3::new(-rng.range(0.08, 0.2), rng.range(-0.3, -0.1), -rng.range(0.3, 0.55)),
        );
        let right = Isometry::new(
            (DQuat::from_rotation_y(-0.3) * base).normalize(),
            DVec3::new(rng.range(0.1, 0.3), rng.range(-0.3, -0.1), -rng.range(0.3, 0.55)),
        );
        let truths = [left, right];
        let (blobs, truth) = sim::observe(&rig, &models, &[Some(left), Some(right)], &noise, &mut rng);
        if visible(&truth, 0) < 6 || visible(&truth, 1) < 6 {
            continue;
        }
        both += 1;
        let priors: Vec<Option<ControllerPrior>> = truths
            .iter()
            .map(|t| {
                Some(ControllerPrior {
                    world_from_controller: sensor_prior(&mut rng, world_from_head * t.rotation, 1.5f64.to_radians()),
                    heading_window: None,
                    predicted: None,
                    rotation_sigma: None,
                })
            })
            .collect();
        let frame = FrameBlobs::new(&rig, blobs);
        let solutions = solve_frame(&rig, &models, &frame, &priors, world_from_head, &config);
        for (i, s) in solutions.iter().enumerate() {
            let Some(s) = s else { continue };
            found += 1;
            let own = (s.pose.translation - truths[i].translation).length();
            let other = (s.pose.translation - truths[1 - i].translation).length();
            if other < own {
                swapped += 1;
            }
            if own < 0.03 && log_so3(s.pose.rotation * truths[i].rotation.inverse()).length() < 8f64.to_radians() {
                accurate += 1;
            }
        }
    }
    eprintln!("frames with both controllers seen: {both}; controllers found {found} of {} ({accurate} within 3 cm and 8 deg); swapped {swapped}", 2 * both);
    assert!(both >= 40);
    // (The error test of a first acquisition, which rejects patterns of the room, also
    // rejects some correct fits here, where the two controllers' LEDs crowd each other
    // and the simulated tilt error (1.5 degrees per axis, standard deviation) reaches 3
    // degrees and more: they are found in a later frame. Hence the bar of 75 % below.)
    assert!(found as f64 >= 0.75 * (2 * both) as f64);
    assert_eq!(accurate, found);
    assert_eq!(swapped, 0);
}

/// Per controller and frame: state, position error if tracked, orientation error,
/// LEDs seen, whether a solution was found.
type ControllerOutcome = (PositionState, Option<f64>, f64, usize, bool);

struct SessionRun {
    frames: Vec<(f64, [ControllerOutcome; 2])>,
    optical: Vec<OrientationSample>,
    gyro: Vec<GyroSample>,
}

fn run_session(session: &Session, seconds: f64, gyro_time_shift_ns: i64) -> SessionRun {
    let rig = sim::rig();
    let models = vec![sim::left_model(), sim::right_model()];
    let mut tracker = ConstellationTracker::new(rig.clone(), models.clone(), TrackerConfig::default());
    let noise = ObservationNoise::default();
    let mut rng = Rng::new(3);
    let biases = [DVec3::new(0.01, -0.005, 0.008), DVec3::new(-0.006, 0.004, 0.01)];
    let start_ns: i64 = 1_000_000_000;
    let to_ns = |t: f64| start_ns + (t * 1e9).round() as i64;
    let imu_period = 0.005;
    let frame_period = 1.0 / 60.0;
    let (mut next_imu, mut next_frame) = (0.0f64, 0.02f64);
    let mut out = SessionRun { frames: Vec::new(), optical: Vec::new(), gyro: Vec::new() };
    while next_frame < seconds {
        if next_imu <= next_frame {
            for c in 0..2 {
                let accelerometer = models[c].accelerometer;
                let traj = |t: f64| session.controller(c, t);
                let mut s = sim::imu_sample(&traj, accelerometer, next_imu, to_ns(next_imu) as u64);
                s.gyro += (biases[c] + rng.gaussian3() * 0.02).as_vec3();
                s.accel += (rng.gaussian3() * 0.3).as_vec3();
                tracker.add_imu(c, &s);
                if c == 1 {
                    out.gyro.push(GyroSample { time_ns: s.timestamp_ns as i64 - gyro_time_shift_ns, gyro: s.gyro.as_dvec3() });
                }
            }
            next_imu += imu_period;
            continue;
        }
        let t = next_frame;
        next_frame += frame_period;
        let head = session.head(t);
        let poses: Vec<Option<Isometry>> = (0..2).map(|c| Some(head.inverse().mul(&session.controller(c, t)))).collect();
        let (blobs, truth) = sim::observe(&rig, &models, &poses, &noise, &mut rng);
        let head_pose = HeadPose { world_from_head: head, position_known: true, position_sigma: 0.0 };
        let reports = tracker.add_frame(to_ns(t), blobs, &head_pose);
        if let Some(s) = &reports[1].solution {
            out.optical.push(OrientationSample { time_ns: to_ns(t), orientation: head.rotation * s.pose.rotation });
        }
        let mut row = [(PositionState::NotAcquired, None, 0.0, 0usize, false); 2];
        for c in 0..2 {
            let estimate = tracker.estimate(c, to_ns(t), &head_pose).expect("orientation known");
            let truth_pose = session.controller(c, t);
            let position_error = estimate.position_tracked.then(|| (estimate.position - truth_pose.translation).length());
            let rotation_error = log_so3(estimate.orientation * truth_pose.rotation.inverse()).length();
            row[c] = (estimate.state, position_error, rotation_error, visible(&truth, c), reports[c].solution.is_some());
        }
        out.frames.push((t, row));
    }
    out
}

#[test]
fn the_tracker_follows_both_controllers_coasts_loses_and_reacquires() {
    let session = Session { gap: (6.0, 8.5) };
    let run = run_session(&session, 12.0, 0);
    for c in 0..2 {
        let tracked: Vec<f64> = run.frames.iter().filter(|(t, _)| *t > 0.5).filter_map(|(_, r)| r[c].1.filter(|_| r[c].0 == PositionState::Tracking)).collect();
        let rms = (tracked.iter().map(|e| e * e).sum::<f64>() / tracked.len() as f64).sqrt();
        let rot: Vec<f64> = run.frames.iter().filter(|(t, r)| *t > 0.5 && r[c].0 == PositionState::Tracking).map(|(_, r)| r[c].2).collect();
        let rot_rms = (rot.iter().map(|e| e * e).sum::<f64>() / rot.len() as f64).sqrt().to_degrees();
        let first = run.frames.iter().find(|(_, r)| r[c].0 == PositionState::Tracking).map(|(t, _)| *t);
        eprintln!("controller {c}: first tracked at {first:?} s; {} tracked frames, position RMS {:.1} mm, orientation RMS {:.2} deg", tracked.len(), rms * 1000.0, rot_rms);
        assert!(first.is_some_and(|t| t < 0.3));
        assert!(rms < 0.01, "position RMS {rms}");
        assert!(rot_rms < 2.0, "orientation RMS {rot_rms}");
    }
    // The left controller stays tracked throughout.
    let left_lost = run.frames.iter().filter(|(t, r)| *t > 0.5 && r[0].0 != PositionState::Tracking && r[0].3 >= 5).count();
    eprintln!("left controller not tracking with >= 5 LEDs in view: {left_lost} frames");
    assert!(left_lost <= 3);
    // The right controller: out of view during the gap.
    let mut states = Vec::new();
    for (t, r) in &run.frames {
        if states.last().is_none_or(|(_, s)| *s != r[1].0) {
            states.push((*t, r[1].0));
        }
    }
    eprintln!("right controller states: {:?}", states.iter().map(|(t, s)| format!("{t:.2} {}", s.name())).collect::<Vec<_>>());
    let unseen_from = run.frames.iter().find(|(t, r)| *t > 6.0 && r[1].3 == 0).map(|(t, _)| *t).expect("leaves the view");
    let seen_again = run.frames.iter().find(|(t, r)| *t > unseen_from && r[1].3 >= 6).map(|(t, _)| *t).expect("comes back");
    eprintln!("right controller unseen from {unseen_from:.2} s, seen again (>= 6 LEDs) at {seen_again:.2} s");
    let lost_at = states.iter().find(|(t, s)| *t > 5.5 && *s == PositionState::Lost).map(|(t, _)| *t).expect("lost");
    assert!(states.iter().any(|(t, s)| *t > 5.5 && *t < lost_at && *s == PositionState::Coasting), "coasts before it is lost");
    assert!(lost_at < unseen_from + 1.0);
    // While lost: the placeholder, not tracked.
    assert!(run.frames.iter().filter(|(_, r)| r[1].0 == PositionState::Lost).all(|(_, r)| r[1].1.is_none()));
    let back = states.iter().find(|(t, s)| *t > lost_at && *s == PositionState::Tracking).map(|(t, _)| *t).expect("re-acquired");
    eprintln!("lost at {lost_at:.2} s, tracking again at {back:.2} s");
    assert!(back - seen_again < 0.3);
}

#[test]
fn the_time_offset_is_found() {
    // Wrist turns: angular velocity up to about 3 rad/s, changing at 0.7 to
    // 1.6 Hz; optical orientations at 60 per second with 1 degree of noise,
    // motion samples at 200 per second with noise and a bias.
    let orientation = |t: f64| {
        exp_so3(DVec3::new(0.5 * (4.4 * t).sin(), 0.3 * (10.0 * t).sin() + 0.2 * t, 0.35 * (7.0 * t + 1.0).cos()))
    };
    let mut rng = Rng::new(5);
    let shift_ns: i64 = 23_000_000;
    let mut optical = Vec::new();
    let mut gyro = Vec::new();
    for i in 0..(20.0 * 200.0) as i64 {
        let t = i as f64 * 0.005;
        let h = 1e-4;
        let omega = log_so3(orientation(t - h).inverse() * orientation(t + h)) / (2.0 * h);
        let noisy = omega + rng.gaussian3() * 0.02 + DVec3::new(0.01, -0.005, 0.004);
        // Mapped times 23 ms early.
        gyro.push(GyroSample { time_ns: (t * 1e9) as i64 - shift_ns, gyro: noisy });
    }
    for i in 6..(19.5 * 60.0) as i64 {
        let t = i as f64 / 60.0;
        let noise = rng.gaussian3() * 1f64.to_radians();
        optical.push(OrientationSample { time_ns: (t * 1e9) as i64, orientation: (exp_so3(noise) * orientation(t)).normalize() });
    }
    let estimate = estimate_time_offset(&optical, &gyro, 60_000_000, 1_000_000, (100_000_000, 300_000_000), 0.05).expect("enough pairs");
    eprintln!(
        "offset {:.2} ms from {} pairs; misfit {:.4} rad there, {:.4} rad at zero",
        estimate.offset_ns as f64 / 1e6,
        estimate.pairs,
        estimate.rms_at_best,
        estimate.rms_at_zero
    );
    assert!((estimate.offset_ns - shift_ns).abs() < 2_000_000);
}

/// The search depths on single frames of the simulated session: the shallow search, the
/// deep one (two-point and P3P hypotheses), and P3P alone with a motion sensor tilt 15
/// degrees off (hard acceleration): P3P does not need the tilt.
#[test]
fn shallow_deep_and_p3p_searches_find_the_controllers() {
    use codebrix_hmd_constellation::search::{SearchDepth, search_depth, search_p3p};
    let rig = sim::rig();
    let models = [sim::left_model(), sim::right_model()];
    let session = Session { gap: (100.0, 101.0) };
    let mut rng = Rng::new(21);
    let config = SearchConfig::default();
    let mut found = [0usize; 3];
    let mut correct = [0usize; 3];
    let mut time = [0.0f64; 3];
    let frames = 40;
    for k in 0..frames {
        let t = 0.3 + k as f64 * 0.27;
        let head = session.head(t);
        let poses: Vec<Option<Isometry>> = (0..2).map(|c| Some(head.inverse().mul(&session.controller(c, t)))).collect();
        let (blobs, truths) = sim::observe(&rig, &models, &poses, &ObservationNoise::default(), &mut rng);
        let frame = FrameBlobs::new(&rig, blobs);
        let c = k % 2;
        // The other controller's blobs are taken (as when it is followed): this test is
        // about the search depths, not about telling the two apart.
        let claims: Vec<Vec<bool>> = truths
            .iter()
            .map(|cam| cam.iter().map(|t| matches!(t, BlobTruth::Led { controller, .. } if *controller != c)).collect())
            .collect();
        let truth = session.controller(c, t);
        let tilt_error = DQuat::from_rotation_x(if k % 4 < 2 { 2f64.to_radians() } else { -2f64.to_radians() });
        let prior = ControllerPrior { world_from_controller: truth.rotation * tilt_error, heading_window: None, predicted: None, rotation_sigma: None };
        let bad_tilt = ControllerPrior { world_from_controller: truth.rotation * DQuat::from_rotation_z(15f64.to_radians()), ..prior };
        let relaxed = SearchConfig { max_tilt_error: 20f64.to_radians(), sigma_tilt: 15f64.to_radians(), ..config };
        for (m, run) in [0usize, 1, 2].into_iter().enumerate() {
            let started = std::time::Instant::now();
            let s = match run {
                0 => search_depth(&rig, &models[c], &frame, &claims, &prior, head.rotation, &config, SearchDepth::Shallow),
                1 => search_depth(&rig, &models[c], &frame, &claims, &prior, head.rotation, &config, SearchDepth::Deep),
                _ => search_p3p(&rig, &models[c], &frame, &claims, &bad_tilt, head.rotation, &relaxed),
            };
            time[m] += started.elapsed().as_secs_f64();
            if let Some(s) = s {
                found[m] += 1;
                let world = head.mul(&s.pose);
                let other = session.controller(1 - c, t);
                if (world.translation - truth.translation).length() < 0.02 {
                    correct[m] += 1;
                } else {
                    eprintln!(
                        "{run}: frame {k} controller {c}: {:.0} mm from it, {:.0} mm from the other, {} LEDs, rms {:.2}",
                        1e3 * (world.translation - truth.translation).length(),
                        1e3 * (world.translation - other.translation).length(),
                        s.matches.len(),
                        s.rms_px
                    );
                }
            }
        }
    }
    for (m, name) in ["shallow", "deep", "P3P, tilt 15 deg off"].iter().enumerate() {
        eprintln!("{name}: found {} of {frames}, {} correct; {:.1} ms per search", found[m], correct[m], 1e3 * time[m] / frames as f64);
        assert_eq!(found[m], correct[m], "{name}: a wrong pose");
    }
    assert!(found[0] >= frames * 6 / 10 && found[1] >= frames * 7 / 10 && found[2] >= frames / 2, "{found:?}");
}
