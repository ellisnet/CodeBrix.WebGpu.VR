//! Live position tracking of the motion controllers by their LEDs.
//!
//! Where this sits: the headset's cameras (`codebrix-hmd-wmr`, read by the single sensor
//! reader of [`crate::source`]) deliver frame sets; the controllers' drivers deliver motion
//! samples through [`crate::controllers::ControllerManager`]; the head tracker
//! (`codebrix-hmd-vio`) delivers head poses. This module joins the three and runs
//! `codebrix-hmd-constellation`'s tracker (blob detection, LED identification, the
//! position filter fused with each controller's motion sensor). Its result goes back to the
//! controller manager as that manager's [`ControllerPositionSource`]: a drawn position per
//! controller and frame, and the camera measurements that judge the wearer's menu taps and
//! straighten headings (the menu button alignment rule, see [`crate::controllers`]). It
//! also feeds [`crate::led_sync`], which keeps each controller's LED pulses inside the
//! short camera exposures.
//!
//! # Threads and data flow
//!
//! [`ControllerPositionTracker`] runs `codebrix-hmd-constellation`'s tracker on a thread of its own
//! (`hmd-ctrl-optics`). Everything reaches it through one channel, and nothing waits for
//! it:
//!
//! * from the sensor pipeline's single reader (`codebrix-hmd-tracking` thread, see
//!   [`crate::source`]): the camera frame sets it uses (room-tracking frames, the
//!   short-exposure controller frames, or both: [`ControllerFrames`]), skipped while
//!   [`ControllerPositionConfig::max_frames_queued`] are still waiting, and every motion
//!   sensor report's clock observation (sensor time, host time it was read). The head
//!   tracker's channel and its frames are untouched: it gets exactly the room frames it
//!   always got, and never a controller frame;
//! * from the head tracker's thread (`codebrix-hmd-vio`): each newest output (head pose, velocity,
//!   position uncertainty, camera time offset), as a [`HeadSample`];
//! * from the controller manager ([`crate::controllers::ControllerMotionSink`]): each
//!   controller's calibration when it starts, its motion samples (200 per second) stamped
//!   with the host time they were read, and when it stops.
//!
//! The thread (`hmd-ctrl-optics`) waits at most 5 ms for an input, takes everything
//! queued, and hands it to a [`ControllerPositionCore`] (deterministic, no
//! threads: the tests drive it directly with simulated data); it publishes, after every
//! step, a small per-controller [`HandEstimate`]. With
//! [`ControllerPositionConfig::search_thread`] the slow LED identification (the search
//! with no prior pose) runs on one more thread, `hmd-ctrl-search`, one request at a time,
//! and its result is taken up by a later frame set. The render thread asks
//! [`ControllerPositionTracker`] (as a [`ControllerPositionSource`]) once per frame and
//! controller; it only reads the published state and computes, so it never waits.
//!
//! # Frames of reference
//!
//! All frames are right-handed with +Y up, and "heading" is a turn about +Y, positive
//! turning left, 0 pointing along -Z (as [`crate::controllers::pointing_heading`] measures
//! it). The CONTROLLER FRAME is the one of the controller's factory calibration, converted
//! by its driver to +X right, +Y up, -Z forward: the controller points along its -Z axis,
//! the LED ring's axis is its Z axis, and its origin (the point an LED pose places) is the
//! calibration's origin, the LED ring's centre (not the handle). The HEAD TRACKER'S WORLD is
//! `codebrix-hmd-vio`'s gravity-aligned world (made continuous across its resets by
//! [`HeadTrack`]); LED poses, the position filter and [`QuietPose`] live there. The
//! RENDERED WORLD is the one the application draws in; it differs from the head tracker's
//! by a turn about +Y and a shift (see "From the tracker's world to the rendered one"
//! below). The head's frame and the cameras' are described in `codebrix-hmd-constellation`'s
//! `rig` module.
//!
//! # Clocks
//!
//! Three clocks meet here: each controller's own clock (100 ns ticks, a 32-bit counter
//! that wraps every 429.5 s, unrelated to the others; `codebrix_hmd_wmr`'s controller
//! protocol), the host's `CLOCK_MONOTONIC` (when a report was read, and the middle of a
//! camera exposure as the camera driver stamps it), and the headset motion sensor's clock
//! (the head tracker's and the camera frames' clock). Everything is put on the headset
//! motion sensor's clock: a controller sample's own timestamp (the device time the driver
//! extends across wraps of the 32-bit, 100 ns tick counter) is mapped to the host clock
//! by the lower envelope of (host read time - device time) ([`ClockEstimator`]: the
//! smallest difference per second, a straight line through the last 60 of those minima,
//! minima more than [`ClockEstimator::OUTLIER_NS`] from their median left out), from
//! there to the headset sensor clock by the same estimator over the headset's reports
//! (as the recorder does), and shifted by the controller-to-camera time offset
//! ([`ControllerPositionConfig::time_offset_ns`], -11 ms: see there; refined online from
//! the optical orientations and the gyroscope when
//! [`ControllerPositionConfig::estimate_time_offset`] is set). The render thread's photon
//! time is put on the sensor clock with the fast orientation path's own mapping.
//!
//! A DEAD END worth knowing: OBSERVED on both controllers, the first status report after
//! the start commands carries the controller's OLD clock (the same stale value session
//! after session), about 130 ms off the line of every later one. Anchoring the tick
//! extension and the clock fit on it skewed the mapping: the controller-to-camera offset
//! was mis-measured (-5.3 ms instead of -11), the LED timesyncs were 17 to 31 ms off at
//! the start, and the LED pulse offsets seemed to change from one start to the next. The
//! driver's `TimestampGuard` therefore anchors on three consistent timestamps, and the clock
//! fit leaves out minima more than 10 ms from their median.
//!
//! # Order of processing and latency
//!
//! The constellation tracker needs its inputs in time order: a frame set is processed once
//! every streaming controller's motion samples have reached its exposure time and the head
//! tracker's output covers it ([`ControllerPositionConfig::max_frame_wait`] at most).
//! Measured in five game sessions on the development laptop (short frames, LED sync on;
//! the exit summary of each): from a frame set's exposure to its LED pose being published
//! took 23 to 27 ms in the median and 44 to 75 ms at the 99th percentile (this includes
//! the camera's delivery, any wait for motion samples and head poses, and the
//! processing); the processing itself (blob detection and tracking) took 0.6 to 1.0 ms
//! per frame set on average, 1.8 to 2.5 ms at the 99th percentile, on the development
//! laptop, and no frame set was dropped for a full queue. How long controller samples
//! take over Bluetooth was not measured separately (see
//! [`ControllerPositionConfig::time_offset_ns`]). Between frame sets the published estimate is
//! carried forward through every motion sample already received ([`NominalState`]), and
//! the render thread predicts it to the photon time with constant angular velocity and
//! velocity: the controller moves at the display's rate, from its own motion sensor.
//!
//! # From the tracker's world to the rendered one
//!
//! Controller poses live in the head tracker's world, made continuous by [`HeadTrack`].
//! They are drawn relative to the rendered head: the position is
//! `head_render + R(psi) (controller - head)`, where `head` is the head tracker's head
//! position predicted to the photon time and `psi` the heading between the head tracker's
//! world and the rendered one (the pose fusion's, [`crate::FusedPosition::heading`]); the
//! orientation is `R(psi) controller`. A controller held still is thus still in the world,
//! and its place relative to the eyes is the measured one.
//!
//! # Smoothness ([`Smoother`])
//!
//! What is shown moves with the estimate's motion, but its *jumps* (an LED correction, a
//! re-acquisition, the switch to and from the stand-in position) are absorbed into an
//! offset that is fed back to zero at a bounded rate: a time constant, and at most a speed
//! plus a fraction of the controller's own speed (corrections hide in motion), the same
//! for the rotation. Right after a switch or re-acquisition faster rates apply
//! ([`SmoothingConfig::settle_speed`]) so a controller found again 20 cm from where it was
//! shown glides there within about half a second instead of jumping. Guarantee (tested):
//! between two frames the shown position moves by at most the estimate's own motion plus
//! the bounded correction. When the estimate is no longer shown as measured (the LEDs
//! lost after coasting on the motion sensor, `codebrix_hmd_constellation`'s
//! `TrackerConfig::max_coast`, 0.5 s, or the coasting uncertainty above
//! [`ControllerPositionConfig::max_coasting_sigma`]), the last shown place is held
//! relative to the head for [`SmoothingConfig::hold`] and still flagged tracked; then the
//! controller glides slowly to the stand-in position and is flagged not tracked (the
//! applications draw it striped). It is drawn at its measured place again only after
//! [`SmoothingConfig::stable_after`] of continuous tracking and with a pose of at least
//! [`SmoothingConfig::follow_min_leds`] LEDs.
//!
//! # Why the short controller frames, and other dead ends
//!
//! * POSITION FROM THE ROOM FRAMES WAS UNUSABLE. Without the LED sync the controllers
//!   pulse their LEDs on their own schedule and are hardly seen in the short controller
//!   frames, so the first form of this tracking looked for the LEDs in the long, automatically exposed
//!   room-tracking frames ([`ControllerFrames::Room`]): there the LEDs are saturated and
//!   smeared by motion, and the room's lamps and reflections make many more bright spots.
//!   OBSERVED in a game played with it: the controllers' drawn positions were "all over
//!   the place", and the headings measured from those poses did more harm than good (see
//!   [`crate::controllers::ControllerManagerConfig::optical_heading`]). The reference
//!   implementations (Monado's WMR controller-tracking branch, see THIRD-PARTY-NOTICES.txt)
//!   track in short exposures of the controller frames instead, and so does this code by
//!   default for the Samsung HMD Odyssey: 400 us exposures in the controller frames (two
//!   of every three frames with the cameras at 90 frames per second), with the
//!   controllers' LED pulses timed into them by the timesync ([`crate::led_sync`]). The
//!   room mode is kept as the neutral default (it needs no LED sync) and for comparisons.
//! * WRONG POSES OF FEW LEDS TILTED THE FILTER. OBSERVED in the guided recordings: no pose
//!   of 8 or more LEDs was misidentified, but poses of 4 to 7 LEDs sometimes were, turned
//!   by up to 90 degrees; the position filter absorbed their tilt as an accelerometer
//!   bias. Such poses
//!   must agree with the controller's own motion sensor (tilt, and heading against
//!   recent many-LED poses: `codebrix_hmd_constellation`'s `TrackerConfig::sensor_tilt_below_leds`
//!   and `sensor_heading_below_leds`; refused poses are counted as
//!   [`DropCause::TiltMismatch`]), and a menu tap or a ghost needs more LEDs
//!   ([`TapConfig::min_leds`], [`TapConfig::ghost_min_leds`]).
//! * THE STRAY FIRST TIMESTAMP (see Clocks above).
//! * HEADINGS DRIFT, and the cure: see [`crate::controllers`]'s "Heading" section (the
//!   gyroscope bias about the vertical, taught from the LED poses by
//!   `codebrix_hmd_constellation::tracker::BiasTeacher`, reaches the drawn heading
//!   through [`ControllerPositionSource::gyro_bias_correction`]).
//!
//! # Evidence quoted in this module
//!
//! The measurements below come from one Samsung HMD Odyssey (2017) and its two
//! controllers: guided LED recordings made with `hmd-tool led-check` (both controllers
//! held still, moved slowly, at arm's length, wrists turned, fast motion, hands crossed,
//! one hidden and brought back, both on the lap and lifted), recorded game sessions of
//! about ten minutes (`--record`), and the terminal logs and exit summaries of game
//! sessions that were not recorded. The recordings are not part of this repository; the
//! tools that replay a recording through this code (`hmd-tool led-eval`) are.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use glam::{DQuat, DVec3};
use codebrix_hmd_constellation::blobs::{BlobConfig, GreyImage, detect_blobs};
use codebrix_hmd_constellation::geometry::{exp_so3, log_so3};
use codebrix_hmd_constellation::head::{ContinuousHead, HeadSample, HeadTrack, HeadTrackConfig};
use codebrix_hmd_constellation::model::LedModel;
use codebrix_hmd_constellation::rig::CameraRig;
use codebrix_hmd_constellation::time_offset::{GyroSample, OrientationSample, estimate_time_offset};
use codebrix_hmd_constellation::tracker::{ConstellationTracker, TrackerConfig};
/// The tracking state of a controller (from `codebrix-hmd-constellation`).
pub use codebrix_hmd_constellation::tracker::PositionState;
use codebrix_hmd_constellation::{Blob, NominalState};
use codebrix_hmd_core::glam::Quat;
use codebrix_hmd_core::{
    CameraFrameKind, ClockEstimator, ControllerCalibration, Hand, HeadsetCalibration, HmdError, HmdResult, ImuSample,
    TrackingHandle,
};
use codebrix_hmd_record::FrameSet;
use codebrix_hmd_vio::{TrackingStatus, VioOutput};

use crate::controllers::{ControllerMotionSink, ControllerPositionSource, PositionQuery, TrackedControllerPose};
use crate::tracker::HeadTracker;

/// Which camera frames the LEDs are looked for in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerFrames {
    /// The room-tracking frames (about 30 per second; long exposure: LEDs saturated,
    /// blurred when moving, many other bright spots). Works with the cameras at 30 frames
    /// per second, as the head tracker runs them anyway, and needs no LED sync; OBSERVED
    /// unusable for play on the Samsung HMD Odyssey (see the module documentation's dead
    /// ends).
    Room,
    /// The short-exposure controller frames (about 60 per second; needs the cameras at 90
    /// frames per second with the controller frames exposed).
    Short,
    /// Both.
    Both,
}

impl ControllerFrames {
    /// The name used on command lines and in settings.
    pub fn name(self) -> &'static str {
        match self {
            ControllerFrames::Room => "room",
            ControllerFrames::Short => "short",
            ControllerFrames::Both => "both",
        }
    }

    /// Parses `room`, `short` or `both`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "room" => Some(ControllerFrames::Room),
            "short" => Some(ControllerFrames::Short),
            "both" => Some(ControllerFrames::Both),
            _ => None,
        }
    }

    /// Whether frames of `kind` are used.
    pub fn uses(self, kind: CameraFrameKind) -> bool {
        matches!(
            (self, kind),
            (ControllerFrames::Both, _)
                | (ControllerFrames::Room, CameraFrameKind::RoomTracking)
                | (ControllerFrames::Short, CameraFrameKind::ControllerTracking)
        )
    }

    /// Whether the cameras must run at 90 frames per second with controller frames.
    pub fn needs_controller_frames(self) -> bool {
        self != ControllerFrames::Room
    }
}

/// How the shown pose follows the estimate (see the module documentation). The defaults
/// are chosen, not derived from a measurement, except where a field gives its reasons.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmoothingConfig {
    /// Time constant of feeding a correction in, seconds.
    pub time_constant: f64,
    /// Fastest a correction is fed in with the controller still, m/s.
    pub speed: f64,
    /// Added per m/s of the controller's speed.
    pub speed_per_speed: f64,
    /// Time constant of feeding a rotation correction in, seconds.
    pub rotation_time_constant: f64,
    /// Fastest a rotation correction is fed in with the controller still, rad/s.
    pub rotation_rate: f64,
    /// Added per rad/s of the controller's angular speed.
    pub rotation_rate_per_rate: f64,
    /// After a switch to or from the stand-in, or a re-acquisition: the time constant,
    /// seconds ...
    pub settle_time_constant: f64,
    /// ... and the fastest correction, m/s (not widened by the controller's speed) ...
    pub settle_speed: f64,
    /// ... and rotation, rad/s, until the remaining offset is below
    /// [`settle_until`](Self::settle_until).
    pub settle_rotation_rate: f64,
    /// The remaining position offset below which settling ends, metres.
    pub settle_until: f64,
    /// Towards the stand-in (the LEDs lost for longer than
    /// [`SmoothingConfig::hold`]): the time constant, seconds ...
    pub leave_time_constant: f64,
    /// ... and the fastest glide, m/s: slow, so that a loss does not look like a jump.
    pub leave_speed: f64,
    /// After the LEDs are lost the last measured place is held relative to the head (still
    /// drawn as tracked) for this long, seconds; then the controller glides to the stand-in.
    pub hold: f64,
    /// Continuous tracking needed before a controller drawn at its stand-in is drawn at
    /// its measured place again, seconds (so that a flickering lock does not make it jump
    /// back and forth).
    pub stable_after: f64,
    /// ... and the LEDs the newest pose must have matched for that (chosen, 8: in an
    /// unrecorded 443 s game session, run with an earlier form of the LED sync loops, the
    /// left controller's poses had a median of 7 LEDs and it
    /// switched to or from the stand-in 117 times in 443 s; poses of fewer LEDs are the
    /// ones most often misidentified, see `codebrix_hmd_constellation::tracker`'s heading
    /// reference). A controller already drawn at its measured place keeps following
    /// poses of fewer LEDs.
    pub follow_min_leds: usize,
    /// After a gap in the motion samples (see [`SmoothingConfig::gap`]), a change of
    /// the estimate beyond its own prediction larger than this is a jump (absorbed and fed
    /// back), metres.
    pub jump: f64,
    /// The estimate's time advancing by more than this between two updates means its
    /// motion samples had a gap, seconds.
    pub gap: f64,
    /// The same for the rotation, radians.
    pub rotation_jump: f64,
}

impl Default for SmoothingConfig {
    fn default() -> Self {
        Self {
            time_constant: 0.08,
            speed: 0.1,
            speed_per_speed: 0.5,
            rotation_time_constant: 0.1,
            rotation_rate: 20f64.to_radians(),
            rotation_rate_per_rate: 0.5,
            settle_time_constant: 0.12,
            settle_speed: 0.8,
            settle_rotation_rate: 180f64.to_radians(),
            settle_until: 0.01,
            leave_time_constant: 0.4,
            leave_speed: 0.25,
            // Chosen, 1.5 s (0.5 at first): the same 443 s game session had about one
            // re-acquisition per second per hand (424 and 469 in 443 s, nearly all after
            // "too few LEDs"), and each loss longer than the hold sent the controller
            // gliding to the stand-in and back; holding the last place relative to the head
            // a little longer looks better than that flicker.
            hold: 1.5,
            // Chosen, 0.6 s (0.3 at first), for the same reason.
            stable_after: 0.6,
            follow_min_leds: 8,
            jump: 0.005,
            gap: 0.03,
            rotation_jump: 1f64.to_radians(),
        }
    }
}

/// Settings of a [`ControllerPositionTracker`]: every threshold worth tuning in one
/// place, readable from and writable to a settings file's JSON object
/// ([`ControllerPositionConfig::apply_json`], [`ControllerPositionConfig::to_json`],
/// [`ControllerPositionConfig::TUNING_KEYS`]). Whether LED tracking runs at all is the
/// application's choice ([`crate::HeadTrackerConfig::controller_position`]): the demo leaves
/// it off unless asked, a game may switch it on by default.
///
/// THE MODEL'S VALUES COME FROM ITS HEADSET PROFILE: [`ControllerPositionConfig::for_profile`]
/// applies the profile's `tracking.controllerTracking` object (the keys of
/// [`TUNING_KEYS`](Self::TUNING_KEYS)) on top of [`Default`], and that is what every live
/// session and every replay starts from; a user's settings are applied after it. `Default`
/// alone holds the family code's neutral values where a model measures its own (the frames
/// the LEDs are looked for in, the gain, the controller-to-camera time offset, the LED sync
/// and its start offsets and intensity): the fields below say which, and what the
/// Samsung HMD Odyssey's profile sets and why. Defaults without a stated
/// reason (the queue and wait limits, `max_speed`, `max_coasting_sigma`,
/// `prediction_velocity_sigma`, `heading_after`) are chosen, not derived from a
/// measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControllerPositionConfig {
    /// Which frames the LEDs are looked for in. Neutral default: room frames (they need
    /// no LED sync). The Odyssey's profile: the synchronised short frames (`"short"`): the
    /// short exposure leaves out the room's bright spots and most motion blur, and the
    /// timesync puts the LED pulses inside it (lit plateau 1.5 ms wide at 400 us, in the
    /// first LED-sync recording). Moving hands: in the first three guided recordings
    /// (replayed offline through this code: held still, moved slowly and
    /// wrists turned 100 % tracked, reaching out 100 / 90 %, fast motion 96.5 / 93.8 %,
    /// hands crossed 90.6 / 98.3 %, left / right) and in the game sessions, judged good
    /// by the wearer on the headset.
    pub frames: ControllerFrames,
    /// Exposure of the short-exposure controller frames, microseconds (used when
    /// [`frames`](Self::frames) needs them; see [`ControllerPositionConfig::live_config`]).
    /// Default 400 us, FROM THE REFERENCE DRIVER: the controller-frame exposure of Jan
    /// Schmidt's Monado branch for WMR controller tracking (it sets 0x0190 = 400 us on
    /// camera ids 2 and 3, the controller-frame slots of the two tracking cameras) and of a
    /// later fork of it; the Odyssey's profile states the same.
    pub exposure_us: u16,
    /// Gain of the controller frames. Neutral default: 16, the cameras' unity gain and the
    /// driver's minimum. The Odyssey's profile: 24, CHOSEN (the gain of every LED-sync
    /// recording and game session made with this code; 24 lies between the unity gain 16
    /// and the 32 of a later fork of the reference branch, and was not derived from a
    /// measurement).
    pub gain: u8,
    /// The constellation tracker's settings.
    pub tracker: TrackerConfig,
    /// The head poses' continuity and uncertainty.
    pub head: HeadTrackConfig,
    /// Blob detection in room-tracking frames.
    pub room_blobs: BlobConfig,
    /// Blob detection in short-exposure controller frames.
    pub short_blobs: BlobConfig,
    /// The search's acceptance rules in short-exposure controller frames (stricter
    /// than in room frames, whose LED images are blurred and crowded:
    /// [`SearchConfig::short_exposure`](codebrix_hmd_constellation::SearchConfig::short_exposure));
    /// room frames use [`tracker`](Self::tracker)'s.
    pub short_search: codebrix_hmd_constellation::SearchConfig,
    /// Added to every controller motion sample's mapped time, nanoseconds (the
    /// controller-to-camera time offset; the start value when estimated online). Neutral
    /// default: 0. The Odyssey's profile (`time_offset_ms`):
    ///
    /// -11 ms: MEASURED offline, by replaying recordings of both controllers through this
    /// code at several offsets (`hmd-tool led-eval DIR --compare
    /// 'LABEL=short:{"time_offset_ms":X}'`): at -5.3, -8, -9.5, -11, -12.5, -14 and -16 ms
    /// over seven of the guided recordings. The scan was made twice, the second time with
    /// this repository's code, and the second reproduced the first one's figures exactly.
    /// The phases with
    /// fast motion care (E: shake, punch, swing; also the quick lifts of H, both on the lap
    /// and lifted); still, slow,
    /// arm's-length and wrist-turn phases change by at most about half a millimetre. Share of frame
    /// sets tracked and the 90th percentile of the estimate's distance from the LED poses,
    /// left / right, in the fast-motion phase E of three guided recordings A, B and C:
    ///
    /// | phase E of | -5.3 ms              | -9.5 ms             | -11 ms              | -12.5 ms            | -16 ms              |
    /// |------------|----------------------|---------------------|---------------------|---------------------|---------------------|
    /// | A          | 85/94 %, 8.2/4.8 mm  | 89/94 %, 4.3/2.7 mm | 97/94 %, 3.6/3.3 mm | 97/92 %, 4.2/4.5 mm | 87/90 %, 6.6/8.4 mm |
    /// | B          | 100/98 %, 6.4/10.1 mm| 100/100 %, 2.6/5.0 mm | 100/100 %, 2.8/3.6 mm | 100/100 %, 4.1/3.0 mm | 98/100 %, 7.7/5.2 mm |
    /// | C          | 76/76 %, 3.4/3.7 mm  | 76/77 %, 1.6/1.6 mm | 76/77 %, 2.1/2.0 mm | 76/76 %, 2.9/2.9 mm | 76/76 %, 5.5/5.8 mm |
    ///
    /// So the best value lies between about -9.5 and -12.5 ms and -11 ms is inside that
    /// flat bottom (B is best at -9.5 ms on the left and -12.5 ms on the
    /// right, C at -9.5 ms on both; the differences from -11 ms are under a
    /// millimetre and were not judged worth a change). No other value
    /// was compared live; every later live recording (and every game session, whose
    /// controller tracking was judged good on the headset) ran with
    /// -11 ms. The first values, -5.3 ms (and -4.3 ms), were measured with a
    /// controller clock mapping skewed by a stray first timestamp (see the module
    /// documentation's Clocks section and `codebrix_hmd_wmr`'s `TimestampGuard`). Why
    /// the offset is this large is not known (Bluetooth delivery, the controller's sample
    /// timestamps marking the end of an averaging window, and the cameras' exposure
    /// timestamps can all contribute: INFERRED candidates, none measured separately).
    pub time_offset_ns: i64,
    /// Refine the time offset online (off by default: when it was tried live, with the
    /// clock mapping still skewed by the stray first timestamp, the online estimate was
    /// noted to wander between -5 and -12 ms; no log of that run was kept, and it has not
    /// been tried since the mapping was corrected). How it refines: see
    /// `ControllerPositionCore::maybe_estimate_offset` (every 5 s, from the last 20 s of
    /// optical orientations against the gyroscope, both hands).
    pub estimate_time_offset: bool,
    /// Keep a per-frame-set record for analysis ([`ControllerPositionStats::log`]).
    pub keep_log: bool,
    /// Frame sets that may wait for processing; more are skipped (counted).
    pub max_frames_queued: usize,
    /// Longest a frame set waits for motion samples and head poses (host time).
    pub max_frame_wait: Duration,
    /// The shown pose's smoothing.
    pub smoothing: SmoothingConfig,
    /// Speed above which the prediction's velocity is clamped, m/s.
    pub max_speed: f64,
    /// While coasting (no LED pose for a while) the estimate is shown as measured only
    /// while its position standard deviation is at most this, metres.
    pub max_coasting_sigma: f64,
    /// The velocity is used in the prediction with the weight `1 / (1 + (sigma / this)^2)`,
    /// `sigma` its standard deviation, m/s.
    pub prediction_velocity_sigma: f64,
    /// Continuous tracking needed before the measured heading is handed to the
    /// controller manager (to align a parked controller, and to steer its heading),
    /// seconds.
    pub heading_after: f64,
    /// Run the searches behind the frames on a thread of their own (`hmd-ctrl-search`;
    /// with [`SearchMode::Deferred`](codebrix_hmd_constellation::tracker::SearchMode::Deferred)).
    /// Off: each search runs right after its frame set and its result is taken up
    /// before the next one (deterministic, for offline evaluation).
    pub search_thread: bool,
    /// The controllers' LED sync (timesync and keepalive reports, LED intensity, the
    /// pulse offset). Neutral default: off, at the reference driver's settings
    /// ([`LedSyncSettings::default`](crate::led_sync::LedSyncSettings)). The Odyssey's
    /// profile: on (`led_sync`), with the short frames, intensity 120 (`led_intensity`), LED
    /// train type 1 (`led_train_type`). The offset counts from the
    /// middle of the exposure of the first controller frame of a cycle; each hand starts
    /// at its own, [`led_offsets_us`](Self::led_offsets_us) (this one's `offset_us` is
    /// not used for the start), and each controller's phase loop ([`crate::led_sync`])
    /// finds and centres its own. Intensity 120 is the start; the brightness loop steers
    /// it. `flags` is the LED train type (1; see `codebrix_hmd_wmr`'s `LedSyncSettings::flags`).
    pub led: crate::led_sync::LedSyncSettings,
    /// The pulse offset each controller starts at (left, right), microseconds. Neutral
    /// default: 0 for both. The Odyssey's profile (`led_offset_us`): -3550 for both
    /// (chosen). With the controller clock as it is now (the timestamp guard
    /// anchored on consistent timestamps, see `codebrix_hmd_wmr`'s `TimestampGuard`), the lit
    /// plateau was measured in two guided recordings an hour apart:
    ///
    /// * the first (re-run sweeps, intensity 120): left fully lit from -4400
    ///   to -2650 us (centre -3525), right from -4461 to -2711 us (centre -3586);
    /// * the second (no re-run; from the brightness per LED of the loops'
    ///   own centring probes): left centre about -3300 (lit edges near -4300 and -2300),
    ///   right fully lit at -3450 but only a quarter as bright at -3200, so its later edge
    ///   near -3300 and its centre about -4300 (its earlier edge was never probed:
    ///   uncertain by several hundred microseconds; with the plateau width of about
    ///   1.75 ms measured in the first session, a later edge at -3300 would put the centre
    ///   nearer -4175 - the figure is kept as it was recorded).
    ///
    /// -3550 lies within every one of these plateaus (near the later edge of the right's
    /// in the second), so in all four controller starts the LEDs would have been lit
    /// at once. The plateau moves from one session to the next
    /// by up to about 0.8 ms (right: -3586 against -3500 to -4300); nothing observable at
    /// the start predicted it in these sessions: the controllers' own sync status
    /// (status report bytes 38 to 43) echoes the time sent (bit 7 set: within 10 us of the
    /// timesync's time plus offset in every report of both recordings) or
    /// carries values with no relation to the pulse (bit 6), and the clock reset is
    /// answered alike every time. The phase loop centres the offset from there and sweeps
    /// only if the controller stays unseen for
    /// [`PhaseLoopConfig::first_acquire_after_ns`](crate::led_sync::PhaseLoopConfig::first_acquire_after_ns).
    /// (Earlier start values, -4400 for the left and +4400 for the right, were derived
    /// from recordings made while the stray first timestamp still skewed the controller
    /// clock; the right's +4400 proved dark in both of the recordings above.) Another
    /// controller model would measure its own plateau (`hmd-tool led-check`) and state
    /// it in its headset profile (`led_offset_left_us`, `led_offset_right_us`).
    pub led_offsets_us: [i64; 2],
    /// How a menu tap is judged (menu button alignment rule): [`TapConfig`].
    pub tap: TapConfig,
}

