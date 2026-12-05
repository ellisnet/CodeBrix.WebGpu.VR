//! Both controllers together: motion samples, frames and the head pose in,
//! a pose per controller out.
//!
//! The live caller is `codebrix-hmd-tracking`'s `controller_position`
//! (`ControllerPositionCore`): it feeds [`ConstellationTracker::add_imu`] with each
//! controller's calibrated motion samples (on the headset motion sensor's clock) and
//! [`ConstellationTracker::add_frame`] with each frame set's blobs and the head pose of
//! its exposure ([`crate::head::HeadTrack::at`]), strictly in time order; it runs the
//! deferred search ([`run_search`]) on a thread of its own, applies the menu button
//! alignment rule through [`ConstellationTracker::restart_tracking`] and
//! [`ConstellationTracker::set_heading_reference`], switches the search settings between
//! short and room frames ([`ConstellationTracker::set_search_config`]), and carries
//! forward, smooths and draws the filter's state ([`ConstellationTracker::filter`]).
//! Index 0 is the left controller, 1 the right one, both there and in this crate's tests.
//!
//! For every controller a [`ConstellationTracker`] keeps
//!
//! * an [`OrientationFilter`] (gyroscope plus accelerometer tilt
//!   correction, arbitrary heading) for the tilt the search needs before
//!   anything else is known and while the controller is out of view,
//! * a [`ControllerFilter`] (position, velocity, orientation, biases)
//!   once the LEDs have been seen,
//! * the heading offset between the two (so the orientation filter can
//!   stand in, heading-corrected, while the LEDs are not seen).
//!
//! Per frame set the predicted pose (while tracking or coasting) or the
//! orientation alone (otherwise) goes to [`solve_frame`]; a solution is
//! turned into a world pose with the head pose of that moment and offered
//! to the filter.
//!
//! # A heading reference
//!
//! An application that knows a controller's absolute heading by other means
//! (the wearer's tap of the MENU button, the menu button alignment rule of
//! `codebrix_hmd_tracking::controllers`) hands it in
//! ([`ConstellationTracker::set_heading_reference`]). It is then the search's
//! heading prior while the controller is not followed, and it opens a heading GATE:
//! every LED pose whose heading differs from the gate's by more than its window is
//! discarded ([`ControllerFrameReport::heading_mismatch`]). The gate's heading is the
//! tapped one until poses of [`TrackerConfig::heading_learn_leds`] or more LEDs have
//! been accepted (the live caller restarts the optical state at the tap, so these are
//! poses taken after it); from then on it is the heading those poses last showed relative
//! to the motion sensor (so that it follows the sensor's drift). Its window is
//! [`TrackerConfig::reference_window`], widened by [`TrackerConfig::reference_drift_rate`]
//! for every second since that heading was last confirmed. The gate exists because,
//! although the ring's LEDs are irregularly spaced, a wrong identification of a few of
//! them still fits, and such misfits are turned by 20 to 180 degrees (OBSERVED on a
//! room-frame recording: such misfits, mostly about a metre away, made the optical
//! heading differ from the tapped one by a median of 80 degrees once the reach limit
//! let them in).
//!
//! # Acquisition is confirmed
//!
//! A pose found while the controller is not followed (never seen, lost), or
//! one that the filter has rejected [`TrackerConfig::restart_after_rejections`]
//! times in a row, does not restart the filter at once: it starts a
//! *candidate* filter beside it, which must take
//! [`TrackerConfig::confirm_after`] further LED poses in a row (each passing
//! its gate, the candidate propagated by the motion sensor in between) within
//! [`TrackerConfig::confirm_within`] before it replaces the filter. A single
//! frame's fit to a few bright spots of the room (OBSERVED on a room-frame recording:
//! 5 or 6 "LEDs" a metre ahead at eye height, where no hand can be; simulated in this
//! crate's `tests/robustness.rs`) cannot pass this unless the room
//! keeps fitting the controller's measured motion. Only a pose whose blobs fit like
//! real LEDs ([`PoseSolution::consistent`]) may start or confirm a candidate. Poses farther from the head than
//! [`TrackerConfig::max_reach`] are discarded outright (beyond an outstretched
//! arm from the eyes).
//!
//! # States
//!
//! * [`PositionState::NotAcquired`]: never seen; position is the
//!   placeholder, not tracked.
//! * [`PositionState::Tracking`]: an LED pose was accepted within
//!   [`TrackerConfig::coast_after`] (by a confirmed filter).
//! * [`PositionState::Coasting`]: no LED pose for longer, at most
//!   [`TrackerConfig::max_coast`]: the motion sensor carries the position
//!   on (still reported as tracked, with a growing uncertainty).
//! * [`PositionState::Lost`]: out of view for longer: the position is the
//!   placeholder ([`codebrix_hmd_core::PlaceholderPosition`]), flagged as not
//!   tracked; the search runs on every frame set (with
//!   [`SearchMode::Deferred`]: on the newest frame set whenever the search behind the
//!   frames is free) until the controller is found again.
//!
//! # What a pose must pass, in order
//!
//! A solution from [`crate::search`] has already met the search's own rules (LED count,
//! error, tilt against its prior, the seen fraction, for new locks the chi-square test).
//! [`ConstellationTracker::add_frame`] then discards it, first rule first, when it lies
//! farther than [`TrackerConfig::max_reach`] from the head
//! ([`ControllerFrameReport::out_of_reach`]), when its heading is outside the heading gate
//! ([`ControllerFrameReport::heading_mismatch`]), or when it has few LEDs and its tilt
//! or heading disagrees with the controller's own motion sensor
//! ([`TrackerConfig::sensor_tilt_below_leds`], [`TrackerConfig::sensor_heading_below_leds`];
//! [`ControllerFrameReport::tilt_mismatch`]). What is left is offered to the candidate
//! filter and the filter, whose chi-square gate ([`FusionConfig::gate`]) has the last
//! word.
//!
//! The numbers in [`TrackerConfig`], [`BiasTeachingConfig`] and the filter's
//! [`FusionConfig`] were chosen during development unless the field's documentation
//! gives a measurement or a source; such a choice is marked "chosen", with the reason
//! where one is known.

use glam::{DQuat, DVec3};
use codebrix_hmd_core::{Hand, ImuSample, OrientationFilter, OrientationFilterConfig, PlaceholderPosition};

use crate::blob_track::{BlobTrackConfig, BlobTracker};
use crate::blobs::Blob;
use crate::fusion::{ControllerFilter, FusionConfig};
use crate::geometry::{Isometry, Matrix, log_so3, split_tilt_heading};
use crate::model::LedModel;
use crate::rig::CameraRig;
use crate::search::{ControllerPrior, FrameBlobs, PoseSolution, SearchConfig, SearchDepth, follow_labels, search_depth, solve_frame, track};

/// How the search from scratch runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SearchMode {
    /// In [`ConstellationTracker::add_frame`], on every frame set that needs one (a
    /// full search then delays that frame set). The default of [`TrackerConfig`].
    Inline,
    /// Behind the frames: [`ConstellationTracker::add_frame`] runs the fast path only
    /// (the predicted pose, then the blobs still labelled from earlier frames) and leaves
    /// a [`SearchRequest`] for the newest frame set that needs a search; whoever runs it
    /// ([`run_search`], on another thread in the live path) hands the result back with
    /// [`ConstellationTracker::add_search_result`], whose labels the blob tracking
    /// carries to the newest frame set, where the fast path takes them up. The search
    /// is shallow first and deep after [`TrackerConfig::deep_after`] of failures.
    Deferred,
}

/// A search to run behind the frames (see [`SearchMode::Deferred`]).
#[derive(Debug, Clone)]
pub struct SearchRequest {
    /// The frame set's time, headset motion sensor clock, nanoseconds.
    pub time_ns: i64,
    /// Its blobs.
    pub blobs: FrameBlobs,
    /// Blobs taken by the controllers followed in it.
    pub claims: Vec<Vec<bool>>,
    /// The blobs' identities ([`crate::blob_track`]).
    pub ids: Vec<Vec<u64>>,
    /// The head's pose then.
    pub world_from_head: Isometry,
    /// The controllers to search for: index, prior, depth.
    pub controllers: Vec<(usize, ControllerPrior, SearchDepth)>,
}

/// What a [`SearchRequest`] found.
#[derive(Debug, Clone)]
pub struct SearchResult {
    /// The request's frame time, nanoseconds.
    pub time_ns: i64,
    /// The request's blob identities.
    pub ids: Vec<Vec<u64>>,
    /// The head's pose then.
    pub world_from_head: Isometry,
    /// The controllers found: index, solution (blob indices of the request's frame).
    pub found: Vec<(usize, PoseSolution)>,
    /// The controllers searched, with the depth used.
    pub searched: Vec<(usize, SearchDepth)>,
    /// Time the search took, seconds.
    pub seconds: f64,
}

