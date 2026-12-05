//! Finding a controller among the blobs of one frame: following it from a
//! predicted pose ([`track`]) or searching from scratch with its motion
//! sensor's tilt ([`search`]), and both controllers at once
//! ([`solve_frame`]).
//!
//! Called by [`crate::tracker`] once per frame set (inline, or the fast path plus
//! [`crate::tracker::run_search`] behind the frames), with the blobs of every rig camera
//! ([`FrameBlobs`]), each controller's [`LedModel`] and a [`ControllerPrior`] built from
//! its motion sensor and filter. All poses here are head-from-controller; the tracker
//! turns them into world poses.
//!
//! # Search
//!
//! Every pair of nearby blobs in one camera is tried against every pair of
//! nearby LEDs of the model ([`two_point_known_vertical`]); each solution
//! (heading and position) is checked for a plausible distance and LEDs
//! facing the camera, then scored by how many LEDs that face a camera land
//! near an unclaimed blob, in every camera (in ray space, so the lens model
//! is not evaluated in the inner loop). The best few distinct hypotheses
//! are matched to blobs in pixels, refined with a tilt prior, matched again
//! more tightly and refined again; the one with most matched LEDs (then
//! the smallest error) wins if it has enough LEDs, a small error and a tilt
//! close to its hypothesis' tilt (for a two-point hypothesis that is the motion
//! sensor's), and no clearly different pose fits about as well (the ambiguity rule of
//! [`SearchConfig::ambiguity_margin`]). The error must also pass a chi-square test
//! with the blob noise of real LEDs ([`SearchConfig::search_sigma_px`]),
//! leaving out the worst LED of every six. OBSERVED on room-frame recordings: a fit of
//! the model to bright spots of the room matched five or six of them, but with errors of
//! 1.5 to 2 pixels at every one, where real LEDs give a few tenths.
//!
//! The deep search ([`SearchDepth::Deep`]) adds P3P hypotheses
//! ([`p3p_hypotheses`]): three blobs against three neighbouring LEDs, solved
//! without the tilt, so it still works while hard acceleration spoils the motion
//! sensor's gravity direction (a P3P hypothesis need only be within
//! [`SearchConfig::p3p_max_tilt`] of the sensor's tilt, and its refinement is held to
//! the hypothesis' own tilt, not the sensor's).
//!
//! Which numbers come from where: the short-exposure acceptance bars of
//! [`SearchConfig::short_exposure`] follow descriptions of the reference trackers
//! (see there); the shape of the P3P search follows descriptions of Monado's
//! correspondence search (THIRD-PARTY-NOTICES.txt, 1.19). The two-point search, the
//! scoring, the visibility and ambiguity rules and the chi-square error test are this
//! project's own (same section), apart from the ring self-occlusion test that the
//! visibility uses, which is ported (see [`crate::model`]).
//!
//! # Tracking
//!
//! From a predicted pose the LEDs facing a camera are projected and matched
//! to the nearest unclaimed blob within a gate, the pose is refined with
//! the predicted rotation as a prior, the LEDs are matched again within the
//! tighter search gate and the pose is refined once more.

use glam::{DQuat, DVec3};

use crate::blobs::Blob;
use crate::geometry::{Isometry, log_so3, split_tilt_heading};
use crate::model::LedModel;
use crate::rig::CameraRig;
use crate::solver::{Correspondence, Refined, RotationPrior, refine_pose, two_point_known_vertical};

/// The blobs of one frame set, per rig camera, with their rays.
#[derive(Debug, Clone, Default)]
pub struct FrameBlobs {
    /// Per rig camera: the blobs.
    pub blobs: Vec<Vec<Blob>>,
    /// Per rig camera and blob: the unit ray (camera frame), if the lens
    /// model covers the blob.
    pub rays: Vec<Vec<Option<DVec3>>>,
    /// Per rig camera and blob: pixels per radian of the lens there.
    pub pixels_per_radian: Vec<Vec<f64>>,
}

impl FrameBlobs {
    /// Prepares the blobs of every rig camera (`blobs[i]` belongs to rig
    /// camera `i`; missing cameras have none).
    pub fn new(rig: &CameraRig, mut blobs: Vec<Vec<Blob>>) -> Self {
        blobs.resize(rig.cameras.len(), Vec::new());
        let mut rays = Vec::with_capacity(blobs.len());
        let mut ppr = Vec::with_capacity(blobs.len());
        for (camera, list) in rig.cameras.iter().zip(&blobs) {
            rays.push(list.iter().map(|b| camera.unproject(b.centre)).collect());
            // (300 px per radian: a chosen stand-in where the lens model gives no value,
            // which happens where it cannot unproject the pixel or its right-hand neighbour,
            // at the edge of its range.)
            ppr.push(list.iter().map(|b| camera.pixels_per_radian(b.centre).unwrap_or(300.0)).collect());
        }
        Self { blobs, rays, pixels_per_radian: ppr }
    }

    /// Number of blobs over all cameras.
    pub fn len(&self) -> usize {
        self.blobs.iter().map(Vec::len).sum()
    }

    /// Whether there are no blobs.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// A claim table (all unclaimed) of the right shape.
    pub fn no_claims(&self) -> Vec<Vec<bool>> {
        self.blobs.iter().map(|b| vec![false; b.len()]).collect()
    }
}

/// A blob matched to an LED.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LedMatch {
    /// Rig camera index.
    pub camera: usize,
    /// LED index.
    pub led: usize,
    /// Blob index in that camera's list.
    pub blob: usize,
    /// Distance between the projected LED and the blob, pixels.
    pub error_px: f64,
}

/// How a pose was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SolveMethod {
    /// Followed from a predicted pose.
    Tracked,
    /// Found by the search.
    Searched,
}

/// A controller pose found in one frame set.
#[derive(Debug, Clone, PartialEq)]
pub struct PoseSolution {
    /// Head-from-controller pose.
    pub pose: Isometry,
    /// Pose covariance (rotation vector on the left, head frame; then
    /// translation), 6 x 6, scaled by the observed error.
    pub covariance: crate::geometry::Matrix,
    /// The matched LEDs.
    pub matches: Vec<LedMatch>,
    /// Root mean square reprojection error, pixels.
    pub rms_px: f64,
    /// How it was found.
    pub method: SolveMethod,
    /// Hypotheses scored (search only).
    pub hypotheses: usize,
    /// LEDs that face a camera squarely and project inside its image but
    /// were not matched (a measure of how much of the model is missing).
    pub unmatched_facing: usize,
    /// Whether the matched blobs fit the model as real LEDs do: the refined
    /// pose's errors pass the chi-square test of [`errors_pass_test`].
    pub consistent: bool,
}