/// How a menu tap is judged while camera position tracking runs (the menu button
/// alignment rule, see `crate::controllers`): one camera measurement of the controller,
/// the newest LED pose found ([`QuietPose`]: never drawn, nothing from before the tap kept
/// beyond it), must be good and show the controller held where its parked representation
/// is shown, pointing as shown; otherwise the tap is refused and nothing changes.
///
/// Exactly, in the order [`judge_tap_measurement`] tests it, with the defaults (ghosts
/// on): a pose at most [`max_age_s`](Self::max_age_s) (0.15 s) older than the tap (the
/// middle of its frame set's exposure against the tap's moment, both on the host clock),
/// of at least [`min_leds`](Self::min_leds) (10) LEDs, whose blobs pass the tracker's
/// error test, with at most [`max_rms_px`](Self::max_rms_px) (1 px) reprojection error and
/// a tilt within [`max_sensor_tilt_deg`](Self::max_sensor_tilt_deg) (12 degrees) of the
/// controller's own motion sensor; brought into the rendered world as the tracked drawing
/// is, its origin (the LED ring's centre) within [`ghost_max_distance_m`](Self::ghost_max_distance_m)
/// (10 cm) of the shown place, and its pointing (its -Z axis) within
/// [`ghost_max_angle_deg`](Self::ghost_max_angle_deg) (25 degrees) of the shown one in
/// elevation, and in heading too for a parked controller
/// (`crate::controllers::TapQuery::check_heading`). An accepted tap gives the
/// measurement's pointing heading ([`heading_from_cameras`](Self::heading_from_cameras)).
///
/// How the judgement came to be (the dead ends): at first a tap was not judged at all; it
/// set the controller's heading to the HEAD'S heading, assuming the wearer pointed the
/// controller where they looked. OBSERVED in a game session's log: from a tap on, the
/// right controller's poses of 21 and 22 LEDs at 0.4 px, which passed every other test,
/// were refused by the LED tracker's 25-degree heading gate ("heading off the tapped
/// one") for about a minute, while the filter followed misidentified poses of 7 to 9
/// LEDs that happened to agree with the tapped heading; so the tapped heading was more
/// than 25 degrees off the one the cameras measured (INFERRED: the controller, held
/// loosely just after dangling, pointed that far from where the wearer looked). Then the
/// cameras judged the tap against the parked picture alone, with no ghost to look at:
/// OBSERVED in the next recorded game session, neither controller could be activated. A
/// wearer holding a controller blind against a floating picture holds it about 14 cm
/// nearer, 10 cm further in and 21 degrees toed in (see
/// [`expected_offset_m`](Self::expected_offset_m)), outside the tolerances of that time;
/// the left controller was refused for too few LEDs as well, its LED sync never having
/// centred (see [`crate::led_sync`]). Since then the ghosts are drawn (the wearer lines
/// the real controller up by eye) and the heading is taken from the cameras at the tap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapConfig {
    /// Judge taps at all (off: a tap aligns to the head's heading as without cameras).
    pub check: bool,
    /// Fewest LEDs in the measurement (chosen, 10: in the guided recordings no
    /// pose of 8 LEDs or more was a misidentification, while poses of 4 to 7 were, up to
    /// 90 degrees off; see `codebrix_hmd_constellation`'s `TrackerConfig::sensor_heading_below_leds`).
    pub min_leds: usize,
    /// Largest reprojection error, pixels (chosen, 1.0: correctly identified poses had
    /// 0.3 to 0.6 px in the recordings and the game logs, the misidentified ones of the
    /// last phase of one guided recording 1.2 px, those of an unrecorded game session 1.2
    /// to 1.4 px).
    pub max_rms_px: f64,
    /// Largest disagreement of the pose's tilt with the controller's own motion sensor,
    /// degrees (chosen, 12: the tracker's own test for poses of few LEDs).
    pub max_sensor_tilt_deg: f64,
    /// Oldest the measurement may be at the tap, seconds (chosen, 0.15: frame sets reach
    /// the tracker 24 ms after exposure in the median and 45 ms at the 99th percentile in
    /// an unrecorded game session, measured from exposure to the published result;
    /// this leaves room for a few frames without a pose).
    pub max_age_s: f64,
    /// Where a person holds a controller they are asked to hold "where it is shown",
    /// relative to the shown place, in the shown heading's frame: outward (away from the
    /// body's middle), up, ahead, metres (used only without ghosts). Measured in the game
    /// session whose taps were judged blind (replayed offline: 70 taps, 26 left and 44
    /// right, relative to the head, head-heading frame): left at
    /// (-14.2, -19.2, 35.0) cm and right
    /// at (10.6, -21.5, 37.0) cm in the median against the parked places (-22, -22, 50) and
    /// (22, -22, 50): both hands about 10 cm further in, 2 cm higher and 14 cm nearer than
    /// shown, mirror-symmetric, and pointing about 21 degrees inward (toe-in), with nothing
    /// to suggest a frame error (the LED pose's and the motion sensor's axes agree to 1 to
    /// 2 degrees in the guided recordings, and the tracked drawing through the same
    /// transform was judged right in the headset). A person presenting a controller they
    /// cannot see against a floating picture holds it nearer and toed in (the measured
    /// offset is a fact; that it is a habit of posture is an inference). The blind
    /// judgement is centred on that place.
    pub expected_offset_m: [f64; 3],
    /// Farthest the controller may be from that place without ghosts, metres (chosen,
    /// 0.25: the 70 measured taps of that session lay 4.0 (left) and 5.7 cm (right) from it
    /// in the median, 19 cm at most; a
    /// controller dangling from its strap hangs 60 cm or more below and is mostly out of
    /// the cameras' view).
    pub max_distance_m: f64,
    /// Largest difference between the pointing heading measured and the one shown when
    /// the heading is ASSUMED at the tap ([`heading_from_cameras`](Self::heading_from_cameras)
    /// off), degrees (chosen, 15: comfortably inside the 25-degree heading gate of the LED
    /// tracker, `TrackerConfig::reference_window`, so that an accepted tap can never start
    /// tracking with poses the gate would refuse).
    pub max_heading_deg: f64,
    /// The same when the heading is taken from the cameras at the tap, degrees (chosen,
    /// 45: the judgement then only has to tell a controller deliberately presented from
    /// one dangling by its strap or held anyhow; in the game session judged blind both
    /// hands were presented about 21 degrees toed in, which the earlier 15 refused).
    pub max_heading_deg_from_cameras: f64,
    /// Largest difference between the pointing elevation measured and the one shown,
    /// degrees (chosen, 45: elevation does not enter the heading gate, and the judgement only
    /// has to tell a controller presented from one dangling, which points down).
    pub max_elevation_deg: f64,
    /// Draw each parked controller's "ghost" (where the cameras see it, display only:
    /// `crate::controllers::GhostPose`) and judge taps for a wearer who sees it (on by
    /// default with camera position tracking, and a profile or settings file cannot switch
    /// it off: CHOSEN, a design decision made after the game session in which neither
    /// controller could be activated by blind taps; see the type's documentation).
    pub ghosts: bool,
    /// Fewest LEDs for a ghost to be drawn (chosen, 8: no pose of 8 LEDs or more was a
    /// misidentification in the guided recordings; poses of 4 to 7 were, turned up
    /// to 90 degrees; the other quality limits are the tap's).
    pub ghost_min_leds: usize,
    /// With ghosts: the farthest the controller may be from where it is shown (no
    /// systematic offset: the wearer lines the ghost up with the picture), metres
    /// (chosen, 0.10: with the ghost to look at, a person can put it on the picture to a
    /// few centimetres; 10 cm still forgives the smoothing and a hand that is not quite
    /// still; a dangling controller is 60 cm or more away).
    pub ghost_max_distance_m: f64,
    /// With ghosts: the largest pointing difference (heading and elevation) from how it is
    /// shown when the heading is taken from the cameras, degrees (chosen, 25: lined up by
    /// eye, the blind presentation's toe-in of 21 degrees is corrected; 25 still forgives
    /// it). With the heading assumed, the tighter [`max_heading_deg`](Self::max_heading_deg)
    /// holds for the heading.
    pub ghost_max_angle_deg: f64,
    /// HOLD TO STRAIGHTEN: an active controller held still at its alignment place for
    /// [`straighten_hold_s`](Self::straighten_hold_s) has its heading set from the cameras
    /// (`crate::controllers::Straightener`, the menu button alignment rule's second form;
    /// on by default with camera position tracking, and only while taps are judged,
    /// [`check`](Self::check)).
    pub straighten: bool,
    /// See [`straighten`](Self::straighten), seconds (chosen, 1.0; not derived from a
    /// measurement).
    pub straighten_hold_s: f64,
    /// STRAIGHTEN ON RETURN (`crate::controllers::ReturnStraightener`, the menu button
    /// alignment rule's third form): on by default with camera position tracking, and only
    /// while taps are judged (CHOSEN, a design decision: straighten automatically
    /// only when the controller has been missing for a while).
    pub straighten_on_return: bool,
    /// Its conditions: missing (no good measurement) for at least this long, seconds
    /// (chosen, 15; in a recorded game session with the controllers held up both always
    /// came back within 15 s, while in one with a second player who let them hang at the
    /// sides the long absences lasted 26 to 62 s) ...
    pub return_unseen_s: f64,
    /// ... a heading difference of more than this, degrees (chosen, 10) ...
    pub return_min_change_deg: f64,
    /// ... shown by good poses agreeing within 5 degrees for this long after the return,
    /// seconds (chosen, 0.5).
    pub return_agree_s: f64,
    /// At an accepted tap, take the controller's heading from that camera measurement
    /// instead of assuming it points where the head looks (on by default: CHOSEN, a design
    /// decision; see the type's documentation for why). With HOLD TO STRAIGHTEN and
    /// STRAIGHTEN ON RETURN (the
    /// rule's other two forms, which take the heading from camera measurements that pass
    /// the tap's quality rules, agreeing over a short time) these are the only moments
    /// the cameras SET a controller's heading; the
    /// gyroscope-bias teaching from the LED poses changes only the rate at which the drawn
    /// heading turns, never the heading itself
    /// (`codebrix_hmd_constellation::tracker::BiasTeacher`).
    pub heading_from_cameras: bool,
}

impl Default for TapConfig {
    fn default() -> Self {
        Self {
            check: true,
            min_leds: 10,
            max_rms_px: 1.0,
            max_sensor_tilt_deg: 12.0,
            max_age_s: 0.15,
            expected_offset_m: [-0.095, 0.015, -0.14],
            max_distance_m: 0.25,
            max_heading_deg: 15.0,
            max_heading_deg_from_cameras: 45.0,
            max_elevation_deg: 45.0,
            heading_from_cameras: true,
            ghosts: true,
            ghost_min_leds: 8,
            ghost_max_distance_m: 0.10,
            ghost_max_angle_deg: 25.0,
            straighten: true,
            straighten_hold_s: 1.0,
            straighten_on_return: true,
            return_unseen_s: 15.0,
            return_min_change_deg: 10.0,
            return_agree_s: 0.5,
        }
    }
}

/// A trustworthy measurement for a ghost (see [`TapConfig::ghost_min_leds`]): the newest
/// LED pose found, recent and well fitted, brought into the views' world as the tap's
/// judgement and the tracked drawing bring it (`head_room + Ry(psi) * (p - head_world)`).
pub fn ghost_measurement(c: &TapConfig, quiet: Option<QuietPose>, at_host_ns: u64, to_room: Option<(DVec3, f64)>, head_room: DVec3) -> Option<(DVec3, DQuat)> {
    let q = quiet?;
    let (head_world, psi) = to_room?;
    let age = (at_host_ns as f64 - q.host_ns as f64) * 1e-9;
    let good = age <= c.max_age_s && q.leds >= c.ghost_min_leds && q.consistent && q.rms_px <= c.max_rms_px && !(q.sensor_tilt_deg > c.max_sensor_tilt_deg);
    if !good {
        return None;
    }
    let turn = DQuat::from_rotation_y(psi);
    Some((head_room + turn * (q.position - head_world), (turn * q.orientation).normalize()))
}

/// The small display filter of a ghost (see `crate::controllers::GhostPose`): follows the
/// measurement with a 50 ms time constant (jumps over 20 cm are taken at once, not swept
/// across), fades in over 0.15 s, and out over 0.25 s once no trustworthy measurement
/// comes (so no stale ghost stays). Discarded at the tap. (These numbers are CHOSEN, not
/// derived from a measurement; a first appearance starts at a fade of 0.2 so that it is
/// visible at once.)
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GhostFilter {
    state: Option<(DVec3, DQuat)>,
    fade: f32,
    last_s: Option<f64>,
}

impl GhostFilter {
    /// Takes the newest measurement (or none) at `now_s` seconds; the ghost to draw.
    pub fn update(&mut self, measurement: Option<(DVec3, DQuat)>, now_s: f64) -> Option<crate::controllers::GhostPose> {
        let dt = self.last_s.map_or(0.0, |t| (now_s - t).clamp(0.0, 0.1));
        self.last_s = Some(now_s);
        match measurement {
            Some((p, q)) => {
                self.state = Some(match self.state {
                    Some((sp, sq)) if (p - sp).length() < 0.2 => {
                        let k = 1.0 - (-dt / 0.05).exp();
                        (sp + (p - sp) * k, sq.slerp(q, k).normalize())
                    }
                    _ => (p, q),
                });
                self.fade = (self.fade + (dt / 0.15) as f32).clamp(if self.fade == 0.0 { 0.2 } else { 0.0 }, 1.0);
            }
            None => {
                self.fade -= (dt / 0.25) as f32;
                if self.fade <= 0.0 {
                    *self = Self { last_s: self.last_s, ..Self::default() };
                    return None;
                }
            }
        }
        let (p, q) = self.state?;
        Some(crate::controllers::GhostPose { position: p.as_vec3(), orientation: q.as_quat(), fade: self.fade })
    }
}

/// The pointing direction of an orientation (its -Z axis): heading as
/// `crate::controllers::pointing_heading` measures it (radians, about +Y, 0 = -Z), and
/// elevation (radians, up positive).
fn pointing(q: DQuat) -> (f64, f64) {
    let f = q * DVec3::NEG_Z;
    ((-f.x).atan2(-f.z), f.y.clamp(-1.0, 1.0).asin())
}

