//! End to end with ground truth: the live controller position path
//! ([`ControllerPositionCore`] and the render side, [`ControllerRender`]) fed with
//! simulated camera images (the real LED models of the development controllers
//! rendered as spots, with noise, dropouts and stray spots), head tracker outputs,
//! headset clock observations and the controllers' motion samples on their own drifting
//! clocks, arriving with Bluetooth-like delays and bursts; the drawn pose asked for at
//! 90 Hz for a photon time 25 ms ahead (a fixed stand-in for the display pipeline's
//! latency; a live application asks for each frame's own photon time). The right controller is
//! lowered out of view for 2.5 s (coasting, lost, the stand-in, re-acquisition), and every
//! 2 s both controllers' sample streams stall for 70 ms.
//!
//! The clocks are those of the live path (see `controller_position`'s module
//! documentation): the headset sensor clock (frame exposures, head poses), the host clock
//! (arrival of every input) and each controller's own clock (here 20 ppm fast against the
//! others), so the core's clock mapping is exercised; a controller sample arrives at least
//! `MIN_DELAY` after it was taken, a delay the mapping cannot see and the time offset
//! stands for. Not simulated: the LED sync (the LEDs are always lit in the frames used,
//! 30 frame sets a second whichever kind), the menu tap (the controllers are tracked from
//! the start), and LED misidentification beyond what the simulated noise and stray spots
//! cause. The settings are the Samsung HMD Odyssey profile's, with the searches run inline
//! (deterministic) and with each test's own frame kind and time offset.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use glam::{DQuat, DVec3, Vec3};
use codebrix_hmd_constellation::geometry::{Isometry, exp_so3};
use codebrix_hmd_constellation::head::HeadSample;
use codebrix_hmd_constellation::model::LedModel;
use codebrix_hmd_constellation::sim::{self, ObservationNoise, Rng, Session};
use codebrix_hmd_core::{
    CameraFrame, CameraFrameKind, ControllerCalibration, Hand, InertialSensorCalibration, InertialSensorKind,
    PlaceholderPosition, Pose, TrackingLed,
};
use codebrix_hmd_record::FrameSet;
use codebrix_hmd_tracking::controller_position::{
    ControllerFrames, ControllerInput, ControllerPositionConfig, ControllerPositionCore, ControllerRender, RenderFrame,
};

/// The settings a Samsung HMD Odyssey session starts from (its profile's), which these
/// simulations of its controllers were written for.
fn odyssey_settings() -> ControllerPositionConfig {
    ControllerPositionConfig::for_profile(&codebrix_hmd_profile::testing::odyssey()).expect("valid").0
}

/// Sensor clock (ns) of simulation time `t` (s).
fn sensor(t: f64) -> i64 {
    1_000_000_000 + (t * 1e9) as i64
}

/// Host clock (ns) of simulation time `t`.
fn host(t: f64) -> u64 {
    (5_000_000_000.0 + t * 1e9) as u64
}

/// A controller's own clock: offset and 20 ppm fast.
fn device(t: f64) -> u64 {
    (3_000_000_000.0 + t * 1e9 * (1.0 + 20e-6)) as u64
}

/// The shortest Bluetooth delay of a controller sample, seconds (the time offset the
/// mapping cannot see).
const MIN_DELAY: f64 = 0.004;

fn calibration_of(model: &LedModel) -> ControllerCalibration {
    let mut accel = InertialSensorCalibration::identity(InertialSensorKind::Accelerometer);
    accel.pose = Pose::new(codebrix_hmd_core::glam::Quat::IDENTITY, model.accelerometer.as_vec3());
    ControllerCalibration {
        leds: model.leds.iter().map(|l| TrackingLed { position: l.position.as_vec3(), normal: l.normal.as_vec3() }).collect(),
        inertial_sensors: vec![accel],
        ..Default::default()
    }
}