/// Runs a [`SearchRequest`]: every controller asked for, the one with more LEDs keeping
/// the blobs two of them want (the other searches again), as [`solve_frame`] does.
pub fn run_search(request: &SearchRequest, rig: &CameraRig, models: &[LedModel], config: &SearchConfig) -> SearchResult {
    let started = std::time::Instant::now();
    let head = request.world_from_head.rotation;
    let mut claims = request.claims.clone();
    let mut found: Vec<(usize, PoseSolution)> = request
        .controllers
        .iter()
        .filter(|(i, _, _)| *i < models.len())
        .filter_map(|(i, prior, depth)| search_depth(rig, &models[*i], &request.blobs, &claims, prior, head, config, *depth).map(|s| (*i, s)))
        .collect();
    found.sort_by(|a, b| b.1.matches.len().cmp(&a.1.matches.len()).then(a.1.rms_px.total_cmp(&b.1.rms_px)));
    let mut kept = Vec::new();
    for (i, s) in found {
        let conflict = s.matches.iter().any(|m| claims[m.camera][m.blob]);
        let s = if conflict {
            let (_, prior, depth) = request.controllers.iter().find(|c| c.0 == i).expect("asked for");
            match search_depth(rig, &models[i], &request.blobs, &claims, prior, head, config, *depth) {
                Some(s) => s,
                None => continue,
            }
        } else {
            s
        };
        for m in &s.matches {
            claims[m.camera][m.blob] = true;
        }
        kept.push((i, s));
    }
    SearchResult {
        time_ns: request.time_ns,
        ids: request.ids.clone(),
        world_from_head: request.world_from_head,
        found: kept,
        searched: request.controllers.iter().map(|c| (c.0, c.2)).collect(),
        seconds: started.elapsed().as_secs_f64(),
    }
}

/// What the fast path and the searches behind it did (see [`SearchMode::Deferred`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SearchCounters {
    /// Controller poses followed from the prediction.
    pub predicted: u64,
    /// Controller poses fitted to blobs labelled in earlier frames.
    pub labelled: u64,
    /// Search requests left (each replaces an unclaimed older one).
    pub requests: u64,
    /// Search results taken back, and the controllers found in them.
    pub results: u64,
    /// Controllers found by those searches.
    pub found: u64,
    /// Deep searches run.
    pub deep: u64,
}

/// Settings of a [`ConstellationTracker`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackerConfig {
    /// Search and tracking settings.
    pub search: SearchConfig,
    /// Filter noise model.
    pub fusion: FusionConfig,
    /// Seconds without an LED pose after which the state is coasting (chosen, 0.1 s:
    /// six controller frames at 60 a second).
    pub coast_after: f64,
    /// Seconds without an LED pose after which the position is given up (chosen,
    /// 0.5 s; OpenHMD's Rift CV1 tracker is reported to freeze the position after 500 ms
    /// without optical fixes too).
    pub max_coast: f64,
    /// Seconds after the last LED pose during which the predicted pose is
    /// used for tracking (chosen, 0.25 s).
    pub predict_for: f64,
    /// Heading window of the search once the filter has a heading, radians (chosen,
    /// 30 degrees; narrowed to four standard deviations of the filter's orientation
    /// plus 3 degrees when that is smaller).
    pub heading_window: f64,
    /// How long after the last LED fix the heading found then still narrows the search
    /// of a lost controller, seconds (afterwards every heading is tried; chosen, 1.5 s).
    pub heading_memory: f64,
    /// The heading gate's window right after the gate's heading was set or last
    /// confirmed, radians (chosen, 25 degrees): with a heading reference, LED poses
    /// whose heading differs from the gate's heading by more than the window are
    /// discarded. The gate's heading is the tapped one until poses of
    /// [`TrackerConfig::heading_learn_leds`] or more LEDs have been accepted, then the
    /// heading they showed relative to the motion sensor (so that the gate follows the
    /// sensor's drift); the window grows by [`TrackerConfig::reference_drift_rate`] per
    /// second since that heading was last confirmed (see the module documentation).
    pub reference_window: f64,
    /// Standard deviation of the head position, metres, added to an LED measurement
    /// when the [`HeadPose`] gives no standard deviation of its own
    /// ([`HeadPose::position_sigma`] 0) and its position is known (chosen, 3 mm). Note
    /// that this is larger than [`TrackerConfig::max_head_position_sigma`], which caps
    /// every other case.
    pub head_position_sigma: f64,
    /// Standard deviation of the head orientation, radians (chosen, 0.15 degrees),
    /// added to every LED measurement's rotation and, times the controller's distance,
    /// to its position.
    pub head_rotation_sigma: f64,
    /// The head position's uncertainty added to an LED measurement is at most this,
    /// metres (2 mm). It applies to a standard deviation the [`HeadPose`] gives, however
    /// large, and it is also the value used while the head position is NOT known and no
    /// standard deviation is given (so an unknown head position counts as 2 mm, less
    /// than the 3 mm of [`TrackerConfig::head_position_sigma`] for a known one). The
    /// head tracker's own standard deviation grows with its drift (and while it coasts,
    /// by decimetres within a second), but that error is common to every LED
    /// measurement and to the head the controller is drawn against (the drawn place is
    /// the measured place relative to the head): added in full, it made the LED
    /// measurements nearly weightless and the filter followed its own integration of the
    /// controller's accelerometer instead (OBSERVED on a recording of controllers held
    /// still with synchronised LEDs: the filtered position was a median 65 mm and at times
    /// 40 cm away from steady, precise LED poses). The value 2 mm itself was CHOSEN.
    pub max_head_position_sigma: f64,
    /// Rejected measurements in a row after which a candidate filter is
    /// started on the newest one (chosen, 3).
    pub restart_after_rejections: u32,
    /// Further LED poses in a row a candidate filter must accept before it
    /// replaces the filter (chosen, 2; 0 replaces the filter at once).
    pub confirm_after: u32,
    /// Time within which a candidate must be confirmed, seconds (chosen, 0.25 s).
    pub confirm_within: f64,
    /// Largest distance of a controller from the head (the eyes), metres:
    /// farther poses are discarded. OBSERVED on a room-frame recording with the wearer
    /// reaching out: followed poses reached 0.90 m and consistent fits of the
    /// outstretched arm 0.96 to 1.10 m (an earlier limit of 0.95 m rejected them); 1.2 m
    /// leaves room for that and for leaning forward, while room patterns are left to
    /// the error test and the confirmation. (The search from scratch has its own
    /// limit, [`SearchConfig::max_distance`], 1 m from a camera.)
    pub max_reach: f64,
    /// The stand-in position while not tracked.
    pub placeholder: PlaceholderPosition,
    /// How the search from scratch runs.
    pub search_mode: SearchMode,
    /// With [`SearchMode::Deferred`]: seconds of failed searches (since the controller
    /// first needed one) after which a deep search is asked for, at most every 0.25 s
    /// with shallow ones in between (chosen, 1 s, after Monado's constellation tracker,
    /// which, as described to this project, holds its deep search back until a device has
    /// gone unsolved for a second and at least ten shallow searches have failed; there is
    /// no count of failed searches here).
    pub deep_after: f64,
    /// Blob identity tracking.
    pub blob_track: BlobTrackConfig,
    /// LED poses with fewer matched LEDs than this must agree in tilt with the
    /// controller's own orientation filter (gravity-referenced by its accelerometer,
    /// independent of the LEDs) within [`TrackerConfig::max_sensor_tilt_deg`], once that
    /// filter has settled ([`TrackerConfig::sensor_settle_samples`]); others are
    /// discarded. OBSERVED in recordings with synchronised LEDs (controllers held still,
    /// and guided sessions of still and moving hands): a wrong identification of the ring
    /// by 4 to 7 LEDs fits the blobs with its tilt 11 to 24 degrees off; accepted, its
    /// tilt went into the filter, gravity was no longer cancelled (a tilt 11 to 24
    /// degrees off leaves 1.9 to 4.1 m/s^2 of it), and the filter explained the rest as
    /// an accelerometer bias of the order of metres per second squared (its size was
    /// not measured precisely), so that every later stretch without LED poses flew off
    /// (the bias is now also bounded: [`FusionConfig::max_accel_bias`]). With the
    /// controllers held still, such poses' tilt wandered between 2 and 20 degrees and lay
    /// 17 to 185 mm from many-LED poses of the same seconds. Poses of 7 LEDs or more are
    /// not tested (default 7, CHOSEN): in hard shaking the orientation filter's own tilt
    /// is off by up to 19 degrees while 7 to 20 LEDs fit correctly. Replayed offline
    /// (`hmd-tool led-eval`), limits of 6 and 8 (at 12 and 15 degrees) gave the same
    /// figures on the guided sessions; 6 kept more of the still recording's (partly
    /// wrong) tracking.
    pub sensor_tilt_below_leds: usize,
    /// See [`TrackerConfig::sensor_tilt_below_leds`], degrees (chosen, 12, near the low
    /// end of the 11 to 24 degrees by which the misidentified poses above were tilted;
    /// the offline comparison above found 12 and 15 equal).
    pub max_sensor_tilt_deg: f64,
    /// Motion samples after which the orientation filter's tilt is trusted (chosen, 600:
    /// 3 s at the controllers' 200 samples a second; the filter's accelerometer feedback,
    /// proportional gain 1, has a time constant of about a second). The orientation
    /// filter is a `codebrix_hmd_core::OrientationFilter` this tracker keeps per
    /// controller (motion sensor only, no camera in it).
    pub sensor_settle_samples: u64,
    /// LED poses with fewer matched LEDs than this must also agree in HEADING with the
    /// controller's own orientation filter, once the turn about the vertical between that
    /// filter and the world is known from recent poses of at least
    /// [`TrackerConfig::heading_learn_leds`] LEDs: within
    /// [`TrackerConfig::max_sensor_heading_deg`], or they are discarded (reported as
    /// [`ControllerFrameReport::tilt_mismatch`]). The tilt test above cannot see a ring
    /// identified turned about the vertical. MEASURED offline (`hmd-tool led-eval --csv`,
    /// the column `sensor_yaw_offset_deg`: LED pose heading minus the orientation filter's)
    /// on guided recordings of both controllers: in most of them every accepted pose lay
    /// within 5 to 16 degrees (5th to 95th percentile) of the session's own offset, poses
    /// of fewer than 8 LEDs included; in one, 122 accepted poses of the left and 312 of the
    /// right were turned by more than 45 degrees, every one of them with fewer than 8 LEDs
    /// (in its last phase, controllers lifted back from the lap, 7 LEDs per pose; the
    /// filtered estimate then sat 5 to 7 mm off the LED poses). Default 8 (CHOSEN), the
    /// same count as `follow_min_leds` of `codebrix_hmd_tracking`'s controller position
    /// smoothing.
    pub sensor_heading_below_leds: usize,
    /// See [`TrackerConfig::sensor_heading_below_leds`], degrees (chosen, 25: above the
    /// largest disagreement of correctly identified poses, 16 degrees, and below the
    /// smallest of the misidentified ones, 45).
    pub max_sensor_heading_deg: f64,
    /// Accepted poses of at least this many LEDs teach the heading offset the test of
    /// [`TrackerConfig::sensor_heading_below_leds`] uses (chosen, 10: no pose of 8 or
    /// more LEDs was turned in the recordings above).
    pub heading_learn_leds: usize,
    /// The learned heading offset is used for this long after the last pose that taught
    /// it, seconds (chosen, 20: OBSERVED, the offset drifted by up to 24 degrees over the
    /// 70 s of a guided recording, the orientation filter's gyroscope drift about the
    /// vertical, so an old value could reject good poses).
    pub sensor_heading_memory: f64,
    /// Settings of each controller's own orientation filter (motion sensor only).
    pub sensor_filter: OrientationFilterConfig,
    /// The heading gate's growth while no pose of many LEDs confirms the heading,
    /// radians per second (chosen, 0.2 degrees per second = 12 degrees a minute: above the
    /// fastest drift of the motion sensor's heading against the LED poses OBSERVED in a
    /// recorded play session, 6 to 8 degrees a minute for minutes on end). The
    /// gate of [`TrackerConfig::reference_window`] is centred on the heading the LED poses
    /// last showed relative to the motion sensor (the tapped one until then) and widened
    /// by this much per second since, up to half a turn (no gate); so it never holds the
    /// tracking hostage to a sensor heading that has drifted. (A DEAD END: a gate that
    /// fell back to the tapped heading itself 20 s after the last pose of many LEDs, with
    /// no allowance for drift. In that play session the left's sensor heading had drifted
    /// 27 to 31 degrees by then, and from minute 8 on 1812 and then 2118 LED poses a
    /// minute were refused as "heading off the tapped one" and the left was tracked 3 to
    /// 17 % of the time, in an offline replay of the session.)
    pub reference_drift_rate: f64,
    /// Teaching of the motion sensor's gyroscope bias by the LED poses (see
    /// [`BiasTeacher`]).
    pub bias_teaching: BiasTeachingConfig,
}