/// Judges a menu tap from one measurement (see [`TapConfig`]). `quiet`: the newest LED
/// pose found (head tracker's world); `at_host_ns`: the tap's moment; `to_room`: the head
/// tracker's head position (its world) and the heading `psi` from that world to the
/// rendered one, to bring the measurement where the controller is shown; `query`: the tap
/// (head and shown pose in the rendered world).
pub fn judge_tap_measurement(c: &TapConfig, quiet: Option<QuietPose>, at_host_ns: u64, to_room: Option<(DVec3, f64)>, query: &crate::controllers::TapQuery) -> crate::controllers::TapJudgement {
    use crate::controllers::{TapJudgement, TapRefusal, TapRefusalReason};
    let refuse = |reason, q: Option<&QuietPose>, age: Option<f64>, place: Option<(f64, DVec3, f64, f64)>| {
        TapJudgement::Refused(TapRefusal {
            reason,
            leds: q.map_or(0, |q| q.leds),
            rms_px: q.map_or(f32::NAN, |q| q.rms_px as f32),
            age_ms: age.map(|a| (a * 1e3) as f32),
            distance_cm: place.map(|p| (p.0 * 100.0) as f32),
            offset_cm: place.map(|p| (p.1 * 100.0).as_vec3().to_array()),
            heading_deg: place.map(|p| p.2.to_degrees() as f32),
            tilt_deg: place.map(|p| p.3.to_degrees() as f32),
        })
    };
    if !c.check {
        return TapJudgement::NotJudged;
    }
    let (Some(q), Some((head_world, psi))) = (quiet, to_room) else { return refuse(TapRefusalReason::NotSeen, None, None, None) };
    let age = (at_host_ns as f64 - q.host_ns as f64) * 1e-9;
    if age > c.max_age_s {
        return refuse(TapRefusalReason::NotSeen, Some(&q), Some(age), None);
    }
    if q.leds < c.min_leds {
        return refuse(TapRefusalReason::TooFewLeds, Some(&q), Some(age), None);
    }
    if !q.consistent || q.rms_px > c.max_rms_px {
        return refuse(TapRefusalReason::PoorFit, Some(&q), Some(age), None);
    }
    if q.sensor_tilt_deg > c.max_sensor_tilt_deg {
        return refuse(TapRefusalReason::TiltOffSensor, Some(&q), Some(age), None);
    }
    let turn = DQuat::from_rotation_y(psi);
    let position = query.head.position.as_dvec3() + turn * (q.position - head_world);
    let orientation = (turn * q.orientation).normalize();
    let (h_meas, e_meas) = pointing(orientation);
    let (h_shown, e_shown) = pointing(query.shown_orientation.as_dquat());
    // Where the controller is against where it is shown, in the shown heading's frame
    // (x right, y up, z ahead), with the systematic part removed (see
    // `TapConfig::expected_offset_m`).
    let to_heading = DQuat::from_rotation_y(-h_shown);
    let mut offset = to_heading * (position - query.shown_position.as_dvec3());
    offset.z = -offset.z;
    let side = if query.hand == Hand::Left { -1.0 } else { 1.0 };
    // With ghosts the wearer lines the controller up by eye: no systematic offset, tighter
    // tolerances; without, the blind presentation's offset and the generous ones.
    let expected = if c.ghosts { DVec3::ZERO } else { DVec3::new(c.expected_offset_m[0] * side, c.expected_offset_m[1], c.expected_offset_m[2]) };
    let (max_distance, max_angle, max_elevation) =
        if c.ghosts { (c.ghost_max_distance_m, c.ghost_max_angle_deg, c.ghost_max_angle_deg) } else { (c.max_distance_m, c.max_heading_deg_from_cameras, c.max_elevation_deg) };
    let residual = offset - expected;
    let distance = residual.length();
    let dh = (h_meas - h_shown + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
    let de = e_meas - e_shown;
    let place = Some((distance, residual, dh, de));
    if distance > max_distance {
        return refuse(TapRefusalReason::TooFar, Some(&q), Some(age), place);
    }
    // The heading tolerance: coarser when the heading is taken from this measurement (it
    // only has to show the controller is presented, not dangling), tight when it is
    // assumed (it must then start inside the LED tracker's 25-degree heading gate).
    let max_heading = if c.heading_from_cameras { max_angle } else { c.max_heading_deg.min(max_angle) };
    // (An active controller's heading is what is being corrected: see TapQuery::check_heading.)
    let heading_off = (query.check_heading || !c.heading_from_cameras) && dh.abs() > max_heading.to_radians();
    if heading_off || de.abs() > max_elevation.to_radians() {
        return refuse(TapRefusalReason::PointingOff, Some(&q), Some(age), place);
    }
    TapJudgement::Accepted { heading: c.heading_from_cameras.then_some(h_meas as f32) }
}

/// The family code's neutral values (see [`ControllerPositionConfig`]): a model's own
/// come from its profile ([`ControllerPositionConfig::for_profile`]).
impl Default for ControllerPositionConfig {
    fn default() -> Self {
        Self {
            frames: ControllerFrames::Room,
            exposure_us: 400,
            gain: codebrix_hmd_wmr::camera::MIN_GAIN,
            // The fast path on every frame set, the search behind the frames.
            tracker: TrackerConfig { search_mode: codebrix_hmd_constellation::tracker::SearchMode::Deferred, ..TrackerConfig::default() },
            head: HeadTrackConfig::default(),
            room_blobs: BlobConfig::room(),
            short_blobs: BlobConfig::short_exposure(),
            short_search: codebrix_hmd_constellation::SearchConfig::short_exposure(),
            time_offset_ns: 0,
            estimate_time_offset: false,
            keep_log: false,
            max_frames_queued: 4,
            max_frame_wait: Duration::from_millis(60),
            smoothing: SmoothingConfig::default(),
            max_speed: 4.0,
            max_coasting_sigma: 0.06,
            prediction_velocity_sigma: 0.1,
            heading_after: 0.3,
            search_thread: true,
            led: crate::led_sync::LedSyncSettings::default(),
            led_offsets_us: [0, 0],
            tap: TapConfig::default(),
        }
    }
}

impl ControllerPositionConfig {
    /// The settings a session with the headset `profile` describes starts from:
    /// [`Default`] with the profile's `tracking.controllerTracking` applied
    /// ([`apply_json`](Self::apply_json)). Returns the warnings about keys the code does
    /// not know (the profile's general rule: unknown fields are reported, never fatal), or
    /// an error naming the profile's field for a value of the wrong type or out of range.
    pub fn for_profile(profile: &codebrix_hmd_profile::HeadsetProfile) -> Result<(Self, Vec<String>), String> {
        let mut c = Self::default();
        let settings = serde_json::Value::Object(profile.tracking.controller_tracking.clone());
        let warnings = c
            .apply_json(&settings)
            .map_err(|e| format!("headset profile \"{}\", at \"tracking.controllerTracking\": {e}", profile.id))?;
        Ok((c, warnings.into_iter().map(|w| format!("headset profile \"{}\", tracking.controllerTracking: {w}", profile.id)).collect()))
    }

    /// The keys [`apply_json`](Self::apply_json) reads, with what they set.
    pub const TUNING_KEYS: [(&'static str, &'static str); 66] = [
        ("frames", "\"room\", \"short\" or \"both\": the frames the LEDs are looked for in"),
        ("exposure_us", "controller frames' exposure, microseconds (1 to 9000)"),
        ("gain", "controller frames' gain (16 to 255; 16 is the cameras' unity gain and the driver's minimum)"),
        ("time_offset_ms", "controller-to-camera time offset, milliseconds"),
        ("estimate_time_offset", "refine the time offset online (true/false)"),
        ("max_reach_m", "poses farther from the eyes are discarded, metres"),
        ("confirm_after", "further LED poses in a row that confirm a new lock"),
        ("confirm_within_s", "time within which a new lock must be confirmed, seconds"),
        ("restart_after_rejections", "rejected poses in a row before a new lock is tried"),
        ("coast_after_s", "seconds without an LED pose before coasting"),
        ("max_coast_s", "seconds of coasting before the position is given up"),
        ("heading_memory_s", "seconds the last heading still narrows the search when lost"),
        ("search_sigma_px", "blob noise of the error test, pixels"),
        ("min_matches", "fewest LEDs for a new lock"),
        ("min_track_matches", "fewest LEDs to keep following"),
        ("max_coasting_sigma_m", "coasting is drawn while its uncertainty is below this, metres"),
        ("stable_after_s", "tracking needed before the controller is drawn at its measured place again"),
        ("follow_min_leds", "LEDs a pose needs before a controller drawn at its stand-in is drawn at its measured place again"),
        ("tap_check", "judge menu taps by the cameras: aligned only when seen held where shown (true/false)"),
        ("tap_min_leds", "fewest LEDs of the camera measurement that judges a menu tap"),
        ("tap_max_rms_px", "largest reprojection error of that measurement, pixels"),
        ("tap_max_sensor_tilt_deg", "largest tilt disagreement of that measurement with the motion sensor, degrees"),
        ("tap_max_age_s", "oldest that measurement may be at the tap, seconds"),
        ("tap_max_distance_m", "farthest the controller may be from where it is shown at a tap, metres"),
        ("tap_max_heading_deg", "largest pointing heading difference from the shown one at a tap when the heading is assumed, degrees"),
        ("tap_max_heading_deg_from_cameras", "the same when the heading is taken from the cameras, degrees"),
        ("tap_max_elevation_deg", "largest pointing elevation difference from the shown one at a tap, degrees"),
        ("tap_heading_from_cameras", "at an accepted tap take the heading from the cameras (true/false)"),
        ("ghost_controllers", "draw parked controllers' camera ghosts and judge taps for a wearer who sees them (true/false)"),
        ("ghost_min_leds", "fewest LEDs for a ghost to be drawn"),
        ("ghost_max_distance_m", "with ghosts: farthest a tapped controller may be from where it is shown, metres"),
        ("ghost_max_angle_deg", "with ghosts: largest pointing difference from how it is shown, degrees"),
        ("hold_s", "after a loss the last place is held relative to the head this long, seconds"),
        ("leave_speed_mps", "glide to the stand-in after a loss, m/s"),
        ("settle_speed_mps", "glide after a re-acquisition, m/s"),
        ("correction_speed_mps", "fastest correction while following, m/s (plus half the hand's speed)"),
        ("max_frame_wait_ms", "longest a frame set waits for motion samples and head poses"),
        ("led_sync", "send the controllers LED timesyncs and keepalives (true/false; needed for the short frames)"),
        ("led_intensity", "LED intensity / pulse length, 1 to 399 (start value when automatic)"),
        ("led_offset_us", "LED pulse offset from the first controller frame, microseconds (-40000 to 40000; the start: each controller's phase loop finds its own)"),
        ("led_offset_left_us", "the left controller's start pulse offset, microseconds (the phase loop centres it)"),
        ("led_offset_right_us", "the right controller's start pulse offset, microseconds (the phase loop centres it)"),
        ("led_train_type", "the timesyncs' LED train type, 1 to 3 (1: the reference's; see codebrix_hmd_wmr's LedSyncSettings::flags)"),
        ("led_auto_intensity", "steer the LED intensity from the matched blobs' brightness (true/false)"),
        ("short_enough_matches", "short frames: LEDs that make a new lock without the two-thirds-in-view test"),
        ("short_max_search_rms_px", "short frames: largest root mean square error of a new lock, pixels"),
        ("short_max_track_rms_px", "short frames: largest root mean square error while following, pixels"),
        ("sensor_tilt_below_leds", "LED poses with fewer LEDs than this must agree in tilt with the controller's motion sensor"),
        ("max_sensor_tilt_deg", "how far such a pose's tilt may be off the motion sensor's, degrees"),
        ("reference_window_deg", "LED poses turned further than this from the heading reference (the tapped heading, later the one many-LED poses showed; the window widens with the time since it was last confirmed) are discarded, degrees"),
        ("sensor_heading_memory_s", "how long the heading learned from many-LED poses is used after the last, seconds"),
        ("sensor_filter_proportional_gain", "the controllers' own orientation filter: tilt feedback, rad/s per unit error"),
        ("sensor_filter_integral_gain", "the same: integral tilt feedback (gyroscope bias about horizontal axes)"),
        ("sensor_filter_gyro_scale", "the same: every gyroscope reading multiplied by this (offline checks)"),
        ("gyro_bias_teaching", "LED poses teach the controllers' motion sensors their gyroscope bias about the vertical (true/false)"),
        ("gyro_bias_teaching_gain", "the share of a measured drift rate corrected at once (0 to 1)"),
        ("gyro_bias_teaching_max_step_deg_s", "largest change of the gyroscope bias by one measurement, degrees per second"),
        ("gyro_bias_teaching_max_total_deg_s", "largest total gyroscope bias correction, degrees per second"),
        ("gyro_bias_teaching_min_span_s", "shortest time between the two measurements of a drift rate, seconds"),
        ("hold_to_straighten", "an active controller held still at its alignment place gets its heading from the cameras (true/false)"),
        ("hold_to_straighten_s", "how long it must be held there, seconds"),
        ("straighten_on_return", "an active controller back in view after missing a while gets its heading from the cameras when it is off (true/false)"),
        ("straighten_on_return_unseen_s", "it must have been missing (no good pose) at least this long, seconds"),
        ("straighten_on_return_min_change_deg", "and off by more than this, degrees"),
        ("straighten_on_return_agree_s", "shown by good poses agreeing for this long, seconds"),
        ("search_mode", "\"deferred\" (searches behind the frames, the fast path on every frame) or \"inline\" (the first implementation)"),
    ];

    /// Sets the values given in `value` (a JSON object with keys of
    /// [`TUNING_KEYS`](Self::TUNING_KEYS)); returns warnings about unknown keys, or an
    /// error for a value of the wrong type or out of range (nothing is changed then).
    pub fn apply_json(&mut self, value: &serde_json::Value) -> Result<Vec<String>, String> {
        let serde_json::Value::Object(map) = value else {
            return Err("controller tracking settings: expected a JSON object".into());
        };
        let mut c = *self;
        let mut warnings = Vec::new();
        let mut both_offsets = None;
        let mut hand_offsets: [Option<i64>; 2] = [None; 2];
        for (key, v) in map {
            let number = || v.as_f64().filter(|x| x.is_finite()).ok_or_else(|| format!("\"{key}\": expected a number, found {v}"));
            let positive = || number().and_then(|x| if x > 0.0 { Ok(x) } else { Err(format!("\"{key}\": must be more than 0")) });
            let whole = |lo: f64, hi: f64| {
                number().and_then(|x| if x.fract() == 0.0 && (lo..=hi).contains(&x) { Ok(x) } else { Err(format!("\"{key}\": must be a whole number from {lo} to {hi}")) })
            };
            match key.as_str() {
                "frames" => c.frames = v.as_str().and_then(ControllerFrames::parse).ok_or_else(|| format!("\"frames\": expected \"room\", \"short\" or \"both\", found {v}"))?,
                "exposure_us" => c.exposure_us = whole(1.0, 9000.0)? as u16,
                // From the driver's minimum, 16 (unity gain): the camera driver raises
                // anything lower to it, so a lower value is refused rather than silently
                // not used (`codebrix_hmd_wmr::camera::MIN_GAIN`).
                "gain" => c.gain = whole(f64::from(codebrix_hmd_wmr::camera::MIN_GAIN), 255.0)? as u8,
                "time_offset_ms" => {
                    let ms = number()?;
                    if ms.abs() > 50.0 {
                        return Err("\"time_offset_ms\": must be within 50 ms of 0".into());
                    }
                    c.time_offset_ns = (ms * 1e6).round() as i64;
                }
                "estimate_time_offset" => c.estimate_time_offset = v.as_bool().ok_or_else(|| format!("\"{key}\": expected true or false"))?,
                "max_reach_m" => c.tracker.max_reach = positive()?,
                "confirm_after" => c.tracker.confirm_after = whole(0.0, 30.0)? as u32,
                "confirm_within_s" => c.tracker.confirm_within = positive()?,
                "restart_after_rejections" => c.tracker.restart_after_rejections = whole(1.0, 100.0)? as u32,
                "coast_after_s" => c.tracker.coast_after = positive()?,
                "max_coast_s" => c.tracker.max_coast = positive()?,
                "heading_memory_s" => c.tracker.heading_memory = positive()?,
                "search_sigma_px" => c.tracker.search.search_sigma_px = positive()?,
                "min_matches" => c.tracker.search.min_matches = whole(3.0, 32.0)? as usize,
                "min_track_matches" => c.tracker.search.min_track_matches = whole(3.0, 32.0)? as usize,
                "max_coasting_sigma_m" => c.max_coasting_sigma = positive()?,
                "stable_after_s" => c.smoothing.stable_after = number()?.max(0.0),
                "follow_min_leds" => c.smoothing.follow_min_leds = whole(0.0, 32.0)? as usize,
                "tap_check" => c.tap.check = v.as_bool().ok_or_else(|| format!("\"{key}\": expected true or false"))?,
                "tap_min_leds" => c.tap.min_leds = whole(4.0, 32.0)? as usize,
                "tap_max_rms_px" => c.tap.max_rms_px = positive()?,
                "tap_max_sensor_tilt_deg" => c.tap.max_sensor_tilt_deg = positive()?,
                "tap_max_age_s" => c.tap.max_age_s = positive()?,
                "tap_max_distance_m" => c.tap.max_distance_m = positive()?,
                "tap_max_heading_deg" => c.tap.max_heading_deg = positive()?,
                "tap_max_heading_deg_from_cameras" => c.tap.max_heading_deg_from_cameras = positive()?,
                "tap_max_elevation_deg" => c.tap.max_elevation_deg = positive()?,
                "tap_heading_from_cameras" => c.tap.heading_from_cameras = v.as_bool().ok_or_else(|| format!("\"{key}\": expected true or false"))?,
                "ghost_controllers" => {
                    // Whenever the cameras judge menu taps the ghosts are drawn: a wearer cannot line up
                    // what the wearer cannot see; false is refused, by name.
                    if !v.as_bool().ok_or_else(|| format!("\"{key}\": expected true or false"))? {
                        return Err(format!("\"{key}\": false is no longer accepted - whenever the cameras judge menu taps the parked controllers' ghosts are drawn (an application that needs no alignment uses the controllers' inputs only); remove the key"));
                    }
                    c.tap.ghosts = true;
                }
                "ghost_min_leds" => c.tap.ghost_min_leds = whole(4.0, 32.0)? as usize,
                "ghost_max_distance_m" => c.tap.ghost_max_distance_m = positive()?,
                "ghost_max_angle_deg" => c.tap.ghost_max_angle_deg = positive()?,
                "hold_s" => c.smoothing.hold = number()?.max(0.0),
                "leave_speed_mps" => c.smoothing.leave_speed = positive()?,
                "settle_speed_mps" => c.smoothing.settle_speed = positive()?,
                "correction_speed_mps" => c.smoothing.speed = positive()?,
                "max_frame_wait_ms" => c.max_frame_wait = Duration::from_secs_f64(positive()? / 1000.0),
                "led_sync" => c.led.enabled = v.as_bool().ok_or_else(|| format!("\"{key}\": expected true or false"))?,
                "led_intensity" => c.led.intensity = whole(1.0, 399.0)? as u16,
                // (Both hands start at it, unless a hand's own key is given too: applied
                // after the loop, whatever the keys' order.)
                "led_offset_us" => {
                    c.led.offset_us = whole(-40_000.0, 40_000.0)? as i64;
                    both_offsets = Some(c.led.offset_us);
                }
                "led_train_type" => c.led.flags = whole(1.0, 3.0)? as u8,
                "led_offset_left_us" => hand_offsets[0] = Some(whole(-40_000.0, 40_000.0)? as i64),
                "led_offset_right_us" => hand_offsets[1] = Some(whole(-40_000.0, 40_000.0)? as i64),
                "short_enough_matches" => c.short_search.enough_matches = whole(3.0, 32.0)? as usize,
                "short_max_search_rms_px" => c.short_search.max_search_rms_px = positive()?,
                "short_max_track_rms_px" => c.short_search.max_rms_px = positive()?,
                "search_mode" => {
                    c.tracker.search_mode = match v.as_str() {
                        Some("deferred") => codebrix_hmd_constellation::tracker::SearchMode::Deferred,
                        Some("inline") => codebrix_hmd_constellation::tracker::SearchMode::Inline,
                        _ => return Err(format!("\"search_mode\": expected \"deferred\" or \"inline\", found {v}")),
                    }
                }
                "sensor_tilt_below_leds" => c.tracker.sensor_tilt_below_leds = whole(0.0, 64.0)? as usize,
                "max_sensor_tilt_deg" => c.tracker.max_sensor_tilt_deg = positive()?,
                "reference_window_deg" => c.tracker.reference_window = positive()?.to_radians(),
                "sensor_heading_memory_s" => c.tracker.sensor_heading_memory = positive()?,
                "sensor_filter_proportional_gain" => c.tracker.sensor_filter.proportional_gain = number()?.max(0.0) as f32,
                "sensor_filter_integral_gain" => c.tracker.sensor_filter.integral_gain = number()?.max(0.0) as f32,
                "sensor_filter_gyro_scale" => c.tracker.sensor_filter.gyro_scale = positive()? as f32,
                "gyro_bias_teaching" => c.tracker.bias_teaching.enabled = v.as_bool().ok_or_else(|| format!("\"{key}\": expected true or false"))?,
                "gyro_bias_teaching_gain" => c.tracker.bias_teaching.gain = number()?.clamp(0.0, 1.0),
                "gyro_bias_teaching_max_step_deg_s" => c.tracker.bias_teaching.max_step = positive()?.to_radians(),
                "gyro_bias_teaching_min_span_s" => c.tracker.bias_teaching.min_span_s = positive()?,
                "gyro_bias_teaching_max_total_deg_s" => c.tracker.bias_teaching.max_total = positive()?.to_radians(),
                "hold_to_straighten" => c.tap.straighten = v.as_bool().ok_or_else(|| format!("\"{key}\": expected true or false"))?,
                "hold_to_straighten_s" => c.tap.straighten_hold_s = positive()?,
                "straighten_on_return" => c.tap.straighten_on_return = v.as_bool().ok_or_else(|| format!("\"{key}\": expected true or false"))?,
                "straighten_on_return_unseen_s" => c.tap.return_unseen_s = positive()?,
                "straighten_on_return_min_change_deg" => c.tap.return_min_change_deg = positive()?,
                "straighten_on_return_agree_s" => c.tap.return_agree_s = positive()?,
                "led_auto_intensity" => c.led.auto_intensity = v.as_bool().ok_or_else(|| format!("\"{key}\": expected true or false"))?,
                other => warnings.push(format!("unknown controller tracking setting \"{other}\" ignored")),
            }
        }
        if let Some(o) = both_offsets {
            c.led_offsets_us = [o; 2];
        }
        for (i, o) in hand_offsets.into_iter().enumerate() {
            if let Some(o) = o {
                c.led_offsets_us[i] = o;
            }
        }
        *self = c;
        Ok(warnings)
    }

    /// The values of [`TUNING_KEYS`](Self::TUNING_KEYS) as a JSON object.
    pub fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "frames": self.frames.name(),
            "exposure_us": self.exposure_us,
            "gain": self.gain,
            "time_offset_ms": self.time_offset_ns as f64 / 1e6,
            "estimate_time_offset": self.estimate_time_offset,
            "max_reach_m": self.tracker.max_reach,
            "confirm_after": self.tracker.confirm_after,
            "confirm_within_s": self.tracker.confirm_within,
            "restart_after_rejections": self.tracker.restart_after_rejections,
            "coast_after_s": self.tracker.coast_after,
            "max_coast_s": self.tracker.max_coast,
            "heading_memory_s": self.tracker.heading_memory,
            "search_sigma_px": self.tracker.search.search_sigma_px,
            "min_matches": self.tracker.search.min_matches,
            "min_track_matches": self.tracker.search.min_track_matches,
            "max_coasting_sigma_m": self.max_coasting_sigma,
            "stable_after_s": self.smoothing.stable_after,
            "follow_min_leds": self.smoothing.follow_min_leds,
            "hold_s": self.smoothing.hold,
            "leave_speed_mps": self.smoothing.leave_speed,
            "settle_speed_mps": self.smoothing.settle_speed,
            "correction_speed_mps": self.smoothing.speed,
            "max_frame_wait_ms": self.max_frame_wait.as_secs_f64() * 1000.0,
            "led_sync": self.led.enabled,
            "led_intensity": self.led.intensity,
            "led_offset_us": self.led.offset_us,
            "led_train_type": self.led.flags,
            "led_offset_left_us": self.led_offsets_us[0],
            "led_offset_right_us": self.led_offsets_us[1],
            "led_auto_intensity": self.led.auto_intensity,
            "short_enough_matches": self.short_search.enough_matches,
            "short_max_search_rms_px": self.short_search.max_search_rms_px,
            "short_max_track_rms_px": self.short_search.max_rms_px,
            "sensor_tilt_below_leds": self.tracker.sensor_tilt_below_leds,
            "max_sensor_tilt_deg": self.tracker.max_sensor_tilt_deg,
            "search_mode": match self.tracker.search_mode {
                codebrix_hmd_constellation::tracker::SearchMode::Deferred => "deferred",
                codebrix_hmd_constellation::tracker::SearchMode::Inline => "inline",
            },
        });
        // (The menu tap's keys apart: one json! of all keys exceeds the macro's recursion
        // limit.)
        if let serde_json::Value::Object(m) = &mut v {
            let t = self.tap;
            for (k, x) in [
                ("tap_check", serde_json::json!(t.check)),
                ("tap_min_leds", serde_json::json!(t.min_leds)),
                ("tap_max_rms_px", serde_json::json!(t.max_rms_px)),
                ("tap_max_sensor_tilt_deg", serde_json::json!(t.max_sensor_tilt_deg)),
                ("tap_max_age_s", serde_json::json!(t.max_age_s)),
                ("tap_max_distance_m", serde_json::json!(t.max_distance_m)),
                ("tap_max_heading_deg", serde_json::json!(t.max_heading_deg)),
                ("tap_max_heading_deg_from_cameras", serde_json::json!(t.max_heading_deg_from_cameras)),
                ("tap_max_elevation_deg", serde_json::json!(t.max_elevation_deg)),
                ("tap_heading_from_cameras", serde_json::json!(t.heading_from_cameras)),
                ("ghost_controllers", serde_json::json!(t.ghosts)),
                ("ghost_min_leds", serde_json::json!(t.ghost_min_leds)),
                ("ghost_max_distance_m", serde_json::json!(t.ghost_max_distance_m)),
                ("ghost_max_angle_deg", serde_json::json!(t.ghost_max_angle_deg)),
                ("reference_window_deg", serde_json::json!(self.tracker.reference_window.to_degrees())),
                ("sensor_heading_memory_s", serde_json::json!(self.tracker.sensor_heading_memory)),
                ("sensor_filter_proportional_gain", serde_json::json!(self.tracker.sensor_filter.proportional_gain)),
                ("sensor_filter_integral_gain", serde_json::json!(self.tracker.sensor_filter.integral_gain)),
                ("sensor_filter_gyro_scale", serde_json::json!(self.tracker.sensor_filter.gyro_scale)),
                ("gyro_bias_teaching", serde_json::json!(self.tracker.bias_teaching.enabled)),
                ("gyro_bias_teaching_gain", serde_json::json!(self.tracker.bias_teaching.gain)),
                ("gyro_bias_teaching_max_step_deg_s", serde_json::json!(self.tracker.bias_teaching.max_step.to_degrees())),
                ("gyro_bias_teaching_min_span_s", serde_json::json!(self.tracker.bias_teaching.min_span_s)),
                ("gyro_bias_teaching_max_total_deg_s", serde_json::json!(self.tracker.bias_teaching.max_total.to_degrees())),
                ("hold_to_straighten", serde_json::json!(t.straighten)),
                ("hold_to_straighten_s", serde_json::json!(t.straighten_hold_s)),
                ("straighten_on_return", serde_json::json!(t.straighten_on_return)),
                ("straighten_on_return_unseen_s", serde_json::json!(t.return_unseen_s)),
                ("straighten_on_return_min_change_deg", serde_json::json!(t.return_min_change_deg)),
                ("straighten_on_return_agree_s", serde_json::json!(t.return_agree_s)),
            ] {
                m.insert(k.to_string(), x);
            }
        }
        v
    }

    /// The live headset settings these frames need: `base` unchanged for room frames;
    /// for short or both, the frame rate at which the headset `profile` has controller
    /// frames (90 frames per second on the Samsung HMD Odyssey) with the controller frames
    /// exposed at [`exposure_us`](Self::exposure_us) and [`gain`](Self::gain). Refuses a
    /// headset without controller frames.
    pub fn live_config(&self, base: codebrix_hmd_record::LiveConfig, profile: &codebrix_hmd_profile::HeadsetProfile) -> HmdResult<codebrix_hmd_record::LiveConfig> {
        if !self.frames.needs_controller_frames() {
            return Ok(base);
        }
        let model = codebrix_hmd_wmr::camera::CameraModel::from_profile(profile)?;
        let frames = model.controller_frames.as_ref().ok_or_else(|| {
            HmdError::InvalidState(format!("the headset profile \"{}\" describes no controller frames for the short-exposure LED tracking", profile.id))
        })?;
        // The LED sync loops (`crate::led_sync`: their cadence and pulse period) are written
        // for a cycle of one room frame and two controller frames at 90 frames per second,
        // one LED pulse per camera frame: what the Samsung HMD Odyssey's profile describes.
        // Another cycle is a fact a profile can state, but driving it needs those loops
        // generalised first, so it is refused here rather than run wrongly.
        if frames.cycle_length != 3 || frames.frame_rate != codebrix_hmd_record::FrameRate::Hz90 {
            return Err(HmdError::InvalidState(format!(
                "the headset profile \"{}\" describes controller frames in a cycle of {} at {} frames per second; this library's LED sync drives only a cycle of 3 (one room frame, two controller frames) at 90",
                profile.id,
                frames.cycle_length,
                frames.frame_rate.per_second()
            )));
        }
        let rate = frames.frame_rate;
        Ok(codebrix_hmd_record::LiveConfig {
            frame_rate: rate,
            controller_frames: true,
            controller_frame_settings: Some(codebrix_hmd_record::FrameSettings { exposure_us: self.exposure_us, gain: self.gain }),
            ..base
        })
    }
}