/// Settings of the search and of tracking.
///
/// Provenance: the defaults were chosen during development, not derived from a
/// measurement, unless the field says otherwise (the tests of this crate check the
/// whole against simulations); [`SearchConfig::short_exposure`] gives the source of its
/// acceptance bars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SearchConfig {
    /// Gate for matching LEDs to blobs after refinement, pixels.
    pub gate_px: f64,
    /// Gate for matching from a predicted pose, pixels.
    pub track_gate_px: f64,
    /// Gate for scoring hypotheses, pixels.
    pub score_gate_px: f64,
    /// Fewest matched LEDs for a pose found by the search.
    pub min_matches: usize,
    /// Fewest matched LEDs for a pose followed from a prediction.
    pub min_track_matches: usize,
    /// Least cosine between an LED's normal and the direction to the
    /// camera for the LED to count as visible.
    pub min_facing: f64,
    /// Cosine above which a visible LED is expected to be seen.
    pub expected_facing: f64,
    /// Largest pixel distance between the two blobs of a search pair.
    pub max_pair_px: f64,
    /// Nearest blobs paired with each blob.
    pub blob_neighbours: usize,
    /// Nearest LEDs paired with each LED.
    pub led_neighbours: usize,
    /// Plausible distance of the controller from a camera, metres.
    pub min_distance: f64,
    /// Plausible distance of the controller from a camera, metres (a
    /// controller held in the hand is within arm's reach). Only hypotheses of the search
    /// from scratch are held to it; a controller once found is followed farther, up to
    /// the tracker's `TrackerConfig::max_reach` (1.2 m from the head).
    pub max_distance: f64,
    /// Largest accepted root mean square error, pixels.
    pub max_rms_px: f64,
    /// Largest accepted root mean square error of a pose found by the
    /// search, pixels (stricter: a cold start has no prior to lean on).
    pub max_search_rms_px: f64,
    /// Standard deviation of a blob position, pixels.
    pub sigma_px: f64,
    /// Standard deviation of the motion sensor's tilt, radians.
    pub sigma_tilt: f64,
    /// Standard deviation of a predicted heading, radians.
    pub sigma_heading: f64,
    /// Largest accepted difference between the solved tilt and the motion
    /// sensor's, radians.
    pub max_tilt_error: f64,
    /// Largest accepted rotation away from a prediction when tracking,
    /// radians (the cap: with a known prediction uncertainty the limit is
    /// [`SearchConfig::track_rotation_sigmas`] times it, at least
    /// [`SearchConfig::min_track_rotation`]).
    pub max_track_rotation: f64,
    /// The rotation limit when tracking, in standard deviations of the
    /// predicted orientation ([`ControllerPrior::rotation_sigma`]).
    pub track_rotation_sigmas: f64,
    /// Standard deviation of a real LED blob's centre, pixels, for the
    /// chi-square test of a search result's error (CHOSEN, 0.7, from a measurement: on
    /// the room frames of an early recording with LEDs tracked in room frames, which
    /// recording is no longer known, the median error of the poses followed with 4 to 12
    /// LEDs was 0.15 to 0.55 px, 90 % below 0.75 px; the worst LED of every six, which
    /// may be two merged into one blob, is left out of the test).
    pub search_sigma_px: f64,
    /// The standard normal quantile of that test (3.09: 99.9 %).
    pub search_gate_z: f64,
    /// The smallest rotation limit when tracking, radians.
    pub min_track_rotation: f64,
    /// Largest accepted distance from a prediction when tracking, metres.
    pub max_track_shift: f64,
    /// Distinct hypotheses refined per search.
    pub refined_hypotheses: usize,
    /// Least fraction of the LEDs expected to be seen (facing a camera at
    /// least [`SearchConfig::expected_facing`] inside its image) that must
    /// be matched, for a pose found by the search: a pose fitted to a few
    /// bright spots of the room predicts many LEDs where there are none.
    pub min_seen_fraction: f64,
    /// The same for a pose followed from a prediction.
    pub min_track_seen_fraction: f64,
    /// A pose found by the search with at least this many matched LEDs passes
    /// without the seen-fraction test ("seven LEDs, or two thirds of those in
    /// view"; `usize::MAX`: never).
    pub enough_matches: usize,
    /// A search result is rejected as ambiguous when a clearly different
    /// pose (more than 10 degrees or 3 cm away) fits about as well (root
    /// mean square error at most 1.5 times the winner's) and matches more
    /// than the winner's LED count minus this margin. Only the best-ranked such pose
    /// among the refined hypotheses is compared.
    pub ambiguity_margin: usize,
    /// The deep search's P3P hypotheses: largest tilt between a hypothesis and the
    /// motion sensor's, radians (chosen, 25 degrees; wider than
    /// [`SearchConfig::max_tilt_error`]: P3P does not need the tilt, so it still works
    /// while hard acceleration spoils it). The refinement of a P3P hypothesis is then
    /// held to [`SearchConfig::max_tilt_error`] of the HYPOTHESIS' tilt, not of the
    /// motion sensor's, so this limit is the only tilt test against the sensor a P3P
    /// result meets in the search (the tracker's own tilt test,
    /// `TrackerConfig::sensor_tilt_below_leds`, still applies to few-LED poses). The
    /// heading test of a P3P hypothesis is widened by this angle too.
    pub p3p_max_tilt: f64,
    /// The shallow search pairs each blob with this many nearest blobs ...
    pub shallow_blob_neighbours: usize,
    /// ... and each LED with this many nearest LEDs.
    pub shallow_led_neighbours: usize,
    /// The deep search's P3P triples: nearest blobs and LEDs combined with each anchor.
    pub p3p_neighbours: usize,
}

impl SearchConfig {
    /// The stricter acceptance for short-exposure controller frames (sharp, isolated
    /// LED images): a new lock needs at least five LEDs and either seven or two thirds
    /// of those in view, with a mean square error below 3 px^2; a followed pose needs
    /// four LEDs and below 2 px^2.
    ///
    /// Origin: the 3 px^2 and 2 px^2 bars, "more than six" LEDs and "two thirds of
    /// the expected LEDs" for a cold lock are the reference trackers' rules as they were
    /// described to this project for Jan Schmidt's Monado branch (THIRD-PARTY-NOTICES.txt
    /// 1.20; its pose_metrics.c was not read here) and Jan Schmidt's blog; "at least
    /// five" is Monado main's version of the same rule. Four (never three) while
    /// following is this project's choice; the reference allows three with a good prior.
    /// Everything not set here is [`SearchConfig::default`]'s.
    pub fn short_exposure() -> Self {
        Self {
            min_matches: 5,
            min_track_matches: 4,
            enough_matches: 7,
            min_seen_fraction: 2.0 / 3.0,
            max_search_rms_px: 3f64.sqrt(),
            max_rms_px: 2f64.sqrt(),
            ..Self::default()
        }
    }
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            gate_px: 5.0,
            track_gate_px: 12.0,
            score_gate_px: 6.0,
            min_matches: 5,
            min_track_matches: 4,
            min_facing: 0.1,
            expected_facing: 0.6,
            max_pair_px: 120.0,
            blob_neighbours: 5,
            led_neighbours: 5,
            min_distance: 0.12,
            max_distance: 1.0,
            max_rms_px: 2.5,
            max_search_rms_px: 2.0,
            sigma_px: 1.0,
            sigma_tilt: 3f64.to_radians(),
            sigma_heading: 5f64.to_radians(),
            max_tilt_error: 10f64.to_radians(),
            max_track_rotation: 15f64.to_radians(),
            track_rotation_sigmas: 5.0,
            search_sigma_px: 0.7,
            search_gate_z: 3.09,
            min_track_rotation: 4f64.to_radians(),
            max_track_shift: 0.12,
            refined_hypotheses: 6,
            ambiguity_margin: 1,
            min_seen_fraction: 0.6,
            min_track_seen_fraction: 0.4,
            enough_matches: usize::MAX,
            p3p_max_tilt: 25f64.to_radians(),
            shallow_blob_neighbours: 5,
            shallow_led_neighbours: 5,
            p3p_neighbours: 4,
        }
    }
}