/// Renders blobs as spots into a 640 x 480 image.
/// A room frame (grey, LEDs bright) or, when `short`, a short-exposure controller frame
/// (nearly black, LEDs at the brightness loop's target).
fn image(blobs: &[codebrix_hmd_constellation::Blob], rng: &mut Rng, short: bool) -> Arc<[u8]> {
    let (w, h) = (640usize, 480usize);
    let (background, noise, led) = if short { (2.0, 1.0, 60.0) } else { (22.0, 4.0, 210.0) };
    let mut data: Vec<f32> = (0..w * h).map(|_| background + noise * rng.gaussian() as f32).collect();
    for b in blobs {
        let (cx, cy) = (b.centre.x, b.centre.y);
        for y in (cy as i64 - 4).max(0)..(cy as i64 + 5).min(h as i64) {
            for x in (cx as i64 - 4).max(0)..(cx as i64 + 5).min(w as i64) {
                let d2 = (x as f64 - cx).powi(2) + (y as f64 - cy).powi(2);
                data[y as usize * w + x as usize] += (led * (-d2 / (2.0 * 1.1f64.powi(2))).exp()) as f32;
            }
        }
    }
    data.iter().map(|v| v.clamp(0.0, 255.0) as u8).collect::<Vec<u8>>().into()
}

/// What one rendered frame showed of one controller.
#[derive(Debug, Clone, Copy)]
struct Shown {
    t: f64,
    position: DVec3,
    orientation: DQuat,
    /// Drawn as tracked (following, or holding the last place briefly).
    measured: bool,
    /// Following the measured estimate.
    following: bool,
    truth: Isometry,
    /// The stand-in position given for the frame.
    stand_in: DVec3,
    /// Whether at least 6 of its LEDs were in view at the last frame set.
    visible: bool,
}

struct Run {
    shown: [Vec<Shown>; 2],
    offset_ns: i64,
    restarts: [u64; 2],
}