/// One hand's published estimate (read by the render thread).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandEstimate {
    /// Whether a controller is connected for this hand.
    pub connected: bool,
    /// The tracking state.
    pub state: PositionState,
    /// The estimate carried forward through every motion sample received (world of the
    /// continuous head track), while the filter exists.
    pub nominal: Option<NominalState>,
    /// Standard deviation of the estimate's velocity (largest axis), m/s.
    pub velocity_sigma: f64,
    /// Standard deviation of the estimate's position (largest axis), metres.
    pub position_sigma: f64,
    /// Counts measurement updates and restarts: a change means the estimate may have
    /// jumped.
    pub generation: u64,
    /// Counts re-acquisitions (filter restarts).
    pub restarts: u64,
    /// The measured heading may be used (tracking for at least
    /// [`ControllerPositionConfig::heading_after`]).
    pub heading_measured: bool,
    /// How long the controller has been tracked without a break, seconds (0 when not
    /// tracking).
    pub tracking_for: f64,
    /// Why the position was last given up.
    pub last_drop: Option<DropCause>,
    /// LEDs matched in the newest frame set with a solution.
    pub leds: usize,
    /// Its reprojection error, pixels.
    pub rms_px: f64,
    /// Distance of the newest estimate from the head, metres.
    pub distance: Option<f64>,
    /// Why the newest frame set's LED pose was not taken (`None`: taken, or no frame set
    /// yet; [`DropCause::NoLedPose`]: none found). The status line reports this, not only
    /// the cause of the last loss: in an unrecorded game session the right
    /// controller's status line said "lost (too few LEDs)" again and again over about half
    /// a minute while poses of 20 to 25 LEDs at about 0.45 px were found and refused (for
    /// a heading off the tapped one).
    pub refused: Option<DropCause>,
    /// The newest LED pose found, whatever became of it (for judging a menu tap; never
    /// drawn): see [`QuietPose`].
    pub quiet: Option<QuietPose>,
    /// The heading of the LED poses of many LEDs (see [`TAP_HEADING_MIN_LEDS`]) found in
    /// the last [`TAP_HEADING_WINDOW_S`] minus the wearer's tapped heading: the median,
    /// degrees, and how many poses (`None` before the tap or without such poses).
    pub tap_heading: Option<(f64, usize)>,
    /// The gyroscope bias correction the LED poses have taught the motion sensor so far
    /// (rad/s, controller frame; `codebrix_hmd_constellation::tracker::BiasTeacher`) and how many
    /// corrections; handed to the controller's own orientation filter (the drawn heading).
    pub gyro_bias_taught: (glam::Vec3, u32),
}

/// LED poses of at least this many LEDs go into the tapped-heading comparison
/// ([`HandEstimate::tap_heading`]); chosen as the tracker's `heading_learn_leds`, 10 (no
/// pose of 8 or more LEDs was misidentified in the guided recordings).
pub const TAP_HEADING_MIN_LEDS: usize = 10;
/// The window of [`HandEstimate::tap_heading`], seconds (chosen, 2; not derived from a
/// measurement).
pub const TAP_HEADING_WINDOW_S: f64 = 2.0;

/// The newest LED pose of a controller as found in one frame set, kept as measured: not
/// filtered, not drawn, and whether or not the tracker took it. Used for one purpose
/// only, to judge the wearer's menu tap (`ControllerPositionTracker::judge_tap`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuietPose {
    /// Controller origin (the LED ring's centre) in the head tracker's world, metres.
    pub position: DVec3,
    /// World from controller.
    pub orientation: DQuat,
    /// LEDs matched.
    pub leds: usize,
    /// Reprojection error, pixels.
    pub rms_px: f64,
    /// The blobs fit like real LEDs (the tracker's error test).
    pub consistent: bool,
    /// Tilt between the pose and the controller's own motion sensor, degrees (NaN while
    /// the sensor's filter has not settled).
    pub sensor_tilt_deg: f64,
    /// Host time of the middle of the frame set's exposure, nanoseconds.
    pub host_ns: u64,
}

impl Default for HandEstimate {
    fn default() -> Self {
        Self {
            connected: false,
            state: PositionState::NotAcquired,
            nominal: None,
            velocity_sigma: f64::INFINITY,
            position_sigma: f64::INFINITY,
            generation: 0,
            restarts: 0,
            heading_measured: false,
            tracking_for: 0.0,
            last_drop: None,
            leds: 0,
            rms_px: f64::NAN,
            distance: None,
            refused: None,
            quiet: None,
            gyro_bias_taught: (glam::Vec3::ZERO, 0),
            tap_heading: None,
        }
    }
}

/// Counters of one hand.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HandStats {
    /// Seconds (of processed frame sets) in each state: not acquired, tracking,
    /// coasting, lost.
    pub seconds: [f64; 4],
    /// Seconds while no controller was connected.
    pub seconds_disconnected: f64,
    /// Frame sets with an LED solution.
    pub solved: u64,
    /// Solutions the filter accepted.
    pub accepted: u64,
    /// Solutions the filter rejected (outside its gate).
    pub rejected: u64,
    /// Re-acquisitions (confirmed restarts of the filter).
    pub restarts: u64,
    /// Candidates given up unconfirmed (false-positive rejections).
    pub candidates_dropped: u64,
    /// Solutions discarded as out of reach.
    pub out_of_reach: u64,
    /// Motion samples received.
    pub samples: u64,
    /// Motion samples dropped (out of time order after the mapping, or before the
    /// clocks were known).
    pub samples_dropped: u64,
    /// Losses (tracking or coasting to lost) by cause, in the order of [`DropCause::ALL`].
    pub drops: [u32; 8],
    /// Solutions that failed the error test.
    pub error_test_failures: u64,
    /// Solutions discarded for a heading off the tapped one.
    pub heading_mismatches: u64,
}

/// Why a controller's position was given up (the commonest reason over the frame sets
/// since its last accepted LED pose).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DropCause {
    /// No LED pose was found (too few LEDs in view, or none matched).
    NoLedPose,
    /// Poses were found farther from the head than the reach limit.
    OutOfReach,
    /// Poses failed the error test (their blobs do not fit like LEDs).
    ErrorTest,
    /// New poses were not confirmed by the next frame sets.
    Unconfirmed,
    /// Poses disagreed with the filter's prediction (outside its gate).
    FilterRejected,
    /// The head tracker gave no position (its own coasting or loss).
    HeadNotTracked,
    /// Poses were turned too far from the heading the wearer set by the menu tap.
    HeadingMismatch,
    /// Poses of few LEDs were tilted or turned off the controller's own motion sensor (by
    /// default poses of fewer than 7 LEDs whose tilt is more than 12 degrees off, and of
    /// fewer than 8 whose heading is more than 25 degrees off the one recent many-LED
    /// poses showed: `codebrix_hmd_constellation`'s `TrackerConfig::sensor_tilt_below_leds`,
    /// `max_sensor_tilt_deg`, `sensor_heading_below_leds`, `max_sensor_heading_deg`).
    TiltMismatch,
}

impl DropCause {
    /// Every cause, in the order of [`HandStats::drops`].
    pub const ALL: [DropCause; 8] = [
        DropCause::NoLedPose,
        DropCause::OutOfReach,
        DropCause::ErrorTest,
        DropCause::Unconfirmed,
        DropCause::FilterRejected,
        DropCause::HeadNotTracked,
        DropCause::HeadingMismatch,
        DropCause::TiltMismatch,
    ];

    /// A short description.
    pub fn name(self) -> &'static str {
        match self {
            DropCause::NoLedPose => "too few LEDs",
            DropCause::OutOfReach => "out of reach",
            DropCause::ErrorTest => "error test",
            DropCause::Unconfirmed => "unconfirmed",
            DropCause::FilterRejected => "filter rejected",
            DropCause::HeadNotTracked => "head pose coasting",
            DropCause::HeadingMismatch => "heading off the tapped one",
            DropCause::TiltMismatch => "tilt or heading off the motion sensor's",
        }
    }

    /// Position in [`DropCause::ALL`].
    pub fn index(self) -> usize {
        DropCause::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }
}

/// The index into [`HandStats::seconds`] of a state.
pub fn state_index(state: PositionState) -> usize {
    match state {
        PositionState::NotAcquired => 0,
        PositionState::Tracking => 1,
        PositionState::Coasting => 2,
        PositionState::Lost => 3,
    }
}

/// Counters of the whole component.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ControllerPositionStats {
    /// Per hand (index with [`Hand::index`]).
    pub hands: [HandStats; 2],
    /// Frame sets received.
    pub frames_received: u64,
    /// Frame sets processed.
    pub frames_processed: u64,
    /// Frame sets dropped because too many were waiting.
    pub frames_dropped: u64,
    /// Frame sets processed without a head pose (skipped).
    pub frames_without_head: u64,
    /// Frame sets processed before the motion samples or head poses had caught up
    /// (after waiting [`ControllerPositionConfig::max_frame_wait`]).
    pub frames_waited_out: u64,
    /// Of those, frame sets whose controller motion samples had not caught up.
    pub waited_for_samples: u64,
    /// Of those, frame sets whose head poses had not caught up.
    pub waited_for_head: u64,
    /// Processing time per frame set, seconds (detection and tracking).
    pub processing: Vec<f32>,
    /// Latency from a frame set's exposure to its result being published, seconds
    /// (exposure to arrival on the host, by the headset clock, plus arrival to publication).
    pub latency: Vec<f32>,
    /// Mean blobs per camera image over the processed frame sets.
    pub mean_blobs: f64,
    /// The time offset in use, nanoseconds.
    pub time_offset_ns: i64,
    /// Online estimates of the time offset made (and applied).
    pub time_offset_updates: u32,
    /// Times the head track re-anchored its world.
    pub head_reanchors: u32,
    /// Searches run behind the frames (see [`codebrix_hmd_constellation::tracker::SearchMode`]):
    /// their durations, seconds.
    pub search_seconds: Vec<f32>,
    /// The fast path's and the searches' counters.
    pub search: codebrix_hmd_constellation::tracker::SearchCounters,
    /// Per hand, with [`ControllerPositionConfig::keep_log`]: what the accepted
    /// well-lit poses (12 LEDs or more) said about each LED and the blobs near the
    /// controller ([`LedCensus`]).
    pub census: [LedCensus; 2],
    /// Per processed frame set and connected controller, when
    /// [`ControllerPositionConfig::keep_log`] is set.
    pub log: Vec<LogRow>,
    /// With [`ControllerPositionConfig::keep_log`]: per accepted pose of 10 LEDs or more
    /// (short and room frames), every LED that faces a camera inside its image, and what
    /// was there ([`LedProbe`]); at most 2 000 000.
    pub probes: Vec<LedProbe>,
    /// With [`ControllerPositionConfig::keep_log`]: in controller frame sets where both
    /// controllers have an accepted pose of 10 LEDs or more, every blob that neither
    /// pose explains ([`StrayBlob`]); at most 500 000. For looking for reflections of
    /// the LEDs (a glossy object near a controller would show a second, weaker, mirrored
    /// copy of part of its ring).
    pub strays: Vec<StrayBlob>,
    /// Per hand: the heading of every LED pose of [`TAP_HEADING_MIN_LEDS`] or more found
    /// after the menu tap, minus the tapped heading, degrees (at most 200 000).
    pub tap_heading_diffs: [Vec<f32>; 2],
}

/// A blob of a controller frame set that neither controller's accepted pose explains: not
/// matched, and farther than 15 px from every model LED of either pose as projected
/// (facing the camera or not).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrayBlob {
    /// Frame time, seconds (sensor clock).
    pub time: f64,
    /// Rig camera.
    pub camera: u8,
    /// Centre, pixels.
    pub x: f32,
    /// Centre, pixels.
    pub y: f32,
    /// Peak brightness (0 to 255).
    pub peak: u8,
    /// Summed energy.
    pub energy: f32,
    /// Pixels.
    pub pixels: u32,
    /// The left and right controllers' origins (ring centres) projected into that camera,
    /// pixels (NaN when outside its lens model).
    pub ring_px: [[f32; 2]; 2],
    /// Distance to the nearest projected LED of either pose, pixels.
    pub nearest_led_px: f32,
    /// Mean peak of the blobs matched to the left and the right pose in that camera.
    pub matched_peak: [f32; 2],
}

/// One LED of an accepted pose that faces a camera (for finding LEDs that are dark,
/// hidden, driven differently, or placed differently from their model).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LedProbe {
    /// Frame time, seconds (sensor clock).
    pub time: f64,
    /// Hand index.
    pub hand: u8,
    /// A room frame (long exposure) rather than a short controller frame.
    pub room: bool,
    /// LED.
    pub led: u8,
    /// Rig camera.
    pub camera: u8,
    /// Cosine between the LED's normal and the direction to the camera.
    pub facing: f32,
    /// The ring's rim hides it from the camera (by the model).
    pub ring_hidden: bool,
    /// LEDs matched in the pose.
    pub pose_leds: u8,
    /// Distance of the controller from the head, metres.
    pub distance: f32,
    /// The LED was matched to a blob in this camera.
    pub matched: bool,
    /// The matched blob's peak (0 when not matched).
    pub matched_peak: u8,
    /// The nearest blob not matched to this pose within 30 pixels of the LED's
    /// projection: offset in pixels and its peak (peak 0: none).
    pub near: (f32, f32, u8),
}

/// Per LED of a controller: how often it should have been seen and was; and where the
/// blobs near the controller that no LED explained were (for dead LEDs and for lights on
/// the controller its model lacks).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LedCensus {
    /// Per LED and camera view: frames in which it should have been seen.
    pub expected: Vec<u32>,
    /// Per LED: frames in which it was matched.
    pub matched: Vec<u32>,
    /// Frames counted.
    pub frames: u32,
    /// Unexplained blobs as points in the controller frame (the point of the blob's ray
    /// nearest the ring's circle), metres; at most 20 000.
    pub unexplained: Vec<[f64; 3]>,
}

/// One frame set's record of one controller (for analysis).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogRow {
    /// Frame time, seconds on the sensor clock.
    pub time: f64,
    /// Hand index.
    pub hand: usize,
    /// State after the frame set.
    pub state: PositionState,
    /// An LED solution was found.
    pub solved: bool,
    /// Its distance from the head, metres.
    pub distance: f64,
    /// Its reprojection error, pixels.
    pub rms_px: f64,
    /// LEDs matched.
    pub leds: usize,
    /// Its blobs passed the error test.
    pub consistent: bool,
    /// The filter (or a candidate) took it.
    pub accepted: bool,
    /// It went to a candidate filter.
    pub candidate: bool,
    /// Discarded as out of reach.
    pub out_of_reach: bool,
    /// The filter's estimate's distance from the head, metres.
    pub estimate_distance: Option<f64>,
    /// The filter's position in the head tracker's (continuous) world, metres, while
    /// tracking or coasting.
    pub estimate_world: Option<[f64; 3]>,
    /// The LED solution's position in the same world, metres (before the filter).
    pub solution_world: Option<[f64; 3]>,
    /// The solution was fitted to blobs labelled in earlier frames.
    pub from_labels: bool,
    /// The controller was lost in this frame set, for this reason.
    pub lost: Option<DropCause>,
    /// Processing time of the frame set, seconds.
    pub processing: f32,
    /// Angle between the LED solution's tilt and the motion sensor's (gravity in the
    /// controller frame by each), degrees (`NaN` without a solution).
    pub solution_tilt_deg: f64,
    /// The same for the filter's orientation, degrees (`NaN` without a filter).
    pub filter_tilt_deg: f64,
    /// The filter's speed, m/s (`NaN` without a filter).
    pub speed: f64,
    /// Length of the filter's accelerometer bias, m/s^2 (`NaN` without a filter).
    pub accel_bias: f64,
    /// The heading (yaw about +Y, degrees, -180 to 180) of this frame's LED pose in the
    /// world, minus that of the controller's own orientation filter (fed by its motion
    /// sensor only, its heading arbitrary): the turn about the vertical from the motion
    /// sensor's frame to the world that the LED pose implies. For checking that the LED
    /// poses and the motion sensor agree up to a constant (a drift of a few degrees per
    /// minute at most): a spread or a second cluster means LED poses turned against the
    /// controller (misidentified LEDs). NaN without both.
    pub sensor_yaw_offset_deg: f64,
    /// This frame's LED pose orientation in the world (x, y, z, w), if any; and the
    /// orientation of the controller's own orientation filter (motion sensor only, its
    /// heading arbitrary) at the frame, for offline comparisons of the two.
    pub led_orientation: Option<[f64; 4]>,
    /// See [`led_orientation`](Self::led_orientation).
    pub sensor_orientation: Option<[f64; 4]>,
    /// The head pose of the frame set in the head tracker's world: position (metres) and
    /// orientation (x, y, z, w), for offline comparisons with places shown relative to
    /// the head (the parked controllers).
    pub head_world: ([f64; 3], [f64; 4]),
    /// Why this frame set gave the filter no LED pose (`None`: one was accepted), as
    /// counted for [`HandStats::drops`].
    pub refused: Option<DropCause>,
    /// How far this frame's LED pose is turned about the vertical from the heading the
    /// wearer's menu tap gave the controller (the drawn heading: the tap's turn applied to
    /// the motion sensor's orientation), degrees; NaN without a pose or a tap. This is the
    /// drift of the drawn heading against the cameras (the status line's "LED heading X deg
    /// from the tapped one").
    pub reference_offset_deg: f64,
    /// The gyroscope bias correction taught to this controller's motion sensor so far by
    /// the LED poses (`codebrix_hmd_constellation::tracker::BiasTeacher`), rad/s, controller frame.
    pub gyro_bias_taught: [f64; 3],
}

/// Why a frame set gave the filter no LED pose; `None` when one was accepted.
fn frame_cause(head_known: bool, report: &codebrix_hmd_constellation::tracker::ControllerFrameReport) -> Option<DropCause> {
    if report.accepted {
        return None;
    }
    Some(if !head_known {
        DropCause::HeadNotTracked
    } else if report.heading_mismatch {
        DropCause::HeadingMismatch
    } else if report.tilt_mismatch {
        DropCause::TiltMismatch
    } else if report.out_of_reach {
        DropCause::OutOfReach
    } else if report.candidate_dropped {
        DropCause::Unconfirmed
    } else {
        match &report.solution {
            None => DropCause::NoLedPose,
            Some(s) if !s.consistent => DropCause::ErrorTest,
            Some(_) => DropCause::FilterRejected,
        }
    })
}

/// A frame set's blobs, detected elsewhere (offline evaluation runs detection once and
/// the tracking many times).
#[derive(Debug, Clone)]
pub struct DetectedFrameSet {
    /// What the frames were exposed for.
    pub kind: CameraFrameKind,
    /// Exposure time on the headset motion sensor's clock, nanoseconds.
    pub sensor_time_ns: u64,
    /// Middle of the exposure, host clock, nanoseconds.
    pub host_exposure_ns: u64,
    /// When the frame set was handed over, host clock, nanoseconds.
    pub host_delivered_ns: u64,
    /// The blobs per rig camera (detected with the settings for `kind`, only those the
    /// lens model covers).
    pub blobs: Vec<Vec<Blob>>,
}

/// What reaches the component's thread.
#[derive(Debug)]
pub enum ControllerInput {
    /// A camera frame set (already filtered by kind), with the instant it arrived.
    Frames(FrameSet, Instant),
    /// A frame set's blobs, already detected (offline), with the instant it arrived.
    Blobs(DetectedFrameSet, Instant),
    /// A headset motion sensor report: its newest sample's sensor time and the host time
    /// it was read.
    Clock {
        /// Sensor time, nanoseconds.
        device_ns: u64,
        /// Host time, `CLOCK_MONOTONIC` nanoseconds.
        host_ns: u64,
    },
    /// The head tracker's newest output.
    Head(HeadSample),
    /// A controller started streaming.
    Started(Hand, Box<ControllerCalibration>),
    /// A controller stopped.
    Stopped(Hand),
    /// The orientation the wearer's alignment (menu tap) gives a controller now, in the
    /// head tracker's world: its heading becomes the LED tracking's heading reference.
    Reference(Hand, DQuat),
    /// The wearer activated `hand`'s controller by its menu tap: its optical tracking
    /// starts afresh (menu button alignment rule, see `crate::controllers`).
    Activated(Hand),
    /// Motion samples of a controller, read at host time `host_ns`.
    Motion {
        /// Hand.
        hand: Hand,
        /// Calibrated samples, device timestamps.
        samples: Vec<ImuSample>,
        /// Host time of the read, nanoseconds.
        host_ns: u64,
    },
}

/// A head tracker output as the component needs it.
pub fn head_sample_of(out: &VioOutput) -> HeadSample {
    HeadSample {
        time_ns: out.timestamp_ns as i64,
        orientation: out.orientation,
        position: out.position.filter(|_| matches!(out.status, TrackingStatus::Tracking | TrackingStatus::Degraded)),
        velocity: out.velocity,
        velocity_sigma: out.velocity_sigma.max_element(),
        position_sigma: out.position_sigma.max_element(),
        time_offset_ns: (out.time_offset * 1e9) as i64,
        resets: out.resets,
        coasting: out.status == TrackingStatus::Degraded,
    }
}

/// The start of the note a recording gets for every head tracker output (see
/// [`head_note`]): with them an offline replay (`hmd-tool led-eval`) has the head poses
/// the LED tracking had live, without re-running the head tracker, and so without the
/// room frames (a lean recording, `codebrix_hmd_record::WriterOptions::room_frames_every`).
pub const HEAD_NOTE: &str = "head sample";

/// The text of a head sample's note: [`HEAD_NOTE`], then the time (ns), orientation
/// (x y z w, or "-"), position (x y z, or "-"), velocity, the velocity's and position's
/// standard deviations, the camera time offset (ns), resets and coasting (0/1).
pub fn head_note(s: &HeadSample) -> String {
    let q = s.orientation.map_or("- - - -".to_string(), |q| format!("{:.7} {:.7} {:.7} {:.7}", q.x, q.y, q.z, q.w));
    let p = s.position.map_or("- - -".to_string(), |p| format!("{:.5} {:.5} {:.5}", p.x, p.y, p.z));
    format!(
        "{HEAD_NOTE} {} {q} {p} {:.4} {:.4} {:.4} {:.5} {:.5} {} {} {}",
        s.time_ns,
        s.velocity.x,
        s.velocity.y,
        s.velocity.z,
        s.velocity_sigma,
        s.position_sigma,
        s.time_offset_ns,
        s.resets,
        u8::from(s.coasting)
    )
}