/// What is known about a controller before a frame is examined.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControllerPrior {
    /// World-from-controller rotation from the motion sensor (world +Y up;
    /// its heading may differ from the head tracker's world by an unknown
    /// angle unless `heading_window` is given).
    pub world_from_controller: DQuat,
    /// When set, the heading of `world_from_controller` is trusted to within this many
    /// radians (the tracker sets it from the fusion filter's orientation, a recent
    /// heading offset or the heading reference's gate); otherwise any heading.
    pub heading_window: Option<f64>,
    /// A predicted head-from-controller pose, for tracking.
    pub predicted: Option<Isometry>,
    /// Standard deviation of the predicted orientation, radians, when known
    /// (from the fusion filter: the gyroscope carries it accurately from frame
    /// to frame). Tracking then accepts only rotations within a few of these
    /// from the prediction, and uses it for the heading prior: although the ring's
    /// LEDs are irregularly spaced (1 to 19 degrees apart), a fit turned by one or two
    /// LED spacings (10 to 20 degrees) can match almost as many blobs as the right one.
    pub rotation_sigma: Option<f64>,
}

/// Matches the LEDs that face a camera (and that the ring does not hide) to the nearest
/// unclaimed blobs within `gate_px` (closest pairs first; each blob at most once, each
/// LED at most once per camera, so an LED seen by both cameras gives two matches).
pub fn associate(
    rig: &CameraRig,
    model: &LedModel,
    pose: &Isometry,
    blobs: &FrameBlobs,
    claims: &[Vec<bool>],
    gate_px: f64,
    min_facing: f64,
) -> Vec<LedMatch> {
    let mut candidates: Vec<LedMatch> = Vec::new();
    let controller_from_head = pose.inverse();
    for (c, camera) in rig.cameras.iter().enumerate() {
        let list = &blobs.blobs[c];
        if list.is_empty() {
            continue;
        }
        let viewpoint = controller_from_head.transform_point(camera.head_from_camera.translation);
        let camera_from_head = camera.head_from_camera.inverse();
        for led in 0..model.leds.len() {
            if !model.visible(led, viewpoint, min_facing) {
                continue;
            }
            let p = camera_from_head.transform_point(pose.transform_point(model.leds[led].position));
            let Some(pixel) = camera.project(p) else { continue };
            for (b, blob) in list.iter().enumerate() {
                if claims[c][b] {
                    continue;
                }
                let error_px = (blob.centre - pixel).length();
                if error_px <= gate_px {
                    candidates.push(LedMatch { camera: c, led, blob: b, error_px });
                }
            }
        }
    }
    candidates.sort_by(|a, b| a.error_px.total_cmp(&b.error_px));
    let mut used_led = vec![false; model.leds.len() * rig.cameras.len()];
    let mut used_blob: Vec<Vec<bool>> = blobs.blobs.iter().map(|b| vec![false; b.len()]).collect();
    let mut matches = Vec::new();
    for m in candidates {
        let key = m.camera * model.leds.len() + m.led;
        if used_led[key] || used_blob[m.camera][m.blob] {
            continue;
        }
        used_led[key] = true;
        used_blob[m.camera][m.blob] = true;
        matches.push(m);
    }
    matches
}

/// Outward-facing LEDs that face a camera at least `expected_facing` and
/// project inside its image (with a margin) but are not among `matches`
/// (inward-facing LEDs are left out: the ring's rim often hides them).
pub fn unmatched_facing(rig: &CameraRig, model: &LedModel, pose: &Isometry, matches: &[LedMatch], expected_facing: f64) -> usize {
    let controller_from_head = pose.inverse();
    let mut count = 0;
    for (c, camera) in rig.cameras.iter().enumerate() {
        let viewpoint = controller_from_head.transform_point(camera.head_from_camera.translation);
        let camera_from_head = camera.head_from_camera.inverse();
        for led in 0..model.leds.len() {
            if model.inward[led] || model.facing(led, viewpoint) < expected_facing {
                continue;
            }
            let p = camera_from_head.transform_point(pose.transform_point(model.leds[led].position));
            let Some(pixel) = camera.project(p) else { continue };
            if camera.in_image(pixel, 4.0) && !matches.iter().any(|m| m.camera == c && m.led == led) {
                count += 1;
            }
        }
    }
    count
}

fn correspondences(blobs: &FrameBlobs, matches: &[LedMatch], sigma_px: f64) -> Vec<Correspondence> {
    matches
        .iter()
        .map(|m| Correspondence { camera: m.camera, led: m.led, pixel: blobs.blobs[m.camera][m.blob].centre, sigma: sigma_px })
        .collect()
}

/// Up in the head frame for a world-from-head rotation.
fn up_in_head(world_from_head: DQuat) -> DVec3 {
    world_from_head.inverse() * DVec3::Y
}