/// Settings of the gyroscope bias teaching ([`BiasTeacher`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiasTeachingConfig {
    /// Teach at all.
    pub enabled: bool,
    /// Fewest LEDs of a pose that may teach (chosen, 12: no pose of 8 or more LEDs was
    /// turned in the guided recordings; 12 leaves a margin and keeps the heading of each
    /// pose good to about half a degree).
    pub min_leds: usize,
    /// Largest reprojection error of a teaching pose, pixels (chosen, 0.8).
    pub max_rms_px: f64,
    /// Fastest the controller may turn during a teaching pose, rad/s (chosen, 1.0: in fast
    /// turns the orientation filter's own heading is off for a moment by the tilt
    /// feedback, and a 1 ms timing error is 0.06 degrees at this rate).
    pub max_turn_rate: f64,
    /// Shortest and longest time between the two measurements of a drift rate, seconds
    /// (chosen, 12 and 120: the heading difference of single quiet moments scatters by
    /// about 2 degrees in a recorded play session (orientation filter transients), so
    /// 12 s give the rate to about 0.15 degrees a second; beyond 120 s the bias may have
    /// changed).
    ///
    /// The four values `min_span_s`, `gain`, `max_step` and `max_total` (12 s, 0.8,
    /// 0.3 deg/s, 1.15 deg/s) replaced a first, slower choice (20 s, 0.5, 0.057, 0.57)
    /// that proved too slow in a recorded play session in which the controllers were held
    /// at the sides, out of view, most of the time: the right's sensor drifted 17 degrees
    /// a minute (its bias about the vertical needed about 0.4 deg/s of correction: the live
    /// status showed 0.405 deg/s taught in 18 steps), the slow teacher could not catch up
    /// (replayed: 40 to 60 degrees off from minute 4), the faster one kept it within 23
    /// degrees (12 in the later minutes), and on a session with the controllers mostly in
    /// view it kept both within 4 degrees instead of 10. On a third session both choices
    /// kept the drift stopped (the faster one at a 4 degrees larger constant offset taken
    /// in the first minute, around a loss of the head tracker). (Offline replays with
    /// `hmd-tool led-eval`.)
    pub min_span_s: f64,
    /// See [`min_span_s`](Self::min_span_s).
    pub max_span_s: f64,
    /// The share of a measured drift rate corrected at once (chosen, 0.8: a drift is
    /// mostly gone after two measurements, about 25 s).
    pub gain: f64,
    /// Largest correction of one measurement, rad/s (chosen, 0.3 degrees a second: the
    /// drawn heading's RATE changes by at most this, an 18 degrees a minute turn, against
    /// a drift of that size; never a jump).
    pub max_step: f64,
    /// Largest total correction, rad/s (chosen, 1.15 degrees a second = 0.02 rad/s, the
    /// size of these controllers' factory gyroscope biases (up to 0.020 rad/s per axis in
    /// the development controllers' calibrations, 0.0025 on the smallest): a bound
    /// against a run of bad measurements; 0.4 deg/s was needed in the play session
    /// described at [`min_span_s`](Self::min_span_s)).
    pub max_total: f64,
    /// A drift rate faster than this is not believed (the poses or the sensor's filter
    /// jumped), radians per second (chosen, 0.5 degrees a second).
    pub max_rate: f64,
}

impl Default for BiasTeachingConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_leds: 12,
            max_rms_px: 0.8,
            max_turn_rate: 1.0,
            min_span_s: 12.0,
            max_span_s: 120.0,
            gain: 0.8,
            max_step: 0.3f64.to_radians(),
            max_total: 0.02,
            max_rate: 0.5f64.to_radians(),
        }
    }
}