/// Reads a note written by [`head_note`].
pub fn parse_head_note(text: &str) -> Option<HeadSample> {
    let rest = text.strip_prefix(HEAD_NOTE)?;
    let f: Vec<&str> = rest.split_whitespace().collect();
    if f.len() != 16 {
        return None;
    }
    let n = |i: usize| f[i].parse::<f64>().ok();
    let orientation = if f[1] == "-" { None } else { Some(DQuat::from_xyzw(n(1)?, n(2)?, n(3)?, n(4)?)) };
    let position = if f[5] == "-" { None } else { Some(DVec3::new(n(5)?, n(6)?, n(7)?)) };
    Some(HeadSample {
        time_ns: f[0].parse().ok()?,
        orientation,
        position,
        velocity: DVec3::new(n(8)?, n(9)?, n(10)?),
        velocity_sigma: n(11)?,
        position_sigma: n(12)?,
        time_offset_ns: f[13].parse().ok()?,
        resets: f[14].parse().ok()?,
        coasting: f[15] == "1",
    })
}

struct PendingFrame {
    source: FrameSource,
    kind: CameraFrameKind,
    time_ns: i64,
    host_exposure_ns: u64,
    host_delivered_ns: u64,
    arrived: Instant,
}

enum FrameSource {
    Images(FrameSet),
    Blobs(Vec<Vec<Blob>>),
}

/// What one hand needs for the online time offset estimate.
#[derive(Default)]
struct OffsetData {
    optical: VecDeque<OrientationSample>,
    /// Gyroscope samples at their mapped times (without the offset).
    gyro: VecDeque<GyroSample>,
}

/// The deterministic part of the live controller tracking: no threads, no clocks of its
/// own; driven by [`ControllerPositionCore::input`] and [`ControllerPositionCore::step`].
pub struct ControllerPositionCore {
    config: ControllerPositionConfig,
    rig: CameraRig,
    tracker: ConstellationTracker,
    connected: [bool; 2],
    controller_clocks: [ClockEstimator; 2],
    headset_clock: ClockEstimator,
    heads: HeadTrack,
    pending: VecDeque<PendingFrame>,
    queued: [VecDeque<ImuSample>; 2],
    last_mapped_ns: [Option<i64>; 2],
    last_motion_host_ns: [Option<u64>; 2],
    host_now_ns: u64,
    last_frame_ns: Option<i64>,
    offset_ns: i64,
    offset_data: [OffsetData; 2],
    last_offset_estimate_ns: Option<i64>,
    published: [HandEstimate; 2],
    tracking_since_ns: [Option<i64>; 2],
    /// Per hand: frame sets without an accepted pose since the last one, by cause.
    causes: [[u32; 8]; 2],
    /// Per hand: the state after the previous frame set.
    report_state: [PositionState; 2],
    /// Per hand: the heading reference's yaw, radians.
    reference_yaw: [Option<f64>; 2],
    /// Per hand: (frame time ns, heading of a many-LED pose minus the tapped heading,
    /// degrees) over the last [`TAP_HEADING_WINDOW_S`].
    tap_headings: [VecDeque<(i64, f64)>; 2],
    stats: ControllerPositionStats,
    blob_total: f64,
    led_sync: Option<Arc<crate::led_sync::LedSync>>,
    searcher: Searcher,
}

/// Runs the searches behind the frames: on a thread of its own, or (offline) right after
/// the frame set with the result held for the next one.
enum Searcher {
    Thread {
        requests: std::sync::mpsc::SyncSender<SearchJob>,
        results: Receiver<codebrix_hmd_constellation::tracker::SearchResult>,
        busy: bool,
        waiting: Option<Box<SearchJob>>,
        handle: Option<JoinHandle<()>>,
    },
    Inline {
        held: Option<Box<codebrix_hmd_constellation::tracker::SearchResult>>,
    },
}

/// A search request with what the search needs.
struct SearchJob {
    request: codebrix_hmd_constellation::tracker::SearchRequest,
    models: Vec<LedModel>,
    config: codebrix_hmd_constellation::SearchConfig,
}

impl Searcher {
    fn new(rig: &CameraRig, thread: bool) -> Self {
        if !thread {
            return Searcher::Inline { held: None };
        }
        let (requests, request_rx) = std::sync::mpsc::sync_channel::<SearchJob>(1);
        let (result_tx, results) = std::sync::mpsc::channel();
        let rig = rig.clone();
        let handle = std::thread::Builder::new()
            .name("hmd-ctrl-search".into())
            .spawn(move || {
                while let Ok(job) = request_rx.recv() {
                    let r = codebrix_hmd_constellation::tracker::run_search(&job.request, &rig, &job.models, &job.config);
                    if result_tx.send(r).is_err() {
                        break;
                    }
                }
            });
        match handle {
            Ok(h) => Searcher::Thread { requests, results, busy: false, waiting: None, handle: Some(h) },
            // Without a thread the searches run after their frame sets.
            Err(_) => Searcher::Inline { held: None },
        }
    }

    /// Results ready now.
    fn take_results(&mut self) -> Vec<codebrix_hmd_constellation::tracker::SearchResult> {
        match self {
            Searcher::Thread { requests, results, busy, waiting, .. } => {
                let mut out = Vec::new();
                while let Ok(r) = results.try_recv() {
                    *busy = false;
                    out.push(r);
                }
                if !*busy && let Some(job) = waiting.take() {
                    *busy = requests.try_send(*job).is_ok();
                }
                out
            }
            Searcher::Inline { held } => held.take().into_iter().map(|r| *r).collect(),
        }
    }

    /// A new request (an older one still waiting is dropped).
    fn submit(&mut self, job: SearchJob, rig: &CameraRig) {
        match self {
            Searcher::Thread { requests, busy, waiting, .. } => {
                if *busy {
                    *waiting = Some(Box::new(job));
                } else {
                    *busy = requests.try_send(job).is_ok();
                }
            }
            Searcher::Inline { held } => {
                *held = Some(Box::new(codebrix_hmd_constellation::tracker::run_search(&job.request, rig, &job.models, &job.config)));
            }
        }
    }
}

impl Drop for Searcher {
    fn drop(&mut self) {
        if let Searcher::Thread { requests, handle, .. } = self {
            // Closing the request channel ends the thread.
            let (dead, _) = std::sync::mpsc::sync_channel(1);
            drop(std::mem::replace(requests, dead));
            if let Some(h) = handle.take() {
                let _ = h.join();
            }
        }
    }
}

impl ControllerPositionCore {
    /// Connects the LED sync: the brightness of the blobs matched to each controller in
    /// short-exposure frames, and brisk accelerations, steer its intensity.
    pub fn set_led_sync(&mut self, led_sync: Option<Arc<crate::led_sync::LedSync>>) {
        self.led_sync = led_sync;
    }

    /// A core for a headset with `calibration`.
    pub fn new(calibration: &HeadsetCalibration, config: ControllerPositionConfig) -> HmdResult<Self> {
        let rig = CameraRig::from_calibration(calibration)?;
        let rig_for_search = rig.clone();
        let empty = |hand| LedModel::new(hand, Vec::new(), DVec3::ZERO);
        let tracker = ConstellationTracker::new(rig.clone(), vec![empty(Hand::Left), empty(Hand::Right)], config.tracker);
        Ok(Self {
            config,
            rig,
            tracker,
            connected: [false; 2],
            controller_clocks: [ClockEstimator::new(1_000_000_000, 60), ClockEstimator::new(1_000_000_000, 60)],
            headset_clock: ClockEstimator::default(),
            heads: HeadTrack::new(config.head),
            pending: VecDeque::new(),
            queued: [VecDeque::new(), VecDeque::new()],
            last_mapped_ns: [None; 2],
            last_motion_host_ns: [None; 2],
            host_now_ns: 0,
            last_frame_ns: None,
            offset_ns: config.time_offset_ns,
            offset_data: Default::default(),
            last_offset_estimate_ns: None,
            published: [HandEstimate::default(); 2],
            tracking_since_ns: [None; 2],
            causes: [[0; 8]; 2],
            report_state: [PositionState::NotAcquired; 2],
            reference_yaw: [None; 2],
            tap_headings: [VecDeque::new(), VecDeque::new()],
            stats: ControllerPositionStats { time_offset_ns: config.time_offset_ns, ..Default::default() },
            blob_total: 0.0,
            led_sync: None,
            searcher: Searcher::new(&rig_for_search, config.search_thread),
        })
    }

    /// The settings.
    pub fn config(&self) -> &ControllerPositionConfig {
        &self.config
    }

    /// The counters.
    pub fn stats(&self) -> &ControllerPositionStats {
        &self.stats
    }

    /// The per-hand estimates as published after the last step.
    pub fn published(&self) -> [HandEstimate; 2] {
        self.published
    }

    /// The newest continuous head sample.
    pub fn head(&self) -> Option<ContinuousHead> {
        self.heads.latest()
    }

    /// Frame sets waiting.
    pub fn frames_waiting(&self) -> usize {
        self.pending.len()
    }

    /// Takes one input.
    pub fn input(&mut self, input: ControllerInput) {
        match input {
            ControllerInput::Frames(set, arrived) => {
                self.stats.frames_received += 1;
                self.host_now_ns = self.host_now_ns.max(set.host_delivered_ns);
                let Some(kind) = set.kind() else { return };
                if !self.config.frames.uses(kind) {
                    return;
                }
                let Some(time) = set.sensor_time_ns() else { return };
                let host_exposure_ns = set.frames.first().map_or(0, |f| f.host_exposure_midpoint_ns);
                let host_delivered_ns = set.host_delivered_ns;
                self.queue(PendingFrame { source: FrameSource::Images(set), kind, time_ns: time as i64, host_exposure_ns, host_delivered_ns, arrived });
            }
            ControllerInput::Blobs(d, arrived) => {
                self.stats.frames_received += 1;
                self.host_now_ns = self.host_now_ns.max(d.host_delivered_ns);
                if !self.config.frames.uses(d.kind) {
                    return;
                }
                self.queue(PendingFrame {
                    source: FrameSource::Blobs(d.blobs),
                    kind: d.kind,
                    time_ns: d.sensor_time_ns as i64,
                    host_exposure_ns: d.host_exposure_ns,
                    host_delivered_ns: d.host_delivered_ns,
                    arrived,
                });
            }
            ControllerInput::Clock { device_ns, host_ns } => {
                self.headset_clock.add(device_ns, host_ns);
                self.host_now_ns = self.host_now_ns.max(host_ns);
            }
            ControllerInput::Head(sample) => self.heads.add(&sample),
            ControllerInput::Started(hand, calibration) => {
                let i = hand.index();
                if let Some(sync) = &self.led_sync {
                    sync.controller_started(hand, self.host_now_ns);
                }
                self.tracker.set_model(i, LedModel::from_calibration(hand, &calibration));
                self.reference_yaw[i] = None;
                self.connected[i] = true;
                self.controller_clocks[i] = ClockEstimator::new(1_000_000_000, 60);
                self.queued[i].clear();
                self.last_mapped_ns[i] = None;
                self.last_motion_host_ns[i] = None;
                self.tracking_since_ns[i] = None;
                self.offset_data[i] = OffsetData::default();
                self.published[i] = HandEstimate { connected: true, ..HandEstimate::default() };
            }
            ControllerInput::Reference(hand, world_from_controller) => {
                let i = hand.index();
                if let Some(raw) = self.tracker.raw_sensor_orientation(i) {
                    // The rotation about +Y from the tracker's own orientation filter to the
                    // tapped heading, smoothed (the two filters see the same motion samples
                    // and differ by little and slowly). 0.1 of the difference per call, at
                    // one call per rendered frame (90 a second): a time constant of about
                    // 0.1 s (CHOSEN).
                    let delta = world_from_controller * raw.inverse();
                    let (yaw, _, _) = delta.to_euler(glam::EulerRot::YXZ);
                    let wrap = |a: f64| (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
                    let smoothed = match self.reference_yaw[i] {
                        Some(old) => wrap(old + 0.1 * wrap(yaw - old)),
                        None => yaw,
                    };
                    self.reference_yaw[i] = Some(smoothed);
                    self.tracker.set_heading_reference(i, Some(DQuat::from_rotation_y(smoothed)));
                }
            }
            ControllerInput::Stopped(hand) => {
                let i = hand.index();
                self.reference_yaw[i] = None;
                self.tracker.reset(i);
                self.connected[i] = false;
                self.queued[i].clear();
                self.last_mapped_ns[i] = None;
                self.published[i] = HandEstimate::default();
            }
            ControllerInput::Activated(hand) => {
                // The menu button alignment rule (see `crate::controllers`): nothing the
                // cameras measured while the controller dangled before its tap carries
                // into its tracked state. The position filter, candidates, the heading
                // reference and learned heading offsets, the blob labels, the loss-cause
                // counts, the published estimate and the tapped-heading window start
                // afresh, and the LED sync drops its brightness references
                // (`crate::led_sync::HandLoop::activated`); the motion sensor's own
                // orientation filter (no camera in it), the time offset and the LED
                // timing are kept.
                let i = hand.index();
                self.tracker.restart_tracking(i);
                self.reference_yaw[i] = None;
                self.tracking_since_ns[i] = None;
                self.causes[i] = [0; 8];
                self.report_state[i] = PositionState::NotAcquired;
                self.tap_headings[i].clear();
                self.published[i] = HandEstimate { connected: self.connected[i], ..HandEstimate::default() };
                if let Some(sync) = &self.led_sync {
                    sync.controller_activated(hand, self.host_now_ns);
                }
            }
            ControllerInput::Motion { hand, samples, host_ns } => {
                let i = hand.index();
                // (The waiting limit is judged on the headset's own times only: a replayed
                // controller's clock need not run exactly with the replayed headset's.)
                if !self.connected[i] {
                    return;
                }
                self.last_motion_host_ns[i] = Some(host_ns);
                if let Some(sync) = &self.led_sync
                    && let Some(peak) = samples.iter().map(|s| s.accel.length()).reduce(f32::max)
                {
                    sync.report_acceleration(hand, peak, host_ns);
                }
                for s in &samples {
                    self.stats.hands[i].samples += 1;
                    self.controller_clocks[i].add(s.timestamp_ns, host_ns);
                    let mapped = self.controller_clocks[i]
                        .device_to_host(s.timestamp_ns)
                        .and_then(|h| self.headset_clock.host_to_device(h))
                        .map(|t| t as i64);
                    let Some(mapped) = mapped else {
                        self.stats.hands[i].samples_dropped += 1;
                        continue;
                    };
                    if self.config.estimate_time_offset {
                        let data = &mut self.offset_data[i];
                        data.gyro.push_back(GyroSample { time_ns: mapped, gyro: s.gyro.as_dvec3() });
                        while data.gyro.front().is_some_and(|g| mapped - g.time_ns > 25_000_000_000) {
                            data.gyro.pop_front();
                        }
                    }
                    let t = mapped + self.offset_ns;
                    if self.last_mapped_ns[i].is_some_and(|last| t <= last) {
                        self.stats.hands[i].samples_dropped += 1;
                        continue;
                    }
                    self.last_mapped_ns[i] = Some(t);
                    self.queued[i].push_back(ImuSample { timestamp_ns: t.max(0) as u64, ..*s });
                }
            }
        }
    }

    fn take_census(&mut self, blobs: &Option<codebrix_hmd_constellation::FrameBlobs>, reports: &[codebrix_hmd_constellation::ControllerFrameReport]) {
        let Some(blobs) = blobs else { return };
        for (i, r) in reports.iter().enumerate().take(2) {
            let Some(s) = r.solution.as_ref().filter(|s| r.accepted && s.matches.len() >= 12) else { continue };
            let model = &self.tracker.models()[i];
            let c = &mut self.stats.census[i];
            if c.expected.len() != model.leds.len() {
                *c = LedCensus { expected: vec![0; model.leds.len()], matched: vec![0; model.leds.len()], ..LedCensus::default() };
            }
            let (expected, unexplained) = codebrix_hmd_constellation::search::census(&self.rig, model, &s.pose, blobs, &s.matches, 0.6);
            c.frames += 1;
            for (_, led) in expected {
                c.expected[led] += 1;
            }
            for m in &s.matches {
                c.matched[m.led] += 1;
            }
            let controller_from_head = s.pose.inverse();
            for (camera, b) in unexplained {
                let (Some(ray), true) = (blobs.rays[camera][b], c.unexplained.len() < 20_000) else { continue };
                let cam = &self.rig.cameras[camera];
                let origin = controller_from_head.transform_point(cam.head_from_camera.translation);
                let dir = (controller_from_head.rotation * (cam.head_from_camera.rotation * ray)).normalize();
                // The ray's point nearest the ring's circle (radius 5 cm about Z).
                let along = -origin.dot(dir);
                let mut best = (f64::INFINITY, origin);
                for k in -60..=60 {
                    let p = origin + dir * (along + k as f64 * 0.0025);
                    let flat = glam::DVec2::new(p.x, p.y);
                    let d = ((flat.length() - 0.05).powi(2) + p.z * p.z).sqrt();
                    if d < best.0 {
                        best = (d, p);
                    }
                }
                c.unexplained.push(best.1.to_array());
            }
        }
    }

    /// See [`ControllerPositionStats::strays`].
    fn take_strays(&mut self, time: i64, blobs: &Option<codebrix_hmd_constellation::FrameBlobs>, reports: &[codebrix_hmd_constellation::ControllerFrameReport]) {
        let Some(blobs) = blobs else { return };
        if reports.len() < 2 || self.stats.strays.len() >= 500_000 {
            return;
        }
        let solutions: Vec<&codebrix_hmd_constellation::PoseSolution> = reports.iter().take(2).filter_map(|r| r.solution.as_ref().filter(|s| r.accepted && s.matches.len() >= 10)).collect();
        if solutions.len() < 2 {
            return;
        }
        for (c, camera) in self.rig.cameras.iter().enumerate() {
            let mut leds: Vec<glam::DVec2> = Vec::new();
            let mut ring = [[f32::NAN; 2]; 2];
            let mut matched_peak = [0.0f32; 2];
            for (i, s) in solutions.iter().enumerate() {
                let model = &self.tracker.models()[i];
                for led in 0..model.leds.len() {
                    if let Some(px) = codebrix_hmd_constellation::solver::project_led(&self.rig, model, &s.pose, c, led) {
                        leds.push(px);
                    }
                }
                if let Some(px) = camera.project(camera.head_from_camera.inverse().transform_point(s.pose.translation)) {
                    ring[i] = [px.x as f32, px.y as f32];
                }
                let peaks: Vec<f32> = s.matches.iter().filter(|m| m.camera == c).map(|m| f32::from(blobs.blobs[c][m.blob].peak)).collect();
                matched_peak[i] = if peaks.is_empty() { f32::NAN } else { peaks.iter().sum::<f32>() / peaks.len() as f32 };
            }
            for (b, blob) in blobs.blobs[c].iter().enumerate() {
                if solutions.iter().any(|s| s.matches.iter().any(|m| m.camera == c && m.blob == b)) {
                    continue;
                }
                let nearest = leds.iter().map(|p| (*p - blob.centre).length()).fold(f64::INFINITY, f64::min);
                if nearest <= 15.0 {
                    continue;
                }
                self.stats.strays.push(StrayBlob {
                    time: time as f64 * 1e-9,
                    camera: c as u8,
                    x: blob.centre.x as f32,
                    y: blob.centre.y as f32,
                    peak: blob.peak,
                    energy: blob.energy,
                    pixels: blob.pixels,
                    ring_px: ring,
                    nearest_led_px: nearest as f32,
                    matched_peak,
                });
            }
        }
    }

    fn take_probes(&mut self, time: i64, room: bool, blobs: &Option<codebrix_hmd_constellation::FrameBlobs>, reports: &[codebrix_hmd_constellation::ControllerFrameReport]) {
        let Some(blobs) = blobs else { return };
        for (i, r) in reports.iter().enumerate().take(2) {
            let Some(s) = r.solution.as_ref().filter(|s| r.accepted && s.matches.len() >= 10) else { continue };
            let model = &self.tracker.models()[i];
            let controller_from_head = s.pose.inverse();
            for (c, camera) in self.rig.cameras.iter().enumerate() {
                if self.stats.probes.len() >= 2_000_000 {
                    return;
                }
                let viewpoint = controller_from_head.transform_point(camera.head_from_camera.translation);
                for led in 0..model.leds.len() {
                    let facing = model.facing(led, viewpoint);
                    if facing < 0.0 {
                        continue;
                    }
                    let Some(px) = codebrix_hmd_constellation::solver::project_led(&self.rig, model, &s.pose, c, led) else { continue };
                    if !camera.in_image(px, 4.0) {
                        continue;
                    }
                    let matched = s.matches.iter().find(|m| m.camera == c && m.led == led);
                    let near = blobs.blobs[c]
                        .iter()
                        .enumerate()
                        .filter(|(b, _)| !s.matches.iter().any(|m| m.camera == c && m.blob == *b))
                        .map(|(_, blob)| (blob.centre - px, blob.peak))
                        .filter(|(d, _)| d.length() <= 30.0)
                        .min_by(|a, b| a.0.length().total_cmp(&b.0.length()))
                        .map_or((0.0, 0.0, 0), |(d, p)| (d.x as f32, d.y as f32, p.max(1)));
                    self.stats.probes.push(LedProbe {
                        time: time as f64 * 1e-9,
                        hand: i as u8,
                        room,
                        led: led as u8,
                        camera: c as u8,
                        facing: facing as f32,
                        ring_hidden: model.ring_hides(led, viewpoint),
                        pose_leds: s.matches.len().min(255) as u8,
                        distance: s.pose.translation.length() as f32,
                        matched: matched.is_some(),
                        matched_peak: matched.map_or(0, |m| blobs.blobs[c][m.blob].peak),
                        near,
                    });
                }
            }
        }
    }

    fn take_search_results(&mut self) {
        for r in self.searcher.take_results() {
            self.stats.search_seconds.push(r.seconds as f32);
            self.tracker.add_search_result(&r);
        }
        self.stats.search = self.tracker.search_counters();
    }

    fn queue(&mut self, frame: PendingFrame) {
        self.pending.push_back(frame);
        while self.pending.len() > self.config.max_frames_queued.max(1) {
            self.pending.pop_front();
            self.stats.frames_dropped += 1;
        }
    }

    /// Whether controller `index` streams (connected, samples within the last 0.3 s).
    fn streaming(&self, index: usize) -> bool {
        self.connected[index] && self.last_motion_host_ns[index].is_some_and(|h| self.host_now_ns.saturating_sub(h) < 300_000_000)
    }

    /// Feeds controller `index`'s queued samples up to `until_ns` into the tracker.
    fn feed(&mut self, index: usize, until_ns: i64) {
        while let Some(s) = self.queued[index].front() {
            if s.timestamp_ns as i64 > until_ns {
                break;
            }
            let s = self.queued[index].pop_front().expect("present");
            self.tracker.add_imu(index, &s);
        }
    }

    /// Processes every frame set that is ready and publishes. `now` is the instant used
    /// for the latency measure. Returns the number of frame sets taken off the queue
    /// (processed or skipped).
    pub fn step(&mut self, now: Instant) -> usize {
        let mut taken = 0;
        self.take_search_results();
        while let Some(frame) = self.pending.front() {
            let time = frame.time_ns;
            let waited_out = self.host_now_ns.saturating_sub(frame.host_delivered_ns) > self.config.max_frame_wait.as_nanos() as u64;
            let samples_ready = (0..2).all(|i| !self.streaming(i) || self.last_mapped_ns[i].is_some_and(|t| t >= time));
            let head_ready = self.heads.latest().is_some_and(|h| h.time_ns >= time + h.time_offset_ns + 1_000_000);
            if !(samples_ready && head_ready) && !waited_out {
                break;
            }
            if !(samples_ready && head_ready) {
                self.stats.frames_waited_out += 1;
                self.stats.waited_for_samples += u64::from(!samples_ready);
                self.stats.waited_for_head += u64::from(!head_ready);
            }
            let frame = self.pending.pop_front().expect("present");
            taken += 1;
            self.process(frame, now);
        }
        // Without frames the samples are fed on, a little behind the newest.
        for i in 0..2 {
            let newest = self.queued[i].back().map_or(i64::MIN, |s| s.timestamp_ns as i64);
            let until = self.last_frame_ns.unwrap_or(i64::MIN).max(newest.saturating_sub(250_000_000));
            if self.pending.is_empty() {
                self.feed(i, until);
            }
        }
        self.publish();
        taken
    }

    fn process(&mut self, frame: PendingFrame, now: Instant) {
        let started = Instant::now();
        let time = frame.time_ns;
        for i in 0..2 {
            self.feed(i, time);
        }
        let dt = self.last_frame_ns.map_or(0.0, |last| ((time - last) as f64 * 1e-9).clamp(0.0, 0.2));
        self.last_frame_ns = Some(self.last_frame_ns.map_or(time, |l| l.max(time)));
        self.stats.frames_processed += 1;
        let Some(head) = self.heads.at(time) else {
            self.stats.frames_without_head += 1;
            return;
        };
        let short = frame.kind == CameraFrameKind::ControllerTracking;
        let blobs: Vec<Vec<Blob>> = match frame.source {
            FrameSource::Blobs(mut blobs) => {
                blobs.resize(self.rig.cameras.len(), Vec::new());
                blobs
            }
            FrameSource::Images(set) => {
                let config = if short { self.config.short_blobs } else { self.config.room_blobs };
                let mut blobs: Vec<Vec<Blob>> = vec![Vec::new(); self.rig.cameras.len()];
                for f in &set.frames {
                    if let Some(position) = self.rig.position_of(f.camera) {
                        let camera = &self.rig.cameras[position];
                        blobs[position] = detect_blobs(&GreyImage::of_frame(f), &config).into_iter().filter(|b| camera.unproject(b.centre).is_some()).collect();
                    }
                }
                blobs
            }
        };
        self.blob_total += blobs.iter().map(Vec::len).sum::<usize>() as f64 / blobs.len().max(1) as f64;
        self.stats.mean_blobs = self.blob_total / self.stats.frames_processed as f64;
        self.tracker.set_search_config(if short { self.config.short_search } else { self.config.tracker.search });
        let brightness: Vec<Vec<(u8, f32)>> =
            if short && self.led_sync.is_some() { blobs.iter().map(|c| c.iter().map(|b| (b.peak, b.energy)).collect()).collect() } else { Vec::new() };
        // A search result that came back meanwhile is taken up first (its labels then
        // reach this frame set).
        self.take_search_results();
        let census_blobs = if self.config.keep_log { Some(codebrix_hmd_constellation::FrameBlobs::new(&self.rig, blobs.clone())) } else { None };
        let reports = self.tracker.add_frame(time, blobs, &head);
        if let Some(request) = self.tracker.take_search_request() {
            let job = SearchJob { request, models: self.tracker.models().to_vec(), config: *self.tracker.search_config() };
            self.searcher.submit(job, &self.rig);
        }
        if let Some(sync) = self.led_sync.as_ref().filter(|_| short) {
            // Each connected controller's loop (phase and brightness) hears what was seen
            // of it: the matched blobs' mean peak and energy.
            let exposure_host = frame.host_exposure_ns;
            for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
                if !self.connected[i] {
                    continue;
                }
                let solution = reports.get(i).filter(|r| !r.out_of_reach).and_then(|r| r.solution.as_ref());
                let values: Vec<(u8, f32)> = solution
                    .map(|s| s.matches.iter().filter_map(|m| brightness.get(m.camera)?.get(m.blob).copied()).collect())
                    .unwrap_or_default();
                let observation = crate::led_sync::LedObservation {
                    host_ns: exposure_host,
                    seen: !values.is_empty(),
                    matched: values.len(),
                    mean_peak: if values.is_empty() { 0.0 } else { values.iter().map(|v| f32::from(v.0)).sum::<f32>() / values.len() as f32 },
                    energy: values.iter().map(|v| v.1).sum(),
                    distance_m: solution.map_or(0.0, |s| s.pose.translation.length() as f32),
                };
                sync.observe(hand, &observation, self.host_now_ns.max(exposure_host));
            }
        }
        if self.config.keep_log && short {
            self.take_census(&census_blobs, &reports);
            self.take_strays(time, &census_blobs, &reports);
        }
        if self.config.keep_log {
            self.take_probes(time, !short, &census_blobs, &reports);
        }
        let first_log_row = self.stats.log.len();
        if self.config.keep_log {
            for (i, r) in reports.iter().enumerate().filter(|(i, _)| self.connected[*i]) {
                let estimate = self.tracker.filter(i).map(|f| head.world_from_head.inverse().transform_point(f.controller_pose().translation).length());
                let estimate_world = self
                    .tracker
                    .filter(i)
                    .filter(|_| matches!(r.state, PositionState::Tracking | PositionState::Coasting))
                    .map(|f| f.controller_pose().translation.to_array());
                self.stats.log.push(LogRow {
                    time: time as f64 * 1e-9,
                    hand: i,
                    state: r.state,
                    solved: r.solution.is_some(),
                    distance: r.solution.as_ref().map_or(f64::NAN, |s| s.pose.translation.length()),
                    rms_px: r.solution.as_ref().map_or(f64::NAN, |s| s.rms_px),
                    leds: r.solution.as_ref().map_or(0, |s| s.matches.len()),
                    consistent: r.solution.as_ref().is_some_and(|s| s.consistent),
                    accepted: r.accepted,
                    candidate: r.candidate,
                    out_of_reach: r.out_of_reach,
                    estimate_distance: estimate,
                    estimate_world,
                    solution_world: r.solution.as_ref().filter(|_| !r.out_of_reach).map(|s| head.world_from_head.transform_point(s.pose.translation).to_array()),
                    from_labels: r.from_labels,
                    lost: None,
                    processing: 0.0,
                    solution_tilt_deg: r
                        .solution
                        .as_ref()
                        .and_then(|s| self.tracker.tilt_disagreement(i, head.world_from_head.rotation * s.pose.rotation))
                        .map_or(f64::NAN, f64::to_degrees),
                    filter_tilt_deg: self.tracker.filter(i).and_then(|f| self.tracker.tilt_disagreement(i, f.orientation)).map_or(f64::NAN, f64::to_degrees),
                    speed: self.tracker.filter(i).map_or(f64::NAN, |f| f.velocity.length()),
                    accel_bias: self.tracker.filter(i).map_or(f64::NAN, |f| f.accel_bias.length()),
                    sensor_yaw_offset_deg: r
                        .solution
                        .as_ref()
                        .filter(|_| !r.out_of_reach)
                        .zip(self.tracker.raw_sensor_orientation(i))
                        .map_or(f64::NAN, |(s, raw)| {
                            let delta = (head.world_from_head.rotation * s.pose.rotation) * raw.inverse();
                            delta.to_euler(glam::EulerRot::YXZ).0.to_degrees()
                        }),
                    led_orientation: r.solution.as_ref().filter(|_| !r.out_of_reach).map(|s| (head.world_from_head.rotation * s.pose.rotation).normalize().to_array()),
                    sensor_orientation: self.tracker.raw_sensor_orientation(i).map(|q| q.to_array()),
                    head_world: (head.world_from_head.translation.to_array(), head.world_from_head.rotation.to_array()),
                    refused: frame_cause(head.position_known, r),
                    reference_offset_deg: r
                        .solution
                        .as_ref()
                        .filter(|_| !r.out_of_reach)
                        .and_then(|s| self.tracker.heading_off_reference(i, head.world_from_head.rotation * s.pose.rotation))
                        .map_or(f64::NAN, f64::to_degrees),
                    gyro_bias_taught: self.tracker.gyro_bias_taught(i).0.to_array(),
                });
            }
        }
        for (i, report) in reports.iter().enumerate() {
            if self.connected[i] {
                self.note_quiet_and_tap_heading(i, time, frame.host_exposure_ns, &head, report);
            }
            let stats = &mut self.stats.hands[i];
            if !self.connected[i] {
                stats.seconds_disconnected += dt;
                continue;
            }
            stats.seconds[state_index(report.state)] += dt;
            // Why there was no LED pose for the filter in this frame set.
            if let Some(cause) = frame_cause(head.position_known, report) {
                self.causes[i][cause.index()] += 1;
                self.published[i].refused = Some(cause);
                if cause == DropCause::ErrorTest {
                    stats.error_test_failures += 1;
                }
            } else {
                self.causes[i] = [0; 8];
                self.published[i].refused = None;
            }
            let before = self.report_state[i];
            self.report_state[i] = report.state;
            if matches!(before, PositionState::Tracking | PositionState::Coasting) && report.state == PositionState::Lost {
                let counts = self.causes[i];
                let cause = loss_cause(&counts);
                stats.drops[cause.index()] += 1;
                self.published[i].last_drop = Some(cause);
                if let Some(row) = self.stats.log[first_log_row..].iter_mut().find(|r| r.hand == i) {
                    row.lost = Some(cause);
                }
            }
            stats.out_of_reach += u64::from(report.out_of_reach);
            stats.heading_mismatches += u64::from(report.heading_mismatch);
            stats.candidates_dropped += u64::from(report.candidate_dropped);
            let published = &mut self.published[i];
            if let Some(s) = &report.solution
                && !report.out_of_reach
            {
                stats.solved += 1;
                published.leds = s.matches.len();
                published.rms_px = s.rms_px;
                if report.accepted {
                    stats.accepted += 1;
                    if self.config.estimate_time_offset {
                        let data = &mut self.offset_data[i];
                        data.optical.push_back(OrientationSample { time_ns: time, orientation: (head.world_from_head.rotation * s.pose.rotation).normalize() });
                        while data.optical.front().is_some_and(|o| time - o.time_ns > 20_000_000_000) {
                            data.optical.pop_front();
                        }
                    }
                } else if !report.candidate {
                    stats.rejected += 1;
                }
            }
            if report.accepted || report.restarted {
                published.generation += 1;
            }
            if report.restarted {
                stats.restarts += 1;
                published.restarts += 1;
            }
            published.state = report.state;
            published.distance = self
                .tracker
                .filter(i)
                .filter(|_| matches!(report.state, PositionState::Tracking | PositionState::Coasting))
                .map(|f| head.world_from_head.inverse().transform_point(f.controller_pose().translation).length());
            match report.state {
                PositionState::Tracking => {
                    self.tracking_since_ns[i].get_or_insert(time);
                }
                _ => self.tracking_since_ns[i] = None,
            }
            published.tracking_for = self.tracking_since_ns[i].map_or(0.0, |since| (time - since) as f64 * 1e-9);
            published.heading_measured = published.tracking_for >= self.config.heading_after;
        }
        self.stats.head_reanchors = self.heads.reanchors();
        let processing = started.elapsed().as_secs_f32();
        for row in &mut self.stats.log[first_log_row..] {
            row.processing = processing;
        }
        self.stats.processing.push(processing);
        // Exposure to arrival (by the headset clock) plus arrival to now.
        if let Some(exposure_host) = self.headset_clock.device_to_host(time.max(0) as u64) {
            let to_arrival = frame.host_delivered_ns as f64 - exposure_host as f64;
            let since_arrival = now.saturating_duration_since(frame.arrived).as_secs_f64() + f64::from(processing);
            self.stats.latency.push((to_arrival * 1e-9 + since_arrival) as f32);
        }
        self.maybe_estimate_offset(time);
    }