/// Refines from `start`, matches again within the final gate and refines
/// again; returns the solution if it passes the checks.
#[allow(clippy::too_many_arguments)]
fn polish(
    rig: &CameraRig,
    model: &LedModel,
    blobs: &FrameBlobs,
    claims: &[Vec<bool>],
    start: Isometry,
    first_gate: f64,
    prior: &RotationPrior,
    config: &SearchConfig,
    min_matches: usize,
    method: SolveMethod,
) -> Option<PoseSolution> {
    let mut matches = associate(rig, model, &start, blobs, claims, first_gate, config.min_facing);
    if matches.len() < 3 {
        return None;
    }
    let mut refined: Option<Refined> = None;
    let mut pose = start;
    for _ in 0..3 {
        let obs = correspondences(blobs, &matches, config.sigma_px);
        let r = refine_pose(rig, model, &obs, Some(prior), pose, 10)?;
        pose = r.pose;
        refined = Some(r);
        let again = associate(rig, model, &pose, blobs, claims, config.gate_px, config.min_facing);
        let same = again.len() == matches.len()
            && again.iter().all(|a| matches.iter().any(|m| m.camera == a.camera && m.led == a.led && m.blob == a.blob));
        matches = again;
        if same || matches.len() < 3 {
            break;
        }
        refined = None;
    }
    if matches.len() < min_matches.max(3) {
        return None;
    }
    let refined = match refined {
        Some(r) => r,
        None => refine_pose(rig, model, &correspondences(blobs, &matches, config.sigma_px), Some(prior), pose, 10)?,
    };
    let max_rms = match method {
        SolveMethod::Searched => config.max_search_rms_px,
        SolveMethod::Tracked => config.max_rms_px,
    };
    if refined.rms_px > max_rms {
        return None;
    }
    // The tilt must agree with the motion sensor's.
    let e = log_so3(refined.pose.rotation * prior.rotation.inverse());
    let (tilt, _) = split_tilt_heading(e, prior.up);
    if tilt > config.max_tilt_error {
        return None;
    }
    // Errors of the final matches against the final pose.
    for m in &mut matches {
        if let Some(px) = crate::solver::project_led(rig, model, &refined.pose, m.camera, m.led) {
            m.error_px = (px - blobs.blobs[m.camera][m.blob].centre).length();
        }
    }
    let scale = (refined.rms_px / config.sigma_px).max(1.0).powi(2);
    let mut covariance = refined.covariance.clone();
    for v in &mut covariance.data {
        *v *= scale;
    }
    let unmatched = unmatched_facing(rig, model, &refined.pose, &matches, config.expected_facing);
    let min_fraction = match method {
        SolveMethod::Searched => config.min_seen_fraction,
        SolveMethod::Tracked => config.min_track_seen_fraction,
    };
    let enough = method == SolveMethod::Searched && matches.len() >= config.enough_matches;
    if !enough && (matches.len() as f64) < min_fraction * (matches.len() + unmatched) as f64 {
        return None;
    }
    // (With the motion sensor's tilt as a prior: without it a 6-parameter fit to five or
    // six spots absorbs most of their misfit, and the test loses its power where it is
    // needed. A tilt a degree or two off raises the errors of a correct fit somewhat.)
    let consistent = errors_pass_test(&refined.errors_px, config);
    Some(PoseSolution {
        pose: refined.pose,
        covariance,
        matches,
        rms_px: refined.rms_px,
        method,
        hypotheses: 0,
        unmatched_facing: unmatched,
        consistent,
    })
}

/// Follows a controller from a predicted head-from-controller pose (with
/// the standard deviation of its rotation, when known).
#[allow(clippy::too_many_arguments)]
pub fn track(
    rig: &CameraRig,
    model: &LedModel,
    blobs: &FrameBlobs,
    claims: &[Vec<bool>],
    predicted: Isometry,
    rotation_sigma: Option<f64>,
    world_from_head: DQuat,
    config: &SearchConfig,
) -> Option<PoseSolution> {
    let sigma_heading = rotation_sigma.map_or(config.sigma_heading, |s| s.max(1f64.to_radians()).min(config.sigma_heading));
    let max_rotation = rotation_sigma.map_or(config.max_track_rotation, |s| {
        (config.track_rotation_sigmas * s).clamp(config.min_track_rotation, config.max_track_rotation)
    });
    let prior = RotationPrior {
        rotation: predicted.rotation,
        up: up_in_head(world_from_head),
        sigma_tilt: config.sigma_tilt,
        sigma_heading,
    };
    let solution = polish(
        rig,
        model,
        blobs,
        claims,
        predicted,
        config.track_gate_px,
        &prior,
        config,
        config.min_track_matches,
        SolveMethod::Tracked,
    )?;
    let rotation = log_so3(solution.pose.rotation * predicted.rotation.inverse()).length();
    let shift = (solution.pose.translation - predicted.translation).length();
    (rotation <= max_rotation && shift <= config.max_track_shift).then_some(solution)
}

/// Follows a controller from blobs labelled as its LEDs in earlier frames (labels
/// carried by [`crate::blob_track`]): the pose is fitted to those blobs from `start`,
/// with the motion sensor's tilt as a prior, then every visible LED is matched and the
/// pose refined as when tracking. With `strict` (the controller is not followed: this
/// is a new lock) the acceptance is the search's (more LEDs, a smaller error, the error
/// test); otherwise tracking's. Needs at least four labelled blobs.
#[allow(clippy::too_many_arguments)]
pub fn follow_labels(
    rig: &CameraRig,
    model: &LedModel,
    blobs: &FrameBlobs,
    claims: &[Vec<bool>],
    labelled: &[(usize, usize, usize)],
    start: Isometry,
    prior: &ControllerPrior,
    world_from_head: DQuat,
    config: &SearchConfig,
    strict: bool,
) -> Option<PoseSolution> {
    let observations: Vec<Correspondence> = labelled
        .iter()
        .filter(|&&(c, b, led)| !claims[c][b] && led < model.leds.len())
        .map(|&(c, b, led)| Correspondence { camera: c, led, pixel: blobs.blobs[c][b].centre, sigma: config.sigma_px })
        .collect();
    if observations.len() < 4 {
        return None;
    }
    let up = up_in_head(world_from_head);
    // The motion sensor's tilt; the heading from the start pose (the labels fix it).
    let sensor = world_from_head.inverse() * prior.world_from_controller;
    let e = log_so3(start.rotation * sensor.inverse());
    let (_, heading) = split_tilt_heading(e, up);
    let rotation = (DQuat::from_axis_angle(up, heading) * sensor).normalize();
    let rotation_prior = RotationPrior { rotation, up, sigma_tilt: config.sigma_tilt, sigma_heading: config.sigma_heading * 4.0 };
    let fitted = refine_pose(rig, model, &observations, Some(&rotation_prior), Isometry::new(rotation, start.translation), 15)?;
    if fitted.rms_px > 3.0 * config.max_rms_px {
        return None;
    }
    let method = if strict { SolveMethod::Searched } else { SolveMethod::Tracked };
    let min_matches = if strict { config.min_matches } else { config.min_track_matches };
    let mut s = polish(rig, model, blobs, claims, fitted.pose, config.gate_px, &rotation_prior, config, min_matches, method)?;
    if strict && !s.consistent {
        return None;
    }
    s.method = method;
    Some(s)
}

/// Per camera: (camera, LED) expected to be seen, and (camera, blob) not explained.
pub type Census = (Vec<(usize, usize)>, Vec<(usize, usize)>);