/// Teaches a controller's motion sensor its gyroscope bias about the vertical from LED
/// poses. A design decision (CHOSEN): the heading drift is removed at its cause, the
/// bias, by changing only the RATE at which the sensor's heading turns; the
/// alternative, steering the drawn heading continuously towards the LED poses, was not
/// built (the drawn heading is SET only under the menu button alignment rule, see
/// `codebrix_hmd_tracking::controllers`; the bias corrections taught here are handed to
/// the drawn heading's motion-sensor filter too, so its drift slows in the same way).
///
/// The orientation filter corrects tilt by gravity, and its integral term learns the
/// gyroscope bias about the axes that are horizontal; the part of the bias about the
/// vertical it can learn only at rest, and a controller in play is never at rest
/// (OBSERVED: no second of four recordings examined, a play session, two guided sessions
/// and one of controllers held still, had the gyroscope still: the quietest second had
/// 0.02 rad/s of motion). That part turns the sensor's heading steadily: in a 10-minute
/// play session the heading of poses of 14 or more LEDs relative to the filter's moved
/// by -35 degrees on the left in 7 minutes (then stayed), and by -23 then +31 on the
/// right (it reversed: not one constant bias). The gyroscope's scale was checked against
/// the poses (turns of more than 25 degrees in 0.25 to 0.35 s: the filter turned 1.002
/// times as far as the LEDs, median, both hands), and the factory bias and mixing matrix
/// are applied as Monado applies them (their temperature models have only constant
/// terms in these controllers' calibrations).
///
/// The teacher measures the drift RATE, never the heading: quiet poses of many LEDs give
/// the heading difference `d` (LED pose minus filter), taken in batches (at least 10
/// poses over at least 0.3 s, within 1 s; the batch's median counts, as one pose's
/// heading scatters by a few tenths of a degree); two such measurements 12 to 120 s
/// apart give the change `Δd`, and the integral `ΔV` of the world's up direction seen in
/// the controller's frame over the same time (kept from the motion samples) says along
/// which body axis a bias would have turned it: `Δd = -b · ΔV`. The least-squares bias
/// along `ΔV`, `b = -Δd ΔV / |ΔV|²`, is added to the filter's bias estimate in part
/// ([`BiasTeachingConfig::gain`]), each step and the total bounded. The heading itself is
/// never set: what has drifted stays drifted (the wearer's menu tap or hold sets it); the
/// drift stops. A step changes the drawn heading's RATE by at most
/// [`BiasTeachingConfig::max_step`], 0.3 degrees a second.
///
/// Any attitude: `ΔV` is up as seen in the controller's own frame, so a controller held
/// level (up along its +Y), hanging at the side pointing down (up along its +Z), or rolled
/// is taught the bias component that turns it about the world's vertical in THAT
/// attitude; a component it never showed is not taught (and causes no drift until the
/// attitude shows it). The sign is checked offline: on three recorded play sessions
/// every replay with teaching drifted less than without, never more; and by this
/// crate's `tests/bias_teaching.rs`, also for a controller that alternates between held
/// level and hanging down.
#[derive(Debug, Clone, Default)]
pub struct BiasTeacher {
    /// Samples of the batch being gathered: time, heading difference (unwrapped near the
    /// first), the integral of up.
    batch: Vec<(i64, f64, DVec3)>,
    /// The measurement the next rate is measured from: time, heading difference, integral.
    anchor: Option<(i64, f64, DVec3)>,
    /// The correction taught so far, rad/s (body frame).
    pub total: DVec3,
    /// Rates measured and corrections made (for the status line).
    pub steps: u32,
}

impl BiasTeacher {
    /// Takes a quiet, well-measured pose at `time_ns`: `d` the heading difference (LED
    /// pose minus orientation filter, radians), `vertical` the integral of up in the body
    /// frame so far. Returns the bias correction to add to the filter, if one is due.
    pub fn observe(&mut self, c: &BiasTeachingConfig, time_ns: i64, d: f64, vertical: DVec3) -> Option<DVec3> {
        // A batch: at least 10 poses over at least 0.3 s (a batch older than 1 s is
        // started afresh), their median (one pose's heading scatters by a few tenths of a
        // degree).
        if let Some(&(t0, d0, _)) = self.batch.first() {
            if (time_ns - t0) as f64 * 1e-9 > 1.0 {
                self.batch.clear();
            } else {
                let d = d0 + wrap_angle(d - d0);
                self.batch.push((time_ns, d, vertical));
            }
        }
        if self.batch.is_empty() {
            self.batch.push((time_ns, d, vertical));
        }
        let (t0, _, _) = self.batch[0];
        if self.batch.len() < 10 || ((time_ns - t0) as f64) * 1e-9 < 0.3 {
            return None;
        }
        let mut ds: Vec<f64> = self.batch.iter().map(|b| b.1).collect();
        ds.sort_by(f64::total_cmp);
        let mid = self.batch[self.batch.len() / 2];
        let measured = (mid.0, ds[ds.len() / 2], mid.2);
        self.batch.clear();
        let Some((ta, da, va)) = self.anchor else {
            self.anchor = Some(measured);
            return None;
        };
        let span = (measured.0 - ta) as f64 * 1e-9;
        if span < c.min_span_s {
            return None;
        }
        self.anchor = Some(measured);
        if span > c.max_span_s {
            return None;
        }
        let dd = wrap_angle(measured.1 - da);
        let dv = measured.2 - va;
        // Not believed: too fast (a jump), or the controller turned over so much that up
        // was seen along no axis for long.
        if (dd / span).abs() > c.max_rate || dv.length() < 0.5 * span {
            return None;
        }
        let step = (-dd * dv / dv.length_squared() * c.gain).clamp_length_max(c.max_step);
        let total = (self.total + step).clamp_length_max(c.max_total);
        let applied = total - self.total;
        self.total = total;
        self.steps += 1;
        Some(applied)
    }

    /// Starts measuring afresh (the filter's heading was disturbed), keeping what was
    /// taught.
    pub fn restart(&mut self) {
        self.batch.clear();
        self.anchor = None;
    }
}

impl Default for TrackerConfig {
    fn default() -> Self {
        Self {
            search: SearchConfig::default(),
            fusion: FusionConfig::default(),
            coast_after: 0.1,
            max_coast: 0.5,
            predict_for: 0.25,
            heading_window: 30f64.to_radians(),
            heading_memory: 1.5,
            reference_window: 25f64.to_radians(),
            head_position_sigma: 0.003,
            head_rotation_sigma: 0.15f64.to_radians(),
            max_head_position_sigma: 0.002,
            restart_after_rejections: 3,
            confirm_after: 2,
            confirm_within: 0.25,
            max_reach: 1.2,
            placeholder: PlaceholderPosition::default(),
            search_mode: SearchMode::Inline,
            deep_after: 1.0,
            blob_track: BlobTrackConfig::default(),
            sensor_tilt_below_leds: 7,
            max_sensor_tilt_deg: 12.0,
            sensor_settle_samples: 600,
            sensor_heading_below_leds: 8,
            max_sensor_heading_deg: 25.0,
            heading_learn_leds: 10,
            sensor_heading_memory: 20.0,
            sensor_filter: OrientationFilterConfig::default(),
            reference_drift_rate: 0.2f64.to_radians(),
            bias_teaching: BiasTeachingConfig::default(),
        }
    }
}

/// Where a controller's position estimate stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PositionState {
    /// The LEDs have not been seen yet.
    NotAcquired,
    /// LED poses arrive.
    Tracking,
    /// Briefly without LED poses; the motion sensor carries the estimate.
    Coasting,
    /// Out of view for too long; the position is a stand-in.
    Lost,
}

impl PositionState {
    /// Short name.
    pub fn name(self) -> &'static str {
        match self {
            PositionState::NotAcquired => "not-acquired",
            PositionState::Tracking => "tracking",
            PositionState::Coasting => "coasting",
            PositionState::Lost => "lost",
        }
    }
}

/// The head's pose at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadPose {
    /// World from head.
    pub world_from_head: Isometry,
    /// Whether the position is measured (otherwise the last known one or
    /// the origin: LED poses then move with the head's errors).
    pub position_known: bool,
    /// Standard deviation of the head position, metres; 0: the tracker's
    /// [`TrackerConfig::head_position_sigma`] (3 mm) while known,
    /// [`TrackerConfig::max_head_position_sigma`] (2 mm) while not. A value given here is
    /// capped at [`TrackerConfig::max_head_position_sigma`] too (see there why), so the
    /// growing uncertainty [`crate::head::HeadTrack`] hands out while the head position
    /// is unknown (from 3 cm up) reaches the LED measurements as 2 mm.
    pub position_sigma: f64,
}

/// A controller's estimate at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControllerEstimate {
    /// Orientation, world from controller.
    pub orientation: DQuat,
    /// Position of the controller frame's origin in the world (the
    /// placeholder unless `position_tracked`).
    pub position: DVec3,
    /// Whether `position` is an estimate from the LEDs (tracking or
    /// coasting) rather than a stand-in.
    pub position_tracked: bool,
    /// The state.
    pub state: PositionState,
    /// Standard deviation of the position (largest axis), metres, when
    /// tracked.
    pub position_sigma: Option<f64>,
}