    /// Every 5 s, refines the time offset from the last 20 s of optical orientations and
    /// gyroscope samples (both hands), by 70 % of the estimated correction, at most 3 ms
    /// per step.
    fn maybe_estimate_offset(&mut self, time: i64) {
        if !self.config.estimate_time_offset || self.last_offset_estimate_ns.is_some_and(|t| time - t < 5_000_000_000) {
            return;
        }
        self.last_offset_estimate_ns = Some(time);
        let mut found = Vec::new();
        for data in &self.offset_data {
            let optical: Vec<OrientationSample> = data.optical.iter().copied().collect();
            let gyro: Vec<GyroSample> = data.gyro.iter().map(|g| GyroSample { time_ns: g.time_ns + self.offset_ns, gyro: g.gyro }).collect();
            // Used only with a clear minimum: the misfit 20 ms either side at least 3 %
            // above the best (slow motion carries no timing information).
            if let Some(e) = estimate_time_offset(&optical, &gyro, 20_000_000, 1_000_000, (100_000_000, 300_000_000), 0.05)
                && e.pairs >= 30
                && e.offset_ns.abs() < 19_000_000
                && e.curve.first().zip(e.curve.last()).is_some_and(|(a, b)| a.1.min(b.1) > 1.03 * e.rms_at_best)
            {
                found.push((e.offset_ns, e.pairs));
            }
        }
        let pairs: usize = found.iter().map(|f| f.1).sum();
        if pairs == 0 {
            return;
        }
        let correction = found.iter().map(|(o, n)| *o as f64 * *n as f64).sum::<f64>() / pairs as f64;
        let step = (0.7 * correction).clamp(-3_000_000.0, 3_000_000.0) as i64;
        self.offset_ns = (self.offset_ns + step).clamp(-50_000_000, 50_000_000);
        self.stats.time_offset_ns = self.offset_ns;
        self.stats.time_offset_updates += 1;
    }

    /// Keeps hand `i`'s newest LED pose as found ([`HandEstimate::quiet`]) and, after the
    /// menu tap, how the heading of poses of many LEDs compares with the tapped heading
    /// ([`HandEstimate::tap_heading`], [`ControllerPositionStats::tap_heading_diffs`]).
    fn note_quiet_and_tap_heading(&mut self, i: usize, time: i64, exposure_host_ns: u64, head: &codebrix_hmd_constellation::HeadPose, report: &codebrix_hmd_constellation::ControllerFrameReport) {
        let Some(sol) = report.solution.as_ref().filter(|_| !report.out_of_reach) else { return };
        let world = head.world_from_head.mul(&sol.pose);
        self.published[i].quiet = Some(QuietPose {
            position: world.translation,
            orientation: world.rotation,
            leds: sol.matches.len(),
            rms_px: sol.rms_px,
            consistent: sol.consistent,
            sensor_tilt_deg: self.tracker.tilt_disagreement(i, world.rotation).map_or(f64::NAN, f64::to_degrees),
            host_ns: exposure_host_ns,
        });
        if sol.matches.len() >= TAP_HEADING_MIN_LEDS
            && let Some(off) = self.tracker.heading_off_reference(i, world.rotation)
        {
            let deg = off.to_degrees();
            let window = &mut self.tap_headings[i];
            window.push_back((time, deg));
            while window.front().is_some_and(|(t, _)| (time - t) as f64 * 1e-9 > TAP_HEADING_WINDOW_S) {
                window.pop_front();
            }
            let mut v: Vec<f64> = window.iter().map(|(_, d)| *d).collect();
            v.sort_by(f64::total_cmp);
            self.published[i].tap_heading = Some((v[v.len() / 2], v.len()));
            if self.stats.tap_heading_diffs[i].len() < 200_000 {
                self.stats.tap_heading_diffs[i].push(deg as f32);
            }
        } else if self.tap_headings[i].front().is_some_and(|(t, _)| (time - t) as f64 * 1e-9 > TAP_HEADING_WINDOW_S) {
            self.tap_headings[i].clear();
            self.published[i].tap_heading = None;
        }
    }

    fn publish(&mut self) {
        for i in 0..2 {
            let p = &mut self.published[i];
            p.connected = self.connected[i];
            let (bias, steps) = self.tracker.gyro_bias_taught(i);
            p.gyro_bias_taught = (bias.as_vec3(), steps);
            p.velocity_sigma = self.tracker.filter(i).map_or(f64::INFINITY, |f| (3..6).map(|k| f.covariance.get(k, k)).fold(0.0, f64::max).sqrt());
            p.position_sigma = self.tracker.filter(i).map_or(f64::INFINITY, |f| f.position_sigma());
            p.nominal = self.tracker.filter(i).map(|f| {
                let mut n = f.nominal();
                for s in &self.queued[i] {
                    n.add_imu(s.timestamp_ns as i64, s.gyro.as_dvec3(), s.accel.as_dvec3());
                }
                n
            });
            // The state at the headset's newest time (the controller samples may run ahead
            // of the frames: their clock is not the camera's).
            if let Some(t) = self.last_frame_ns {
                let now = self.heads.latest().map_or(t, |h| h.time_ns.max(t));
                p.state = self.tracker.state(i, now);
            }
        }
    }
}

/// The cause reported for a loss, from the frame sets without a taken pose since the last
/// taken one (counts per [`DropCause`]): when poses were found and refused in at least a
/// quarter of those frame sets, the most frequent refusal (the true reason the controller
/// was lost although its LEDs were seen); otherwise the most frequent cause. (The most
/// frequent cause alone misled: frames without any pose, common while a refused
/// controller is followed by nothing, outnumbered the refusals, so an unrecorded game
/// session's log reported "too few LEDs" for poses of 20 LEDs and more that the heading
/// gate refused.)
fn loss_cause(counts: &[u32; 8]) -> DropCause {
    let total: u32 = counts.iter().sum();
    let refusal = |c: &DropCause| !matches!(c, DropCause::NoLedPose | DropCause::HeadNotTracked);
    let refused: u32 = DropCause::ALL.iter().filter(|c| refusal(c)).map(|c| counts[c.index()]).sum();
    if total > 0 && 4 * refused >= total {
        DropCause::ALL.into_iter().filter(refusal).max_by_key(|c| counts[c.index()]).unwrap_or(DropCause::NoLedPose)
    } else {
        DropCause::ALL.into_iter().max_by_key(|c| counts[c.index()]).unwrap_or(DropCause::NoLedPose)
    }
}

// ---- the render side -----------------------------------------------------------------

/// The shown pose of one controller: follows the target's motion, absorbs its jumps and
/// feeds them back at a bounded rate (see the module documentation).
#[derive(Debug, Clone, Default)]
pub struct Smoother {
    shown: Option<(DVec3, DQuat)>,
    offset: DVec3,
    offset_rotation: DVec3,
    last: Option<Target>,
    last_time: Option<f64>,
    settling: bool,
    leaving: bool,
    /// The largest correction fed in during one update, metres.
    pub max_correction_step: f64,
    /// The largest change of the shown position between two updates, metres.
    pub max_position_step: f64,
    /// Switches between measured and stand-in.
    pub switches: u32,
}

/// What a [`Smoother`] follows in one update.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    /// Position, metres.
    pub position: DVec3,
    /// Orientation.
    pub orientation: DQuat,
    /// Velocity, m/s (for the correction limit).
    pub velocity: DVec3,
    /// Angular speed, rad/s.
    pub angular_speed: f64,
    /// Whether it is measured (tracking or coasting) rather than the stand-in.
    pub measured: bool,
    /// Whether it is the last measured place, held relative to the head after the LEDs
    /// were lost (neither measured nor the stand-in).
    pub held: bool,
    /// The estimate's generation (a change: it may have jumped).
    pub generation: u64,
    /// The previous update's estimate predicted for this update's moment (when both are
    /// measured), and how far the estimate's time advanced since, seconds. After a
    /// measurement update the difference is a jump, absorbed; so is a difference beyond
    /// [`SmoothingConfig::jump`] when the estimate's time advanced by more than
    /// [`SmoothingConfig::gap`]: motion samples arrived after a gap in the Bluetooth
    /// stream, and the integrated estimate differs from the extrapolation through the gap.
    pub previous: Option<(DVec3, DQuat, f64)>,
}

impl Smoother {
    /// One update at `time` (seconds, any clock): returns the shown pose.
    pub fn update(&mut self, time: f64, target: &Target, config: &SmoothingConfig) -> (DVec3, DQuat) {
        let dt = self.last_time.map_or(0.0, |t| (time - t).clamp(0.0, 0.1));
        self.last_time = Some(time);
        match self.last {
            None => {
                self.offset = DVec3::ZERO;
                self.offset_rotation = DVec3::ZERO;
            }
            Some(last) if (last.measured, last.held) != (target.measured, target.held) => {
                // A switch: continue from what was shown; towards the stand-in slowly.
                if let Some((p, q)) = self.shown {
                    self.offset = p - target.position;
                    self.offset_rotation = log_so3(q * target.orientation.inverse());
                }
                self.settling = true;
                self.leaving = !target.measured && !target.held;
                self.switches += 1;
            }
            Some(last) => {
                // The estimate may have jumped: absorb the jump.
                if let Some((p, q, advanced)) = target.previous {
                    let jump = p - target.position;
                    let turn = log_so3(q * target.orientation.inverse());
                    let gap = advanced > config.gap && (jump.length() > config.jump || turn.length() > config.rotation_jump);
                    if last.generation != target.generation || gap {
                        self.offset += jump;
                        self.offset_rotation = log_so3(exp_so3(self.offset_rotation) * exp_so3(turn));
                    }
                }
                if target.measured && self.offset.length() > 0.05 {
                    self.settling = true;
                }
            }
        }
        // Feed the offset back.
        let (tc, speed, rate) = if self.settling && self.leaving {
            (config.leave_time_constant, config.leave_speed, config.settle_rotation_rate)
        } else if self.settling {
            (config.settle_time_constant, config.settle_speed, config.settle_rotation_rate)
        } else {
            (config.time_constant, config.speed, config.rotation_rate)
        };
        let gain = if dt > 0.0 { 1.0 - (-dt / tc).exp() } else { 0.0 };
        // While settling, the flat rate only: right after a re-acquisition the estimate's
        // velocity is not known well enough to widen the limit with.
        let per_speed = if self.settling { 0.0 } else { config.speed_per_speed };
        let limit = (speed + per_speed * target.velocity.length()) * dt;
        let step = clamp_length(-self.offset * gain, limit);
        self.offset += step;
        let rotation_gain = if dt > 0.0 { 1.0 - (-dt / config.rotation_time_constant.min(tc)).exp() } else { 0.0 };
        let rotation_limit = (rate + config.rotation_rate_per_rate * target.angular_speed) * dt;
        let rotation_step = clamp_length(-self.offset_rotation * rotation_gain, rotation_limit);
        self.offset_rotation += rotation_step;
        if self.settling && self.offset.length() < config.settle_until && self.offset_rotation.length() < 2f64.to_radians() {
            self.settling = false;
        }
        self.max_correction_step = self.max_correction_step.max(step.length());
        let shown = (target.position + self.offset, (exp_so3(self.offset_rotation) * target.orientation).normalize());
        if let (Some((p, _)), Some(last)) = (self.shown, self.last)
            && last.measured == target.measured
        {
            self.max_position_step = self.max_position_step.max((shown.0 - p).length());
        }
        self.shown = Some(shown);
        self.last = Some(*target);
        shown
    }

    /// Remaining offset (position, metres; rotation, radians).
    pub fn offset(&self) -> (f64, f64) {
        (self.offset.length(), self.offset_rotation.length())
    }
}

fn clamp_length(v: DVec3, max: f64) -> DVec3 {
    let l = v.length();
    if l > max && l > 0.0 { v * (max / l) } else { v }
}

/// The render thread's side of one controller: turns the published estimate into the
/// pose drawn for one frame (prediction to the photon time, the smoothing, the mapping into
/// the rendered world), and keeps the figures of what was drawn.
#[derive(Debug, Default)]
pub struct ControllerRender {
    smoother: Smoother,
    last_nominal: Option<NominalState>,
    last_measured: bool,
    ever_tracked: bool,
    mode: DrawMode,
    /// The last measured place relative to the head (its heading frame), and when the
    /// LEDs were lost.
    held: Option<(DVec3, f64)>,
    shown_tracker_world: Option<DVec3>,
    visual_switches: u32,
    max_step: f64,
    max_rotation_step: f64,
    last_shown: Option<(DVec3, DQuat, bool)>,
    frames_measured: u64,
    frames: u64,
}

/// Where the drawn controller is taken from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum DrawMode {
    /// The stand-in (or the parked place).
    #[default]
    StandIn,
    /// The measured estimate.
    Following,
    /// The last measured place held relative to the head (LEDs lost briefly).
    Holding,
}

/// What [`ControllerRender::update`] needs about the frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderFrame {
    /// The photon time on the headset sensor clock, nanoseconds.
    pub photon_ns: i64,
    /// The same moment in seconds on any steady clock (for the smoothing's rates).
    pub time: f64,
    /// Heading of the head tracker's world in the rendered world, radians.
    pub psi: f64,
    /// The rendered head position, metres.
    pub head_render: DVec3,
    /// The stand-in position (rendered world), metres.
    pub stand_in: DVec3,
    /// The stand-in orientation (rendered world).
    pub stand_in_orientation: DQuat,
}