/// What one accepted pose says about the LEDs and blobs (for finding dead LEDs and
/// light sources on the controller that its model lacks): per camera the LEDs that
/// should be seen (facing it at least `expected_facing`, not hidden by the ring, inside
/// the image), and the blobs inside the area the pose's LEDs project to (their bounding
/// box plus 10 pixels) that no LED was matched to.
pub fn census(
    rig: &CameraRig,
    model: &LedModel,
    pose: &Isometry,
    blobs: &FrameBlobs,
    matches: &[LedMatch],
    expected_facing: f64,
) -> Census {
    let controller_from_head = pose.inverse();
    let mut expected = Vec::new();
    let mut unexplained = Vec::new();
    for (c, camera) in rig.cameras.iter().enumerate() {
        let viewpoint = controller_from_head.transform_point(camera.head_from_camera.translation);
        let camera_from_head = camera.head_from_camera.inverse();
        let mut lo = glam::DVec2::splat(f64::INFINITY);
        let mut hi = glam::DVec2::splat(f64::NEG_INFINITY);
        for led in 0..model.leds.len() {
            let p = camera_from_head.transform_point(pose.transform_point(model.leds[led].position));
            let Some(px) = camera.project(p) else { continue };
            lo = lo.min(px);
            hi = hi.max(px);
            if model.visible(led, viewpoint, expected_facing) && camera.in_image(px, 4.0) {
                expected.push((c, led));
            }
        }
        if lo.x > hi.x {
            continue;
        }
        let (lo, hi) = (lo - glam::DVec2::splat(10.0), hi + glam::DVec2::splat(10.0));
        for (b, blob) in blobs.blobs[c].iter().enumerate() {
            let inside = blob.centre.x >= lo.x && blob.centre.y >= lo.y && blob.centre.x <= hi.x && blob.centre.y <= hi.y;
            if inside && !matches.iter().any(|m| m.camera == c && m.blob == b) {
                unexplained.push((c, b));
            }
        }
    }
    (expected, unexplained)
}

/// A scored hypothesis.
#[derive(Debug, Clone, Copy)]
pub struct Hypothesis {
    pose: Isometry,
    score: usize,
    error: f64,
}

/// Counts LEDs facing a camera that land within the score gate of an
/// unclaimed blob (ray space), and sums their angular errors in pixels. Each blob counts
/// for one LED only, however many blobs a camera has ([`UsedBlobs`]: a 64-bit mask, and a
/// list beside it for blob 64 onwards). (The mask alone used to stop at blob 64, so in a
/// frame with more blobs one blob could count for several LEDs and inflate a wrong pose's
/// score; short controller frames hold far fewer, room frames can hold more.)
fn score(rig: &CameraRig, model: &LedModel, pose: &Isometry, blobs: &FrameBlobs, claims: &[Vec<bool>], config: &SearchConfig) -> (usize, f64) {
    let controller_from_head = pose.inverse();
    let (mut count, mut error) = (0usize, 0.0f64);
    for (c, camera) in rig.cameras.iter().enumerate() {
        let rays = &blobs.rays[c];
        if rays.is_empty() {
            continue;
        }
        let viewpoint = controller_from_head.transform_point(camera.head_from_camera.translation);
        let camera_from_head = camera.head_from_camera.inverse();
        let camera_from_controller = camera_from_head.mul(pose);
        let mut used = UsedBlobs::new(rays.len());
        for (led, l) in model.leds.iter().enumerate() {
            if !model.visible(led, viewpoint, config.min_facing) {
                continue;
            }
            let p = camera_from_controller.transform_point(l.position);
            if p.z >= 0.0 {
                continue;
            }
            let dir = p.normalize();
            let mut best: Option<(usize, f64)> = None;
            for (b, ray) in rays.iter().enumerate() {
                let Some(ray) = ray else { continue };
                if claims[c][b] || used.contains(b) {
                    continue;
                }
                let angle_px = dir.dot(*ray).clamp(-1.0, 1.0).acos() * blobs.pixels_per_radian[c][b];
                if angle_px <= config.score_gate_px && best.is_none_or(|(_, e)| angle_px < e) {
                    best = Some((b, angle_px));
                }
            }
            if let Some((b, e)) = best {
                used.insert(b);
                count += 1;
                error += e;
            }
        }
    }
    (count, error)
}

/// The blobs of one camera already counted by [`score`]: a bit mask for the first 64 (no
/// allocation for the usual frame) and a list of flags for the rest, made only when a camera
/// has more blobs.
struct UsedBlobs {
    low: u64,
    high: Vec<bool>,
}

impl UsedBlobs {
    fn new(blobs: usize) -> Self {
        Self { low: 0, high: if blobs > 64 { vec![false; blobs - 64] } else { Vec::new() } }
    }

    fn contains(&self, b: usize) -> bool {
        if b < 64 { self.low & (1 << b) != 0 } else { self.high.get(b - 64).copied().unwrap_or(false) }
    }

    fn insert(&mut self, b: usize) {
        if b < 64 {
            self.low |= 1 << b;
        } else if let Some(flag) = self.high.get_mut(b - 64) {
            *flag = true;
        }
    }
}

/// Searches for a controller from scratch, with the tilt (and, with a
/// heading window, the heading) from its motion sensor.
pub fn search(
    rig: &CameraRig,
    model: &LedModel,
    blobs: &FrameBlobs,
    claims: &[Vec<bool>],
    prior: &ControllerPrior,
    world_from_head: DQuat,
    config: &SearchConfig,
) -> Option<PoseSolution> {
    let (best, hypotheses) = two_point_hypotheses(rig, model, blobs, claims, prior, world_from_head, config);
    choose(rig, model, blobs, claims, prior, world_from_head, config, &best, hypotheses)
}

/// How much a search tries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SearchDepth {
    /// Two-point hypotheses with the motion sensor's tilt over the nearest blobs and LEDs
    /// ([`SearchConfig::shallow_blob_neighbours`], [`SearchConfig::shallow_led_neighbours`]:
    /// by default the same as the plain [`search`]).
    Shallow,
    /// Two-point hypotheses over more LED neighbours (at least 8) and P3P hypotheses
    /// ([`p3p_hypotheses`]).
    Deep,
}

/// A search of the given depth (see [`SearchDepth`]).
#[allow(clippy::too_many_arguments)]
pub fn search_depth(
    rig: &CameraRig,
    model: &LedModel,
    blobs: &FrameBlobs,
    claims: &[Vec<bool>],
    prior: &ControllerPrior,
    world_from_head: DQuat,
    config: &SearchConfig,
    depth: SearchDepth,
) -> Option<PoseSolution> {
    match depth {
        SearchDepth::Shallow => {
            let c = SearchConfig {
                blob_neighbours: config.shallow_blob_neighbours.min(config.blob_neighbours),
                led_neighbours: config.shallow_led_neighbours.min(config.led_neighbours),
                ..*config
            };
            search(rig, model, blobs, claims, prior, world_from_head, &c)
        }
        SearchDepth::Deep => {
            // More LED neighbours than the first search, and P3P hypotheses besides.
            let wide = SearchConfig { led_neighbours: config.led_neighbours.max(8), ..*config };
            let (mut best, mut n) = two_point_hypotheses(rig, model, blobs, claims, prior, world_from_head, &wide);
            let (more, m) = p3p_hypotheses(rig, model, blobs, claims, prior, world_from_head, config);
            for h in more {
                insert_hypothesis(&mut best, h, config.refined_hypotheses);
            }
            n += m;
            choose(rig, model, blobs, claims, prior, world_from_head, config, &best, n)
        }
    }
}