/// What happened to one controller in one frame set.
#[derive(Debug, Clone, PartialEq)]
pub struct ControllerFrameReport {
    /// The LED solution, if one was found.
    pub solution: Option<PoseSolution>,
    /// Whether the filter accepted it.
    pub accepted: bool,
    /// The filter restarted (or started) on it.
    pub restarted: bool,
    /// Its normalised innovation squared, if offered.
    pub nis: Option<f64>,
    /// The state after the frame set.
    pub state: PositionState,
    /// Predicted head-from-controller pose before the frame set, if there
    /// was one.
    pub predicted: Option<Isometry>,
    /// The solution was discarded as out of reach ([`TrackerConfig::max_reach`]).
    pub out_of_reach: bool,
    /// The solution went to a candidate filter (see the module documentation).
    pub candidate: bool,
    /// A candidate filter was given up in this frame set (not confirmed).
    pub candidate_dropped: bool,
    /// The solution was discarded: its heading was off the heading reference.
    pub heading_mismatch: bool,
    /// The solution was discarded: few LEDs, and its tilt (see
    /// [`TrackerConfig::sensor_tilt_below_leds`]) or its heading (see
    /// [`TrackerConfig::sensor_heading_below_leds`]) off the motion sensor's.
    pub tilt_mismatch: bool,
    /// The solution was fitted to blobs labelled in earlier frames.
    pub from_labels: bool,
}

/// A filter on probation (see the module documentation).
#[derive(Debug, Clone)]
struct Candidate {
    filter: ControllerFilter,
    started_ns: i64,
    last_fix_ns: i64,
    accepted: u32,
}

#[derive(Debug, Clone)]
struct Track {
    model: LedModel,
    orientation: OrientationFilter,
    filter: Option<ControllerFilter>,
    candidate: Option<Candidate>,
    /// World from orientation-filter frame (about +Y), from the application.
    reference: Option<DQuat>,
    /// When the reference was first given after the last restart (nanoseconds).
    reference_since: Option<i64>,
    /// The integral over time of the world's up direction in the controller's frame (by
    /// the orientation filter), seconds: for the bias teaching.
    vertical: DVec3,
    /// The gyroscope bias teaching.
    teacher: BiasTeacher,
    /// World from orientation-filter frame: a rotation about +Y.
    heading_offset: Option<DQuat>,
    /// The heading (yaw, radians) of accepted LED poses of many LEDs minus the
    /// orientation filter's, smoothed, and when it was last taught (nanoseconds): see
    /// [`TrackerConfig::sensor_heading_below_leds`].
    led_heading_offset: Option<(f64, i64)>,
    last_fix_ns: Option<i64>,
    last_imu_ns: Option<i64>,
    rejections: u32,
    last_angular_velocity: DVec3,
    /// World-from-controller pose when its blobs were last labelled.
    label_world: Option<Isometry>,
    /// Since when a search is wanted for it (nanoseconds).
    searching_since: Option<i64>,
    /// When it was last asked for a deep search (nanoseconds).
    last_deep: Option<i64>,
}

impl Track {
    fn new(model: LedModel, sensor_filter: OrientationFilterConfig) -> Self {
        Self {
            model,
            orientation: OrientationFilter::new(sensor_filter),
            filter: None,
            candidate: None,
            reference: None,
            reference_since: None,
            vertical: DVec3::ZERO,
            teacher: BiasTeacher::default(),
            heading_offset: None,
            led_heading_offset: None,
            last_fix_ns: None,
            last_imu_ns: None,
            rejections: 0,
            last_angular_velocity: DVec3::ZERO,
            label_world: None,
            searching_since: None,
            last_deep: None,
        }
    }
}

/// Tracks the controllers of one headset.
#[derive(Debug, Clone)]
pub struct ConstellationTracker {
    rig: CameraRig,
    config: TrackerConfig,
    tracks: Vec<Track>,
    models: Vec<LedModel>,
    blob_tracker: BlobTracker,
    pending_request: Option<SearchRequest>,
    search_counters: SearchCounters,
}

impl ConstellationTracker {
    /// A tracker for controllers with the given LED models.
    pub fn new(rig: CameraRig, models: Vec<LedModel>, config: TrackerConfig) -> Self {
        let tracks = models
            .iter()
            .map(|m| Track::new(m.clone(), config.sensor_filter))
            .collect();
        let blob_tracker = BlobTracker::new(rig.cameras.len(), config.blob_track);
        Self { rig, config, tracks, models, blob_tracker, pending_request: None, search_counters: SearchCounters::default() }
    }

    /// Replaces the tracker's settings (from the next frame on), the search settings
    /// included.
    pub fn set_config(&mut self, config: TrackerConfig) {
        self.config = config;
    }

    /// The newest frame set's search request, if one is waiting (see
    /// [`SearchMode::Deferred`]).
    pub fn take_search_request(&mut self) -> Option<SearchRequest> {
        self.pending_request.take()
    }

    /// Takes a search's result: the blobs it identified are labelled (their identities
    /// carry the labels to the newest frame set; the fast path takes them up at the
    /// next one).
    pub fn add_search_result(&mut self, result: &SearchResult) {
        self.search_counters.results += 1;
        self.search_counters.deep += result.searched.iter().filter(|(_, d)| *d == SearchDepth::Deep).count() as u64;
        for (i, solution) in &result.found {
            let Some(track) = self.tracks.get_mut(*i) else { continue };
            let mapped: Vec<(usize, usize, usize)> = solution
                .matches
                .iter()
                .filter_map(|m| {
                    let id = *result.ids.get(m.camera)?.get(m.blob)?;
                    Some((m.camera, self.blob_tracker.index_of(m.camera, id)?, m.led))
                })
                .collect();
            if mapped.len() >= 4 {
                self.search_counters.found += 1;
                self.blob_tracker.set_labels(*i, &mapped, true);
                track.label_world = Some(result.world_from_head.mul(&solution.pose));
            }
        }
    }

    /// What the fast path and the searches behind it did.
    pub fn search_counters(&self) -> SearchCounters {
        self.search_counters
    }

    /// The fast path of [`SearchMode::Deferred`]: per controller the predicted pose, then
    /// its labelled blobs; a search request for the rest.
    fn fast_path(&mut self, time_ns: i64, frame: &FrameBlobs, ids: Vec<Vec<u64>>, priors: &[Option<ControllerPrior>], head: &HeadPose) -> (Vec<Option<PoseSolution>>, Vec<bool>) {
        let config = self.config.search;
        let world_from_head = head.world_from_head.rotation;
        let head_from_world = head.world_from_head.inverse();
        let mut claims = frame.no_claims();
        let n = self.models.len();
        let mut out: Vec<Option<PoseSolution>> = vec![None; n];
        let mut from_labels = vec![false; n];
        let claim = |claims: &mut Vec<Vec<bool>>, s: &PoseSolution| {
            for m in &s.matches {
                claims[m.camera][m.blob] = true;
            }
        };
        for (i, prior) in priors.iter().enumerate().take(n) {
            let Some(prior) = prior else { continue };
            let Some(predicted) = prior.predicted else { continue };
            if let Some(s) = track(&self.rig, &self.models[i], frame, &claims, predicted, prior.rotation_sigma, world_from_head, &config) {
                claim(&mut claims, &s);
                self.search_counters.predicted += 1;
                out[i] = Some(s);
            }
        }
        for (i, prior) in priors.iter().enumerate().take(n) {
            let Some(prior) = prior else { continue };
            if out[i].is_some() {
                continue;
            }
            let labelled = self.blob_tracker.labelled(i);
            // The pose the labels were set with first (a prediction that no longer finds
            // the LEDs may be what went wrong), the prediction otherwise.
            let start = self.tracks[i].label_world.map(|w| head_from_world.mul(&w)).or(prior.predicted);
            if labelled.len() >= 4
                && let Some(start) = start
                && let Some(s) = follow_labels(&self.rig, &self.models[i], frame, &claims, &labelled, start, prior, world_from_head, &config, prior.predicted.is_none())
            {
                claim(&mut claims, &s);
                self.search_counters.labelled += 1;
                from_labels[i] = true;
                out[i] = Some(s);
            }
        }
        let wanted: Vec<(usize, ControllerPrior, SearchDepth)> = priors
            .iter()
            .enumerate()
            .take(n)
            .filter(|(i, p)| p.is_some() && out[*i].is_none())
            .map(|(i, p)| {
                let track = &mut self.tracks[i];
                let since = *track.searching_since.get_or_insert(time_ns);
                // After a second of failures, deep searches, but at most every
                // 0.25 s: shallow ones in between keep re-acquisition quick.
                let failing = (time_ns - since) as f64 * 1e-9 >= self.config.deep_after;
                let deep_due = track.last_deep.is_none_or(|d| (time_ns - d) as f64 * 1e-9 >= 0.25);
                let depth = if failing && deep_due {
                    track.last_deep = Some(time_ns);
                    SearchDepth::Deep
                } else {
                    SearchDepth::Shallow
                };
                (i, p.expect("checked"), depth)
            })
            .collect();
        if !wanted.is_empty() {
            self.search_counters.requests += 1;
            self.pending_request = Some(SearchRequest { time_ns, blobs: frame.clone(), claims, ids, world_from_head: head.world_from_head, controllers: wanted });
        }
        (out, from_labels)
    }