/// Runs `seconds` of the scripted session through the live path; with `brisk`, both
/// controllers also make quick wrist turns (up to about 3 rad/s).
fn run(seconds: f64, config: ControllerPositionConfig, brisk: bool) -> Run {
    let session = Session { gap: (6.0, 8.5) };
    let controller = move |c: usize, t: f64| {
        let p = session.controller(c, t);
        if !brisk {
            return p;
        }
        let k = c as f64;
        let wrist = exp_so3(DVec3::new(0.35 * (4.4 * t + k).sin(), 0.25 * (9.0 * t + 2.0 * k).sin(), 0.3 * (6.0 * t + 1.0).cos()));
        Isometry::new((p.rotation * wrist).normalize(), p.translation)
    };
    let calibration = sim::headset_calibration();
    let rig = sim::rig();
    let models = [sim::left_model(), sim::right_model()];
    let mut core = ControllerPositionCore::new(&calibration, config).expect("rig");
    let mut renders = [ControllerRender::default(), ControllerRender::default()];
    let mut rng = Rng::new(21);
    let noise = ObservationNoise::default();
    // Every input, by host arrival time (a sequence number keeps the order stable).
    let mut events: BTreeMap<(u64, u64), ControllerInput> = BTreeMap::new();
    let mut seq = 0u64;
    let mut push = |events: &mut BTreeMap<(u64, u64), ControllerInput>, at: u64, input: ControllerInput| {
        seq += 1;
        events.insert((at, seq), input);
    };
    for hand in [Hand::Left, Hand::Right] {
        push(&mut events, host(0.0), ControllerInput::Started(hand, Box::new(calibration_of(&models[hand.index()]))));
    }
    // Headset clock observations (1 per ms) and head tracker outputs (every 2 ms, 2 ms late).
    let mut t = 0.0;
    while t < seconds + 0.2 {
        push(&mut events, host(t) + 150_000, ControllerInput::Clock { device_ns: sensor(t) as u64, host_ns: host(t) + 150_000 });
        if ((t * 1000.0).round() as i64) % 2 == 0 {
            let head = session.head(t);
            let velocity = (session.head(t + 1e-3).translation - session.head(t - 1e-3).translation) / 2e-3;
            push(
                &mut events,
                host(t + 0.002),
                ControllerInput::Head(HeadSample {
                    time_ns: sensor(t),
                    orientation: Some(head.rotation),
                    position: Some(head.translation),
                    velocity,
                    velocity_sigma: 0.01,
                    position_sigma: 0.003,
                    time_offset_ns: 0,
                    resets: 0,
                    coasting: false,
                }),
            );
        }
        t += 0.001;
    }
    // Controller samples at 200 per second on their own clocks, read in bursts of one to
    // three samples (5 to 15 ms apart) with 4 to 12 ms of delay.
    for (c, model) in models.iter().enumerate() {
        let hand = if c == 0 { Hand::Left } else { Hand::Right };
        let traj = |t: f64| controller(c, t);
        let bias = DVec3::new(0.01, -0.006, 0.004) * if c == 0 { 1.0 } else { -1.0 };
        let mut batch = Vec::new();
        let mut k = 0;
        loop {
            let t = k as f64 * 0.005;
            if t > seconds + 0.2 {
                break;
            }
            let mut s = sim::imu_sample(&traj, model.accelerometer, t, device(t));
            s.gyro += (bias + rng.gaussian3() * 0.015).as_vec3();
            s.accel += (rng.gaussian3() * 0.15).as_vec3();
            batch.push(s);
            k += 1;
            if batch.len() >= 3 || rng.uniform() < 0.3 {
                // Every 2 s the Bluetooth stream stalls for 70 ms: what was sent meanwhile
                // arrives at once at the end.
                let phase = t.rem_euclid(2.0);
                let delay = if (1.0..1.07).contains(&phase) { 1.07 - phase + MIN_DELAY } else { MIN_DELAY + rng.range(0.0, 0.008) };
                push(&mut events, host(t + delay), ControllerInput::Motion { hand, samples: std::mem::take(&mut batch), host_ns: host(t + delay) });
            }
        }
    }
    // Camera frame sets: 30 per second, delivered 18 ms after the exposure midpoint.
    let mut visible = [false; 2];
    let mut visible_at: BTreeMap<u64, [bool; 2]> = BTreeMap::new();
    let mut k = 0;
    loop {
        let t = 0.05 + k as f64 / 30.0;
        if t > seconds {
            break;
        }
        let head = session.head(t);
        let poses: Vec<Option<Isometry>> = (0..2).map(|c| Some(head.inverse().mul(&controller(c, t)))).collect();
        let (blobs, truth) = sim::observe(&rig, &models, &poses, &noise, &mut rng);
        let seen = |c: usize| truth.iter().flatten().filter(|b| matches!(b, sim::BlobTruth::Led { controller, .. } if *controller == c)).count();
        let frames = blobs
            .iter()
            .enumerate()
            .map(|(i, list)| {
                let short = config.frames == ControllerFrames::Short;
                let mut f = CameraFrame::new(image(list, &mut rng, short), 0, 640, 640, 480);
                f.camera = rig.cameras[i].calibration_index;
                f.kind = if short { CameraFrameKind::ControllerTracking } else { CameraFrameKind::RoomTracking };
                f.sequence = k;
                f.sensor_exposure_midpoint_ns = Some(sensor(t) as u64);
                f.host_exposure_midpoint_ns = host(t);
                f
            })
            .collect();
        let delivered = host(t + 0.018);
        visible_at.insert(delivered, [seen(0) >= 6, seen(1) >= 6]);
        push(&mut events, delivered, ControllerInput::Frames(FrameSet { sequence: k, host_delivered_ns: delivered, frames }, Instant::now()));
        k += 1;
    }
    // The render loop at 90 Hz.
    let mut out: [Vec<Shown>; 2] = [Vec::new(), Vec::new()];
    let placeholder = PlaceholderPosition::default();
    let mut frame = 0;
    loop {
        let t = 0.1 + frame as f64 / 90.0;
        if t > seconds {
            break;
        }
        frame += 1;
        let now = host(t);
        while let Some(entry) = events.first_entry() {
            if entry.key().0 > now {
                break;
            }
            let ((at, _), input) = entry.remove_entry();
            if let Some(v) = visible_at.get(&at) {
                visible = *v;
            }
            core.input(input);
            core.step(Instant::now());
        }
        let Some(head_sample) = core.head() else { continue };
        let photon = t + 0.025;
        let head = session.head(photon);
        let published = core.published();
        for c in 0..2 {
            let truth = controller(c, photon);
            let hand = if c == 0 { Hand::Left } else { Hand::Right };
            let stand_in = placeholder.position(Some(hand), &head.to_pose(), truth.rotation.as_quat()).as_dvec3();
            let frame = RenderFrame {
                photon_ns: sensor(photon),
                time: photon,
                psi: 0.0,
                head_render: head.translation,
                stand_in,
                stand_in_orientation: truth.rotation,
            };
            let drawn = renders[c].update(&published[c], &head_sample, &frame, core.config());
            let (position, orientation, measured, following) =
                drawn.map_or((stand_in, truth.rotation, false, false), |d| (d.position, d.orientation, d.measured, d.following));
            out[c].push(Shown { t: photon, position, orientation, measured, following, truth, stand_in, visible: visible[c] });
        }
    }
    let stats = core.stats();
    Run { shown: out, offset_ns: stats.time_offset_ns, restarts: [stats.hands[0].restarts, stats.hands[1].restarts] }
}