/// One frame's drawn pose of a controller (rendered world).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnPose {
    /// Position, metres.
    pub position: DVec3,
    /// Orientation.
    pub orientation: DQuat,
    /// Whether it is drawn as tracked: following the measured estimate, or holding its last
    /// place for a moment after the LEDs were lost.
    pub measured: bool,
    /// Whether it follows the measured estimate (not held, not the stand-in).
    pub following: bool,
    /// Whether the measured heading may be used.
    pub heading_measured: bool,
}

impl ControllerRender {
    /// The pose to draw for `frame`, from the newest published `estimate` and head sample;
    /// `None` until the controller's position has been measured once (the stand-in is
    /// then drawn without smoothing, by the caller).
    pub fn update(&mut self, estimate: &HandEstimate, head: &ContinuousHead, frame: &RenderFrame, config: &ControllerPositionConfig) -> Option<DrawnPose> {
        // Coasting on the motion sensor alone is shown only while the estimate is still
        // good to a few centimetres.
        let measured = match estimate.state {
            PositionState::Tracking => estimate.nominal.is_some(),
            PositionState::Coasting => estimate.nominal.is_some() && estimate.position_sigma <= config.max_coasting_sigma,
            _ => false,
        };
        self.ever_tracked |= measured;
        if !self.ever_tracked {
            return None;
        }
        self.frames += 1;
        // The head (tracker's world, continuous) at the photon time, and its heading.
        let head_dt = ((frame.photon_ns - head.time_ns) as f64 * 1e-9).clamp(-0.1, 0.1);
        let head_now = head.position + head.velocity * head_dt;
        let head_heading = {
            let (yaw, _, _) = head.orientation.to_euler(glam::EulerRot::YXZ);
            DQuat::from_rotation_y(yaw)
        };
        let turn = DQuat::from_rotation_y(frame.psi);
        // Following the estimate starts only from a stable lock; a loss first holds the
        // last place relative to the head, then glides slowly to the stand-in.
        let mode = match self.mode {
            DrawMode::StandIn if measured && estimate.tracking_for >= config.smoothing.stable_after && estimate.leds >= config.smoothing.follow_min_leds => {
                DrawMode::Following
            }
            DrawMode::StandIn => DrawMode::StandIn,
            DrawMode::Following | DrawMode::Holding if measured => DrawMode::Following,
            DrawMode::Following => {
                let place = self.shown_tracker_world.unwrap_or(head_now);
                self.held = Some((head_heading.inverse() * (place - head_now), frame.time));
                DrawMode::Holding
            }
            DrawMode::Holding if self.held.is_some_and(|(_, since)| frame.time - since <= config.smoothing.hold) => DrawMode::Holding,
            DrawMode::Holding => DrawMode::StandIn,
        };
        let solid_before = self.mode != DrawMode::StandIn;
        let solid = mode != DrawMode::StandIn;
        if solid != solid_before {
            self.visual_switches += 1;
        }
        self.mode = mode;
        let stand_in = Target {
            // The stand-in, brought into the tracker's world.
            position: head_now + turn.inverse() * (frame.stand_in - frame.head_render),
            orientation: (turn.inverse() * frame.stand_in_orientation).normalize(),
            velocity: DVec3::ZERO,
            angular_speed: 0.0,
            measured: false,
            held: false,
            generation: estimate.generation,
            previous: None,
        };
        let target = match (mode, estimate.nominal) {
            (DrawMode::Holding, _) => Target {
                position: head_now + head_heading * self.held.map_or(DVec3::ZERO, |h| h.0),
                held: true,
                ..stand_in
            },
            (DrawMode::Following, Some(n)) => {
                // The velocity is used for the prediction in proportion to how well it is
                // known (right after a re-acquisition hardly at all).
                let weight = 1.0 / (1.0 + (estimate.velocity_sigma / config.prediction_velocity_sigma).powi(2));
                let n = NominalState { velocity: n.velocity * weight, ..n };
                let pose = n.predict((frame.photon_ns - n.time_ns) as f64 * 1e-9, config.max_speed);
                let previous = self
                    .last_measured
                    .then_some(self.last_nominal)
                    .flatten()
                    .map(|old| (old.predict((frame.photon_ns - old.time_ns) as f64 * 1e-9, config.max_speed), (n.time_ns - old.time_ns) as f64 * 1e-9))
                    .map(|(p, advanced)| (p.translation, p.rotation, advanced));
                Target {
                    position: pose.translation,
                    orientation: pose.rotation,
                    velocity: n.velocity,
                    angular_speed: n.angular_velocity().length(),
                    measured: true,
                    held: false,
                    generation: estimate.generation,
                    previous,
                }
            }
            _ => stand_in,
        };
        let measured = mode == DrawMode::Following;
        self.last_measured = measured;
        self.last_nominal = match (measured, estimate.nominal) {
            (true, Some(n)) => {
                let weight = 1.0 / (1.0 + (estimate.velocity_sigma / config.prediction_velocity_sigma).powi(2));
                Some(NominalState { velocity: n.velocity * weight, ..n })
            }
            _ => estimate.nominal,
        };
        let (p, q) = self.smoother.update(frame.time, &target, &config.smoothing);
        self.shown_tracker_world = Some(p);
        let position = frame.head_render + turn * (p - head_now);
        let orientation = (turn * q).normalize();
        if solid {
            self.frames_measured += 1;
            if let Some((lp, lq, true)) = self.last_shown {
                self.max_step = self.max_step.max((position - lp).length());
                self.max_rotation_step = self.max_rotation_step.max(lq.angle_between(orientation));
            }
        }
        self.last_shown = Some((position, orientation, solid));
        Some(DrawnPose { position, orientation, measured: solid, following: measured, heading_measured: measured && estimate.heading_measured })
    }

    /// The figures of what was drawn.
    pub fn stats(&self) -> RenderStats {
        RenderStats {
            frames: self.frames,
            frames_measured: self.frames_measured,
            max_step: self.max_step,
            max_rotation_step: self.max_rotation_step,
            max_correction_step: self.smoother.max_correction_step,
            switches: self.visual_switches,
        }
    }
}

/// The fusion's heading between the head tracker's world and the rendered one, handed
/// from [`HeadTracker::render_pose`] to the component (radians, `NaN`: none yet).
#[derive(Debug, Default)]
pub struct RenderHeading(AtomicU64);

impl RenderHeading {
    /// Stores the newest heading.
    pub fn set(&self, heading: Option<f64>) {
        self.0.store(heading.unwrap_or(f64::NAN).to_bits(), Ordering::Relaxed);
    }

    /// The newest heading.
    pub fn get(&self) -> Option<f64> {
        let v = f64::from_bits(self.0.load(Ordering::Relaxed));
        v.is_finite().then_some(v)
    }
}

/// What the component's thread publishes.
#[derive(Debug, Clone, Default)]
struct Shared {
    hands: [HandEstimate; 2],
    head: Option<ContinuousHead>,
    stats: ControllerPositionStats,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Per-hand figures for a status line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandStatus {
    /// Connected.
    pub connected: bool,
    /// Tracking state.
    pub state: PositionState,
    /// LEDs matched in the newest solution.
    pub leds: usize,
    /// Its reprojection error, pixels.
    pub rms_px: f64,
    /// Distance from the head, metres.
    pub distance: Option<f64>,
    /// Why the position was last given up.
    pub last_drop: Option<DropCause>,
    /// Why the newest frame set's pose was not taken ([`HandEstimate::refused`]).
    pub refused: Option<DropCause>,
    /// Heading of recent many-LED poses minus the tapped heading ([`HandEstimate::tap_heading`]).
    pub tap_heading: Option<(f64, usize)>,
    /// See [`HandEstimate::gyro_bias_taught`].
    pub gyro_bias_taught: (glam::Vec3, u32),
}

/// Render-side figures of one hand for the summary.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RenderStats {
    /// Frames rendered with this controller connected.
    pub frames: u64,
    /// Of those, frames drawn as tracked (following the measured estimate, or holding its
    /// last place briefly after a loss).
    pub frames_measured: u64,
    /// Largest per-frame change of the shown position while measured, metres.
    pub max_step: f64,
    /// Largest per-frame change of the shown orientation while measured, radians.
    pub max_rotation_step: f64,
    /// Largest correction fed in per frame, metres.
    pub max_correction_step: f64,
    /// Switches between drawn as tracked and drawn at the stand-in.
    pub switches: u32,
}

impl RenderStats {
    /// The figures of two stretches together.
    pub fn merged(&self, other: &RenderStats) -> RenderStats {
        RenderStats {
            frames: self.frames + other.frames,
            frames_measured: self.frames_measured + other.frames_measured,
            max_step: self.max_step.max(other.max_step),
            max_rotation_step: self.max_rotation_step.max(other.max_rotation_step),
            max_correction_step: self.max_correction_step.max(other.max_correction_step),
            switches: self.switches + other.switches,
        }
    }
}

/// Live controller position tracking; see the [module documentation](self).
pub struct ControllerPositionTracker {
    config: ControllerPositionConfig,
    sender: Mutex<Option<Sender<ControllerInput>>>,
    shared: Arc<Mutex<Shared>>,
    render: [Mutex<ControllerRender>; 2],
    /// Figures of controllers drawn before (they are reset when a controller starts or
    /// stops).
    render_before: [Mutex<RenderStats>; 2],
    handle: TrackingHandle,
    heading: Arc<RenderHeading>,
    in_flight: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
    epoch: Instant,
    led_sync: Option<Arc<crate::led_sync::LedSync>>,
    /// Per hand: the parked controller's ghost filter (display only).
    ghosts: [Mutex<GhostFilter>; 2],
}

impl std::fmt::Debug for ControllerPositionTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ControllerPositionTracker").field("config", &self.config).finish_non_exhaustive()
    }
}

/// The pipeline's side of the component: where the sensor reader sends frames and clock
/// observations.
#[derive(Debug, Clone)]
pub(crate) struct OpticsFeed {
    pub sender: Sender<ControllerInput>,
    pub frames: ControllerFrames,
    pub in_flight: Arc<AtomicUsize>,
    pub max_in_flight: usize,
    pub led_sync: Option<Arc<crate::led_sync::LedSync>>,
}

impl ControllerPositionTracker {
    /// Starts the component's thread. `receiver` is the other end of the channel whose
    /// sender went to the sensor pipeline (`feed`) and to the head tracker's thread;
    /// `handle` is the fast orientation path's (photon times onto the sensor clock),
    /// `heading` filled by the render thread's pose fusion.
    #[allow(clippy::too_many_arguments)] // (crate-internal: the pieces the head tracker wires up)
    pub(crate) fn start(
        calibration: &HeadsetCalibration,
        config: ControllerPositionConfig,
        sender: Sender<ControllerInput>,
        receiver: Receiver<ControllerInput>,
        in_flight: Arc<AtomicUsize>,
        handle: TrackingHandle,
        heading: Arc<RenderHeading>,
        led_sync: Option<Arc<crate::led_sync::LedSync>>,
    ) -> HmdResult<Arc<Self>> {
        let mut core = ControllerPositionCore::new(calibration, config)?;
        core.set_led_sync(led_sync.clone());
        let shared = Arc::new(Mutex::new(Shared::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_shared = Arc::clone(&shared);
        let thread_stop = Arc::clone(&stop);
        let thread_in_flight = Arc::clone(&in_flight);
        let thread = std::thread::Builder::new()
            .name("hmd-ctrl-optics".into())
            .spawn(move || {
                let mut published_frames = u64::MAX;
                loop {
                    if thread_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let mut disconnected = false;
                    match receiver.recv_timeout(Duration::from_millis(5)) {
                        Ok(input) => core.input(input),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => disconnected = true,
                    }
                    while let Ok(input) = receiver.try_recv() {
                        core.input(input);
                    }
                    core.step(Instant::now());
                    // The channel is empty now: what waits is in the core's queue.
                    thread_in_flight.store(core.frames_waiting(), Ordering::Relaxed);
                    {
                        let mut s = lock(&thread_shared);
                        s.hands = core.published();
                        s.head = core.head();
                        let frames = core.stats().frames_received + core.stats().frames_processed;
                        if frames != published_frames {
                            published_frames = frames;
                            s.stats = core.stats().clone();
                        }
                    }
                    if disconnected {
                        break;
                    }
                }
                lock(&thread_shared).stats = core.stats().clone();
            })
            .map_err(HmdError::Io)?;
        Ok(Arc::new(Self {
            config,
            sender: Mutex::new(Some(sender)),
            shared,
            render: [Mutex::new(ControllerRender::default()), Mutex::new(ControllerRender::default())],
            render_before: [Mutex::new(RenderStats::default()), Mutex::new(RenderStats::default())],
            handle,
            heading,
            in_flight,
            stop,
            thread: Mutex::new(Some(thread)),
            epoch: Instant::now(),
            led_sync,
            ghosts: [Mutex::new(GhostFilter::default()), Mutex::new(GhostFilter::default())],
        }))
    }

    /// The settings.
    pub fn config(&self) -> &ControllerPositionConfig {
        &self.config
    }

    /// Frame sets waiting for the component.
    pub fn frames_in_flight(&self) -> usize {
        self.in_flight.load(Ordering::Relaxed)
    }

    fn send(&self, input: ControllerInput) {
        if let Some(s) = lock(&self.sender).as_ref() {
            let _ = s.send(input);
        }
    }

    /// The counters (copied).
    pub fn stats(&self) -> ControllerPositionStats {
        lock(&self.shared).stats.clone()
    }

    /// Per-hand figures for a status line (index with [`Hand::index`]).
    pub fn status(&self) -> [HandStatus; 2] {
        let s = lock(&self.shared);
        s.hands.map(|h| HandStatus {
            connected: h.connected,
            state: h.state,
            leds: h.leds,
            rms_px: h.rms_px,
            distance: h.distance,
            last_drop: h.last_drop,
            refused: h.refused,
            tap_heading: h.tap_heading,
            gyro_bias_taught: h.gyro_bias_taught,
        })
    }

    /// The orientation the LEDs measure for `hand`'s controller (in the rendered world,
    /// predicted for `at`), while it is tracked: for comparing with the motion sensor's.
    pub fn optical_orientation(&self, hand: Hand, at: Instant) -> Option<Quat> {
        let estimate = lock(&self.shared).hands[hand.index()];
        if estimate.state != PositionState::Tracking {
            return None;
        }
        let n = estimate.nominal?;
        let psi = self.heading.get()?;
        let photon_ns = HeadTracker::device_time_of(&self.handle.latest()?, at) as i64;
        let pose = n.predict((photon_ns - n.time_ns) as f64 * 1e-9, self.config.max_speed);
        Some((DQuat::from_rotation_y(psi) * pose.rotation).normalize().as_quat())
    }

    /// The time offset in use, nanoseconds.
    pub fn time_offset_ns(&self) -> i64 {
        lock(&self.shared).stats.time_offset_ns
    }

    /// The LED sync's state per hand for a status line (`None` while the sync is off).
    fn led_sync_text(&self) -> Option<String> {
        let sync = self.led_sync.as_ref().filter(|s| s.enabled())?;
        let parts: Vec<String> = [Hand::Left, Hand::Right]
            .into_iter()
            .map(|hand| {
                let s = sync.control(hand).settings();
                let l = sync.loop_status(hand);
                let state = match l.state {
                    crate::led_sync::PhaseState::Hold if l.locked => "holding (locked)".to_string(),
                    crate::led_sync::PhaseState::Hold => "holding".to_string(),
                    crate::led_sync::PhaseState::Sweep(k) => format!("sweeping (step {k})"),
                    crate::led_sync::PhaseState::Centre => "centring".to_string(),
                };
                format!(
                    "{} offset {:+.2} ms {state}, intensity {}, {} sweeps, {} centrings",
                    crate::controllers::hand_name(hand),
                    s.offset_us as f64 / 1000.0,
                    s.intensity,
                    l.sweeps,
                    l.centrings
                )
            })
            .collect();
        Some(format!("LED sync: {}", parts.join("; ")))
    }

    /// The once-a-second line about LED tracking (state per hand, LEDs, error, distance,
    /// the LED sync), indented for a status block.
    pub fn status_line(&self) -> String {
        let status = self.status();
        let mut parts = Vec::new();
        for hand in [Hand::Left, Hand::Right] {
            let s = status[hand.index()];
            parts.push(if !s.connected {
                format!("{} -", crate::controllers::hand_name(hand))
            } else {
                format!(
                    "{} {}{}, {} LEDs, error {}, {} from the head{}{}",
                    crate::controllers::hand_name(hand),
                    state_name(s.state),
                    // Why it is not followed: the newest frame set's own reason when a pose
                    // was found and refused (with that pose's LEDs and error, shown next),
                    // otherwise the cause of the loss.
                    match (s.state, s.refused, s.last_drop) {
                        (PositionState::Tracking, _, _) => String::new(),
                        (_, Some(why), _) if why != DropCause::NoLedPose => format!(" (pose refused: {})", why.name()),
                        (PositionState::Lost, _, Some(why)) => format!(" ({})", why.name()),
                        _ => String::new(),
                    },
                    s.leds,
                    if s.rms_px.is_finite() { format!("{:.2} px", s.rms_px) } else { "-".to_string() },
                    s.distance.map_or("-".to_string(), |d| format!("{:.0} cm", d * 100.0)),
                    s.tap_heading.map_or(String::new(), |(d, n)| format!(", LED heading {d:+.0} deg from the tapped one ({n} poses)")),
                    if s.gyro_bias_taught.1 > 0 {
                        format!(", gyro bias taught {:.3} deg/s ({} steps)", s.gyro_bias_taught.0.length().to_degrees(), s.gyro_bias_taught.1)
                    } else {
                        String::new()
                    }
                )
            });
        }
        let stats = self.stats();
        let mut line = format!(
            "           LED tracking ({} frames): {}; time offset {:+.1} ms; {} frame sets, {:.1} blobs per image, {:.2} ms per frame set",
            self.config.frames.name(),
            parts.join("; "),
            self.time_offset_ns() as f64 / 1e6,
            stats.frames_processed,
            stats.mean_blobs,
            1e3 * stats.processing.iter().rev().take(60).map(|v| f64::from(*v)).sum::<f64>() / stats.processing.len().clamp(1, 60) as f64
        );
        if let Some(sync) = self.led_sync_text() {
            line += &format!("\n           {sync}");
        }
        line
    }

    /// The summary lines of LED tracking (indented for a summary block): per hand the
    /// share of time tracked, coasting, lost, re-acquisitions, losses by cause, what was
    /// drawn; the cost and latency; the LED sync.
    pub fn summary_lines(&self) -> Vec<String> {
        let stats = self.stats();
        let render = self.render_stats();
        let mut out = vec![format!("  LED position tracking ({} frames):", self.config.frames.name())];
        for hand in [Hand::Left, Hand::Right] {
            let name = crate::controllers::hand_name(hand);
            let h = &stats.hands[hand.index()];
            let r = &render[hand.index()];
            let total: f64 = h.seconds.iter().sum();
            if total <= 0.0 {
                out.push(format!("    {name}: never connected while tracking ran"));
                continue;
            }
            let share = |i: usize| 100.0 * h.seconds[i] / total;
            out.push(format!(
                "    {name}: tracked {:.1} %, coasting {:.1} %, lost {:.1} %, not seen yet {:.1} % of {:.1} s; {} re-acquisitions; LED poses {} found, {} accepted, {} rejected by the filter; false positives rejected: {} unconfirmed, {} out of reach",
                share(1),
                share(2),
                share(3),
                share(0),
                total,
                h.restarts,
                h.solved,
                h.accepted,
                h.rejected,
                h.candidates_dropped,
                h.out_of_reach
            ));
            let mut diffs = stats.tap_heading_diffs[hand.index()].clone();
            if !diffs.is_empty() {
                diffs.sort_by(f32::total_cmp);
                let q = |p: f64| diffs[((diffs.len() - 1) as f64 * p).round() as usize];
                let off = diffs.iter().filter(|d| d.abs() > 25.0).count();
                out.push(format!(
                    "      LED poses of {TAP_HEADING_MIN_LEDS}+ LEDs after the menu tap: heading minus the tapped heading median {:+.1} deg, 10 % {:+.1}, 90 % {:+.1}; beyond the 25 deg gate {:.1} % of {}",
                    q(0.5),
                    q(0.1),
                    q(0.9),
                    100.0 * off as f64 / diffs.len() as f64,
                    diffs.len()
                ));
            }
            out.push(format!(
                "      losses by cause: {}",
                DropCause::ALL.iter().zip(&h.drops).map(|(c, n)| format!("{} {n}", c.name())).collect::<Vec<_>>().join(", ")
            ));
            out.push(format!(
                "      drawn: {} frames, {:.1} % drawn as tracked; largest change per frame while tracked {:.1} mm and {:.2} deg; largest correction fed in per frame {:.2} mm; {} switches to or from the stand-in",
                r.frames,
                100.0 * r.frames_measured as f64 / r.frames.max(1) as f64,
                r.max_step * 1e3,
                r.max_rotation_step.to_degrees(),
                r.max_correction_step * 1e3,
                r.switches
            ));
        }
        let mut p: Vec<f32> = stats.processing.clone();
        p.sort_by(f32::total_cmp);
        let mut l: Vec<f32> = stats.latency.clone();
        l.sort_by(f32::total_cmp);
        let pct = |v: &[f32], q: f64| v.get(((v.len() as f64 - 1.0) * q).round() as usize).map_or(f64::NAN, |x| f64::from(*x) * 1e3);
        out.push(format!(
            "    {} frame sets received, {} processed, {} dropped (queue full), {} without a head pose; cost per frame set mean {:.2} ms, p99 {:.2} ms, max {:.2} ms; exposure to result median {:.1} ms, p99 {:.1} ms; time offset {:+.1} ms ({} online updates); head track re-anchored {} times",
            stats.frames_received,
            stats.frames_processed,
            stats.frames_dropped,
            stats.frames_without_head,
            p.iter().map(|v| f64::from(*v)).sum::<f64>() * 1e3 / p.len().max(1) as f64,
            pct(&p, 0.99),
            pct(&p, 1.0),
            pct(&l, 0.5),
            pct(&l, 0.99),
            stats.time_offset_ns as f64 / 1e6,
            stats.time_offset_updates,
            stats.head_reanchors
        ));
        if let Some(sync) = self.led_sync_text() {
            out.push(format!("    {sync}"));
        }
        out
    }

    /// The render side's figures per hand.
    pub fn render_stats(&self) -> [RenderStats; 2] {
        [0, 1].map(|i| lock(&self.render_before[i]).merged(&lock(&self.render[i]).stats()))
    }

    /// Stops the thread (the head tracker does this when it stops).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        lock(&self.sender).take();
        if let Some(t) = lock(&self.thread).take() {
            let _ = t.join();
        }
    }
}

impl ControllerPositionTracker {
    fn reset_render(&self, hand: Hand) {
        let finished = std::mem::take(&mut *lock(&self.render[hand.index()])).stats();
        let mut before = lock(&self.render_before[hand.index()]);
        *before = before.merged(&finished);
    }
}

impl Drop for ControllerPositionTracker {
    fn drop(&mut self) {
        self.stop();
    }
}

impl ControllerMotionSink for ControllerPositionTracker {
    fn controller_started(&self, hand: Hand, calibration: &ControllerCalibration) {
        self.reset_render(hand);
        self.send(ControllerInput::Started(hand, Box::new(calibration.clone())));
    }

    fn controller_stopped(&self, hand: Hand) {
        self.reset_render(hand);
        self.send(ControllerInput::Stopped(hand));
    }

    fn motion(&self, hand: Hand, samples: &[ImuSample], host_ns: u64) {
        self.send(ControllerInput::Motion { hand, samples: samples.to_vec(), host_ns });
    }
}

impl ControllerPositionSource for ControllerPositionTracker {
    fn judge_tap(&self, query: &crate::controllers::TapQuery) -> crate::controllers::TapJudgement {
        let (quiet, head) = {
            let s = lock(&self.shared);
            (s.hands[query.hand.index()].quiet, s.head)
        };
        let to_room = head.zip(self.heading.get()).map(|(h, psi)| (h.position, psi));
        // The tap's moment on the host clock of the frame sets (CLOCK_MONOTONIC).
        let now = Instant::now();
        let now_host = codebrix_hmd_v4l2::monotonic_ns();
        let at_host = if query.at >= now { now_host + (query.at - now).as_nanos() as u64 } else { now_host.saturating_sub((now - query.at).as_nanos() as u64) };
        judge_tap_measurement(&self.config.tap, quiet, at_host, to_room, query)
    }