    /// The search settings in use.
    pub fn search_config(&self) -> &crate::search::SearchConfig {
        &self.config.search
    }

    /// Replaces the search settings (from the next frame on), e.g. per kind of frame.
    pub fn set_search_config(&mut self, search: crate::search::SearchConfig) {
        self.config.search = search;
    }

    /// Replaces controller `index`'s LED model (another controller was
    /// connected for that hand) and forgets everything about it.
    pub fn set_model(&mut self, index: usize, model: LedModel) {
        self.models[index] = model.clone();
        self.tracks[index] = Track::new(model, self.config.sensor_filter);
        self.blob_tracker.clear_labels(index);
    }

    /// Forgets everything about controller `index` (it was disconnected).
    pub fn reset(&mut self, index: usize) {
        self.tracks[index] = Track::new(self.models[index].clone(), self.config.sensor_filter);
        self.blob_tracker.clear_labels(index);
    }

    /// Starts controller `index`'s optical tracking afresh while keeping its motion
    /// sensor's orientation filter (which knows nothing of the cameras): the position
    /// filter, a candidate, the heading reference and both learned heading offsets, the
    /// last fix, the search's bookkeeping and the blob labels go, and the bias teaching
    /// starts measuring afresh (keeping what it has taught). For the wearer's activation
    /// of a controller (the
    /// applications' menu tap): what was measured while it dangled from the wrist must
    /// not carry into its tracked state (`codebrix_hmd_tracking::controllers`, menu button
    /// alignment rule). Keeping the orientation filter keeps the tilt test of
    /// [`TrackerConfig::sensor_tilt_below_leds`] working at once (it needs
    /// [`TrackerConfig::sensor_settle_samples`] samples, 3 s, after a full reset).
    pub fn restart_tracking(&mut self, index: usize) {
        let track = &mut self.tracks[index];
        track.filter = None;
        track.candidate = None;
        track.reference = None;
        track.reference_since = None;
        track.teacher.restart();
        track.heading_offset = None;
        track.led_heading_offset = None;
        track.last_fix_ns = None;
        track.rejections = 0;
        track.label_world = None;
        track.searching_since = None;
        track.last_deep = None;
        self.blob_tracker.clear_labels(index);
    }

    /// The camera rig.
    pub fn rig(&self) -> &CameraRig {
        &self.rig
    }

    /// The LED models, in controller order.
    pub fn models(&self) -> &[LedModel] {
        &self.models
    }

    /// The settings.
    pub fn config(&self) -> &TrackerConfig {
        &self.config
    }

    /// Feeds a motion sample of controller `index`, its timestamp already
    /// on the headset motion sensor's clock. Samples must come in time
    /// order, interleaved with [`add_frame`](Self::add_frame) by time.
    pub fn add_imu(&mut self, index: usize, sample: &ImuSample) {
        let track = &mut self.tracks[index];
        let t = sample.timestamp_ns as i64;
        if track.last_imu_ns.is_some_and(|last| t <= last) {
            return;
        }
        let dt = track.last_imu_ns.map_or(0.0, |last| ((t - last) as f64 * 1e-9).min(0.05));
        track.last_imu_ns = Some(t);
        track.orientation.update(sample);
        if track.orientation.is_initialized() {
            track.vertical += track.orientation.orientation().inverse().as_dquat() * DVec3::Y * dt;
        }
        track.last_angular_velocity = sample.gyro.as_dvec3();
        if let Some(filter) = &mut track.filter {
            filter.add_imu(t, sample.gyro.as_dvec3(), sample.accel.as_dvec3());
        }
        if let Some(c) = &mut track.candidate {
            c.filter.add_imu(t, sample.gyro.as_dvec3(), sample.accel.as_dvec3());
        }
    }

    /// The state of controller `index` at time `time_ns`.
    pub fn state(&self, index: usize, time_ns: i64) -> PositionState {
        let track = &self.tracks[index];
        match (track.filter.as_ref(), track.last_fix_ns) {
            (Some(_), Some(fix)) => {
                let since = (time_ns - fix) as f64 * 1e-9;
                if since <= self.config.coast_after {
                    PositionState::Tracking
                } else if since <= self.config.max_coast {
                    PositionState::Coasting
                } else {
                    PositionState::Lost
                }
            }
            _ => {
                if track.last_fix_ns.is_some() {
                    PositionState::Lost
                } else {
                    PositionState::NotAcquired
                }
            }
        }
    }

    /// The orientation-filter orientation of a controller, heading-corrected
    /// into the world when the offset is known.
    fn sensor_orientation(&self, index: usize) -> Option<DQuat> {
        let track = &self.tracks[index];
        if !track.orientation.is_initialized() {
            return None;
        }
        let q = track.orientation.orientation().as_dquat().normalize();
        Some(match track.heading_offset {
            Some(offset) => (offset * q).normalize(),
            None => q,
        })
    }

    /// The estimate of controller `index` at `time_ns` (the newest state
    /// is used as is; call after feeding everything up to that time), with
    /// the placeholder position for a head at `head`.
    pub fn estimate(&self, index: usize, time_ns: i64, head: &HeadPose) -> Option<ControllerEstimate> {
        let track = &self.tracks[index];
        let state = self.state(index, time_ns);
        match (&track.filter, state) {
            (Some(filter), PositionState::Tracking | PositionState::Coasting) => {
                let mut f = filter.clone();
                f.propagate_to(time_ns);
                let pose = f.controller_pose();
                Some(ControllerEstimate {
                    orientation: pose.rotation,
                    position: pose.translation,
                    position_tracked: true,
                    state,
                    position_sigma: Some(f.position_sigma()),
                })
            }
            _ => {
                let orientation = self.sensor_orientation(index)?;
                let position = self.config.placeholder.position(
                    Some(track.model.hand),
                    &head.world_from_head.to_pose(),
                    orientation.as_quat(),
                );
                Some(ControllerEstimate {
                    orientation,
                    position: position.as_dvec3(),
                    position_tracked: false,
                    state,
                    position_sigma: None,
                })
            }
        }
    }