fn percentile(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p).round() as usize]
}

#[test]
fn the_live_path_draws_both_controllers_where_they_are_smoothly_through_loss_and_reacquisition() {
    let mut config = ControllerPositionConfig {
        frames: ControllerFrames::Room,
        time_offset_ns: -(MIN_DELAY * 1e9) as i64,
        estimate_time_offset: false,
        search_thread: false,
        ..odyssey_settings()
    };
    // The first implementation (search inline) and the default (search behind the
    // frames, which re-acquires a frame or more later: it may miss a few more frames).
    // The shares allow for the 0.6 s of steady tracking (and 8 LEDs) a controller needs
    // before it is drawn at its measured place again after a loss
    // (`SmoothingConfig::stable_after`, `follow_min_leds`; they were 0.3 s and no LED
    // count until a game session's log showed hands flickering to and from the stand-in):
    // the right controller, lowered out of view and brought back, is drawn at its
    // stand-in or held place for those first frames back.
    for (mode, share) in [(codebrix_hmd_constellation::tracker::SearchMode::Inline, 0.91), (codebrix_hmd_constellation::tracker::SearchMode::Deferred, 0.89)] {
        config.tracker.search_mode = mode;
        eprintln!("--- search {mode:?} ---");
        check_live_path(run(12.0, config, false), share);
    }
}