/// A search from scratch with P3P hypotheses only (see [`p3p_hypotheses`]).
pub fn search_p3p(
    rig: &CameraRig,
    model: &LedModel,
    blobs: &FrameBlobs,
    claims: &[Vec<bool>],
    prior: &ControllerPrior,
    world_from_head: DQuat,
    config: &SearchConfig,
) -> Option<PoseSolution> {
    let (best, n) = p3p_hypotheses(rig, model, blobs, claims, prior, world_from_head, config);
    choose(rig, model, blobs, claims, prior, world_from_head, config, &best, n)
}

/// P3P hypotheses, after the reference correspondence search: in each camera every
/// unclaimed blob with two of its [`SearchConfig::p3p_neighbours`] nearest blobs, against
/// every LED with two of its nearest LEDs (both orders), solved by Lambda Twist
/// ([`crate::p3p`]); a solution is kept when it is at a plausible distance, its tilt is
/// within [`SearchConfig::p3p_max_tilt`] of the motion sensor's (and its heading within
/// the prior's window plus that same angle, if the prior has a window), the three LEDs
/// face the camera, and a fourth LED (the anchor's nearest other neighbour that faces
/// the camera, if there is one) lands near an unclaimed blob; it is then scored as the
/// two-point hypotheses are. Returns the best few and the number solved.
pub fn p3p_hypotheses(
    rig: &CameraRig,
    model: &LedModel,
    blobs: &FrameBlobs,
    claims: &[Vec<bool>],
    prior: &ControllerPrior,
    world_from_head: DQuat,
    config: &SearchConfig,
) -> (Vec<Hypothesis>, usize) {
    let up_world = DVec3::Y;
    let prior_up = prior.world_from_controller.inverse() * up_world;
    let mut best: Vec<Hypothesis> = Vec::new();
    let mut solved = 0usize;
    let k = config.p3p_neighbours.max(2);
    for (c, camera) in rig.cameras.iter().enumerate() {
        let list = &blobs.blobs[c];
        let rays = &blobs.rays[c];
        let head_from_camera = camera.head_from_camera;
        for i in 0..list.len() {
            if claims[c][i] || rays[i].is_none() {
                continue;
            }
            let mut partners: Vec<(f64, usize)> = (0..list.len())
                .filter(|&j| j != i && !claims[c][j] && rays[j].is_some())
                .map(|j| ((list[j].centre - list[i].centre).length(), j))
                .filter(|&(d, _)| d <= config.max_pair_px && d > 1.0)
                .collect();
            partners.sort_by(|a, b| a.0.total_cmp(&b.0));
            partners.truncate(k);
            for (pj, &(_, j)) in partners.iter().enumerate() {
                for &(_, l) in &partners[pj + 1..] {
                    let r = [rays[i].expect("checked"), rays[j].expect("checked"), rays[l].expect("checked")];
                    for a in 0..model.leds.len() {
                        let near = &model.neighbours[a];
                        for (nb, &b) in near.iter().take(k).enumerate() {
                            for &cc in near.iter().take(k).skip(nb + 1) {
                                for (b2, c2) in [(b, cc), (cc, b)] {
                                    let points = [model.leds[a].position, model.leds[b2].position, model.leds[c2].position];
                                    for sol in &crate::p3p::p3p(r, points) {
                                        solved += 1;
                                        let camera_from_model = sol.camera_from_model();
                                        let pose = head_from_camera.mul(&camera_from_model);
                                        let distance = camera_from_model.translation.length();
                                        if distance < config.min_distance || distance > config.max_distance {
                                            continue;
                                        }
                                        let world_rotation = world_from_head * pose.rotation;
                                        let up = world_rotation.inverse() * up_world;
                                        if up.angle_between(prior_up) > config.p3p_max_tilt {
                                            continue;
                                        }
                                        if let Some(window) = prior.heading_window {
                                            let e = log_so3(world_rotation * prior.world_from_controller.inverse());
                                            if split_tilt_heading(e, up_world).1.abs() > window + config.p3p_max_tilt {
                                                continue;
                                            }
                                        }
                                        let viewpoint = pose.inverse().transform_point(head_from_camera.translation);
                                        if [a, b2, c2].iter().any(|&n| !model.visible(n, viewpoint, config.min_facing)) {
                                            continue;
                                        }
                                        // The fourth LED.
                                        let fourth = near.iter().copied().find(|&n| n != b2 && n != c2 && model.visible(n, viewpoint, config.min_facing));
                                        if let Some(d) = fourth {
                                            let p = camera_from_model.transform_point(model.leds[d].position);
                                            let Some(px) = camera.project(p) else { continue };
                                            let gate = config.score_gate_px;
                                            if !list.iter().enumerate().any(|(n, bl)| !claims[c][n] && (bl.centre - px).length() <= gate) {
                                                continue;
                                            }
                                        }
                                        let (count, error) = score(rig, model, &pose, blobs, claims, config);
                                        if count < config.min_matches.min(3) {
                                            continue;
                                        }
                                        insert_hypothesis(&mut best, Hypothesis { pose, score: count, error }, config.refined_hypotheses);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    (best, solved)
}

/// The two-point hypotheses of [`search`]: the best few and the number solved.
fn two_point_hypotheses(
    rig: &CameraRig,
    model: &LedModel,
    blobs: &FrameBlobs,
    claims: &[Vec<bool>],
    prior: &ControllerPrior,
    world_from_head: DQuat,
    config: &SearchConfig,
) -> (Vec<Hypothesis>, usize) {
    let head_from_world = world_from_head.inverse();
    let y: Vec<DVec3> = model.leds.iter().map(|l| prior.world_from_controller * l.position).collect();
    let mut best: Vec<Hypothesis> = Vec::new();
    let mut hypotheses = 0usize;
    for (c, camera) in rig.cameras.iter().enumerate() {
        let list = &blobs.blobs[c];
        let world_from_camera = world_from_head * camera.head_from_camera.rotation;
        let centre_head = camera.head_from_camera.translation;
        let rays: Vec<Option<DVec3>> = blobs.rays[c].iter().map(|r| r.map(|r| world_from_camera * r)).collect();
        for i in 0..list.len() {
            if claims[c][i] || rays[i].is_none() {
                continue;
            }
            // Nearest unclaimed blobs within the pair distance.
            let mut partners: Vec<(f64, usize)> = (0..list.len())
                .filter(|&j| j != i && !claims[c][j] && rays[j].is_some())
                .map(|j| ((list[j].centre - list[i].centre).length(), j))
                .filter(|&(d, _)| d <= config.max_pair_px && d > 1.0)
                .collect();
            partners.sort_by(|a, b| a.0.total_cmp(&b.0));
            partners.truncate(config.blob_neighbours);
            let d1 = rays[i].expect("checked");
            for &(_, j) in &partners {
                let d2 = rays[j].expect("checked");
                for a in 0..model.leds.len() {
                    for &b in model.neighbours[a].iter().take(config.led_neighbours) {
                        for (psi, t) in two_point_known_vertical(d1, d2, y[a], y[b]) {
                            hypotheses += 1;
                            if let Some(window) = prior.heading_window {
                                let wrapped = (psi + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
                                if wrapped.abs() > window {
                                    continue;
                                }
                            }
                            let distance = t.length();
                            if distance < config.min_distance || distance > config.max_distance {
                                continue;
                            }
                            let world_from_controller = DQuat::from_rotation_y(psi) * prior.world_from_controller;
                            let pose = Isometry::new(
                                (head_from_world * world_from_controller).normalize(),
                                centre_head + head_from_world * t,
                            );
                            let viewpoint = pose.inverse().transform_point(centre_head);
                            if model.facing(a, viewpoint) < config.min_facing || model.facing(b, viewpoint) < config.min_facing {
                                continue;
                            }
                            let (count, error) = score(rig, model, &pose, blobs, claims, config);
                            if count < config.min_matches.min(3) {
                                continue;
                            }
                            insert_hypothesis(&mut best, Hypothesis { pose, score: count, error }, config.refined_hypotheses);
                        }
                    }
                }
            }
        }
    }
    (best, hypotheses)
}

/// The search's second half: refines the best hypotheses and picks the winner (or none
/// when the winner fails the error test or a clearly different pose fits about as well).
#[allow(clippy::too_many_arguments)]
fn choose(
    rig: &CameraRig,
    model: &LedModel,
    blobs: &FrameBlobs,
    claims: &[Vec<bool>],
    prior: &ControllerPrior,
    world_from_head: DQuat,
    config: &SearchConfig,
    best: &[Hypothesis],
    hypotheses: usize,
) -> Option<PoseSolution> {
    let up = up_in_head(world_from_head);
    let mut solutions: Vec<PoseSolution> = Vec::new();
    for h in best {
        let prior_rotation = RotationPrior {
            rotation: h.pose.rotation,
            up,
            sigma_tilt: config.sigma_tilt,
            sigma_heading: if prior.heading_window.is_some() { config.sigma_heading * 4.0 } else { f64::INFINITY },
        };
        // The rotation prior is the hypothesis' own rotation. For a two-point
        // hypothesis that is the motion sensor's orientation turned to the hypothesis'
        // heading, so the tilt prior is the sensor's; for a P3P hypothesis it is the
        // P3P rotation (within `p3p_max_tilt` of the sensor's tilt), and `polish`'s
        // tilt test then compares with that, not with the sensor.
        let Some(solution) = polish(rig, model, blobs, claims, h.pose, config.score_gate_px, &prior_rotation, config, config.min_matches, SolveMethod::Searched) else {
            continue;
        };
        solutions.push(solution);
    }
    solutions.sort_by(|a, b| b.matches.len().cmp(&a.matches.len()).then(a.rms_px.total_cmp(&b.rms_px)));
    let mut winner = solutions.first()?.clone();
    if !winner.consistent {
        return None;
    }
    // Ambiguity: a clearly different pose that explains almost as many
    // LEDs (a ring turned by one LED, or mirrored) means the frame cannot
    // decide; wait for a better one. KNOWN LIMIT, kept as it is (the tracking was
    // confirmed on the headset with it): only the FIRST clearly different solution in
    // rank order is compared with the winner, not every rival; a lower-ranked rival that
    // would also qualify is not looked at.
    let rival = solutions[1..].iter().find(|s| {
        log_so3(s.pose.rotation * winner.pose.rotation.inverse()).length() > 10f64.to_radians()
            || (s.pose.translation - winner.pose.translation).length() > 0.03
    });
    if let Some(rival) = rival
        && rival.matches.len() + config.ambiguity_margin > winner.matches.len()
        && rival.rms_px <= 1.5 * winner.rms_px
    {
        return None;
    }
    winner.hypotheses = hypotheses;
    Some(winner)
}

/// The chi-square test of a fit's reprojection errors (pixels, one per LED), trimmed:
/// the worst LED of every six is left out (a blob of two merged LEDs or a stray spot
/// spoils single LEDs; a fit to a pattern of the room spoils them all; with 5 or fewer
/// every LED counts): 2 (N - N/6) residuals, 6 pose parameters, blob noise
/// [`SearchConfig::search_sigma_px`], quantile [`SearchConfig::search_gate_z`]. Search
/// results and new locks from labelled blobs must pass it, and so must the poses that
/// start or confirm an acquisition (see [`crate::tracker`]); its outcome is
/// [`PoseSolution::consistent`].
pub fn errors_pass_test(errors_px: &[f64], config: &SearchConfig) -> bool {
    let mut squares: Vec<f64> = errors_px.iter().map(|e| e * e).collect();
    squares.sort_by(f64::total_cmp);
    squares.truncate(squares.len() - squares.len() / 6);
    let dof = (2.0 * squares.len() as f64 - 6.0).max(1.0);
    let chi2 = squares.iter().sum::<f64>() / config.search_sigma_px.powi(2);
    chi2 <= chi_square_quantile(dof, config.search_gate_z)
}

/// The quantile of the chi-square distribution with `dof` degrees of freedom at the
/// standard normal quantile `z` (Wilson and Hilferty's approximation).
pub fn chi_square_quantile(dof: f64, z: f64) -> f64 {
    let a = 2.0 / (9.0 * dof);
    dof * (1.0 - a + z * a.sqrt()).powi(3)
}

/// Keeps the `keep` best distinct hypotheses (more matches, then smaller
/// error); a hypothesis within 3 degrees and 1 cm of a kept one replaces it
/// only if better.
fn insert_hypothesis(best: &mut Vec<Hypothesis>, h: Hypothesis, keep: usize) {
    let better = |a: &Hypothesis, b: &Hypothesis| a.score > b.score || (a.score == b.score && a.error < b.error);
    if let Some(existing) = best.iter_mut().find(|e| {
        log_so3(e.pose.rotation * h.pose.rotation.inverse()).length() < 3f64.to_radians()
            && (e.pose.translation - h.pose.translation).length() < 0.01
    }) {
        if better(&h, existing) {
            *existing = h;
        }
    } else if best.len() < keep {
        best.push(h);
    } else if let Some(worst) = (0..best.len()).min_by(|&a, &b| {
        if better(&best[a], &best[b]) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Less
        }
    }) && better(&h, &best[worst])
    {
        best[worst] = h;
    }
}

/// Finds every controller in one frame set: those with a prediction are
/// followed first (in order of the priors), then the others are searched
/// for among the blobs nobody claimed. A tracked controller that cannot be
/// followed is searched for too (with its prior's heading window).
///
/// Returns one entry per prior: the solution, if any.
pub fn solve_frame(
    rig: &CameraRig,
    models: &[LedModel],
    blobs: &FrameBlobs,
    priors: &[Option<ControllerPrior>],
    world_from_head: DQuat,
    config: &SearchConfig,
) -> Vec<Option<PoseSolution>> {
    let mut claims = blobs.no_claims();
    let mut out: Vec<Option<PoseSolution>> = vec![None; models.len()];
    let claim = |claims: &mut Vec<Vec<bool>>, s: &PoseSolution| {
        for m in &s.matches {
            claims[m.camera][m.blob] = true;
        }
    };
    for (i, prior) in priors.iter().enumerate().take(models.len()) {
        let Some(prior) = prior else { continue };
        let Some(predicted) = prior.predicted else { continue };
        if let Some(s) = track(rig, &models[i], blobs, &claims, predicted, prior.rotation_sigma, world_from_head, config) {
            claim(&mut claims, &s);
            out[i] = Some(s);
        }
    }
    // Search for the rest; when two searches want the same blobs, the one
    // with more matches keeps them and the other searches again.
    let pending: Vec<usize> = (0..models.len()).filter(|&i| out[i].is_none() && priors.get(i).is_some_and(Option::is_some)).collect();
    let mut found: Vec<(usize, PoseSolution)> = pending
        .iter()
        .filter_map(|&i| {
            let prior = priors[i].as_ref().expect("checked");
            search(rig, &models[i], blobs, &claims, prior, world_from_head, config).map(|s| (i, s))
        })
        .collect();
    found.sort_by(|a, b| b.1.matches.len().cmp(&a.1.matches.len()).then(a.1.rms_px.total_cmp(&b.1.rms_px)));
    for (i, s) in found {
        let conflict = s.matches.iter().any(|m| claims[m.camera][m.blob]);
        if !conflict {
            claim(&mut claims, &s);
            out[i] = Some(s);
            continue;
        }
        let prior = priors[i].as_ref().expect("checked");
        if let Some(s) = search(rig, &models[i], blobs, &claims, prior, world_from_head, config) {
            claim(&mut claims, &s);
            out[i] = Some(s);
        }
    }
    out
}

#[cfg(test)]
mod score_tests {
    use super::*;
    use crate::sim;

    /// The scoring as it was, with the 64-bit mask alone (the reference for up to 64 blobs).
    fn score_with_mask_alone(rig: &CameraRig, model: &LedModel, pose: &Isometry, blobs: &FrameBlobs, claims: &[Vec<bool>], config: &SearchConfig) -> (usize, f64) {
        let controller_from_head = pose.inverse();
        let (mut count, mut error) = (0usize, 0.0f64);
        for (c, camera) in rig.cameras.iter().enumerate() {
            let rays = &blobs.rays[c];
            let viewpoint = controller_from_head.transform_point(camera.head_from_camera.translation);
            let camera_from_controller = camera.head_from_camera.inverse().mul(pose);
            let mut used = 0u64;
            for (led, l) in model.leds.iter().enumerate() {
                if !model.visible(led, viewpoint, config.min_facing) {
                    continue;
                }
                let p = camera_from_controller.transform_point(l.position);
                if p.z >= 0.0 {
                    continue;
                }
                let dir = p.normalize();
                let mut best: Option<(usize, f64)> = None;
                for (b, ray) in rays.iter().enumerate() {
                    let Some(ray) = ray else { continue };
                    if claims[c][b] || (b < 64 && used & (1 << b) != 0) {
                        continue;
                    }
                    let angle_px = dir.dot(*ray).clamp(-1.0, 1.0).acos() * blobs.pixels_per_radian[c][b];
                    if angle_px <= config.score_gate_px && best.is_none_or(|(_, e)| angle_px < e) {
                        best = Some((b, angle_px));
                    }
                }
                if let Some((b, e)) = best {
                    if b < 64 {
                        used |= 1 << b;
                    }
                    count += 1;
                    error += e;
                }
            }
        }
        (count, error)
    }

    fn pose(x: f64, y: f64, z: f64, yaw: f64) -> Isometry {
        Isometry::new(DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(0.3), DVec3::new(x, y, z))
    }

    #[test]
    fn up_to_64_blobs_the_score_is_what_the_mask_alone_gave() {
        let (rig, model) = (sim::rig(), sim::right_model());
        let mut rng = sim::Rng::new(7);
        let config = SearchConfig::default();
        for k in 0..40 {
            let truth = pose(-0.15 + 0.01 * k as f64, -0.2, -0.45, 0.1 * k as f64);
            let noise = sim::ObservationNoise { outliers: 12, ..sim::ObservationNoise::default() };
            let (blobs, _) = sim::observe(&rig, std::slice::from_ref(&model), &[Some(truth)], &noise, &mut rng);
            assert!(blobs.iter().all(|b| b.len() <= 64));
            let frame = FrameBlobs::new(&rig, blobs);
            let claims: Vec<Vec<bool>> = frame.blobs.iter().map(|b| vec![false; b.len()]).collect();
            for candidate in [truth, pose(-0.1, -0.15, -0.5, 0.05 * k as f64)] {
                let new = score(&rig, &model, &candidate, &frame, &claims, &config);
                let old = score_with_mask_alone(&rig, &model, &candidate, &frame, &claims, &config);
                assert_eq!(new.0, old.0);
                assert_eq!(new.1.to_bits(), old.1.to_bits());
            }
        }
    }

    #[test]
    fn past_64_blobs_each_blob_still_counts_once() {
        let (rig, model) = (sim::rig(), sim::right_model());
        let mut rng = sim::Rng::new(11);
        // A generous gate, so that LEDs whose own blob is missing reach a neighbour's blob.
        let config = SearchConfig { score_gate_px: 40.0, ..SearchConfig::default() };
        let truth = pose(0.0, -0.2, -0.45, 0.4);
        let noise = sim::ObservationNoise { dropout: 0.5, outliers: 0, ..sim::ObservationNoise::default() };
        let (blobs, _) = sim::observe(&rig, std::slice::from_ref(&model), &[Some(truth)], &noise, &mut rng);
        let claims_for = |f: &FrameBlobs| -> Vec<Vec<bool>> { f.blobs.iter().map(|b| vec![false; b.len()]).collect() };
        // The LED blobs first, then the same blobs behind 70 far-away ones.
        let first = FrameBlobs::new(&rig, blobs.clone());
        let padded: Vec<Vec<Blob>> = blobs
            .iter()
            .map(|list| {
                let far = Blob { centre: glam::DVec2::new(5.0, 5.0), peak: 200, background: 20.0, pixels: 7, energy: 600.0, elongation: 1.1, radius: 1.1 };
                let mut v = vec![far; 70];
                v.extend(list.iter().cloned());
                v
            })
            .collect();
        let late = FrameBlobs::new(&rig, padded);
        let (count_first, _) = score(&rig, &model, &truth, &first, &claims_for(&first), &config);
        let (count_late, _) = score(&rig, &model, &truth, &late, &claims_for(&late), &config);
        let (count_old, _) = score_with_mask_alone(&rig, &model, &truth, &late, &claims_for(&late), &config);
        let led_blobs: usize = blobs.iter().map(Vec::len).sum();
        assert!(count_first <= led_blobs, "{count_first} counted from {led_blobs} blobs");
        assert_eq!(count_late, count_first, "the blobs' place in the list changes nothing");
        assert!(count_old > count_late, "the mask alone counted blobs past 64 more than once ({count_old} against {count_late})");
    }
}