    /// Processes one frame set taken at `time_ns` (headset motion sensor
    /// clock): `blobs[i]` are the blobs of rig camera `i`, `head` the head
    /// pose at that moment. Returns one report per controller.
    pub fn add_frame(&mut self, time_ns: i64, blobs: Vec<Vec<Blob>>, head: &HeadPose) -> Vec<ControllerFrameReport> {
        let frame_blobs = FrameBlobs::new(&self.rig, blobs);
        let ids = self.blob_tracker.update(&frame_blobs.blobs);
        let head_from_world = head.world_from_head.inverse();
        let mut priors = Vec::with_capacity(self.tracks.len());
        let mut predictions = Vec::with_capacity(self.tracks.len());
        let mut dropped = vec![false; self.tracks.len()];
        for track in &mut self.tracks {
            // (The heading gate widens from when the reference first came: see gate_of.)
            if track.reference.is_some() && track.reference_since.is_none() {
                track.reference_since = Some(time_ns);
            }
        }
        for index in 0..self.tracks.len() {
            let state = self.state(index, time_ns);
            let config = self.config;
            let track = &mut self.tracks[index];
            if track.candidate.as_ref().is_some_and(|c| (time_ns - c.started_ns) as f64 * 1e-9 > config.confirm_within) {
                track.candidate = None;
                dropped[index] = true;
            }
            let since_fix = track.last_fix_ns.map(|f| (time_ns - f) as f64 * 1e-9);
            let mut predicted = None;
            let mut world_from_controller = None;
            let mut rotation_sigma = None;
            let sigma_of = |f: &ControllerFilter| {
                let p = (6..9).map(|i| f.covariance.get(i, i)).fold(0.0, f64::max);
                (p + config.head_rotation_sigma.powi(2)).sqrt()
            };
            if let Some(filter) = &mut track.filter {
                filter.propagate_to(time_ns);
                if state != PositionState::Lost {
                    world_from_controller = Some(filter.orientation);
                    rotation_sigma = Some(sigma_of(filter));
                }
                if since_fix.is_some_and(|s| s <= config.predict_for) {
                    predicted = Some(head_from_world.mul(&filter.controller_pose()));
                }
            }
            // A candidate is the newer hypothesis: it is followed instead.
            if let Some(c) = &mut track.candidate {
                c.filter.propagate_to(time_ns);
                world_from_controller = Some(c.filter.orientation);
                rotation_sigma = Some(sigma_of(&c.filter));
                predicted = Some(head_from_world.mul(&c.filter.controller_pose()));
            }
            // The heading offset from the last fix guides the search only for a while: if
            // that fix was wrong (a false lock), a heading window around it would keep the
            // search from ever finding the controller again.
            let offset_fresh = since_fix.is_none_or(|s| s <= config.heading_memory);
            let heading_known = world_from_controller.is_some() || (track.heading_offset.is_some() && offset_fresh);
            let orientation = world_from_controller.or_else(|| {
                if !track.orientation.is_initialized() {
                    return None;
                }
                let q = track.orientation.orientation().as_dquat().normalize();
                Some(track.heading_offset.map_or(q, |o| (o * q).normalize()))
            });
            predictions.push(predicted);
            // The heading window of a search: the filter's orientation is known
            // to a few of its standard deviations (plus a margin for the ring's
            // own fit); otherwise the configured window.
            let mut window = rotation_sigma.map_or(config.heading_window, |s| (4.0 * s + 3f64.to_radians()).min(config.heading_window));
            let mut heading_known = heading_known;
            let mut orientation = orientation;
            // Not following it: the heading reference (when given) is the prior, its window
            // widened by the drift since the heading was last confirmed.
            if world_from_controller.is_none()
                && let Some((r, w)) = Self::gate_of(track, &config, time_ns)
            {
                orientation = Some(r);
                heading_known = w < std::f64::consts::PI;
                window = w;
            }
            priors.push(orientation.map(|q| ControllerPrior {
                world_from_controller: q,
                heading_window: heading_known.then_some(window),
                predicted,
                rotation_sigma,
            }));
        }
        let (solutions, from_labels) = match self.config.search_mode {
            SearchMode::Inline => {
                (solve_frame(&self.rig, &self.models, &frame_blobs, &priors, head.world_from_head.rotation, &self.config.search), vec![false; self.models.len()])
            }
            SearchMode::Deferred => self.fast_path(time_ns, &frame_blobs, ids, &priors, head),
        };
        let mut reports = Vec::with_capacity(self.tracks.len());
        for (index, solution) in solutions.into_iter().enumerate() {
            let mut report = ControllerFrameReport {
                solution: None,
                accepted: false,
                restarted: false,
                nis: None,
                state: PositionState::NotAcquired,
                predicted: predictions[index],
                out_of_reach: false,
                candidate: false,
                candidate_dropped: dropped[index],
                heading_mismatch: false,
                tilt_mismatch: false,
                from_labels: from_labels[index],
            };
            if let Some(solution) = solution {
                // The gate's heading: the tapped one, or, once poses of many LEDs have been
                // taken since the tap, the heading they showed relative to the motion sensor
                // (learned slowly, see `led_heading_offset`). The motion sensor's heading
                // drifts (OBSERVED: the heading of LED poses relative to the orientation filter
                // moved by 13 to 24 degrees over the 70 s of a guided recording), so a gate
                // held on the tap alone would, within a minute or two, refuse every correct
                // pose.
                // The drawn heading is not touched by this (it stays the tapped one: the menu
                // button alignment rule).
                let gate = Self::gate_of(&self.tracks[index], &self.config, time_ns);
                let off_reference = gate.is_some_and(|(r, window)| {
                    let e = log_so3((head.world_from_head.rotation * solution.pose.rotation) * r.inverse());
                    split_tilt_heading(e, DVec3::Y).1.abs() > window
                });
                let world_rotation = head.world_from_head.rotation * solution.pose.rotation;
                let off_tilt = solution.matches.len() < self.config.sensor_tilt_below_leds
                    && self.settled_tilt_error(index, world_rotation).is_some_and(|e| e > self.config.max_sensor_tilt_deg.to_radians());
                let sensor_yaw = self.sensor_yaw_offset(index, world_rotation);
                let off_heading = solution.matches.len() < self.config.sensor_heading_below_leds
                    && match (sensor_yaw, self.tracks[index].led_heading_offset) {
                        (Some(yaw), Some((learned, at))) if (time_ns - at) as f64 * 1e-9 <= self.config.sensor_heading_memory => {
                            wrap_angle(yaw - learned).abs() > self.config.max_sensor_heading_deg.to_radians()
                        }
                        _ => false,
                    };
                let off_tilt = off_tilt || off_heading;
                if solution.pose.translation.length() > self.config.max_reach {
                    report.out_of_reach = true;
                } else if off_reference {
                    report.heading_mismatch = true;
                } else if off_tilt {
                    report.tilt_mismatch = true;
                } else {
                    let world = head.world_from_head.mul(&solution.pose);
                    let covariance = self.world_covariance(head, &solution);
                    let looks_like_leds = solution.consistent;
                    self.offer(index, time_ns, &world, &covariance, looks_like_leds, &mut report);
                    // The blobs of a pose the filter or a candidate took are this
                    // controller's LEDs (its other labels go).
                    if report.accepted || report.candidate {
                        let labels: Vec<(usize, usize, usize)> = solution.matches.iter().map(|m| (m.camera, m.blob, m.led)).collect();
                        self.blob_tracker.set_labels(index, &labels, true);
                        self.tracks[index].label_world = Some(world);
                    }
                    if report.accepted {
                        self.tracks[index].searching_since = None;
                        // Quiet poses of many LEDs teach the gyroscope bias (BiasTeacher).
                        let teach = self.config.bias_teaching;
                        let track = &mut self.tracks[index];
                        if teach.enabled
                            && solution.matches.len() >= teach.min_leds
                            && solution.rms_px <= teach.max_rms_px
                            && solution.consistent
                            && track.last_angular_velocity.length() <= teach.max_turn_rate
                            && let Some(yaw) = sensor_yaw
                            && let Some(delta) = track.teacher.observe(&teach, time_ns, yaw, track.vertical)
                        {
                            track.orientation.add_gyro_bias(delta.as_vec3());
                        }
                        // Many LEDs: teach the heading offset (see
                        // TrackerConfig::sensor_heading_below_leds).
                        if solution.matches.len() >= self.config.heading_learn_leds
                            && let Some(yaw) = sensor_yaw
                        {
                            let track = &mut self.tracks[index];
                            let fresh = track.led_heading_offset.filter(|(_, at)| (time_ns - at) as f64 * 1e-9 <= self.config.sensor_heading_memory);
                            track.led_heading_offset = Some(match fresh {
                                // (Chosen: 2 % per pose, a time constant of about 50 poses,
                                // under a second at 60 poses a second: slow beside a single
                                // pose, fast beside the sensor's drift.)
                                Some((old, _)) => (wrap_angle(old + 0.02 * wrap_angle(yaw - old)), time_ns),
                                None => (yaw, time_ns),
                            });
                        }
                    }
                }
                report.solution = Some(solution);
            }
            report.state = self.state(index, time_ns);
            reports.push(report);
        }
        reports
    }

    /// Offers a world pose to controller `index`'s candidate and filter. Only a pose whose
    /// blobs fit like real LEDs (`looks_like_leds`, [`PoseSolution::consistent`]) may
    /// start or confirm a candidate.
    fn offer(&mut self, index: usize, time_ns: i64, world: &Isometry, covariance: &Matrix, looks_like_leds: bool, report: &mut ControllerFrameReport) {
        let state_before = self.state(index, time_ns);
        let config = self.config;
        let track = &mut self.tracks[index];
        // 1. A candidate on probation takes it if it fits.
        if let Some(c) = &mut track.candidate
            && looks_like_leds
        {
            let outcome = c.filter.update_pose(world, covariance);
            report.nis = Some(outcome.nis);
            report.candidate = true;
            if outcome.accepted {
                c.accepted += 1;
                c.last_fix_ns = time_ns;
                if c.accepted >= config.confirm_after {
                    let c = track.candidate.take().expect("present");
                    track.filter = Some(c.filter);
                    Self::fixed(track, time_ns);
                    report.accepted = true;
                    report.restarted = true;
                }
                return;
            }
            // It does not fit the candidate: give the candidate up; the filter
            // may still take it.
            track.candidate = None;
            report.candidate_dropped = true;
            report.candidate = false;
        }
        // 2. The filter, while it follows the controller.
        if let (Some(filter), PositionState::Tracking | PositionState::Coasting) = (&mut track.filter, state_before) {
            let outcome = filter.update_pose(world, covariance);
            report.nis = Some(outcome.nis);
            if outcome.accepted {
                Self::fixed(track, time_ns);
                report.accepted = true;
                return;
            }
            track.rejections += 1;
            if track.rejections < config.restart_after_rejections {
                return;
            }
        }
        // 3. A new candidate on this pose.
        if !looks_like_leds {
            return;
        }
        let filter = match &track.filter {
            Some(f) => {
                let mut f = f.clone();
                f.restart(time_ns, world, covariance);
                f
            }
            None => {
                let mut f = ControllerFilter::new(config.fusion, track.model.accelerometer, time_ns, world, covariance, (DVec3::ZERO, DVec3::ZERO));
                f.add_imu(time_ns, track.last_angular_velocity, world.rotation.inverse() * DVec3::new(0.0, 9.80665, 0.0));
                f
            }
        };
        track.rejections = 0;
        report.candidate = true;
        if config.confirm_after == 0 {
            track.filter = Some(filter);
            Self::fixed(track, time_ns);
            report.accepted = true;
            report.restarted = true;
        } else {
            track.candidate = Some(Candidate { filter, started_ns: time_ns, last_fix_ns: time_ns, accepted: 0 });
        }
    }