fn check_live_path(r: Run, share: f64) {
    for (c, shown) in r.shown.iter().enumerate() {
        // Frames following the estimate, leaving out the first 0.6 s after each switch to
        // following (the glide from where it was drawn).
        let mut since_switch = f64::INFINITY;
        let mut settled = Vec::new();
        for w in shown.windows(2) {
            since_switch = if w[1].following && !w[0].following { 0.0 } else { since_switch + (w[1].t - w[0].t) };
            if w[1].following && w[1].t > 1.0 && since_switch > 0.6 {
                settled.push(&w[1]);
            }
        }
        let measured = settled;
        let mut errors: Vec<f64> = measured.iter().map(|s| (s.position - s.truth.translation).length()).collect();
        let mut angles: Vec<f64> = measured.iter().map(|s| s.orientation.angle_between(s.truth.rotation).to_degrees()).collect();
        // Smoothness over everything drawn (measured or not), after the start: the drawn
        // position's change between frames beyond the controller's own motion.
        let excess: Vec<(f64, f64)> = shown
            .windows(2)
            .filter(|w| w[0].t > 0.5)
            .map(|w| {
                let drawn = (w[1].position - w[0].position).length();
                let truth = (w[1].truth.translation - w[0].truth.translation).length();
                (drawn - truth, w[1].t)
            })
            .collect();
        let steps: Vec<(f64, f64)> = shown.windows(2).filter(|w| w[0].t > 0.5).map(|w| ((w[1].position - w[0].position).length(), w[1].t)).collect();
        let truth_steps: Vec<f64> = shown.windows(2).map(|w| (w[1].truth.translation - w[0].truth.translation).length()).collect();
        let largest = steps.iter().copied().fold((0.0, 0.0), |a, b| if b.0 > a.0 { b } else { a });
        let largest_excess = excess.iter().copied().fold((f64::MIN, 0.0), |a, b| if b.0 > a.0 { b } else { a });
        let visible_frames = shown.iter().filter(|s| s.visible && s.t > 1.0).count();
        let measured_when_visible = shown.iter().filter(|s| s.visible && s.t > 1.0 && s.measured).count();
        eprintln!(
            "controller {c}: measured in {} of {} frames with its LEDs in view; error (settled) median {:.1} mm, p95 {:.1} mm, max {:.1} mm; orientation median {:.2} deg, max {:.2} deg; largest drawn step {:.1} mm at {:.2} s (truth's largest {:.1} mm); largest step beyond the truth's motion {:.1} mm at {:.2} s; restarts {}",
            measured_when_visible,
            visible_frames,
            1e3 * percentile(&mut errors, 0.5),
            1e3 * percentile(&mut errors, 0.95),
            1e3 * percentile(&mut errors, 1.0),
            percentile(&mut angles, 0.5),
            percentile(&mut angles, 1.0),
            1e3 * largest.0,
            largest.1,
            1e3 * truth_steps.iter().copied().fold(0.0, f64::max),
            1e3 * largest_excess.0,
            largest_excess.1,
            r.restarts[c]
        );
        // Drawn where it is: within 5 mm in the median and 2 cm in 95 % of the frames
        // following the estimate (these include the right controller coasting on its motion
        // sensor while it is lowered out of view at up to 2.4 m/s), 2 degrees in the median.
        assert!(percentile(&mut errors, 0.5) < 0.005, "controller {c}");
        assert!(percentile(&mut errors, 0.95) < 0.02, "controller {c}");
        assert!(percentile(&mut angles, 0.5) < 2.0, "controller {c}");
        // Measured in nearly every frame in which its LEDs are in view.
        assert!(measured_when_visible as f64 >= share * visible_frames as f64, "controller {c}");
        // Never a jump: between two frames the drawn position moves at most by the
        // controller's own motion plus the bounded correction (at most the faster rate of
        // a re-acquisition, 0.8 m/s, or 0.1 m/s plus half the controller's speed) and 6 mm
        // (the estimate's own motion against the truth's: a filter that has just re-acquired
        // the controller knows its velocity poorly), through the loss of the right controller, the
        // glide to the stand-in and back, and its re-acquisition.
        let smoothing = codebrix_hmd_tracking::controller_position::SmoothingConfig::default();
        for w in shown.windows(2).filter(|w| w[0].t > 0.5) {
            let dt = w[1].t - w[0].t;
            // What was followed moved by the truth's motion, or the stand-in's.
            let truth = (w[1].truth.translation - w[0].truth.translation).length();
            let stand_in = (w[1].stand_in - w[0].stand_in).length();
            let motion = truth.max(stand_in);
            let bound = motion + smoothing.settle_speed.max(smoothing.speed + smoothing.speed_per_speed * truth / dt) * dt + 0.006;
            let drawn = (w[1].position - w[0].position).length();
            assert!(drawn <= bound, "controller {c} at {:.2} s: drawn step {drawn} > bound {bound}", w[1].t);
        }
    }
    // The right controller: measured before the gap; once out of view it coasts, then its
    // last place is held (`SmoothingConfig::hold`, 1.5 s), then it glides to the stand-in
    // (not drawn as tracked); measured again soon after it is back in view.
    let right = &r.shown[1];
    let unseen = right.iter().find(|s| s.t > 6.0 && !s.visible).map(|s| s.t).expect("leaves the view");
    let striped = right.iter().find(|s| s.t > unseen && !s.measured).map(|s| s.t).expect("given up");
    eprintln!("right controller out of view at {unseen:.2} s, drawn as a stand-in from {striped:.2} s");
    let smoothing = codebrix_hmd_tracking::controller_position::SmoothingConfig::default();
    assert!(striped - unseen < 0.5 + smoothing.hold + 0.2, "{striped} - {unseen}");
    assert!(right.iter().filter(|s| (striped..8.0).contains(&s.t)).all(|s| !s.measured));
    let back_in_view = right.iter().find(|s| s.t > 8.0 && s.visible).map(|s| s.t).expect("back in view");
    let measured_again = right.iter().find(|s| s.t > 8.0 && s.measured).map(|s| s.t).expect("re-acquired");
    eprintln!("right controller back in view at {back_in_view:.2} s, measured again at {measured_again:.2} s");
    // (Drawn at its measured place only after `SmoothingConfig::stable_after` of stable
    // tracking: the hysteresis that keeps a flickering lock from making it jump back and
    // forth.)
    assert!(measured_again - back_in_view < 0.35 + smoothing.stable_after, "{measured_again} - {back_in_view}");
}