    fn ghost_pose(&self, query: &crate::controllers::TapQuery) -> Option<crate::controllers::GhostPose> {
        // (Always: taps judged by these cameras always come with the ghosts.)
        let (quiet, head) = {
            let s = lock(&self.shared);
            (s.hands[query.hand.index()].quiet, s.head)
        };
        let to_room = head.zip(self.heading.get()).map(|(h, psi)| (h.position, psi));
        let measurement = ghost_measurement(&self.config.tap, quiet, codebrix_hmd_v4l2::monotonic_ns(), to_room, query.head.position.as_dvec3());
        lock(&self.ghosts[query.hand.index()]).update(measurement, self.epoch.elapsed().as_secs_f64())
    }

    fn gyro_bias_correction(&self, hand: Hand) -> Option<glam::Vec3> {
        let s = lock(&self.shared);
        let h = &s.hands[hand.index()];
        (h.connected && h.gyro_bias_taught.1 > 0).then_some(h.gyro_bias_taught.0)
    }

    fn straighten_config(&self) -> Option<crate::controllers::StraightenConfig> {
        let t = &self.config.tap;
        (t.straighten && t.check).then(|| crate::controllers::StraightenConfig { hold_s: t.straighten_hold_s, ..Default::default() })
    }

    fn return_straighten_config(&self) -> Option<crate::controllers::ReturnStraightenConfig> {
        let t = &self.config.tap;
        (t.straighten_on_return && t.check).then(|| crate::controllers::ReturnStraightenConfig {
            missing_s: t.return_unseen_s,
            min_change: (t.return_min_change_deg as f32).to_radians(),
            agree_s: t.return_agree_s,
            ..Default::default()
        })
    }

    fn camera_heading(&self, query: &crate::controllers::TapQuery) -> Option<f32> {
        // One good measurement wherever the controller is held (the tap's quality rules;
        // no place or pointing condition).
        let config = TapConfig { ghosts: true, heading_from_cameras: true, check: true, ghost_max_distance_m: 1e6, ghost_max_angle_deg: 180.0, ..self.config.tap };
        let (quiet, head) = {
            let s = lock(&self.shared);
            (s.hands[query.hand.index()].quiet, s.head)
        };
        let to_room = head.zip(self.heading.get()).map(|(h, psi)| (h.position, psi));
        match judge_tap_measurement(&config, quiet, codebrix_hmd_v4l2::monotonic_ns(), to_room, query) {
            crate::controllers::TapJudgement::Accepted { heading } => heading,
            _ => None,
        }
    }

    fn straighten_heading(&self, query: &crate::controllers::TapQuery) -> Option<f32> {
        // Judged as a tap is, with the tolerances of a wearer who sees what to line up
        // (centred on the alignment place) and the heading taken from the cameras.
        let config = TapConfig { ghosts: true, heading_from_cameras: true, check: true, ..self.config.tap };
        let (quiet, head) = {
            let s = lock(&self.shared);
            (s.hands[query.hand.index()].quiet, s.head)
        };
        let to_room = head.zip(self.heading.get()).map(|(h, psi)| (h.position, psi));
        match judge_tap_measurement(&config, quiet, codebrix_hmd_v4l2::monotonic_ns(), to_room, query) {
            crate::controllers::TapJudgement::Accepted { heading } => heading,
            _ => None,
        }
    }

    fn controller_parked(&self, hand: Hand) {
        // Parked again (REALIGN): its ghost starts afresh, its drawing and its tracked state
        // too (the same restart as at a tap: the menu button alignment rule).
        *lock(&self.ghosts[hand.index()]) = GhostFilter::default();
        self.reset_render(hand);
        self.send(ControllerInput::Activated(hand));
    }

    fn controller_activated(&self, hand: Hand) {
        // (The ghost and its filter end here: nothing of them carries over.)
        *lock(&self.ghosts[hand.index()]) = GhostFilter::default();
        self.reset_render(hand);
        lock(&self.shared).hands[hand.index()] = HandEstimate { connected: true, ..HandEstimate::default() };
        self.send(ControllerInput::Activated(hand));
    }

    fn tracked_pose(&self, query: &PositionQuery<'_>) -> Option<TrackedControllerPose> {
        let i = query.hand.index();
        let (estimate, head) = {
            let s = lock(&self.shared);
            (s.hands[i], s.head?)
        };
        if !estimate.connected {
            return None;
        }
        let psi = self.heading.get()?;
        let state = self.handle.latest()?;
        let frame = RenderFrame {
            photon_ns: HeadTracker::device_time_of(&state, query.at) as i64,
            time: query.at.saturating_duration_since(self.epoch).as_secs_f64(),
            psi,
            head_render: query.head.position.as_dvec3(),
            stand_in: query.stand_in.as_dvec3(),
            stand_in_orientation: query.orientation.as_dquat(),
        };
        // The wearer's alignment is the LED tracking's heading reference (by default the
        // manager asks only once the controller is aligned by its menu tap). It is sent
        // once per rendered frame; the core smooths it (see `ControllerInput::Reference`).
        let reference = (DQuat::from_rotation_y(-psi) * query.orientation.as_dquat()).normalize();
        self.send(ControllerInput::Reference(query.hand, reference));
        let drawn = lock(&self.render[i]).update(&estimate, &head, &frame, &self.config)?;
        Some(TrackedControllerPose {
            position: drawn.position.as_vec3(),
            orientation: Some(drawn.orientation.as_quat()),
            position_tracked: drawn.measured,
            heading_measured: drawn.heading_measured,
        })
    }
}

/// A short description of a position state for status lines.
pub fn state_name(state: PositionState) -> &'static str {
    match state {
        PositionState::NotAcquired => "not seen yet",
        PositionState::Tracking => "tracked",
        PositionState::Coasting => "coasting",
        PositionState::Lost => "lost",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The menu tap's judgement (menu button alignment rule): accepted when one good,
    /// recent measurement shows the controller held where it is shown; each reason for a
    /// refusal; the heading taken from the cameras or not; not judged when switched off.
    #[test]
    fn a_menu_tap_is_judged_by_one_good_camera_measurement() {
        use crate::controllers::{TapJudgement, TapQuery, TapRefusalReason, parked_pose};
        use codebrix_hmd_core::Pose;
        // Without ghosts (judged blind) first; the ghost tolerances at the end.
        let c = TapConfig { ghosts: false, ..TapConfig::default() };
        // The rendered world turned 0.4 rad from the head tracker's; the head at (0.1, 1.6, 0.2)
        // in the rendered world, at (2, 1.5, -1) in the tracker's.
        let psi = 0.4;
        let head_world = DVec3::new(2.0, 1.5, -1.0);
        let head = Pose::new(Quat::from_rotation_y(0.4), codebrix_hmd_core::glam::Vec3::new(0.1, 1.6, 0.2));
        let (shown_p, shown_q) = parked_pose(Hand::Right, &head, 0.4);
        let query = TapQuery { hand: Hand::Right, at: Instant::now(), head, shown_position: shown_p, shown_orientation: shown_q, check_heading: true };
        // The measurement that matches what is shown, in the tracker's world, offset by
        // `dp` (metres: right, up, ahead in the shown heading's frame) and turned by `yaw`
        // and `pitch` (radians).
        let measure = |dp: DVec3, yaw: f64, pitch: f64| {
            let turn = DQuat::from_rotation_y(-psi);
            let q = DQuat::from_rotation_y(yaw) * shown_q.as_dquat() * DQuat::from_rotation_x(pitch);
            let dp_room = DQuat::from_rotation_y(0.4) * DVec3::new(dp.x, dp.y, -dp.z);
            QuietPose {
                position: head_world + turn * (shown_p.as_dvec3() + dp_room - head.position.as_dvec3()),
                orientation: (turn * q).normalize(),
                leds: 16,
                rms_px: 0.45,
                consistent: true,
                sensor_tilt_deg: 3.0,
                host_ns: 1_000_000_000,
            }
        };
        let at = 1_030_000_000;
        let judge = |q: Option<QuietPose>, cfg: &TapConfig| judge_tap_measurement(cfg, q, at, Some((head_world, psi)), &query);
        let reason = |j: TapJudgement| match j {
            TapJudgement::Refused(r) => Some(r.reason),
            _ => None,
        };
        // Held where shown, 4 cm off and 5 degrees turned: accepted, its measured heading used.
        match judge(Some(measure(DVec3::new(-0.04, 0.0, 0.0), 0.087, 0.0)), &c) {
            TapJudgement::Accepted { heading: Some(h) } => {
                let shown = crate::controllers::pointing_heading(shown_q).unwrap();
                assert!((f64::from(h - shown) - 0.087).abs() < 0.01, "{h} {shown}");
            }
            other => panic!("{other:?}"),
        }
        // The heading from the cameras switched off: accepted without a heading.
        let no_heading = TapConfig { heading_from_cameras: false, ..c };
        assert_eq!(judge(Some(measure(DVec3::ZERO, 0.0, 0.0)), &no_heading), TapJudgement::Accepted { heading: None });
        // Refusals.
        assert_eq!(reason(judge(None, &c)), Some(TapRefusalReason::NotSeen));
        let old = QuietPose { host_ns: at - 300_000_000, ..measure(DVec3::ZERO, 0.0, 0.0) };
        assert_eq!(reason(judge(Some(old), &c)), Some(TapRefusalReason::NotSeen));
        assert_eq!(reason(judge(Some(QuietPose { leds: 7, ..measure(DVec3::ZERO, 0.0, 0.0) }), &c)), Some(TapRefusalReason::TooFewLeds));
        assert_eq!(reason(judge(Some(QuietPose { rms_px: 1.3, ..measure(DVec3::ZERO, 0.0, 0.0) }), &c)), Some(TapRefusalReason::PoorFit));
        assert_eq!(reason(judge(Some(QuietPose { consistent: false, ..measure(DVec3::ZERO, 0.0, 0.0) }), &c)), Some(TapRefusalReason::PoorFit));
        assert_eq!(reason(judge(Some(QuietPose { sensor_tilt_deg: 30.0, ..measure(DVec3::ZERO, 0.0, 0.0) }), &c)), Some(TapRefusalReason::TiltOffSensor));
        assert_eq!(reason(judge(Some(measure(DVec3::new(0.0, -0.4, 0.0), 0.0, 0.0)), &c)), Some(TapRefusalReason::TooFar));
        assert_eq!(reason(judge(Some(measure(DVec3::ZERO, 0.9, 0.0)), &c)), Some(TapRefusalReason::PointingOff));
        assert_eq!(reason(judge(Some(measure(DVec3::ZERO, 0.0, 0.9)), &c)), Some(TapRefusalReason::PointingOff));
        // The heading assumed: the tight tolerance (20 degrees is refused, 10 accepted).
        assert_eq!(reason(judge(Some(measure(DVec3::ZERO, 0.35, 0.0)), &no_heading)), Some(TapRefusalReason::PointingOff));
        assert_eq!(judge(Some(measure(DVec3::ZERO, 0.17, 0.0)), &no_heading), TapJudgement::Accepted { heading: None });
        // How the controllers were presented blind in a recorded game session (median,
        // right hand: 11 cm
        // further in, 14 cm nearer, 21 degrees toed in) is accepted; a controller dangling
        // from its strap (60 cm below the shown place, pointing down) is not.
        let presented = measure(DVec3::new(-0.11, 0.005, -0.14), 0.37, 0.0);
        assert!(matches!(judge(Some(presented), &c), TapJudgement::Accepted { heading: Some(_) }), "{:?}", judge(Some(presented), &c));
        assert_eq!(reason(judge(Some(measure(DVec3::new(0.0, -0.6, -0.2), 0.0, -1.4)), &c)), Some(TapRefusalReason::TooFar));
        // The direction hints follow the offset from where the controller is expected.
        let hint = |dp: DVec3| match judge(Some(measure(dp, 0.0, 0.0)), &c) {
            TapJudgement::Refused(r) => r.hint(),
            other => panic!("{other:?}"),
        };
        let expected = DVec3::new(-0.095, 0.015, -0.14);
        assert_eq!(hint(expected + DVec3::new(0.0, 0.0, 0.3)), "bring it closer");
        assert_eq!(hint(expected + DVec3::new(0.0, 0.0, -0.3)), "hold it further out");
        assert_eq!(hint(expected + DVec3::new(0.0, 0.3, 0.0)), "lower");
        assert_eq!(hint(expected + DVec3::new(0.0, -0.3, 0.0)), "higher");
        assert_eq!(hint(expected + DVec3::new(0.3, 0.0, 0.0)), "more to the left");
        assert_eq!(hint(expected + DVec3::new(-0.3, 0.0, 0.0)), "more to the right");
        match judge(Some(measure(DVec3::ZERO, 0.9, 0.0)), &c) {
            TapJudgement::Refused(r) => assert_eq!(r.hint(), "point it as shown"),
            other => panic!("{other:?}"),
        }
        // No head pose (the cameras cannot place it): refused.
        assert_eq!(reason(judge_tap_measurement(&c, Some(measure(DVec3::ZERO, 0.0, 0.0)), at, None, &query)), Some(TapRefusalReason::NotSeen));
        // The tolerance for an assumed heading is inside the LED tracker's heading gate.
        assert!(c.max_heading_deg + 5.0 <= TrackerConfig::default().reference_window.to_degrees());
        // Not judged when switched off.
        assert_eq!(judge(None, &TapConfig { check: false, ..c }), TapJudgement::NotJudged);
        // An active controller (re-tap, HOLD TO STRAIGHTEN): its heading is what is being
        // corrected, so 50 degrees off the drawn one is accepted (and measured); its
        // elevation is still checked; with the heading assumed it is checked too.
        let active = TapQuery { check_heading: false, ..query };
        let judge_active = |q: Option<QuietPose>, cfg: &TapConfig| judge_tap_measurement(cfg, q, at, Some((head_world, psi)), &active);
        match judge_active(Some(measure(DVec3::ZERO, 0.87, 0.0)), &c) {
            TapJudgement::Accepted { heading: Some(h) } => {
                let shown = crate::controllers::pointing_heading(shown_q).unwrap();
                assert!((f64::from(h - shown) - 0.87).abs() < 0.02, "{h} {shown}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(reason(judge_active(Some(measure(DVec3::ZERO, 0.0, 0.9)), &c)), Some(TapRefusalReason::PointingOff));
        assert_eq!(reason(judge_active(Some(measure(DVec3::ZERO, 0.87, 0.0)), &no_heading)), Some(TapRefusalReason::PointingOff));
        // With ghosts the wearer lines the controller up by eye: centred on the shown place,
        // 10 cm and 25 degrees.
        let g = TapConfig::default();
        assert!(matches!(judge(Some(measure(DVec3::new(0.06, -0.04, 0.03), 0.3, 0.1)), &g), TapJudgement::Accepted { heading: Some(_) }));
        match judge(Some(measure(DVec3::new(0.0, 0.0, 0.13), 0.0, 0.0)), &g) {
            TapJudgement::Refused(r) => assert_eq!((r.reason, r.hint()), (TapRefusalReason::TooFar, "bring it closer")),
            other => panic!("{other:?}"),
        }
        // That blind presentation (14 cm nearer, 10 cm in) is refused with ghosts: with
        // the ghost the wearer can see it is off.
        assert_eq!(reason(judge(Some(presented), &g)), Some(TapRefusalReason::TooFar));
        assert_eq!(reason(judge(Some(measure(DVec3::ZERO, 0.5, 0.0)), &g)), Some(TapRefusalReason::PointingOff));
    }

    /// A head sample written as a recording note reads back (to the precision written).
    #[test]
    fn a_head_sample_note_reads_back() {
        let s = HeadSample {
            time_ns: 1_234_567_890_123,
            orientation: Some(DQuat::from_rotation_y(0.7) * DQuat::from_rotation_x(-0.2)),
            position: Some(DVec3::new(0.1, 1.62, -0.33)),
            velocity: DVec3::new(0.01, -0.2, 0.3),
            velocity_sigma: 0.02,
            position_sigma: 0.004,
            time_offset_ns: -11_000_000,
            resets: 2,
            coasting: true,
        };
        let back = parse_head_note(&head_note(&s)).unwrap();
        assert_eq!((back.time_ns, back.time_offset_ns, back.resets, back.coasting), (s.time_ns, s.time_offset_ns, s.resets, s.coasting));
        assert!(back.orientation.unwrap().angle_between(s.orientation.unwrap()) < 1e-6);
        assert!((back.position.unwrap() - s.position.unwrap()).length() < 1e-5);
        assert!((back.velocity - s.velocity).length() < 1e-3);
        let none = HeadSample { orientation: None, position: None, ..s };
        let back = parse_head_note(&head_note(&none)).unwrap();
        assert!(back.orientation.is_none() && back.position.is_none());
        assert!(parse_head_note("menu tap accepted Left").is_none());
    }

    /// A ghost is drawn only from trustworthy measurements (8+ LEDs, a good fit, fresh),
    /// follows them smoothly, fades in, and fades out within a fraction of a second when
    /// they stop (never a stale ghost).
    #[test]
    fn a_ghost_shows_only_good_fresh_measurements_and_fades_out() {
        let c = TapConfig::default();
        let good = QuietPose {
            position: DVec3::new(0.2, 1.3, -0.4),
            orientation: DQuat::IDENTITY,
            leds: 12,
            rms_px: 0.5,
            consistent: true,
            sensor_tilt_deg: 2.0,
            host_ns: 1_000_000_000,
        };
        let at = 1_030_000_000;
        let to_room = Some((DVec3::ZERO, 0.0));
        let head = DVec3::ZERO;
        assert!(ghost_measurement(&c, Some(good), at, to_room, head).is_some());
        for bad in [
            QuietPose { leds: 6, ..good },
            QuietPose { rms_px: 1.3, ..good },
            QuietPose { consistent: false, ..good },
            QuietPose { sensor_tilt_deg: 30.0, ..good },
            QuietPose { host_ns: at - 300_000_000, ..good },
        ] {
            assert!(ghost_measurement(&c, Some(bad), at, to_room, head).is_none(), "{bad:?}");
        }
        assert!(ghost_measurement(&c, None, at, to_room, head).is_none());
        assert!(ghost_measurement(&c, Some(good), at, None, head).is_none());
        // The filter: in, steady, out.
        let mut f = GhostFilter::default();
        let m = Some((good.position, good.orientation));
        let first = f.update(m, 0.0).unwrap();
        assert!(first.fade > 0.0 && first.fade < 0.5);
        let mut last = first;
        for k in 1..30 {
            last = f.update(m, k as f64 * 0.011).unwrap();
        }
        assert!((last.fade - 1.0).abs() < 1e-6 && (last.position.as_dvec3() - good.position).length() < 1e-3);
        // A small move is followed smoothly, a jump taken at once.
        let moved = f.update(Some((good.position + DVec3::new(0.05, 0.0, 0.0), good.orientation)), 0.33).unwrap();
        assert!((moved.position.as_dvec3() - good.position).length() < 0.05);
        let jumped = f.update(Some((good.position + DVec3::new(0.5, 0.0, 0.0), good.orientation)), 0.341).unwrap();
        assert!((jumped.position.as_dvec3() - good.position - DVec3::new(0.5, 0.0, 0.0)).length() < 1e-3);
        // No measurement: gone within 0.3 s.
        let mut t = 0.35;
        let mut gone_at = None;
        while t < 1.0 {
            if f.update(None, t).is_none() {
                gone_at = Some(t);
                break;
            }
            t += 0.011;
        }
        assert!(gone_at.is_some_and(|g| g - 0.341 <= 0.3), "{gone_at:?}");
    }

    /// A target moving in loops, with jumps of up to 4 cm per axis at measurement updates
    /// (every 33 ms), switches to and from a stand-in 30 cm away; the shown position must
    /// never step by more than the target's own motion plus the bounded correction.
    #[test]
    fn the_shown_position_moves_with_the_target_plus_a_bounded_correction() {
        let config = SmoothingConfig::default();
        let mut smoother = Smoother::default();
        let mut seed = 99u64;
        let mut rnd = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 11) as f64 / (1u64 << 53) as f64) - 0.5
        };
        let motion = |t: f64| DVec3::new(0.3 * (1.3 * t).sin(), -0.25 + 0.1 * (2.1 * t).cos(), -0.35 + 0.08 * (0.7 * t).sin());
        let dt = 1.0 / 90.0;
        let (mut generation, mut error) = (0u64, DVec3::ZERO);
        let mut last: Option<(DVec3, bool)> = None;
        let mut largest_offset_settled: f64 = 0.0;
        for k in 0..5400 {
            let t = k as f64 * dt;
            let measured = (t % 6.0) < 4.5;
            if measured && k % 3 == 0 {
                generation += 1;
                error = DVec3::new(rnd(), rnd(), rnd()) * 0.08;
            }
            let velocity = (motion(t + 1e-3) - motion(t - 1e-3)) / 2e-3;
            let position = if measured { motion(t) + error } else { motion(t) + DVec3::new(0.3, 0.0, 0.0) };
            // The previous update's estimate, carried forward to this moment.
            let previous = last.filter(|(_, m)| *m && measured).map(|(p, _)| (p + velocity * dt, DQuat::IDENTITY, dt));
            let target = Target { position, orientation: DQuat::IDENTITY, velocity, angular_speed: 0.0, measured, held: false, generation, previous };
            let before = smoother.shown;
            let (shown, _) = smoother.update(t, &target, &config);
            if let Some((p, _)) = before {
                let own = (motion(t) - motion(t - dt)).length();
                let bound = own + config.settle_speed.max(config.speed + config.speed_per_speed * velocity.length()) * dt + 1e-4;
                assert!((shown - p).length() <= bound, "t {t:.3}: step {} > {bound}", (shown - p).length());
            }
            if measured && (t % 6.0) > 1.0 {
                largest_offset_settled = largest_offset_settled.max(smoother.offset().0);
            }
            last = Some((position, measured));
        }
        // The corrections are fed in: the shown position stays within a few centimetres of
        // the (jumping) estimate.
        assert!(largest_offset_settled < 0.1, "{largest_offset_settled}");
        assert!(smoother.switches >= 4, "{}", smoother.switches);
    }

    /// The controller frames' gain is refused below the driver's minimum of 16 instead of
    /// being accepted and then silently raised by the driver.
    #[test]
    fn the_controller_gain_starts_at_the_drivers_minimum() {
        let mut c = ControllerPositionConfig::default();
        assert!(c.apply_json(&serde_json::json!({"gain": 15})).is_err());
        assert_eq!(c.gain, ControllerPositionConfig::default().gain);
        c.apply_json(&serde_json::json!({"gain": 16})).unwrap();
        assert_eq!(c.gain, 16);
    }

    /// The Samsung HMD Odyssey's profile gives exactly the settings every live session
    /// and every evaluation of its recordings ran with before the model's values moved
    /// into its profile.
    #[test]
    fn the_odyssey_profile_gives_its_measured_settings() {
        let (c, warnings) = ControllerPositionConfig::for_profile(&codebrix_hmd_profile::testing::odyssey()).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let expected = ControllerPositionConfig {
            frames: ControllerFrames::Short,
            exposure_us: 400,
            gain: 24,
            time_offset_ns: -11_000_000,
            led: crate::led_sync::LedSyncSettings { enabled: true, offset_us: -3_550, intensity: 120, ..Default::default() },
            led_offsets_us: [-3_550, -3_550],
            ..ControllerPositionConfig::default()
        };
        assert_eq!(c, expected);
        // A bad value in a profile names the profile's field.
        let text = codebrix_hmd_profile::testing::odyssey_edited(|v| v["tracking"]["controllerTracking"]["gain"] = serde_json::json!(8));
        let profile = codebrix_hmd_profile::HeadsetProfile::parse(&text).unwrap();
        let e = ControllerPositionConfig::for_profile(&profile).unwrap_err();
        assert!(e.contains("tracking.controllerTracking") && e.contains("gain"), "{e}");
        // An unknown key is a warning.
        let text = codebrix_hmd_profile::testing::odyssey_edited(|v| v["tracking"]["controllerTracking"]["led_colour"] = serde_json::json!("red"));
        let (_, warnings) = ControllerPositionConfig::for_profile(&codebrix_hmd_profile::HeadsetProfile::parse(&text).unwrap()).unwrap();
        assert!(warnings.iter().any(|w| w.contains("led_colour")), "{warnings:?}");
    }
}