    /// Bookkeeping after the filter took an LED pose: the time of the fix and
    /// the heading offset between the orientation filter and the world.
    fn fixed(track: &mut Track, time_ns: i64) {
        track.rejections = 0;
        track.last_fix_ns = Some(time_ns);
        if track.orientation.is_initialized()
            && let Some(filter) = &track.filter
        {
            let sensor = track.orientation.orientation().as_dquat().normalize();
            let delta = filter.orientation * sensor.inverse();
            let (yaw, _, _) = delta.to_euler(glam::EulerRot::YXZ);
            track.heading_offset = Some(DQuat::from_rotation_y(yaw));
        }
    }

    /// The heading gate of a track at `time_ns`: the world orientation it expects (the
    /// heading the LED poses of many LEDs last showed relative to the orientation filter,
    /// else the tapped one) and the window, widened by
    /// [`TrackerConfig::reference_drift_rate`] since that heading was last confirmed;
    /// `None` without a heading reference (no tap yet).
    fn gate_of(track: &Track, config: &TrackerConfig, time_ns: i64) -> Option<(DQuat, f64)> {
        track.reference?;
        let raw = track.orientation.is_initialized().then(|| track.orientation.orientation().as_dquat().normalize())?;
        let (centre, since) = match (track.led_heading_offset, track.reference) {
            (Some((learned, at)), _) => (DQuat::from_rotation_y(learned), at),
            (None, Some(r)) => (r, track.reference_since.unwrap_or(time_ns)),
            (None, None) => return None,
        };
        let age = ((time_ns - since) as f64 * 1e-9).max(0.0);
        let window = (config.reference_window + config.reference_drift_rate * age).min(std::f64::consts::PI);
        Some(((centre * raw).normalize(), window))
    }

    /// The gyroscope bias correction taught to controller `index`'s orientation filter so
    /// far by the LED poses (rad/s, controller frame; see [`BiasTeacher`]), and the number
    /// of corrections.
    pub fn gyro_bias_taught(&self, index: usize) -> (DVec3, u32) {
        let t = &self.tracks[index].teacher;
        (t.total, t.steps)
    }

    /// Sets (or clears) controller `index`'s heading reference: the rotation about +Y from
    /// the frame of its orientation filter ([`raw_sensor_orientation`](Self::raw_sensor_orientation))
    /// to the world. See the module documentation.
    pub fn set_heading_reference(&mut self, index: usize, reference: Option<DQuat>) {
        let track = &mut self.tracks[index];
        if reference.is_none() {
            track.reference_since = None;
        }
        track.reference = reference;
    }

    /// The orientation filter's orientation of controller `index` (its own heading,
    /// unrelated to the world's), once it has one.
    pub fn raw_sensor_orientation(&self, index: usize) -> Option<DQuat> {
        let track = &self.tracks[index];
        track.orientation.is_initialized().then(|| track.orientation.orientation().as_dquat().normalize())
    }

    /// How far the heading of a world-from-controller rotation is turned from controller
    /// `index`'s heading reference (the wearer's menu-tap heading), radians, signed; `None`
    /// without a reference.
    pub fn heading_off_reference(&self, index: usize, world_from_controller: DQuat) -> Option<f64> {
        let r = self.reference_orientation(index)?;
        Some(split_tilt_heading(log_so3(world_from_controller * r.inverse()), DVec3::Y).1)
    }

    /// The world orientation the heading reference gives controller `index` now.
    fn reference_orientation(&self, index: usize) -> Option<DQuat> {
        let r = self.tracks[index].reference?;
        Some((r * self.raw_sensor_orientation(index)?).normalize())
    }

    /// Whether controller `index` has a candidate filter on probation.
    pub fn has_candidate(&self, index: usize) -> bool {
        self.tracks[index].candidate.is_some()
    }

    /// The covariance of a solution's pose in the world (rotation vector,
    /// then position), with the head pose's own uncertainty added.
    fn world_covariance(&self, head: &HeadPose, solution: &PoseSolution) -> Matrix {
        let r = glam::DMat3::from_quat(head.world_from_head.rotation);
        let mut rot = Matrix::zeros(6, 6);
        rot.set_block3(0, 0, &r);
        rot.set_block3(3, 3, &r);
        let mut c = rot.mul(&solution.covariance).mul(&rot.transpose());
        let distance = solution.pose.translation.length();
        let head_position = match (head.position_sigma > 0.0, head.position_known) {
            (true, _) => head.position_sigma.min(self.config.max_head_position_sigma),
            (false, true) => self.config.head_position_sigma,
            (false, false) => self.config.max_head_position_sigma,
        };
        for i in 0..3 {
            c.add_at(i, i, self.config.head_rotation_sigma.powi(2));
            c.add_at(3 + i, 3 + i, head_position.powi(2) + (self.config.head_rotation_sigma * distance).powi(2));
        }
        c.symmetrise();
        c
    }

    /// The fusion filter of controller `index`, once started.
    pub fn filter(&self, index: usize) -> Option<&ControllerFilter> {
        self.tracks[index].filter.as_ref()
    }

    /// The hand of controller `index`.
    pub fn hand(&self, index: usize) -> Hand {
        self.tracks[index].model.hand
    }

    /// [`tilt_disagreement`](Self::tilt_disagreement), once the orientation filter has
    /// settled ([`TrackerConfig::sensor_settle_samples`]).
    fn settled_tilt_error(&self, index: usize, world_from_controller: DQuat) -> Option<f64> {
        let track = &self.tracks[index];
        (track.orientation.sample_count() >= self.config.sensor_settle_samples).then(|| self.tilt_disagreement(index, world_from_controller))?
    }

    /// The heading (yaw about +Y) of a world-from-controller rotation minus the orientation
    /// filter's, radians (-pi to pi), once the filter has settled.
    fn sensor_yaw_offset(&self, index: usize, world_from_controller: DQuat) -> Option<f64> {
        let track = &self.tracks[index];
        if !track.orientation.is_initialized() || track.orientation.sample_count() < self.config.sensor_settle_samples {
            return None;
        }
        let sensor = track.orientation.orientation().as_dquat().normalize();
        Some((world_from_controller * sensor.inverse()).to_euler(glam::EulerRot::YXZ).0)
    }

    /// Tilt between a world-from-controller rotation and the orientation
    /// filter's (heading ignored), radians: how well the motion sensor's
    /// tilt agrees with an optical pose.
    pub fn tilt_disagreement(&self, index: usize, world_from_controller: DQuat) -> Option<f64> {
        let track = &self.tracks[index];
        if !track.orientation.is_initialized() {
            return None;
        }
        let sensor = track.orientation.orientation().as_dquat().normalize();
        // Compare the directions of gravity in the controller frame.
        let a = world_from_controller.inverse() * DVec3::Y;
        let b = sensor.inverse() * DVec3::Y;
        Some(a.angle_between(b))
    }

    /// Angle between the filter's orientation and the heading-corrected
    /// orientation filter of controller `index`, radians (a consistency
    /// check), once both exist.
    pub fn orientation_disagreement(&self, index: usize) -> Option<f64> {
        let filter = self.tracks[index].filter.as_ref()?;
        let sensor = self.sensor_orientation(index)?;
        Some(log_so3(filter.orientation * sensor.inverse()).length())
    }
}

/// An angle wrapped into -pi to pi, radians.
fn wrap_angle(a: f64) -> f64 {
    (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
}