#[test]
fn the_time_offset_is_found_online_and_left_alone_without_information() {
    // Slow motion carries no timing information: the estimate must not wander.
    let config = ControllerPositionConfig { time_offset_ns: -2_000_000, estimate_time_offset: true, search_thread: false,
        ..odyssey_settings() };
    let r = run(16.0, config, false);
    eprintln!("time offset after 16 s of slow motion: {:+.2} ms (started at -2 ms)", r.offset_ns as f64 / 1e6);
    assert!((r.offset_ns + 2_000_000).abs() <= 2_000_000);
    // Quick wrist turns: from 4 ms off (no correction at all) to within 2.5 ms of the
    // truth (-4 ms) in 20 s, having moved at least 1.5 ms towards it (the estimator's
    // resolution is about 2 ms with 1 degree of optical noise).
    let config = ControllerPositionConfig { time_offset_ns: 0, estimate_time_offset: true, search_thread: false,
        ..odyssey_settings() };
    let r = run(20.0, config, true);
    eprintln!("time offset after 20 s: {:+.2} ms (truth {:+.2} ms)", r.offset_ns as f64 / 1e6, -MIN_DELAY * 1e3);
    assert!((r.offset_ns as f64 / 1e6 + MIN_DELAY * 1e3).abs() < 2.5);
    assert!(r.offset_ns <= -1_500_000);
    // And the controllers were drawn the whole time.
    assert!(r.shown.iter().all(|s| s.iter().filter(|x| x.measured).count() > 1000));
    let _ = Vec3::ZERO;
}

#[test]
fn short_frames_with_their_stricter_acceptance_track_as_well() {
    // The same session seen in short-exposure controller frames: dark images, dimmer
    // LEDs (the brightness loop's target), the short-frame blob detector and the
    // stricter acceptance (five LEDs, and seven or two thirds of those in view, with a
    // root mean square error below sqrt(3) px for a new lock; four LEDs and sqrt(2) px
    // while following: `SearchConfig::short_exposure`).
    let config = ControllerPositionConfig {
        frames: ControllerFrames::Short,
        time_offset_ns: -(MIN_DELAY * 1e9) as i64,
        estimate_time_offset: false,
        search_thread: false,
        ..odyssey_settings()
    };
    let r = run(8.0, config, false);
    for (c, shown) in r.shown.iter().enumerate() {
        let mut errors: Vec<f64> = shown.iter().filter(|s| s.following && s.t > 1.5).map(|s| (s.position - s.truth.translation).length()).collect();
        let visible = shown.iter().filter(|s| s.visible && s.t > 1.0).count();
        let measured = shown.iter().filter(|s| s.visible && s.t > 1.0 && s.measured).count();
        eprintln!("short frames, controller {c}: measured in {measured} of {visible} frames in view; median error {:.1} mm", 1e3 * percentile(&mut errors, 0.5));
        assert!(!errors.is_empty() && percentile(&mut errors, 0.5) < 0.005, "controller {c}");
        assert!(measured as f64 >= 0.9 * visible as f64, "controller {c}");
    }
}
