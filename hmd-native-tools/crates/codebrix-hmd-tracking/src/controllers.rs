//! Motion controllers in a live application: discovery, calibration, tracking, heading
//! alignment and a cheap per-frame view for the render loop.
//!
//! Where this sits: below it, a [`ControllerSource`] (for the Bluetooth controllers of the
//! Windows Mixed Reality family, `codebrix_hmd_wmr::controller`, which owns the report
//! layouts, the firmware commands and the LED sync's packets) and codebrix-hmd-core's
//! [`ControllerTrackingService`] (orientation from each controller's motion sensor);
//! beside it, an optional [`ControllerPositionSource`] (in this crate,
//! [`crate::controller_position::ControllerPositionTracker`], position from the LEDs seen
//! by the headset's cameras); above it, the render loop of an application
//! (`codebrix-hmd-runtime`, hmd-demo), which calls [`ControllerManager::snapshot`] once per
//! frame and [`ControllerManager::align_heading`] at a menu tap. Nothing here is specific to
//! one controller model: identities, calibration and LED layout come from the source.
//!
//! # What runs where
//!
//! [`ControllerManager::start`] starts one thread (`hmd-controllers`) that wakes every
//! 50 ms (to take up opened controllers and check their health) and asks a
//! [`ControllerSource`] which controllers are connected, about once a second
//! ([`ControllerManagerConfig::poll_interval`]). Listing must be quick and must not open
//! anything (for Bluetooth controllers: reading the hidraw device list). For each new
//! controller it starts an opening thread (`hmd-ctrl-open`), which runs codebrix-hmd-core's
//! [`ControllerTrackingService`]: open the device, read its factory calibration (3 to 5 s
//! on the real controllers: measured, 3.4 to 4.6 s from appearing to streaming in 19
//! controller starts logged by game sessions), switch
//! its reports on and then track its orientation with the
//! usual [`OrientationFilter`](codebrix_hmd_core::OrientationFilter) on a thread of its own
//! (it reads the controller's reports, about 200 motion samples a second on the
//! Samsung HMD Odyssey's controllers). While
//! the calibration is read the controller is already listed, in
//! [`ControllerPhase::Calibrating`] (no orientation yet: the driver does not stream while
//! it reads the calibration).
//!
//! A controller is dropped cleanly (its tracking thread stopped, its LED ring handed back
//! to it by its driver, its device closed) when
//! it is no longer listed (switched off, out of range), when its tracking thread ends with
//! an error (hidraw read errors), or when no motion data has arrived for
//! [`ControllerManagerConfig::drop_after`]; and every controller is, at the same time, when
//! the manager stops or is dropped (so every program using the manager hands the rings
//! back on its way out; see `codebrix_hmd_wmr::controller::release`). It is adopted again as soon as it is listed
//! again (after [`ControllerManagerConfig::retry_after_failure`] when the last attempt
//! failed while it stayed listed). Zero, one or two controllers are handled, one per hand;
//! a controller that does not say which hand it is for takes the free hand (the right
//! first). When the manager stops, every controller's service is stopped at the same time,
//! each on a short-lived thread of its own (`hmd-ctrl-stop`), so that the LED releases do
//! not wait for one another.
//!
//! Nothing here blocks the render thread: [`ControllerManager::snapshot`] takes two short
//! locks per controller and computes the predicted pose. Without controllers it only
//! takes one lock. Things worth printing (a controller appeared, finished calibrating,
//! disappeared) are queued as [`ControllerNotice`]s for [`ControllerManager::take_notices`].
//!
//! # Heading
//!
//! Frames: the world frame of the views is the application's (the head pose's), +Y up;
//! a HEADING is a turn about +Y, positive turning left, 0 pointing along -Z
//! ([`pointing_heading`]). A controller points along its own -Z axis (the convention of
//! codebrix-hmd-core's controller calibration: +X right, +Y up, -Z forward, origin at the
//! calibration's origin, the LED ring's centre on the Windows Mixed Reality controllers).
//!
//! A controller's orientation filter knows "up" from gravity, but its heading starts
//! wherever the controller happened to point, unrelated to the head's. The manager keeps
//! a heading correction per controller (a turn about the vertical axis applied on top of
//! the tracking service's orientation: drawn orientation = `Ry(correction) * filter`):
//!
//! * until its heading is known a controller is **parked** ([`HeadingAlignment::Parked`]):
//!   its view shows it hovering at a fixed place in front of the wearer (left hand
//!   front-left, right hand front-right, [`PARK_OFFSET`]), following the head's position
//!   and, lazily ([`PARK_FOLLOW_TIME_CONSTANT`]), its heading, so it stays in view; it does
//!   not move or turn with the physical controller at all. (A DEAD END: guessing the
//!   heading from how the controller happens to lie when it is switched on put a
//!   controller switched on lying the wrong way round behind the wearer, OBSERVED on the
//!   hardware.) A parked controller says "connected, waiting to be
//!   aligned"; it does not point at anything;
//! * [`ControllerManager::align_heading`] **aligns** it ([`HeadingAlignment::Aligned`]):
//!   without a position source, called while the wearer holds the
//!   controller out pointing straight ahead (where they look), it turns the controller's
//!   heading to the head's; with camera tracking the tap is judged and the heading taken
//!   from the cameras (the rule below). From then on the view follows
//!   the physical controller. [`ButtonTap`] detects a short tap: pressed for at most a
//!   given time and released for [`ButtonTap::SETTLE`] (150 ms), so that a tap counts
//!   exactly once. hmd-demo taps the menu button with at most 0.6 s; `codebrix_hmd_runtime`
//!   has its own detector with the same numbers (`MenuButton`, which also tells a tap
//!   from a hold). The Windows buttons are left for recentring ([`BothButtonsTap`]). A
//!   later tap aligns again (to correct drift);
//! * the **menu button alignment rule** (CHOSEN: a design decision of this code, confirmed
//!   in play on the headset) governs when a controller's heading may be set, and from what.
//!   The headset is put on
//!   with the controllers dangling from the wrists by their straps, so nothing measured
//!   about a controller before the wearer deliberately presents it says where the wearer
//!   means it to be: a controller is never active until it has been activated by its own
//!   menu tap, and nothing measured about it before that tap is shown as its pose or
//!   carried into its tracked state. The rule has three forms:
//!   1. ACTIVATION by a menu tap that the cameras confirm, once per controller (at the
//!      start, after a reconnection, after REALIGN). While a controller is parked, a
//!      translucent GHOST of it, where the cameras see it, may be drawn beside its parked
//!      picture ([`GhostPose`]; a display only, never its pose), so that the wearer can
//!      line the real controller up with the picture, and [`ControllerView::tap_ready`]
//!      says when a tap would count (a "ready" cue). With a position source (camera
//!      tracking on), [`ControllerManager::align_heading`] first asks it to judge the tap
//!      ([`ControllerPositionSource::judge_tap`]): one recent camera measurement of good
//!      quality must show the controller held where it is shown and pointing as shown, or
//!      the tap is refused ([`AlignError::Refused`], with a hint which way to move) and
//!      nothing changes. What judges it is the newest LED pose the cameras found of that
//!      controller, nothing older and nothing averaged. The button says only WHEN; the
//!      motion sensor enters only through the pose's tilt check (and, before any
//!      judgement, the controller must not point within 25 degrees of straight up or down:
//!      [`AlignError::PointingVertically`]). (The numbers
//!      are [`TapConfig`](crate::controller_position::TapConfig)'s; by
//!      default, with ghosts drawn: 10 or more LEDs, at most 0.15 s old at the tap, blobs
//!      passing the tracker's error test, at most 1 px reprojection error, tilt within 12
//!      degrees of the motion sensor's; the LED ring's centre within 10 cm of the parked
//!      picture's and the pointing within 25 degrees of the picture's in heading and
//!      elevation.) If accepted, the
//!      heading is taken from that same measurement ([`TapJudgement::Accepted`]) and the
//!      source starts the controller's tracked state afresh
//!      ([`ControllerPositionSource::controller_activated`]). Without a position source the
//!      tap aligns the controller's heading to the head's. (How the judgement came to be,
//!      after a tap aligned to the head's heading and a blind judgement both failed in
//!      play: see [`TapConfig`](crate::controller_position::TapConfig).)
//!   2. HOLD TO STRAIGHTEN ([`Straightener`]), in play: an active controller held still at
//!      its alignment place for a second is a deliberate gesture too, and its heading is
//!      then taken from the cameras as at a tap.
//!   3. STRAIGHTEN ON RETURN ([`ReturnStraightener`]), the only automatic form: a
//!      controller that was missing from the cameras' view (no good measurement) for at
//!      least 15 s and comes back more than 10 degrees off, its first good measurements
//!      agreeing within 5 degrees for 0.5 s, has its heading set from them.
//!
//!   Apart from these three moments (and the `optical_heading` option below, off by
//!   default) the cameras never act on a controller's heading. A
//!   REALIGN chosen in an application's menu parks the controllers again
//!   ([`ControllerManager::park`]) and the first form applies as at the start. Teaching
//!   the motion sensor its gyroscope bias from the LED poses
//!   (`codebrix_hmd_constellation::tracker::BiasTeacher`) changes the rate the heading
//!   drifts at, never the heading itself;
//! * only with [`ControllerManagerConfig::optical_heading`] (off by default): while a
//!   position estimator sees the controller's LEDs, it measures the controller's absolute
//!   heading: a parked controller is then aligned at once, with no button
//!   ([`HeadingAlignment::Optical`]), and afterwards the heading correction is turned
//!   towards the measured heading slowly and at a bounded rate
//!   ([`OPTICAL_HEADING_TIME_CONSTANT`], [`OPTICAL_HEADING_MAX_RATE`]). By default the
//!   menu tap alone aligns, and an estimator supplies positions only, only after the tap;
//! * [`ControllerManager::turn_world`] turns every controller (and the parking place) by
//!   the same angle as the head when the head is recentred, so that they stay aligned;
//! * a controller that is dropped and comes back (switched off and on) is parked again.
//!
//! # Why headings drift, and the cure
//!
//! The filter corrects tilt from gravity and learns the gyroscope bias about the
//! horizontal axes, but it can only learn the bias about the vertical axis while the
//! controller is at rest, and a controller in play is never at rest, so the heading
//! drifts by what is left of that bias (OBSERVED against the LED poses in a 10-minute
//! recorded game session: about 5 degrees a minute for minutes on end, 6 to 8 at
//! the fastest, and on one hand the drift reversed half-way). What was ruled out there:
//! the gyroscope's scale (checked against the LED poses, right to 0.2 %), the sample
//! timing (no fault), and the head tracker (the drift is measured between each
//! controller's LED poses and its own motion sensor, so the head's yaw cancels; the two
//! hands also drifted differently). INFERRED, not proven: the controllers' factory
//! calibration has no temperature terms (only constant ones), and their raw temperature
//! rose throughout the session, so a bias that moves as they warm stays uncorrected.
//!
//! The cure has two parts. (1) With a position source, the LED poses teach the filter
//! that bias ([`ControllerPositionSource::gyro_bias_correction`], `codebrix_hmd_constellation`'s
//! `BiasTeacher`, applied to the drawn heading's filter here and to the LED tracker's own
//! copy of it): the drift stops (replayed over that session: the left within 8 degrees of
//! the cameras instead of 30, the right's swing about halved), but what drifted before
//! stays. (2) The heading SOURCE: the drawn heading is always the motion sensor's,
//! turned by the correction; the correction is set only at the rule's three moments
//! (and turned with the world at a recentre), and there from camera measurements rather
//! than from where the head looks. Steering the drawn heading continuously towards the
//! LED-measured one ([`ControllerManagerConfig::optical_heading`]) is off by default:
//! when tried, with the LEDs in the room frames, it did more harm than good. Apart from straightening on return after 15 s out of view, the cameras never set
//! the heading by themselves. The
//! wearer realigns by a menu tap (the menu button
//! alignment rule), by holding the controller still at its alignment place (HOLD TO
//! STRAIGHTEN, [`Straightener`], the rule's in-play form), or by REALIGN in an
//! application's menu ([`ControllerManager::park`]).
//!
//! # Position
//!
//! The controllers' motion sensors give orientation only. Without optical tracking a
//! controller's position is the stand-in of codebrix-hmd-core's [`PlaceholderPosition`] (an elbow
//! model that follows the head's heading and keeps the hand in front of the body whatever
//! the controller's own heading), flagged `position_tracked: false`. A position estimator
//! plugs in through [`ControllerPositionSource`] ([`ControllerManager::set_position_source`]):
//! when it returns a pose for a controller, the view carries that position (and
//! orientation, if given) with the estimator's `position_tracked` flag (an estimator may
//! also return the stand-in position itself, eased in, while it does not track).
//!
//! # Motion samples
//!
//! A [`ControllerMotionSink`] ([`ControllerManager::set_motion_sink`]) receives every
//! controller's calibrated motion samples as they are read (on the controller's own thread,
//! stamped with the host time of the read from [`ControllerSource::host_now_ns`]) and hears
//! when a controller starts and stops: what an optical tracker needs besides the images.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::{EulerRot, Quat, Vec3};
use codebrix_hmd_core::{
    BatteryLevel, Controller, ControllerButton, ControllerCalibration, ControllerEvent, ControllerInput,
    ControllerPose, ControllerTrackingConfig, ControllerTrackingHandle, ControllerTrackingService, Hand, HmdError,
    HmdResult, ImuSample, PlaceholderPosition, Pose,
};

/// A controller a [`ControllerSource`] can see, not opened yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerCandidate {
    /// Identifies the controller while it stays connected (for example its hidraw device
    /// node). A controller that disappears and comes back may get the same key again.
    pub key: String,
    /// Which hand it is for, if the source can tell.
    pub hand: Option<Hand>,
    /// A name for messages (for example the device name the system reports).
    pub name: String,
}

/// Where a [`ControllerManager`] finds controllers: the real Bluetooth controllers, or
/// synthetic ones in tests and self-tests.
pub trait ControllerSource: Send + Sync + 'static {
    /// The controllers connected now. Called on the manager's thread about once a second;
    /// it must be quick and must not open the devices.
    fn enumerate(&self) -> HmdResult<Vec<ControllerCandidate>>;

    /// Opens one controller listed by [`enumerate`](Self::enumerate). Called on the
    /// controller's own tracking thread, which then reads its calibration, starts it and
    /// polls it.
    fn open(&self, candidate: &ControllerCandidate) -> HmdResult<Box<dyn Controller>>;

    /// The host time "now", `CLOCK_MONOTONIC` nanoseconds, used to stamp the motion samples
    /// handed to a [`ControllerMotionSink`] (the host time of the read that delivered them).
    /// A source that replays recorded reports returns the recording's host time it has
    /// reached, so that the stamps are on the same clock as the replayed headset's.
    fn host_now_ns(&self) -> u64 {
        codebrix_hmd_record::monotonic_ns()
    }
}

/// Receives every controller's motion samples and hears when controllers start and stop
/// (see [`ControllerManager::set_motion_sink`]). The calls come from the manager's and the
/// controllers' threads; they must return at once (hand the data on, do not process it).
pub trait ControllerMotionSink: Send + Sync {
    /// `hand`'s controller has been calibrated and streams from now on.
    fn controller_started(&self, hand: Hand, calibration: &ControllerCalibration);

    /// `hand`'s controller was dropped (switched off, out of range, silent, or the manager
    /// stopped).
    fn controller_stopped(&self, hand: Hand);

    /// Calibrated motion samples of `hand`'s controller (device timestamps, in arrival
    /// order), read from the device at host time `host_ns` (`CLOCK_MONOTONIC` nanoseconds,
    /// see [`ControllerSource::host_now_ns`]).
    fn motion(&self, hand: Hand, samples: &[ImuSample], host_ns: u64);
}

/// The motion sink shared between the manager and its controllers' threads.
type SinkCell = Arc<RwLock<Option<Arc<dyn ControllerMotionSink>>>>;

fn sink_of(cell: &SinkCell) -> Option<Arc<dyn ControllerMotionSink>> {
    cell.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A boxed controller as a [`Controller`] (the tracking service takes a concrete type);
/// hands its motion samples to the motion sink, if one is set.
struct BoxedController {
    inner: Box<dyn Controller>,
    hand: Hand,
    source: Arc<dyn ControllerSource>,
    sink: SinkCell,
    samples: Vec<ImuSample>,
}

impl Controller for BoxedController {
    fn model_name(&self) -> &str {
        self.inner.model_name()
    }

    fn hand(&self) -> Option<Hand> {
        self.inner.hand()
    }

    fn read_calibration(&mut self) -> HmdResult<ControllerCalibration> {
        self.inner.read_calibration()
    }

    fn start(&mut self) -> HmdResult<()> {
        self.inner.start()
    }

    fn poll_events(&mut self, timeout: Duration, events: &mut Vec<ControllerEvent>) -> HmdResult<usize> {
        let before = events.len();
        let n = self.inner.poll_events(timeout, events)?;
        if let Some(sink) = sink_of(&self.sink) {
            self.samples.clear();
            self.samples.extend(events[before..].iter().filter_map(|e| match e {
                ControllerEvent::Imu(s) => Some(*s),
                _ => None,
            }));
            if !self.samples.is_empty() {
                sink.motion(self.hand, &self.samples, self.source.host_now_ns());
            }
        }
        Ok(n)
    }

    fn stop(&mut self) -> HmdResult<()> {
        self.inner.stop()
    }
}

/// Settings of a [`ControllerManager`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControllerManagerConfig {
    /// How often the source is asked which controllers are connected.
    pub poll_interval: Duration,
    /// How long to wait before opening a controller again after opening it failed (or it
    /// was dropped) while it stayed listed.
    pub retry_after_failure: Duration,
    /// A tracked controller whose newest motion sample is older than this is shown as
    /// [`ControllerPhase::Silent`].
    pub silent_after: Duration,
    /// A tracked controller that has sent no motion data for this long is dropped (and
    /// opened again if it is still listed).
    pub drop_after: Duration,
    /// Let a position estimator's measured heading act on the controllers (off by default):
    /// a parked controller is then aligned by its LEDs without a button, the heading
    /// correction is steered towards the measured heading, and a measured orientation
    /// replaces the motion sensor's while the position is tracked. Off, alignment is by the
    /// menu tap only, the orientation always comes from the motion sensor (aligned by the
    /// tap), and an estimator contributes the position alone, and only once the controller
    /// is aligned. (OBSERVED when it was tried live, with the LEDs looked for in the room
    /// frames: the measured headings did more harm than good. The runtime leaves it off;
    /// `hmd-tool controller-live --optical-heading` and the tests switch it on.)
    pub optical_heading: bool,
    /// Settings of each controller's tracking service (orientation filter, prediction,
    /// stand-in position).
    pub tracking: ControllerTrackingConfig,
}

impl Default for ControllerManagerConfig {
    fn default() -> Self {
        // poll_interval, silent_after and drop_after: chosen; not derived from a
        // measurement; for scale: the controllers send about 200 motion samples a second,
        // and the longest gap between samples in a 10-minute game session was 30 ms.
        Self {
            poll_interval: Duration::from_secs(1),
            // (Chosen, 1 s: in a recorded game session the left's Bluetooth link
            // dropped at 304 s; its hidraw node was listed again from 313 s but the
            // controller answered no firmware command until 326 s; attempts every 3 to 4 s
            // found it 0.9 s late. A failed attempt costs 0.25 s; answering is all that is
            // waited for. Repeated failures back off from this: see `Watcher::retry_delay`.)
            retry_after_failure: Duration::from_secs(1),
            silent_after: Duration::from_millis(500),
            drop_after: Duration::from_secs(5),
            optical_heading: false,
            tracking: ControllerTrackingConfig::default(),
        }
    }
}

/// Where a connected controller is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerPhase {
    /// Found; its calibration is being read (no orientation yet).
    Calibrating,
    /// Streaming: orientation and input are current.
    Tracking,
    /// Tracked, but no motion sample for a while ([`ControllerManagerConfig::silent_after`]);
    /// dropped if it stays silent.
    Silent,
}

impl ControllerPhase {
    /// A short lower-case name, for printing.
    pub fn name(self) -> &'static str {
        match self {
            ControllerPhase::Calibrating => "calibrating",
            ControllerPhase::Tracking => "tracking",
            ControllerPhase::Silent => "no data",
        }
    }
}

/// How a controller's heading relates to the head's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadingAlignment {
    /// No orientation yet.
    Unknown,
    /// Streaming, but not aligned yet: shown parked in front of the wearer, not following
    /// the physical controller.
    Parked,
    /// Aligned by [`ControllerManager::align_heading`].
    Aligned,
    /// Measured: a position estimator saw the controller's LEDs and the heading follows its
    /// measurement (see [`ControllerManager`]'s heading section).
    Optical,
}

impl HeadingAlignment {
    /// A short lower-case name, for printing.
    pub fn name(self) -> &'static str {
        match self {
            HeadingAlignment::Unknown => "unknown",
            HeadingAlignment::Parked => "parked (not aligned yet)",
            HeadingAlignment::Aligned => "aligned",
            HeadingAlignment::Optical => "measured by the LEDs",
        }
    }

    /// Whether the heading is known (aligned by hand or measured), rather than guessed.
    pub fn is_known(self) -> bool {
        matches!(self, HeadingAlignment::Aligned | HeadingAlignment::Optical)
    }
}

/// What the render loop needs of one controller for one frame (cheap to copy).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControllerView {
    /// The hand it is for (or was assigned).
    pub hand: Hand,
    /// Where it is in its life.
    pub phase: ControllerPhase,
    /// When it was found (for "calibrating for 2.5 s").
    pub found_at: Instant,
    /// The pose predicted for the requested moment, in the head's world frame; `None` while
    /// calibrating and until the orientation filter has an orientation. The position is a
    /// stand-in unless `position_tracked` is set.
    pub pose: Option<ControllerPose>,
    /// How its heading relates to the head's.
    pub heading: HeadingAlignment,
    /// When its heading was last aligned.
    pub aligned_at: Option<Instant>,
    /// Buttons and axes, once reported.
    pub input: Option<ControllerInput>,
    /// Newest battery reading.
    pub battery: Option<BatteryLevel>,
    /// Motion samples per second over the last complete second.
    pub sample_rate_hz: f64,
    /// Motion samples received since it was opened.
    pub samples: u64,
    /// A parked controller's ghost (where the cameras see it; display only, see
    /// [`GhostPose`]); `None` once aligned, without a position source, or while there is
    /// no trustworthy measurement.
    pub ghost: Option<GhostPose>,
    /// A parked controller that a menu tap would align now: the position source's
    /// judgement of the newest camera measurement against where it is shown ([`TapQuery`];
    /// `false` without a position source, or once aligned). For a "ready" cue only: it
    /// shows nothing of where the controller was measured (menu button alignment rule).
    pub tap_ready: bool,
}

impl ControllerView {
    /// Whether `button` is held (false before the first input report).
    pub fn held(&self, button: ControllerButton) -> bool {
        self.input.is_some_and(|i| i.buttons.contains(button))
    }

    /// The battery charge in percent: the driver's reading when it gives one, otherwise
    /// the raw byte read as 0 to 255.
    pub fn battery_percent(&self) -> Option<u8> {
        self.battery.map(|b| b.percent.unwrap_or(((u32::from(b.raw) * 100 + 127) / 255) as u8))
    }
}

/// Both hands' views for one frame: index with [`Hand::index`].
pub type ControllerFrame = [Option<ControllerView>; 2];

/// Something worth telling the user about.
#[derive(Debug, Clone, PartialEq)]
pub enum ControllerNotice {
    /// A controller appeared; its calibration is being read.
    Found {
        /// Hand.
        hand: Hand,
        /// Name from the source.
        name: String,
    },
    /// A controller finished calibrating and streams.
    Calibrated {
        /// Hand.
        hand: Hand,
        /// Name from the source.
        name: String,
        /// Serial number from the calibration (empty if unknown).
        serial: String,
        /// Tracking LEDs in its calibration.
        leds: usize,
        /// How long opening and calibrating took.
        took: Duration,
    },
    /// Opening or calibrating failed; it is tried again later if it stays listed.
    OpenFailed {
        /// Hand.
        hand: Hand,
        /// Name from the source.
        name: String,
        /// The error.
        error: String,
    },
    /// A controller was dropped.
    Lost {
        /// Hand.
        hand: Hand,
        /// Name from the source.
        name: String,
        /// Why.
        reason: String,
        /// How long it had been connected.
        connected_for: Duration,
    },
    /// A controller is listed but not used (both hands taken, or its hand taken).
    Ignored {
        /// Name from the source.
        name: String,
        /// Why.
        reason: String,
    },
    /// Listing the controllers failed (reported once until it works again).
    ListingFailed {
        /// The error.
        error: String,
    },
    /// An active controller's heading was set from the cameras because the wearer held it
    /// still at its alignment place (HOLD TO STRAIGHTEN, see [`Straightener`]).
    Straightened {
        /// Hand.
        hand: Hand,
        /// The heading change, radians (positive: turned left), applied over
        /// [`StraightenConfig::glide_s`].
        turned: f32,
    },
    /// An active controller back in view after missing for a while had its heading set
    /// from the cameras (STRAIGHTEN ON RETURN, see [`ReturnStraightener`]).
    StraightenedOnReturn {
        /// Hand.
        hand: Hand,
        /// The heading change, radians, glided in.
        turned: f32,
        /// How long it had been missing, seconds.
        unseen_s: f32,
    },
    /// A parked controller was aligned by its LEDs (no button needed).
    AlignedByLeds {
        /// Hand.
        hand: Hand,
        /// The heading change, radians (positive: turned left).
        turned: f32,
    },
}

/// A lower-case hand name for messages.
pub fn hand_name(hand: Hand) -> &'static str {
    match hand {
        Hand::Left => "left",
        Hand::Right => "right",
    }
}

impl fmt::Display for ControllerNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ControllerNotice::Found { hand, name } => {
                write!(f, "{} controller appeared ({name}); reading its calibration", hand_name(*hand))
            }
            ControllerNotice::Calibrated { hand, name, serial, leds, took } => write!(
                f,
                "{} controller ready after {:.1} s ({name}, serial {}, {leds} LEDs): tracking its rotation",
                hand_name(*hand),
                took.as_secs_f64(),
                if serial.is_empty() { "unknown" } else { serial }
            ),
            ControllerNotice::OpenFailed { hand, name, error } => {
                write!(f, "{} controller ({name}) could not be started: {error}", hand_name(*hand))
            }
            ControllerNotice::Lost { hand, name, reason, connected_for } => write!(
                f,
                "{} controller gone ({name}): {reason}; it had been connected {:.1} s",
                hand_name(*hand),
                connected_for.as_secs_f64()
            ),
            ControllerNotice::Ignored { name, reason } => write!(f, "controller {name} not used: {reason}"),
            ControllerNotice::ListingFailed { error } => write!(f, "listing the controllers failed: {error}"),
            ControllerNotice::Straightened { hand, turned } => write!(
                f,
                "{} controller: held at its alignment place: heading straightened by the cameras (turned {:+.1} deg)",
                hand_name(*hand),
                turned.to_degrees()
            ),
            ControllerNotice::StraightenedOnReturn { hand, turned, unseen_s } => write!(
                f,
                "{} controller: back in view after {:.1} s missing: heading straightened by the cameras (turned {:+.1} deg)",
                hand_name(*hand),
                unseen_s,
                turned.to_degrees()
            ),
            ControllerNotice::AlignedByLeds { hand, turned } => write!(
                f,
                "{} controller: seen by the cameras; heading aligned by its LEDs (turned {:+.1} deg), it follows your hand now",
                hand_name(*hand),
                turned.to_degrees()
            ),
        }
    }
}

/// Why [`ControllerManager::align_heading`] did nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AlignError {
    /// No controller for that hand, or no orientation yet.
    NotTracking,
    /// The controller points within 25 degrees of straight up or down, where its heading
    /// is not defined well.
    PointingVertically,
    /// The position source refused the tap (see [`TapJudgement::Refused`]).
    Refused(TapRefusal),
}

impl fmt::Display for AlignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AlignError::NotTracking => write!(f, "the controller is not tracked yet"),
            AlignError::PointingVertically => {
                write!(f, "the controller points (almost) straight up or down; point it ahead")
            }
            AlignError::Refused(r) => write!(f, "tap refused: {r}; hold the controller where it is shown, then tap MENU"),
        }
    }
}

/// What a position estimator is asked for one controller and one moment.
#[derive(Debug, Clone, Copy)]
pub struct PositionQuery<'a> {
    /// The hand.
    pub hand: Hand,
    /// The source's key of the controller.
    pub key: &'a str,
    /// The controller's factory calibration (its LEDs, for optical tracking).
    pub calibration: &'a ControllerCalibration,
    /// The moment the pose is wanted for.
    pub at: Instant,
    /// The head pose the application uses for that moment (world frame).
    pub head: Pose,
    /// The controller orientation from its motion sensor (aligned heading), world frame.
    pub orientation: Quat,
    /// The stand-in position the manager uses when the source answers `None` (world
    /// frame), so that a source can ease between it and its measurements.
    pub stand_in: Vec3,
}

/// A controller pose from a position estimator, in the head's world frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackedControllerPose {
    /// Position, metres.
    pub position: Vec3,
    /// Orientation, if the estimator measures it too. It replaces the motion sensor's
    /// (including the heading) only with [`ControllerManagerConfig::optical_heading`] on;
    /// otherwise, and when `None`, the motion sensor's is kept.
    pub orientation: Option<Quat>,
    /// Whether `position` is measured: `false` while the estimator eases the controller
    /// to or from the stand-in position without tracking it (it is then drawn as a
    /// stand-in).
    pub position_tracked: bool,
    /// Whether `orientation` holds a measured absolute heading worth following: the
    /// manager then turns its own heading correction slowly towards it (see
    /// [`HeadingAlignment::Optical`]).
    pub heading_measured: bool,
}

/// The start of the recording note written at an accepted menu tap (`codebrix_hmd_runtime`'s
/// `--record`): "menu tap accepted Left ..." (the hand follows); offline replays
/// (`hmd-tool led-eval`) start the controller's optical tracking afresh there.
pub const TAP_ACCEPTED_NOTE: &str = "menu tap accepted";

/// The note a recording gets when a controller is parked again (REALIGN), followed by the
/// hand ("Left" or "Right"); `hmd-tool led-eval` starts the controller's optical tracking
/// afresh there, as live.
pub const PARKED_NOTE: &str = "controller parked again";
/// The start of the note written at a refused menu tap.
pub const TAP_REFUSED_NOTE: &str = "menu tap refused";

/// A source of measured controller positions (for example optical tracking of the
/// controllers' LEDs), plugged in with [`ControllerManager::set_position_source`].
///
/// Called on the render thread for every tracked controller every frame (with the
/// manager's lock held): it must answer at once from what it has already estimated.
pub trait ControllerPositionSource: Send + Sync {
    /// The pose for the query, or `None` while the source has nothing to say about the
    /// controller (the stand-in position is used then). A source may also return a pose
    /// flagged `position_tracked: false` (for example the stand-in position, eased in).
    fn tracked_pose(&self, query: &PositionQuery<'_>) -> Option<TrackedControllerPose>;

    /// Judges a menu tap (see the menu button alignment rule in the module documentation):
    /// whether the controller is held where it is shown. The default does not judge (the
    /// tap aligns as without a position source).
    fn judge_tap(&self, query: &TapQuery) -> TapJudgement {
        let _ = query;
        TapJudgement::NotJudged
    }

    /// A tap was accepted and the controller aligned: its tracked state starts afresh.
    fn controller_activated(&self, hand: Hand) {
        let _ = hand;
    }

    /// The gyroscope bias correction the cameras have taught `hand`'s motion sensor so far
    /// (rad/s, controller frame), for the controller's own orientation filter: the drawn
    /// heading stops drifting (it is never set by this). The default teaches nothing.
    fn gyro_bias_correction(&self, hand: Hand) -> Option<Vec3> {
        let _ = hand;
        None
    }

    /// HOLD TO STRAIGHTEN (see [`Straightener`]): its settings, when the gesture is on.
    /// The default: off.
    fn straighten_config(&self) -> Option<StraightenConfig> {
        None
    }

    /// For HOLD TO STRAIGHTEN: the pointing heading the cameras measure now (one good
    /// measurement, judged as a menu tap is, with the tolerances of a wearer who sees what
    /// to line up: centred on where the controller's parked picture would be shown,
    /// `query`), or `None` when it is not held there or not well seen.
    fn straighten_heading(&self, query: &TapQuery) -> Option<f32> {
        let _ = query;
        None
    }

    /// STRAIGHTEN ON RETURN ([`ReturnStraightener`]): its settings, when on. The default
    /// (a source without cameras): off.
    fn return_straighten_config(&self) -> Option<ReturnStraightenConfig> {
        None
    }

    /// The pointing heading the cameras measure now (one good measurement: the menu tap's
    /// quality rules, wherever the controller is held), or `None`.
    fn camera_heading(&self, query: &TapQuery) -> Option<f32> {
        let _ = query;
        None
    }

    /// The controller was parked again (the wearer asked to realign it): like the start,
    /// it waits for its menu tap, and nothing measured before that tap may be carried into
    /// its tracked state (menu button alignment rule). The default does nothing.
    fn controller_parked(&self, hand: Hand) {
        let _ = hand;
    }

    /// The "ghost" of a parked controller: where the cameras see it now (world frame),
    /// for display during activation only (see [`GhostPose`]). The default shows none.
    fn ghost_pose(&self, query: &TapQuery) -> Option<GhostPose> {
        let _ = query;
        None
    }
}

/// A parked controller's ghost: the newest trustworthy camera measurement of it, smoothed a
/// little, in the world frame of the views, with a fade (0 to 1) so that it appears and
/// disappears within a fraction of a second. A DISPLAY ONLY (CHOSEN, part of the menu
/// button alignment rule): it lets the wearer line the real
/// controller up with its parked picture; it never reaches the pose of the controller,
/// its input, or anything the application acts on, and nothing of it is kept at the tap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GhostPose {
    /// Position, metres (world frame of the views).
    pub position: Vec3,
    /// Orientation.
    pub orientation: Quat,
    /// How visible, 0 to 1.
    pub fade: f32,
}

/// What a position source is asked when the wearer taps a controller's menu button.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapQuery {
    /// The hand.
    pub hand: Hand,
    /// The moment of the tap.
    pub at: Instant,
    /// The head pose at that moment (world frame).
    pub head: Pose,
    /// Where the controller is shown (world frame): its parked place, or for a re-tap the
    /// pose last drawn.
    pub shown_position: Vec3,
    /// How it is shown pointing (world frame).
    pub shown_orientation: Quat,
    /// Whether the measured pointing HEADING must match the shown one (its elevation is
    /// always checked). True for a parked controller (its picture shows how to point it);
    /// false for an active controller (a re-tap, HOLD TO STRAIGHTEN): what is drawn of it
    /// points by the drifted heading that the tap or the gesture is to correct, and the
    /// wearer lines up what they see, so its real pointing is off the shown one by exactly
    /// that drift (OBSERVED in a recorded game session with the controllers often out of
    /// view, 40 to 60 degrees for the right, against a tolerance of 25: the correction
    /// would have been refused precisely when it
    /// was needed). Only with the heading taken from the cameras; an assumed heading is
    /// always checked. The elevation is checked either way.
    pub check_heading: bool,
}

/// Why a menu tap was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapRefusalReason {
    /// No LED pose of the controller recent enough (out of view, too low, too dark).
    NotSeen,
    /// The newest pose had too few LEDs.
    TooFewLeds,
    /// The newest pose fitted its blobs poorly (reprojection error, or the error test).
    PoorFit,
    /// The pose's tilt disagreed with the controller's motion sensor (a misidentified ring).
    TiltOffSensor,
    /// The controller is too far from where it is shown.
    TooFar,
    /// The controller points too differently from how it is shown.
    PointingOff,
}

/// A refused menu tap, with what was measured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapRefusal {
    /// Why.
    pub reason: TapRefusalReason,
    /// LEDs of the pose judged (0 without one).
    pub leds: usize,
    /// Its reprojection error, pixels.
    pub rms_px: f32,
    /// Its age at the tap, milliseconds.
    pub age_ms: Option<f32>,
    /// Distance from the shown place (after the expected systematic offset is taken out),
    /// centimetres.
    pub distance_cm: Option<f32>,
    /// That offset as a vector in the shown heading's frame, centimetres: right, up,
    /// ahead of where the controller is expected when held as shown.
    pub offset_cm: Option<[f32; 3]>,
    /// Pointing heading minus the shown one, degrees.
    pub heading_deg: Option<f32>,
    /// Pointing elevation minus the shown one, degrees.
    pub tilt_deg: Option<f32>,
}

/// Offsets smaller than this (each component) give no direction hint, centimetres
/// (CHOSEN).
pub const HINT_THRESHOLD_CM: f32 = 8.0;

impl TapRefusal {
    /// Which way to go for the tap to count, in a few words, when the measurement says
    /// ("bring it closer", "lower", "point it ahead", ...): the largest component of the
    /// offset beyond [`HINT_THRESHOLD_CM`], or the pointing, or what is wrong with the
    /// view of it. Shows nothing of where the controller is drawn or measured beyond that.
    pub fn hint(&self) -> &'static str {
        match self.reason {
            TapRefusalReason::NotSeen => "hold it up in view",
            TapRefusalReason::TooFewLeds | TapRefusalReason::PoorFit | TapRefusalReason::TiltOffSensor => "turn its ring towards you",
            TapRefusalReason::PointingOff => "point it as shown",
            TapRefusalReason::TooFar => {
                let Some([x, y, z]) = self.offset_cm else { return "hold it where it is shown" };
                let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
                if ax.max(ay).max(az) < HINT_THRESHOLD_CM {
                    "hold it where it is shown"
                } else if az >= ax && az >= ay {
                    if z > 0.0 { "bring it closer" } else { "hold it further out" }
                } else if ay >= ax {
                    if y > 0.0 { "lower" } else { "higher" }
                } else if x > 0.0 {
                    "more to the left"
                } else {
                    "more to the right"
                }
            }
        }
    }
}

impl fmt::Display for TapRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self.reason {
            TapRefusalReason::NotSeen => "the cameras do not see the controller",
            TapRefusalReason::TooFewLeds => "too few of its LEDs are seen",
            TapRefusalReason::PoorFit => "its LEDs fit poorly",
            TapRefusalReason::TiltOffSensor => "its LED pose disagrees with its motion sensor",
            TapRefusalReason::TooFar => "it is not held where it is shown",
            TapRefusalReason::PointingOff => "it does not point as shown",
        };
        write!(f, "{why}: {}", self.hint())?;
        if self.leds > 0 {
            write!(f, " ({} LEDs, {:.2} px", self.leds, self.rms_px)?;
            if let Some(a) = self.age_ms {
                write!(f, ", {a:.0} ms old")?;
            }
            if let Some(d) = self.distance_cm {
                write!(f, "; {d:.1} cm from the shown place")?;
            }
            if let Some([x, y, z]) = self.offset_cm {
                write!(f, " ({x:+.1} right, {y:+.1} up, {z:+.1} ahead)")?;
            }
            if let (Some(h), Some(t)) = (self.heading_deg, self.tilt_deg) {
                write!(f, ", pointing {h:+.0} deg in heading and {t:+.0} deg in elevation from the shown")?;
            }
            write!(f, ")")?;
        }
        Ok(())
    }
}

/// A position source's verdict on a menu tap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TapJudgement {
    /// The source does not judge taps (or position tracking is off): the tap aligns the
    /// heading to the head's, as without cameras.
    NotJudged,
    /// Held where shown: align. `heading`: the pointing heading (world frame, radians, as
    /// [`pointing_heading`]) to align to, measured by the cameras at the tap; `None`:
    /// align to the head's heading as without cameras.
    Accepted {
        /// The measured pointing heading, if it is to be used.
        heading: Option<f32>,
    },
    /// Not held where shown, or not seen: nothing changes.
    Refused(TapRefusal),
}

/// Time constant with which the heading correction follows a measured (optical) heading,
/// seconds (CHOSEN; used only with [`ControllerManagerConfig::optical_heading`]).
pub const OPTICAL_HEADING_TIME_CONSTANT: f32 = 0.5;

/// Fastest the heading correction turns towards a measured heading, radians per second
/// (60 degrees per second; CHOSEN).
pub const OPTICAL_HEADING_MAX_RATE: f32 = 60.0 * std::f32::consts::PI / 180.0;

/// Where a parked controller hovers, for the right hand (the left mirrors X), relative to
/// the head in a frame that follows the head's heading (not its pitch or roll; +X right,
/// +Y up, -Z ahead): 22 cm to the side, 22 cm below the eyes, 50 cm ahead (about 25
/// degrees below and to the side of straight ahead: in view when looking ahead). CHOSEN;
/// it is also the alignment place of HOLD TO STRAIGHTEN, and the place a menu tap is
/// judged against while parked. (Measured blind presentations against it: see
/// `crate::controller_position::TapConfig::expected_offset_m`.)
pub const PARK_OFFSET: Vec3 = Vec3::new(0.22, -0.22, -0.5);

/// A parked controller is shown pointing ahead, tipped up by this angle, radians (its LED
/// ring then faces the wearer; CHOSEN).
pub const PARK_PITCH: f32 = 10.0 * std::f32::consts::PI / 180.0;

/// Time constant with which the parking place follows the head's heading, seconds (it
/// trails a head turn smoothly instead of being nailed to the view; CHOSEN).
pub const PARK_FOLLOW_TIME_CONSTANT: f32 = 0.35;

/// The parked pose of `hand`'s controller for a head at `head` with the parking heading
/// `yaw` (radians): position and orientation (world frame).
pub fn parked_pose(hand: Hand, head: &Pose, yaw: f32) -> (Vec3, Quat) {
    let heading = Quat::from_rotation_y(yaw);
    let offset = Vec3::new(PARK_OFFSET.x * hand.side(), PARK_OFFSET.y, PARK_OFFSET.z);
    (head.position + heading * offset, (heading * Quat::from_rotation_x(PARK_PITCH)).normalize())
}

/// Counts a straightening notice in the hand's summary: HOLD TO STRAIGHTEN and STRAIGHTEN ON
/// RETURN each in their own counter; other notices count nothing here.
fn count_straightening(summary: &mut HandSummary, notice: &ControllerNotice) {
    match notice {
        ControllerNotice::Straightened { .. } => summary.straightened += 1,
        ControllerNotice::StraightenedOnReturn { .. } => summary.straightened_on_return += 1,
        _ => {}
    }
}

/// What happened with one hand's controllers over a run.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HandSummary {
    /// Times a controller was found for this hand.
    pub connections: u32,
    /// Times one finished calibrating.
    pub calibrations: u32,
    /// Times opening or calibrating failed.
    pub open_failures: u32,
    /// Times a tracked or calibrating controller was dropped.
    pub losses: u32,
    /// Heading alignments.
    pub alignments: u32,
    /// Menu taps refused because the cameras did not see the controller held where it is
    /// shown (see [`TapJudgement`]).
    pub refused_taps: u32,
    /// Headings set by HOLD TO STRAIGHTEN ([`Straightener`]).
    pub straightened: u32,
    /// Headings set by STRAIGHTEN ON RETURN ([`ReturnStraightener`]), counted apart from
    /// the held ones so that a summary says which form acted.
    pub straightened_on_return: u32,
    /// Motion samples received.
    pub samples: u64,
    /// Time spent tracked.
    pub tracked: Duration,
    /// Name of the last controller seen for this hand.
    pub name: Option<String>,
}

/// One hand's controller as the render thread sees it.
struct Slot {
    key: String,
    name: String,
    found_at: Instant,
    tracked: Option<Tracked>,
}

struct Tracked {
    handle: ControllerTrackingHandle,
    calibration: Arc<ControllerCalibration>,
    since: Instant,
    /// Heading correction (a turn about +Y) applied on top of the service's orientation.
    align: Quat,
    heading: HeadingAlignment,
    aligned_at: Option<Instant>,
    /// The pose last shown for it (world frame), for judging a re-tap.
    last_drawn: Option<(Vec3, Quat)>,
    /// HOLD TO STRAIGHTEN's state.
    straightener: Straightener,
    /// STRAIGHTEN ON RETURN's state.
    returner: ReturnStraightener,
}

/// Settings of STRAIGHTEN ON RETURN ([`ReturnStraightener`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReturnStraightenConfig {
    /// The controller must have been MISSING this long: no good camera measurement (the
    /// menu tap's quality rules) at all, continuously, seconds (chosen, 15, within a design
    /// decision: "only if the controller is missing for a while"; a
    /// controller in view and tracked is left to the bias teaching, HOLD TO STRAIGHTEN and
    /// REALIGN). In a recorded game session with a second player who let the controllers
    /// hang at the sides, the left came back after 15 s or more without a good pose 7
    /// times and the right 3 times in the 10 minutes the recording holds camera frames
    /// for; in one with the controllers held up, never.
    /// Replayed offline with the bias teaching, it would have straightened the right twice
    /// (by -22 and +14 degrees, after 47 and 62 s missing) and the left never; without the
    /// teaching (as that session ran live), the right 3 times (-19, -76, +20) and the left
    /// once (-14).
    pub missing_s: f64,
    /// Only a heading difference larger than this is corrected, radians (chosen, 10
    /// degrees: smaller ones are left to the bias teaching and the wearer's gestures).
    pub min_change: f32,
    /// The first good measurements after the return must agree within
    /// [`StraightenConfig::max_spread`] (5 degrees) for this long, seconds (chosen, 0.5:
    /// up to about 30 poses of 10 or more LEDs at 60 controller frame sets a second).
    pub agree_s: f64,
    /// How long after the return it may still decide, seconds (chosen, 2).
    pub within_s: f64,
    /// The change is glided in over this long, seconds (0.3, as HOLD TO STRAIGHTEN).
    pub glide_s: f64,
}

impl Default for ReturnStraightenConfig {
    fn default() -> Self {
        Self { missing_s: 15.0, min_change: 10f32.to_radians(), agree_s: 0.5, within_s: 2.0, glide_s: 0.3 }
    }
}

/// STRAIGHTEN ON RETURN: the menu button alignment rule's THIRD form (the forms: the
/// activation by a menu tap; HOLD TO STRAIGHTEN, a deliberate gesture in play,
/// [`Straightener`]; and this automatic straightening, which acts only after a controller
/// has been missing from the cameras' view). CHOSEN, a design decision (on
/// by default with camera position tracking), made because in a recorded game session a
/// second player let the controllers hang at the sides out of view: with few poses to
/// teach its gyroscope bias, the right's motion sensor drifted and it came back into view
/// 40 to 60 degrees off (OBSERVED).
///
/// A controller with no good camera measurement for [`ReturnStraightenConfig::missing_s`]
/// that comes back, and whose first good measurements (10 or more LEDs, good fit, fresh,
/// tilt agreeing with its motion sensor) agree with one another within 5 degrees for
/// [`ReturnStraightenConfig::agree_s`], gets its heading set to theirs when that differs
/// from the drawn one by more than [`ReturnStraightenConfig::min_change`], glided in over
/// [`ReturnStraightenConfig::glide_s`]. Once per return. Never while the controller stays
/// in view and tracked. Its confirmation is quiet (the plate's brief green flash only,
/// no sound: a player who did nothing should not be puzzled by a sound).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReturnStraightener {
    /// Since when there has been no good measurement.
    missing_since: Option<f64>,
    /// Back (after a long enough absence) since, and how long it was missing.
    back_since: Option<f64>,
    missing_for: f64,
    headings: Vec<f32>,
    agree_since: Option<f64>,
    glide: Option<(f32, f64)>,
    last: Option<f64>,
}

impl ReturnStraightener {
    /// One frame at `now`: `measured`, the cameras' heading from a good measurement now
    /// (or `None`), and `current`, the drawn heading. Returns the turn to apply now, and
    /// the whole change when it decides one (with the time it was missing).
    pub fn update(&mut self, c: &ReturnStraightenConfig, spread: f32, now: f64, measured: Option<f32>, current: Option<f32>) -> (f32, Option<(f32, f32)>) {
        let dt = self.last.map_or(0.0, |l| (now - l).clamp(0.0, 0.1));
        self.last = Some(now);
        let mut turn = 0.0;
        if let Some((left, time)) = self.glide {
            let share = if time <= dt { 1.0 } else { (dt / time) as f32 };
            turn = left * share;
            self.glide = (time > dt).then_some((left - turn, time - dt));
        }
        let Some(h) = measured else {
            self.missing_since.get_or_insert(now);
            self.headings.clear();
            self.agree_since = None;
            return (turn, None);
        };
        if let Some(since) = self.missing_since.take()
            && now - since >= c.missing_s
        {
            self.back_since = Some(now);
            self.missing_for = now - since;
            self.headings.clear();
            self.agree_since = None;
        }
        let Some(back) = self.back_since else { return (turn, None) };
        if now - back > c.within_s {
            self.back_since = None;
            self.headings.clear();
            return (turn, None);
        }
        let first = *self.headings.first().unwrap_or(&h);
        if wrap(h - first).abs() > spread {
            self.headings.clear();
            self.agree_since = None;
        }
        self.headings.push(h);
        let since = *self.agree_since.get_or_insert(now);
        if now - since < c.agree_s {
            return (turn, None);
        }
        // Decided: once per return.
        self.back_since = None;
        let first = self.headings[0];
        let mut rel: Vec<f32> = self.headings.iter().map(|x| wrap(x - first)).collect();
        rel.sort_by(f32::total_cmp);
        let target = wrap(first + rel[rel.len() / 2]);
        self.headings.clear();
        self.agree_since = None;
        let Some(current) = current else { return (turn, None) };
        let change = wrap(target - current);
        if change.abs() <= c.min_change {
            return (turn, None);
        }
        self.glide = Some((change, c.glide_s));
        (turn, Some((change, self.missing_for as f32)))
    }
}

/// Settings of HOLD TO STRAIGHTEN ([`Straightener`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StraightenConfig {
    /// How long the controller must be held still at its alignment place, seconds
    /// (chosen, 1.0; not derived from a measurement; see [`Straightener`] for how often
    /// a 10-minute recorded game session had such a moment by accident).
    pub hold_s: f64,
    /// Fastest the controller may turn meanwhile (its motion sensor), rad/s (chosen, 0.35,
    /// 20 degrees a second: a hand held out still turns by a few degrees a second).
    pub max_turn_rate: f32,
    /// Largest spread of the measured headings during the hold, radians (chosen, 5
    /// degrees: a still hand and good poses scatter by about 1 degree).
    pub max_spread: f32,
    /// A heading difference smaller than this is left alone (no change, no sound),
    /// radians (chosen, 3 degrees: below what is seen of a pointing ray at arm's length).
    pub min_change: f32,
    /// The change is applied over this long, seconds (chosen, 0.3: a glide reads as the
    /// controller "straightening", where a snap of up to 25 degrees looks like a tracking
    /// glitch; 0.3 s is short enough to be over while the hand is still held).
    pub glide_s: f64,
    /// After a decision (fired or not), the gesture re-arms only once the controller has
    /// been away from the place for this long, seconds (chosen, 0.5), and no sooner than
    /// [`cooldown_s`](Self::cooldown_s) after it.
    pub rearm_s: f64,
    /// See [`rearm_s`](Self::rearm_s), seconds (chosen, 3).
    pub cooldown_s: f64,
}

impl Default for StraightenConfig {
    fn default() -> Self {
        Self { hold_s: 1.0, max_turn_rate: 0.35, max_spread: 5f32.to_radians(), min_change: 3f32.to_radians(), glide_s: 0.3, rearm_s: 0.5, cooldown_s: 3.0 }
    }
}

/// HOLD TO STRAIGHTEN: the menu button alignment rule's second, in-play form (CHOSEN, a
/// design decision). The wearer, seeing an active controller drawn off from
/// how it is held, brings it to its alignment place (where its parked picture is shown at
/// activation: relative to the head, as the menu tap is judged) and holds it there still;
/// that deliberate gesture counts as a request: after [`StraightenConfig::hold_s`] of one
/// good camera measurement after another showing it there (the tap's quality rules and
/// the ghost tolerances: within 10 cm of the place and 25 degrees of its elevation; the
/// heading is not checked, since it is what is being corrected), turning less than
/// [`StraightenConfig::max_turn_rate`], its trigger released, and the measured headings
/// agreeing within [`StraightenConfig::max_spread`], the controller's heading is set to the
/// one the cameras measure (their median over the hold) exactly as an accepted tap sets
/// it, glided in over [`StraightenConfig::glide_s`]. A difference under
/// [`StraightenConfig::min_change`] changes nothing. Nothing else restarts: the position
/// tracking goes on (a restart would show a hiccup), and the gyroscope bias teaching
/// measures the sensor against the LEDs, which a new heading does not disturb.
///
/// Accidental firing, counted offline in a 10-minute recorded game session: without the
/// trigger condition, an active controller was held still at its
/// alignment place for a second 2 times, both while the player carried an object with
/// both triggers pulled (at 71.5 s, both hands at once); with the trigger released as a
/// condition, never. (With looser tolerances of 15 cm and 30 degrees, once; with 20 cm
/// and 35 degrees, 3 and 9 times.) An accidental firing is benign when the measurement is
/// good: it moves the heading to what the cameras measure.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Straightener {
    /// Since when (seconds) the controller has been at the place, still.
    since: Option<f64>,
    /// Since when it has been away.
    away_since: Option<f64>,
    /// The measured headings of this hold.
    headings: Vec<f32>,
    armed: bool,
    /// When it last decided.
    decided_at: Option<f64>,
    /// The turn still to apply and the time left for it.
    glide: Option<(f32, f64)>,
    last: Option<f64>,
}

/// What a [`Straightener`] does in one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StraightenStep {
    /// The turn to apply to the heading now, radians.
    pub turn: f32,
    /// It fired now: the whole turn decided.
    pub fired: Option<f32>,
}

impl Straightener {
    /// One frame at `now` (seconds): `measured`, the cameras' heading while the controller
    /// is judged at its place (`None` otherwise), `turn_rate` its motion sensor's turning
    /// rate, `trigger` its trigger, `current` the heading it is drawn with.
    pub fn update(&mut self, c: &StraightenConfig, now: f64, measured: Option<f32>, turn_rate: f32, trigger: f32, current: Option<f32>) -> StraightenStep {
        let dt = self.last.map_or(0.0, |l| (now - l).clamp(0.0, 0.1));
        self.last = Some(now);
        let mut step = StraightenStep::default();
        if let Some((left, time)) = self.glide {
            let share = if time <= dt { 1.0 } else { (dt / time) as f32 };
            let turn = left * share;
            step.turn = turn;
            self.glide = (time > dt).then_some((left - turn, time - dt));
        }
        let at_place = measured.filter(|_| turn_rate <= c.max_turn_rate && trigger < 0.2);
        match at_place {
            None => {
                self.since = None;
                self.headings.clear();
                let away = *self.away_since.get_or_insert(now);
                if now - away >= c.rearm_s && self.decided_at.is_none_or(|d| now - d >= c.cooldown_s) {
                    self.armed = true;
                }
            }
            Some(h) => {
                self.away_since = None;
                let since = *self.since.get_or_insert(now);
                if self.headings.len() < 1024 {
                    self.headings.push(h);
                }
                if self.armed && now - since >= c.hold_s && self.glide.is_none() {
                    let first = self.headings[0];
                    let mut rel: Vec<f32> = self.headings.iter().map(|x| wrap(x - first)).collect();
                    rel.sort_by(f32::total_cmp);
                    let spread = rel[rel.len() - 1] - rel[0];
                    if spread <= c.max_spread
                        && let Some(current) = current
                    {
                        self.armed = false;
                        self.decided_at = Some(now);
                        let target = wrap(first + rel[rel.len() / 2]);
                        let change = wrap(target - current);
                        if change.abs() >= c.min_change {
                            step.fired = Some(change);
                            self.glide = Some((change, c.glide_s));
                        }
                    } else {
                        // Not agreeing: start the hold afresh.
                        self.since = Some(now);
                        self.headings.clear();
                    }
                }
            }
        }
        step
    }
}

struct Shared {
    slots: [Option<Slot>; 2],
    notices: Vec<ControllerNotice>,
    summary: [HandSummary; 2],
    position_source: Option<Arc<dyn ControllerPositionSource>>,
    /// When the heading was last steered towards a measured one (per hand).
    last_steer: [Option<Instant>; 2],
    /// Parking heading and when it was last updated (per hand).
    park: [Option<(f32, Instant)>; 2],
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// The heading (yaw, radians, positive turning left) of the direction `q` points its -Z
/// axis to, or `None` when that is within 25 degrees of vertical.
pub fn pointing_heading(q: Quat) -> Option<f32> {
    let forward = q * Vec3::NEG_Z;
    let horizontal = (forward.x * forward.x + forward.z * forward.z).sqrt();
    (horizontal >= 25f32.to_radians().sin()).then(|| (-forward.x).atan2(-forward.z))
}

/// The head's heading: the yaw of its orientation (well defined at any pitch short of
/// straight up or down).
fn head_heading(head: &Pose) -> f32 {
    head.orientation.to_euler(EulerRot::YXZ).0
}

/// The heading (yaw about +Y) of an orientation.
fn yaw_of(q: Quat) -> f32 {
    q.to_euler(EulerRot::YXZ).0
}

/// An angle wrapped into -pi..pi.
fn wrap(angle: f32) -> f32 {
    (angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// Finds, opens, tracks and drops motion controllers on a thread of its own; see the
/// [module documentation](self).
pub struct ControllerManager {
    shared: Arc<Mutex<Shared>>,
    /// The time base of HOLD TO STRAIGHTEN.
    epoch: Instant,
    sink: SinkCell,
    config: ControllerManagerConfig,
    stop: Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl ControllerManager {
    /// Starts watching `source` for controllers.
    pub fn start(source: Arc<dyn ControllerSource>, config: ControllerManagerConfig) -> HmdResult<Self> {
        let shared = Arc::new(Mutex::new(Shared {
            slots: [None, None],
            notices: Vec::new(),
            summary: Default::default(),
            position_source: None,
            last_steer: [None; 2],
            park: [None; 2],
        }));
        let sink: SinkCell = Arc::new(RwLock::new(None));
        let (stop_tx, stop_rx) = mpsc::channel();
        let thread_shared = Arc::clone(&shared);
        let thread_sink = Arc::clone(&sink);
        let thread = std::thread::Builder::new()
            .name("hmd-controllers".into())
            .spawn(move || Watcher::new(source, config, thread_shared, thread_sink).run(&stop_rx))
            .map_err(HmdError::Io)?;
        Ok(Self { shared, epoch: Instant::now(), sink, config, stop: stop_tx, thread: Some(thread) })
    }

    /// Plugs in (or removes) a receiver of every controller's motion samples; see
    /// [`ControllerMotionSink`]. Controllers already streaming are announced to it at once
    /// ([`ControllerMotionSink::controller_started`]).
    pub fn set_motion_sink(&self, sink: Option<Arc<dyn ControllerMotionSink>>) {
        let shared = lock(&self.shared);
        if let Some(sink) = &sink {
            for hand in [Hand::Left, Hand::Right] {
                if let Some(t) = shared.slots[hand.index()].as_ref().and_then(|s| s.tracked.as_ref()) {
                    sink.controller_started(hand, &t.calibration);
                }
            }
        }
        *self.sink.write().unwrap_or_else(|e| e.into_inner()) = sink;
    }

    /// The settings it runs with.
    pub fn config(&self) -> &ControllerManagerConfig {
        &self.config
    }

    /// The stand-in position model used while positions are not tracked.
    pub fn placeholder(&self) -> PlaceholderPosition {
        self.config.tracking.placeholder
    }

    /// Plugs in (or removes) a position estimator; see [`ControllerPositionSource`].
    pub fn set_position_source(&self, source: Option<Arc<dyn ControllerPositionSource>>) {
        lock(&self.shared).position_source = source;
    }

    /// Both hands' controllers for a frame whose light leaves the panel at `at`, rendered
    /// with the head pose `head` (world frame). Cheap; call once per frame from the render
    /// thread. A controller seen with an orientation for the first time is parked here
    /// ([`HeadingAlignment::Parked`]) until its heading is aligned.
    pub fn snapshot(&self, at: Instant, head: &Pose) -> ControllerFrame {
        let mut shared = lock(&self.shared);
        if shared.slots.iter().all(Option::is_none) {
            return [None, None];
        }
        let now = Instant::now();
        let placeholder = self.config.tracking.placeholder;
        let silent_after = self.config.silent_after;
        let optical_heading = self.config.optical_heading;
        let position_source = shared.position_source.clone();
        let mut frame: ControllerFrame = [None, None];
        for hand in [Hand::Left, Hand::Right] {
            let last_steer = shared.last_steer[hand.index()];
            let park = shared.park[hand.index()];
            let Some(slot) = shared.slots[hand.index()].as_mut() else { continue };
            let Some(t) = slot.tracked.as_mut() else {
                frame[hand.index()] = Some(ControllerView {
                    hand,
                    phase: ControllerPhase::Calibrating,
                    found_at: slot.found_at,
                    pose: None,
                    heading: HeadingAlignment::Unknown,
                    aligned_at: None,
                    input: None,
                    battery: None,
                    sample_rate_hz: 0.0,
                    samples: 0,
                    ghost: None,
                    tap_ready: false,
                });
                continue;
            };
            let state = t.handle.state();
            let stats = t.handle.stats();
            let fresh = state.motion.is_some_and(|m| now.saturating_duration_since(m.sample_time) <= silent_after);
            let mut steered = None;
            let mut new_park = None;
            let mut notice = None;
            // The gyroscope bias the cameras taught the motion sensor (the drawn heading stops
            // drifting; it is never set by this).
            if let Some(b) = position_source.as_ref().and_then(|s| s.gyro_bias_correction(hand)) {
                t.handle.set_gyro_bias_correction(b);
            }
            // HOLD TO STRAIGHTEN (an active controller held still at its alignment place).
            if matches!(t.heading, HeadingAlignment::Aligned | HeadingAlignment::Optical)
                && let Some(source) = position_source.as_ref()
                && let Some(config) = source.straighten_config()
                && let Some(raw) = t.handle.predict(at)
            {
                let (shown_position, shown_orientation) = parked_pose(hand, head, head_heading(head));
                let measured = source.straighten_heading(&TapQuery { hand, at, head: *head, shown_position, shown_orientation, check_heading: false });
                let turn_rate = state.motion.map_or(f32::INFINITY, |m| m.angular_velocity.length());
                let trigger = state.input.map_or(0.0, |i| i.trigger);
                let current = pointing_heading((t.align * raw).normalize());
                let step = t.straightener.update(&config, now.saturating_duration_since(self.epoch).as_secs_f64(), measured, turn_rate, trigger, current);
                if step.turn != 0.0 {
                    t.align = (Quat::from_rotation_y(step.turn) * t.align).normalize();
                }
                if let Some(turned) = step.fired {
                    notice = Some(ControllerNotice::Straightened { hand, turned });
                }
            }
            let pose = t.handle.predict(at).map(|raw| {
                if t.heading == HeadingAlignment::Unknown {
                    t.heading = HeadingAlignment::Parked;
                }
                let parked = t.heading == HeadingAlignment::Parked;
                let (orientation, angular_velocity, stand_in) = if parked {
                    // Parked: at a fixed place in front, trailing the head's heading.
                    let target = head_heading(head);
                    let yaw = match park {
                        Some((yaw, when)) => {
                            let dt = now.saturating_duration_since(when).as_secs_f32().min(0.2);
                            wrap(yaw + wrap(target - yaw) * (1.0 - (-dt / PARK_FOLLOW_TIME_CONSTANT).exp()))
                        }
                        None => target,
                    };
                    new_park = Some((yaw, now));
                    let (position, orientation) = parked_pose(hand, head, yaw);
                    (orientation, Vec3::ZERO, position)
                } else {
                    let orientation = (t.align * raw).normalize();
                    let angular_velocity = state.motion.map_or(Vec3::ZERO, |m| m.angular_velocity);
                    (orientation, angular_velocity, placeholder.position(Some(hand), head, orientation))
                };
                let query = PositionQuery {
                    hand,
                    key: &slot.key,
                    calibration: &t.calibration,
                    at,
                    head: *head,
                    orientation,
                    stand_in,
                };
                // A parked controller asks nobody: it waits for its menu tap (unless measured
                // headings may align it).
                let source = position_source.as_ref().filter(|_| !parked || optical_heading);
                match source.and_then(|s| s.tracked_pose(&query)) {
                    Some(measured) => {
                        if let (true, true, Some(q)) = (optical_heading, measured.heading_measured, measured.orientation) {
                            let sensor = (t.align * raw).normalize();
                            let difference = wrap(yaw_of(q) - yaw_of(sensor));
                            let step = if parked {
                                // Aligned by the LEDs, at once: the parked view ends.
                                notice = Some(ControllerNotice::AlignedByLeds { hand, turned: difference });
                                difference
                            } else {
                                // Turn the heading correction towards the measured heading.
                                let dt = last_steer.map_or(0.0, |l| now.saturating_duration_since(l).as_secs_f32().min(0.1));
                                (difference * (1.0 - (-dt / OPTICAL_HEADING_TIME_CONSTANT).exp()))
                                    .clamp(-OPTICAL_HEADING_MAX_RATE * dt, OPTICAL_HEADING_MAX_RATE * dt)
                            };
                            t.align = (Quat::from_rotation_y(step) * t.align).normalize();
                            t.heading = HeadingAlignment::Optical;
                            t.aligned_at.get_or_insert_with(Instant::now);
                            steered = Some(now);
                        }
                        ControllerPose {
                            orientation: measured.orientation.filter(|_| optical_heading).unwrap_or(orientation),
                            position: measured.position,
                            position_tracked: measured.position_tracked,
                            angular_velocity,
                        }
                    }
                    None => ControllerPose { orientation, position: stand_in, position_tracked: false, angular_velocity },
                }
            });
            if let Some(p) = &pose {
                t.last_drawn = Some((p.position, p.orientation));
            }
            // STRAIGHTEN ON RETURN (the rule's third form; on by default with camera tracking).
            if matches!(t.heading, HeadingAlignment::Aligned)
                && let (Some(source), Some(p)) = (position_source.as_ref(), pose.as_ref())
                && let Some(config) = source.return_straighten_config()
                && let Some(raw) = t.handle.predict(at)
            {
                let (shown_position, shown_orientation) = (p.position, p.orientation);
                let measured = source.camera_heading(&TapQuery { hand, at, head: *head, shown_position, shown_orientation, check_heading: false });
                let current = pointing_heading((t.align * raw).normalize());
                // KNOWN LIMIT, kept as it is: the spread allowed here is the DEFAULT
                // StraightenConfig's (5 degrees), not the source's own straighten
                // configuration; nothing changes that setting today, so the two agree.
                let (turn, decided) = t.returner.update(&config, StraightenConfig::default().max_spread, now.saturating_duration_since(self.epoch).as_secs_f64(), measured, current);
                if turn != 0.0 {
                    t.align = (Quat::from_rotation_y(turn) * t.align).normalize();
                }
                if let Some((turned, unseen_s)) = decided {
                    notice = Some(ControllerNotice::StraightenedOnReturn { hand, turned, unseen_s });
                }
            }
            // The ready cue: would a tap be accepted now? (Judged against the parked place
            // shown, from the newest camera measurement; nothing is kept from it.)
            let (tap_ready, ghost) = match (t.heading, position_source.as_ref(), new_park, pose.is_some()) {
                (HeadingAlignment::Parked, Some(source), Some((yaw, _)), true) => {
                    let (shown_position, shown_orientation) = parked_pose(hand, head, yaw);
                    let query = TapQuery { hand, at: now, head: *head, shown_position, shown_orientation, check_heading: true };
                    (matches!(source.judge_tap(&query), TapJudgement::Accepted { .. }), source.ghost_pose(&query))
                }
                _ => (false, None),
            };
            frame[hand.index()] = Some(ControllerView {
                hand,
                phase: if fresh { ControllerPhase::Tracking } else { ControllerPhase::Silent },
                found_at: slot.found_at,
                pose,
                heading: t.heading,
                aligned_at: t.aligned_at,
                input: state.input,
                battery: state.battery,
                sample_rate_hz: stats.sample_rate_hz,
                samples: stats.samples,
                ghost,
                tap_ready,
            });
            shared.last_steer[hand.index()] = steered;
            shared.park[hand.index()] = new_park;
            if let Some(n) = notice {
                count_straightening(&mut shared.summary[hand.index()], &n);
                shared.notices.push(n);
            }
        }
        frame
    }

    /// Aligns the heading of `hand`'s controller (call it at the wearer's menu tap). With
    /// a position source the tap is judged first (the menu button alignment rule, see the
    /// module documentation) and the heading usually comes from the cameras' measurement;
    /// without one, or when the source gives no heading, the controller's heading is set to
    /// the head's, as if the wearer pointed it straight ahead where they look. `at` and
    /// `head` as for [`snapshot`](Self::snapshot). Returns the heading change in radians
    /// (positive: turned left).
    pub fn align_heading(&self, hand: Hand, at: Instant, head: &Pose) -> Result<f32, AlignError> {
        let mut shared = lock(&self.shared);
        let shared = &mut *shared;
        let t = shared.slots[hand.index()]
            .as_mut()
            .and_then(|s| s.tracked.as_mut())
            .ok_or(AlignError::NotTracking)?;
        let raw = t.handle.predict(at).ok_or(AlignError::NotTracking)?;
        let current = pointing_heading((t.align * raw).normalize()).ok_or(AlignError::PointingVertically)?;
        let mut target = head_heading(head);
        // With a position source (camera tracking on), the tap is judged first (menu button
        // alignment rule): only a controller seen held where it is shown is aligned, and
        // the heading may come from that single measurement.
        let source = shared.position_source.clone();
        if let Some(source) = &source {
            let (shown_position, shown_orientation) = if t.heading == HeadingAlignment::Parked || t.heading == HeadingAlignment::Unknown {
                let yaw = shared.park[hand.index()].map_or_else(|| head_heading(head), |p| p.0);
                parked_pose(hand, head, yaw)
            } else {
                t.last_drawn.unwrap_or_else(|| ((head.position), (t.align * raw).normalize()))
            };
            let check_heading = t.heading == HeadingAlignment::Parked || t.heading == HeadingAlignment::Unknown;
            match source.judge_tap(&TapQuery { hand, at, head: *head, shown_position, shown_orientation, check_heading }) {
                TapJudgement::NotJudged => {}
                TapJudgement::Refused(r) => {
                    shared.summary[hand.index()].refused_taps += 1;
                    return Err(AlignError::Refused(r));
                }
                TapJudgement::Accepted { heading } => {
                    if let Some(h) = heading {
                        target = h;
                    }
                }
            }
        }
        let change = wrap(target - current);
        t.align = (Quat::from_rotation_y(change) * t.align).normalize();
        t.heading = HeadingAlignment::Aligned;
        t.aligned_at = Some(Instant::now());
        shared.summary[hand.index()].alignments += 1;
        if let Some(source) = &source {
            source.controller_activated(hand);
        }
        Ok(change)
    }

    /// Parks `hand`'s controller again, as at its start: it hovers in front, follows
    /// nothing, and waits for its menu tap (for a REALIGN chosen by the wearer: the menu
    /// button alignment rule applies exactly as at the start; the tap that aligns it is
    /// judged by the cameras and takes its heading from them). Returns whether there was a
    /// controller to park.
    pub fn park(&self, hand: Hand) -> bool {
        let mut shared = lock(&self.shared);
        let shared = &mut *shared;
        let Some(t) = shared.slots[hand.index()].as_mut().and_then(|s| s.tracked.as_mut()) else { return false };
        t.heading = HeadingAlignment::Parked;
        t.aligned_at = None;
        t.last_drawn = None;
        t.straightener = Straightener::default();
        t.returner = ReturnStraightener::default();
        // Its picture appears in front of the head's heading now (not where it was parked
        // at the start).
        shared.park[hand.index()] = None;
        shared.last_steer[hand.index()] = None;
        if let Some(source) = &shared.position_source {
            source.controller_parked(hand);
        }
        true
    }

    /// Turns every tracked controller's heading by `yaw` radians (positive: left), as the
    /// head's heading turned when it was recentred, so that they stay aligned.
    pub fn turn_world(&self, yaw: f32) {
        let mut shared = lock(&self.shared);
        for t in shared.slots.iter_mut().flatten().filter_map(|s| s.tracked.as_mut()) {
            if t.heading.is_known() {
                t.align = (Quat::from_rotation_y(yaw) * t.align).normalize();
            }
        }
        for park in shared.park.iter_mut().flatten() {
            park.0 = wrap(park.0 + yaw);
        }
    }

    /// The factory calibration of `hand`'s controller, once read.
    pub fn calibration(&self, hand: Hand) -> Option<Arc<ControllerCalibration>> {
        lock(&self.shared).slots[hand.index()].as_ref()?.tracked.as_ref().map(|t| Arc::clone(&t.calibration))
    }

    /// The tracking handle of `hand`'s controller (raw orientation, input, counters), once
    /// it is tracked.
    pub fn handle(&self, hand: Hand) -> Option<ControllerTrackingHandle> {
        lock(&self.shared).slots[hand.index()].as_ref()?.tracked.as_ref().map(|t| t.handle.clone())
    }

    /// The name of `hand`'s controller, while one is connected.
    pub fn name(&self, hand: Hand) -> Option<String> {
        lock(&self.shared).slots[hand.index()].as_ref().map(|s| s.name.clone())
    }

    /// Takes the notices queued since the last call.
    pub fn take_notices(&self) -> Vec<ControllerNotice> {
        std::mem::take(&mut lock(&self.shared).notices)
    }

    /// What happened per hand so far (index with [`Hand::index`]), counting the
    /// controllers still connected.
    pub fn summary(&self) -> [HandSummary; 2] {
        let shared = lock(&self.shared);
        let mut summary = shared.summary.clone();
        for (i, slot) in shared.slots.iter().enumerate() {
            if let Some(t) = slot.as_ref().and_then(|s| s.tracked.as_ref()) {
                summary[i].samples += t.handle.stats().samples;
                summary[i].tracked += t.since.elapsed();
            }
        }
        summary
    }

    /// Stops watching, drops every controller and returns the summary.
    pub fn stop(mut self) -> [HandSummary; 2] {
        self.shutdown();
        lock(&self.shared).summary.clone()
    }

    fn shutdown(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for ControllerManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// How often the watcher thread wakes (to pick up opened controllers and check health).
const WATCH_TICK: Duration = Duration::from_millis(50);

/// A controller the watcher has adopted.
struct Session {
    hand: Hand,
    name: String,
    found_at: Instant,
    /// `None` while it is being opened and calibrated.
    service: Option<ControllerTrackingService>,
    /// When it started streaming.
    streaming_since: Option<Instant>,
}

/// The result of an opening thread.
struct Opened {
    key: String,
    result: HmdResult<ControllerTrackingService>,
    took: Duration,
}

/// The manager's thread.
struct Watcher {
    source: Arc<dyn ControllerSource>,
    config: ControllerManagerConfig,
    shared: Arc<Mutex<Shared>>,
    sink: SinkCell,
    sessions: HashMap<String, Session>,
    /// Keys whose opening thread has not returned yet (never opened twice at once).
    opening: HashSet<String>,
    /// Keys not to open again before the given time.
    retry_at: HashMap<String, Instant>,
    /// Failed starts in a row per key (the back-off, see [`Watcher::retry_delay`]).
    failures: HashMap<String, u32>,
    ignored: HashSet<String>,
    listing_failed: bool,
    listed: HashSet<String>,
    opened_tx: Sender<Opened>,
    opened_rx: Receiver<Opened>,
}

impl Watcher {
    fn new(source: Arc<dyn ControllerSource>, config: ControllerManagerConfig, shared: Arc<Mutex<Shared>>, sink: SinkCell) -> Self {
        let (opened_tx, opened_rx) = mpsc::channel();
        Self {
            source,
            config,
            shared,
            sink,
            sessions: HashMap::new(),
            opening: HashSet::new(),
            retry_at: HashMap::new(),
            failures: HashMap::new(),
            ignored: HashSet::new(),
            listing_failed: false,
            listed: HashSet::new(),
            opened_tx,
            opened_rx,
        }
    }

    fn run(mut self, stop: &Receiver<()>) {
        let mut next_listing = Instant::now();
        loop {
            match stop.recv_timeout(WATCH_TICK) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            while let Ok(opened) = self.opened_rx.try_recv() {
                self.finish_opening(opened);
            }
            self.check_health();
            if Instant::now() >= next_listing {
                self.list();
                next_listing = Instant::now() + self.config.poll_interval;
            }
        }
        // Stop every tracked controller (all at once, see `drop_all_sessions`); opening
        // threads still busy find their result channel closed and drop what they opened.
        self.drop_all_sessions();
    }

    fn list(&mut self) {
        let candidates = match self.source.enumerate() {
            Ok(c) => {
                self.listing_failed = false;
                c
            }
            Err(e) => {
                if !self.listing_failed {
                    self.listing_failed = true;
                    lock(&self.shared).notices.push(ControllerNotice::ListingFailed { error: e.to_string() });
                }
                return;
            }
        };
        self.listed = candidates.iter().map(|c| c.key.clone()).collect();
        // Gone from the list: switched off or out of range.
        let gone: Vec<String> = self.sessions.keys().filter(|k| !self.listed.contains(*k)).cloned().collect();
        for key in gone {
            self.drop_session(&key, Some("no longer connected (switched off or out of range)".into()));
        }
        let listed = &self.listed;
        self.retry_at.retain(|k, _| listed.contains(k));
        self.failures.retain(|k, _| listed.contains(k));
        self.ignored.retain(|k| listed.contains(k));
        let now = Instant::now();
        for candidate in candidates {
            if self.sessions.contains_key(&candidate.key)
                || self.opening.contains(&candidate.key)
                || self.retry_at.get(&candidate.key).is_some_and(|t| now < *t)
            {
                continue;
            }
            let taken = |hand: Hand| self.sessions.values().any(|s| s.hand == hand);
            let hand = match candidate.hand {
                Some(h) if !taken(h) => Some(h),
                Some(_) => None,
                None => [Hand::Right, Hand::Left].into_iter().find(|h| !taken(*h)),
            };
            let Some(hand) = hand else {
                if self.ignored.insert(candidate.key.clone()) {
                    let reason = match candidate.hand {
                        Some(h) => format!("a {} controller is already in use", hand_name(h)),
                        None => "both hands already have a controller".to_string(),
                    };
                    lock(&self.shared).notices.push(ControllerNotice::Ignored { name: candidate.name.clone(), reason });
                }
                continue;
            };
            self.adopt(candidate, hand);
        }
    }

    fn adopt(&mut self, candidate: ControllerCandidate, hand: Hand) {
        let found_at = Instant::now();
        {
            let mut shared = lock(&self.shared);
            shared.slots[hand.index()] =
                Some(Slot { key: candidate.key.clone(), name: candidate.name.clone(), found_at, tracked: None });
            let summary = &mut shared.summary[hand.index()];
            summary.connections += 1;
            summary.name = Some(candidate.name.clone());
            shared.notices.push(ControllerNotice::Found { hand, name: candidate.name.clone() });
        }
        self.sessions
            .insert(
                candidate.key.clone(),
                Session { hand, name: candidate.name.clone(), found_at, service: None, streaming_since: None },
            );
        self.opening.insert(candidate.key.clone());
        let key = candidate.key.clone();
        let source = Arc::clone(&self.source);
        let sink = Arc::clone(&self.sink);
        let tracking = self.config.tracking;
        let tx = self.opened_tx.clone();
        let spawned = std::thread::Builder::new().name("hmd-ctrl-open".into()).spawn(move || {
            let key = candidate.key.clone();
            let result = ControllerTrackingService::start(
                move || {
                    source.open(&candidate).map(|inner| BoxedController {
                        inner,
                        hand,
                        source: Arc::clone(&source),
                        sink,
                        samples: Vec::new(),
                    })
                },
                tracking,
            );
            // If the manager has stopped, the service is dropped here (and stops).
            let _ = tx.send(Opened { key, result, took: found_at.elapsed() });
        });
        if let Err(e) = spawned {
            // Reported as a failed opening on the next tick.
            let _ = self.opened_tx.send(Opened { key, result: Err(HmdError::Io(e)), took: Duration::ZERO });
        }
    }

    fn finish_opening(&mut self, opened: Opened) {
        self.opening.remove(&opened.key);
        let Some(session) = self.sessions.get_mut(&opened.key) else {
            // Dropped while it was being opened (no longer listed): the service, if any,
            // stops when `opened` goes out of scope.
            return;
        };
        let hand = session.hand;
        match opened.result {
            Ok(service) => {
                let calibration = Arc::new(service.calibration().clone());
                let handle = service.handle();
                session.service = Some(service);
                session.streaming_since = Some(Instant::now());
                let mut shared = lock(&self.shared);
                if let Some(slot) = shared.slots[hand.index()].as_mut() {
                    slot.tracked = Some(Tracked {
                        handle,
                        calibration: Arc::clone(&calibration),
                        since: Instant::now(),
                        align: Quat::IDENTITY,
                        heading: HeadingAlignment::Unknown,
                        aligned_at: None,
                        last_drawn: None,
                        straightener: Straightener::default(),
                        returner: ReturnStraightener::default(),
                    });
                }
                shared.summary[hand.index()].calibrations += 1;
                shared.park[hand.index()] = None;
                if let Some(sink) = sink_of(&self.sink) {
                    sink.controller_started(hand, &calibration);
                }
                self.failures.remove(&opened.key);
                shared.notices.push(ControllerNotice::Calibrated {
                    hand,
                    name: session.name.clone(),
                    serial: calibration.identity.serial.clone(),
                    leds: calibration.leds.len(),
                    took: opened.took,
                });
            }
            Err(e) => {
                let name = session.name.clone();
                self.sessions.remove(&opened.key);
                let n = self.failures.entry(opened.key.clone()).or_insert(0);
                *n += 1;
                let delay = Self::retry_delay(self.config.retry_after_failure, *n);
                self.retry_at.insert(opened.key, Instant::now() + delay);
                let mut shared = lock(&self.shared);
                shared.slots[hand.index()] = None;
                shared.summary[hand.index()].open_failures += 1;
                shared.notices.push(ControllerNotice::OpenFailed { hand, name, error: e.to_string() });
            }
        }
    }

    /// How long to wait before the `failures`-th start attempt in a row is followed by
    /// another: `base`, doubled after each further failure, at most 8 s (or `base` when
    /// that is longer). In a recorded game session a controller switched off
    /// stayed listed (its hidraw node) for about 15 s after it was dropped, and every start
    /// attempt wrote a firmware command towards it, one every 2 s, 7 in all, none answered;
    /// the other controller's link then failed (the two events are only correlated in
    /// time; the cause of that drop was not established). With the back-off and the 1 s
    /// listing, attempts come about 0, 2, 5 and 10 s after the first (worked out from this
    /// code, not measured): 4 such commands in the same 15 s instead of 7, and a controller
    /// that starts answering is still found within about 9 s.
    fn retry_delay(base: Duration, failures: u32) -> Duration {
        let factor = 1u32 << failures.saturating_sub(1).min(4);
        (base * factor).min(Duration::from_secs(8).max(base))
    }

    /// Drops tracked controllers whose thread ended or that went silent.
    fn check_health(&mut self) {
        let now = Instant::now();
        let mut lost = Vec::new();
        for (key, session) in &self.sessions {
            let Some(service) = &session.service else { continue };
            let handle = service.handle();
            if let Some(error) = handle.stats().error {
                lost.push((key.clone(), format!("read error ({error})")));
                continue;
            }
            // Silence counts from the newest motion sample, but not from before streaming
            // started.
            let started = session.streaming_since.unwrap_or(now);
            let quiet_since = handle.state().motion.map_or(started, |m| m.sample_time.max(started));
            if now.saturating_duration_since(quiet_since) > self.config.drop_after {
                lost.push((key.clone(), format!("no motion data for {:.0} s", self.config.drop_after.as_secs_f64())));
            }
        }
        for (key, reason) in lost {
            self.drop_session(&key, Some(reason));
            // Still listed: open it again, but not at once.
            self.retry_at.insert(key, now + self.config.retry_after_failure);
        }
    }

    /// Drops a session; `reason` `None` means the manager is stopping (no notice).
    fn drop_session(&mut self, key: &str, reason: Option<String>) {
        if let Some((hand, service)) = self.detach_session(key, reason) {
            // The error that ended it (if any) is already in the reason. Stopping it ends
            // its driver's use of the controller: a Bluetooth controller's driver hands the
            // LED ring back to the controller then (`codebrix_hmd_wmr::controller::release`).
            let _ = service.stop();
            if let Some(sink) = sink_of(&self.sink) {
                sink.controller_stopped(hand);
            }
        }
    }

    /// Drops every session at once (the manager is stopping): the services are stopped all
    /// at the same time, each on a thread of its own, because each controller's driver
    /// releases its LED ring as it stops (bounded, at most a few hundred milliseconds,
    /// `codebrix_hmd_wmr::controller::release::RELEASE_BOUND`): one after the other, the
    /// waits would add up.
    fn drop_all_sessions(&mut self) {
        let keys: Vec<String> = self.sessions.keys().cloned().collect();
        let stopping: Vec<(Hand, ControllerTrackingService)> = keys.iter().filter_map(|key| self.detach_session(key, None)).collect();
        let hands: Vec<Hand> = stopping.iter().map(|(hand, _)| *hand).collect();
        std::thread::scope(|scope| {
            for (_, service) in stopping {
                let spawned = std::thread::Builder::new().name("hmd-ctrl-stop".into()).spawn_scoped(scope, move || {
                    let _ = service.stop();
                });
                // (If no thread could be started, the service was dropped with the closure,
                // which stops it here and now.)
                drop(spawned);
            }
        });
        if let Some(sink) = sink_of(&self.sink) {
            for hand in hands {
                sink.controller_stopped(hand);
            }
        }
    }

    /// Takes a session out of the books (slot, summary, the notice when `reason` is given)
    /// and returns its service, if it had one, for the caller to stop.
    fn detach_session(&mut self, key: &str, reason: Option<String>) -> Option<(Hand, ControllerTrackingService)> {
        let session = self.sessions.remove(key)?;
        let (samples, tracked) = match &session.service {
            Some(service) => {
                let tracked = lock(&self.shared).slots[session.hand.index()]
                    .as_ref()
                    .and_then(|s| s.tracked.as_ref())
                    .map_or(Duration::ZERO, |t| t.since.elapsed());
                (service.handle().stats().samples, tracked)
            }
            None => (0, Duration::ZERO),
        };
        let mut shared = lock(&self.shared);
        if shared.slots[session.hand.index()].as_ref().is_some_and(|s| s.key == key) {
            shared.slots[session.hand.index()] = None;
        }
        let summary = &mut shared.summary[session.hand.index()];
        summary.samples += samples;
        summary.tracked += tracked;
        if let Some(reason) = reason {
            summary.losses += 1;
            shared.notices.push(ControllerNotice::Lost {
                hand: session.hand,
                name: session.name,
                reason,
                connected_for: session.found_at.elapsed(),
            });
        }
        drop(shared);
        session.service.map(|service| (session.hand, service))
    }
}

/// Detects short taps of one or more buttons: pressed and released again within a time
/// limit (a longer hold is not a tap). A tap is reported once the button has stayed released
/// for [`ButtonTap::SETTLE`]; a release shorter than that (contact bounce, or a report that
/// briefly shows the button up) is part of the same press, so one tap counts exactly once.
#[derive(Debug, Clone, PartialEq)]
pub struct ButtonTap {
    buttons: Vec<ControllerButton>,
    max_hold: Duration,
    pressed_at: Option<Instant>,
    released_at: Option<Instant>,
}

impl ButtonTap {
    /// How long a button must stay released before a tap counts (CHOSEN, 150 ms: longer
    /// than the brief "released" reports seen on the hardware in the middle of one press,
    /// see the test `taps_are_short_presses_counted_once`).
    pub const SETTLE: Duration = Duration::from_millis(150);

    /// A detector for taps of `button` held at most `max_hold`.
    pub fn new(button: ControllerButton, max_hold: Duration) -> Self {
        Self::any(&[button], max_hold)
    }

    /// A detector for taps of any of `buttons` (pressing several together counts as one
    /// press) held at most `max_hold`.
    pub fn any(buttons: &[ControllerButton], max_hold: Duration) -> Self {
        Self { buttons: buttons.to_vec(), max_hold, pressed_at: None, released_at: None }
    }

    /// Feeds the newest input (`None`: no controller or no input yet) seen at `now`;
    /// returns true when a tap has just been completed.
    pub fn update(&mut self, input: Option<&ControllerInput>, now: Instant) -> bool {
        let Some(input) = input else {
            // Losing the controller while pressed is not a tap.
            self.pressed_at = None;
            self.released_at = None;
            return false;
        };
        let held = self.buttons.iter().any(|b| input.buttons.contains(*b));
        if held {
            self.pressed_at.get_or_insert(now);
            self.released_at = None;
            return false;
        }
        match (self.pressed_at, self.released_at) {
            (Some(_), None) => {
                self.released_at = Some(now);
                false
            }
            (Some(pressed), Some(released)) if now.saturating_duration_since(released) >= Self::SETTLE => {
                self.pressed_at = None;
                self.released_at = None;
                released.saturating_duration_since(pressed) <= self.max_hold
            }
            _ => false,
        }
    }
}

/// Detects a short press of one button on BOTH controllers together (hmd-demo: the
/// Windows buttons, to recentre; `codebrix_hmd_runtime` has its own detector with the same
/// numbers): both must go down within [`BothButtonsTap::TOGETHER`] of
/// each other and both be up again within [`BothButtonsTap::MAX_HOLD`] of the first going
/// down; it fires once, when the last one is released (after [`ButtonTap::SETTLE`], so a
/// report that briefly shows a button up does not end the press). A press of one button
/// alone, a long hold (which switches a controller off, for the Windows button), or a
/// controller lost meanwhile does nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct BothButtonsTap {
    button: ControllerButton,
    down: [Option<Instant>; 2],
    up: [Option<Instant>; 2],
    spoiled: bool,
}

impl BothButtonsTap {
    /// Longest time between the two buttons going down (CHOSEN).
    pub const TOGETHER: Duration = Duration::from_millis(300);
    /// Longest time from the first going down to the last coming up (CHOSEN: well short of
    /// the long hold that switches a controller off).
    pub const MAX_HOLD: Duration = Duration::from_millis(1000);

    /// A detector for `button` on both controllers.
    pub fn new(button: ControllerButton) -> Self {
        Self { button, down: [None; 2], up: [None; 2], spoiled: false }
    }

    /// Feeds both controllers' newest input (index with [`Hand::index`]; `None`: no
    /// controller or no input) seen at `now`; returns true when a chord has just ended.
    pub fn update(&mut self, inputs: [Option<&ControllerInput>; 2], now: Instant) -> bool {
        if inputs.iter().any(Option::is_none) {
            *self = Self::new(self.button);
            return false;
        }
        let held = inputs.map(|i| i.is_some_and(|i| i.buttons.contains(self.button)));
        for i in 0..2 {
            if held[i] {
                self.down[i].get_or_insert(now);
                self.up[i] = None;
            } else if self.down[i].is_some() && self.up[i].is_none() {
                self.up[i] = Some(now);
            }
        }
        let first = self.down.iter().flatten().min().copied();
        let Some(first) = first else { return false };
        // One alone for too long, or the whole press too long: not a chord.
        if self.down.iter().filter(|d| d.is_some()).count() == 1 && now.saturating_duration_since(first) > Self::TOGETHER {
            self.spoiled = true;
        }
        if let [Some(a), Some(b)] = self.down
            && (a.max(b).saturating_duration_since(a.min(b)) > Self::TOGETHER)
        {
            self.spoiled = true;
        }
        let settled = self.up.iter().flatten().all(|u| now.saturating_duration_since(*u) >= ButtonTap::SETTLE);
        if !held[0] && !held[1] && settled {
            // Everything is up again: decide and start over.
            let last_up = self.up.iter().flatten().max().copied();
            let both = self.down.iter().all(Option::is_some);
            let short = last_up.is_some_and(|u| u.saturating_duration_since(first) <= Self::MAX_HOLD);
            let fire = both && short && !self.spoiled;
            *self = Self::new(self.button);
            return fire;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic_controllers::{SyntheticControllerSource, SyntheticControllerSpec};
    use codebrix_hmd_core::ButtonSet;
    use std::f32::consts::FRAC_PI_2;

    /// HOLD TO STRAIGHTEN: fires after the hold with the cameras' heading, glided in; not
    /// again while still held (cooldown, re-armed only after leaving); not while moving,
    /// with the trigger pulled, or away from the place; nothing (no change, no notice)
    /// when the heading is already right.
    #[test]
    fn holding_a_controller_still_at_its_place_straightens_it() {
        let c = StraightenConfig::default();
        let dt = 1.0 / 90.0;
        // Runs `seconds` of frames from `t`; returns the total turn applied, the fired
        // changes, and the time after.
        let run = |s: &mut Straightener, t: f64, seconds: f64, measured: Option<f32>, rate: f32, trigger: f32, current: f32| {
            let (mut turned, mut fired, mut t) = (0.0f32, Vec::new(), t);
            let mut current = current;
            while t < seconds {
                let step = s.update(&c, t, measured, rate, trigger, Some(current));
                turned += step.turn;
                current += step.turn;
                if let Some(f) = step.fired {
                    fired.push((t, f));
                }
                t += dt;
            }
            (turned, fired, t)
        };
        // Held still at the place, measured 12 degrees off the drawn heading: fires once
        // after about a second, the 12 degrees glided in over 0.3 s.
        let mut s = Straightener::default();
        let (_, _, t) = run(&mut s, 0.0, 1.0, None, 0.0, 0.0, 0.0);
        let (turned, fired, t) = run(&mut s, t, 4.0, Some(0.2), 0.1, 0.0, 0.0);
        assert_eq!(fired.len(), 1, "{fired:?}");
        assert!((fired[0].0 - 2.0).abs() < 0.05 && (fired[0].1 - 0.2).abs() < 1e-4, "{fired:?}");
        assert!((turned - 0.2).abs() < 1e-4, "{turned}");
        // Still held (3 s more): no second firing (cooldown, not re-armed).
        let (turned, fired, t) = run(&mut s, t, 7.0, Some(0.25), 0.1, 0.0, 0.2);
        assert!(fired.is_empty() && turned == 0.0);
        // Away for a second, back: re-armed, fires again (5 degrees off now).
        let (_, _, t) = run(&mut s, t, t + 1.0, None, 0.1, 0.0, 0.2);
        let (_, fired, t) = run(&mut s, t, t + 1.5, Some(0.287), 0.1, 0.0, 0.2);
        assert_eq!(fired.len(), 1);
        // Moving (turning 40 degrees a second), the trigger pulled, or away: never.
        for (measured, rate, trigger) in [(Some(0.6), 0.7, 0.0), (Some(0.6), 0.1, 0.9), (None, 0.0, 0.0)] {
            let mut s = Straightener::default();
            let (_, _, t2) = run(&mut s, t, t + 1.0, None, 0.0, 0.0, 0.0);
            let (turned, fired, _) = run(&mut s, t2, t2 + 5.0, measured, rate, trigger, 0.0);
            assert!(fired.is_empty() && turned == 0.0, "{measured:?} {rate} {trigger}");
        }
        // Already right (2 degrees off): decides, but changes nothing and says nothing.
        let mut s = Straightener::default();
        let (_, _, t2) = run(&mut s, 0.0, 1.0, None, 0.0, 0.0, 0.0);
        let (turned, fired, _) = run(&mut s, t2, t2 + 3.0, Some(0.035), 0.0, 0.0, 0.0);
        assert!(fired.is_empty() && turned == 0.0);
        // Measurements disagreeing (spread over 5 degrees) do not fire.
        let mut s = Straightener::default();
        let (_, _, mut t3) = run(&mut s, 0.0, 1.0, None, 0.0, 0.0, 0.0);
        let mut fired = 0;
        for k in 0..300 {
            let m = if k % 2 == 0 { 0.2 } else { 0.4 };
            fired += usize::from(s.update(&c, t3, Some(m), 0.0, 0.0, Some(0.0)).fired.is_some());
            t3 += dt;
        }
        assert_eq!(fired, 0);
    }

    /// The run's summary counts HOLD TO STRAIGHTEN and STRAIGHTEN ON RETURN apart.
    #[test]
    fn the_summary_counts_held_and_returned_straightening_apart() {
        let mut summary = HandSummary::default();
        count_straightening(&mut summary, &ControllerNotice::Straightened { hand: Hand::Left, turned: 0.1 });
        count_straightening(&mut summary, &ControllerNotice::StraightenedOnReturn { hand: Hand::Left, turned: -0.2, unseen_s: 24.5 });
        count_straightening(&mut summary, &ControllerNotice::StraightenedOnReturn { hand: Hand::Left, turned: 0.05, unseen_s: 16.0 });
        count_straightening(&mut summary, &ControllerNotice::ListingFailed { error: "test".into() });
        assert_eq!((summary.straightened, summary.straightened_on_return), (1, 2));
    }

    /// STRAIGHTEN ON RETURN: after 15 s or more missing, good agreeing measurements more
    /// than 10 degrees off set the heading (glided in), once per return; a short absence,
    /// a small difference, disagreeing measurements, or a controller continuously in view
    /// do nothing.
    #[test]
    fn a_controller_back_in_view_after_missing_a_while_is_straightened() {
        let c = ReturnStraightenConfig::default();
        let spread = StraightenConfig::default().max_spread;
        let dt = 1.0 / 90.0;
        // Frames: 1 s seen (heading 0), missing for `gap` s, then seen with `measured`
        // for 6 s; returns the total turn and the decisions.
        let run = |gap: f64, measured: &dyn Fn(usize) -> Option<f32>| {
            let mut r = ReturnStraightener::default();
            let (mut t, mut turned, mut decided, mut current) = (0.0, 0.0f32, Vec::new(), 0.0f32);
            let step = |r: &mut ReturnStraightener, t: f64, m: Option<f32>, current: &mut f32, turned: &mut f32, decided: &mut Vec<(f32, f32)>| {
                let (turn, d) = r.update(&c, spread, t, m, Some(*current));
                *turned += turn;
                *current += turn;
                if let Some(d) = d {
                    decided.push(d);
                }
            };
            for _ in 0..90 {
                step(&mut r, t, Some(0.0), &mut current, &mut turned, &mut decided);
                t += dt;
            }
            let end = t + gap;
            while t < end {
                step(&mut r, t, None, &mut current, &mut turned, &mut decided);
                t += dt;
            }
            for k in 0..540 {
                step(&mut r, t, measured(k), &mut current, &mut turned, &mut decided);
                t += dt;
            }
            (turned, decided)
        };
        let (turned, decided) = run(20.0, &|_| Some(-0.7));
        assert_eq!(decided.len(), 1, "once per return: {decided:?}");
        assert!((decided[0].0 + 0.7).abs() < 1e-4 && decided[0].1 >= 20.0);
        assert!((turned + 0.7).abs() < 1e-3, "{turned}");
        // Missing for less than 15 s, a difference of 8 degrees, disagreeing poses, none.
        assert!(run(10.0, &|_| Some(-0.7)).1.is_empty());
        assert!(run(20.0, &|_| Some(-0.14)).1.is_empty());
        assert!(run(20.0, &|k| Some(if k % 2 == 0 { -0.7 } else { -0.9 })).1.is_empty());
        assert!(run(20.0, &|_| None).1.is_empty());
        // Continuously in view (never missing), 40 degrees off the drawn heading: nothing.
        assert!(run(0.0, &|_| Some(-0.7)).1.is_empty());
    }

    /// Failed starts back off: 1, 2, 4, then 8 s (at most).
    #[test]
    fn failed_starts_back_off() {
        let base = Duration::from_secs(1);
        let delays: Vec<u64> = (1..=6).map(|n| Watcher::retry_delay(base, n).as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 8, 8]);
    }

    fn fast_config() -> ControllerManagerConfig {
        ControllerManagerConfig {
            poll_interval: Duration::from_millis(50),
            retry_after_failure: Duration::from_millis(200),
            ..ControllerManagerConfig::default()
        }
    }

    /// Waits up to `limit` for `done` to hold, checking every 10 ms.
    fn wait_for(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        done()
    }

    fn head(yaw_degrees: f32) -> Pose {
        Pose::new(Quat::from_rotation_y(yaw_degrees.to_radians()), Vec3::new(0.0, 1.6, 0.0))
    }

    #[test]
    fn no_controllers_means_an_empty_frame_and_no_notices() {
        let source = Arc::new(SyntheticControllerSource::new(Instant::now(), Vec::new()));
        let manager = ControllerManager::start(source, fast_config()).unwrap();
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(manager.snapshot(Instant::now(), &head(0.0)), [None, None]);
        assert!(manager.take_notices().is_empty());
        let summary = manager.stop();
        assert_eq!(summary, [HandSummary::default(), HandSummary::default()]);
    }

    #[test]
    fn controllers_are_adopted_calibrated_dropped_and_adopted_again() {
        let mut left = SyntheticControllerSpec::new(Some(Hand::Left), "left one");
        // Connected from 0 to 0.8 s and again from 1.2 s.
        left.present = vec![(0.0, 0.8), (1.2, f64::INFINITY)];
        left.calibration_time = Duration::from_millis(150);
        left.orientation = Arc::new(|_| Quat::from_rotation_x(-0.3));
        let mut right = SyntheticControllerSpec::new(None, "no hand in its name");
        right.calibration_time = Duration::from_millis(100);
        let source = Arc::new(SyntheticControllerSource::new(Instant::now(), vec![left, right]));
        let manager = ControllerManager::start(source.clone(), fast_config()).unwrap();

        // Both are found at once and shown as calibrating.
        assert!(wait_for(Duration::from_millis(300), || manager.snapshot(Instant::now(), &head(0.0))
            .iter()
            .flatten()
            .count()
            == 2));
        // Then both track; the one without a hand took the free (right) hand.
        assert!(wait_for(Duration::from_secs(1), || {
            let f = manager.snapshot(Instant::now(), &head(0.0));
            f.iter().flatten().all(|v| v.phase == ControllerPhase::Tracking && v.pose.is_some())
                && f.iter().flatten().count() == 2
        }));
        let frame = manager.snapshot(Instant::now(), &head(0.0));
        let l = frame[0].unwrap();
        assert_eq!(l.hand, Hand::Left);
        assert_eq!(frame[1].unwrap().hand, Hand::Right);
        // Not aligned yet: parked front-left, not following the controller.
        let pose = l.pose.unwrap();
        assert_eq!(l.heading, HeadingAlignment::Parked);
        let (p, q) = parked_pose(Hand::Left, &head(0.0), 0.0);
        assert!((pose.position - p).length() < 1e-4 && pose.orientation.angle_between(q) < 1e-3, "{pose:?}");
        assert!(!pose.position_tracked && pose.position.x < 0.0, "{pose:?}");
        assert_eq!(l.battery_percent(), Some(78));
        // Aligned: it follows the controller; pitch is the scripted one, the position a
        // stand-in on the left.
        manager.align_heading(Hand::Left, Instant::now(), &head(0.0)).unwrap();
        let pose = manager.snapshot(Instant::now(), &head(0.0))[0].unwrap().pose.unwrap();
        let pitch = pose.orientation.to_euler(EulerRot::YXZ).1;
        assert!((pitch + 0.3).abs() < 0.02, "{pitch}");
        assert!(!pose.position_tracked && pose.position.x < 0.0, "{pose:?}");

        // The left one is switched off at 0.8 s: dropped, then adopted again from 1.2 s.
        assert!(wait_for(Duration::from_secs(1), || manager.snapshot(Instant::now(), &head(0.0))[0].is_none()));
        assert!(wait_for(Duration::from_secs(2), || manager
            .snapshot(Instant::now(), &head(0.0))[0]
            .is_some_and(|v| v.phase == ControllerPhase::Tracking)));
        let notices = manager.take_notices();
        let kinds: Vec<String> = notices
            .iter()
            .filter(|n| matches!(n, ControllerNotice::Found { hand: Hand::Left, .. }
                | ControllerNotice::Calibrated { hand: Hand::Left, .. }
                | ControllerNotice::Lost { hand: Hand::Left, .. }))
            .map(|n| n.to_string().split_whitespace().take(3).collect::<Vec<_>>().join(" "))
            .collect();
        assert_eq!(
            kinds,
            vec![
                "left controller appeared",
                "left controller ready",
                "left controller gone",
                "left controller appeared",
                "left controller ready"
            ],
            "{notices:?}"
        );
        assert_eq!(source.opened(), 3);
        let summary = manager.stop();
        assert_eq!((summary[0].connections, summary[0].calibrations, summary[0].losses), (2, 2, 1));
        assert_eq!(summary[1].connections, 1);
        assert!(summary[0].samples > 50 && summary[1].samples > 100, "{summary:?}");
    }

    #[test]
    fn a_second_controller_for_the_same_hand_is_ignored() {
        let a = SyntheticControllerSpec::new(Some(Hand::Right), "first");
        let b = SyntheticControllerSpec::new(Some(Hand::Right), "second");
        let source = Arc::new(SyntheticControllerSource::new(Instant::now(), vec![a, b]));
        let manager = ControllerManager::start(source, fast_config()).unwrap();
        std::thread::sleep(Duration::from_millis(250));
        let notices = manager.take_notices();
        assert!(notices.iter().any(|n| matches!(n, ControllerNotice::Ignored { name, .. } if name == "second")), "{notices:?}");
        assert_eq!(notices.iter().filter(|n| matches!(n, ControllerNotice::Ignored { .. })).count(), 1);
        assert_eq!(manager.name(Hand::Right).as_deref(), Some("first"));
        assert!(manager.name(Hand::Left).is_none());
    }

    #[test]
    fn opening_failures_are_reported_and_retried() {
        let mut spec = SyntheticControllerSpec::new(Some(Hand::Left), "fails");
        spec.fail_opening = 1;
        let source = Arc::new(SyntheticControllerSource::new(Instant::now(), vec![spec]));
        let manager = ControllerManager::start(source.clone(), fast_config()).unwrap();
        assert!(wait_for(Duration::from_secs(2), || manager
            .snapshot(Instant::now(), &head(0.0))[0]
            .is_some_and(|v| v.pose.is_some())));
        let notices = manager.take_notices();
        assert!(notices.iter().any(|n| matches!(n, ControllerNotice::OpenFailed { .. })), "{notices:?}");
        assert_eq!(source.opened(), 2);
        assert_eq!(manager.stop()[0].open_failures, 1);
    }

    #[test]
    fn a_controller_connecting_while_pointing_backwards_is_parked_in_view_until_aligned() {
        // Seen on the hardware: a controller switched on lying the wrong way round, its
        // heading guessed, was drawn behind the wearer. A controller is therefore parked
        // in view until aligned. Here: pointing backwards (yaw 180 degrees) until 0.8 s,
        // then held out straight ahead (yaw 0) from 1.0 s.
        let mut spec = SyntheticControllerSpec::new(Some(Hand::Right), "r");
        spec.calibration_time = Duration::from_millis(50);
        spec.orientation = Arc::new(|t| {
            let f = ((t - 0.8) / 0.2).clamp(0.0, 1.0) as f32;
            let yaw = 180.0 * (1.0 - f * f * (3.0 - 2.0 * f));
            Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(-0.2)
        });
        let source = Arc::new(SyntheticControllerSource::new(Instant::now(), vec![spec]));
        let manager = ControllerManager::start(source.clone(), fast_config()).unwrap();
        let looking = head(-10.0);
        assert!(wait_for(Duration::from_secs(1), || manager
            .snapshot(Instant::now(), &looking)[1]
            .is_some_and(|v| v.pose.is_some())));
        // In front of the head, to the right, below the eyes; pointing ahead (not backwards).
        let in_head = |p: Vec3, h: &Pose| Quat::from_rotation_y(-(h.orientation.to_euler(EulerRot::YXZ).0)) * (p - h.position);
        let first = manager.snapshot(Instant::now(), &looking)[1].unwrap();
        assert_eq!(first.heading, HeadingAlignment::Parked);
        let pose = first.pose.unwrap();
        let p = in_head(pose.position, &looking);
        assert!(p.z < -0.3 && p.x > 0.1 && p.y < -0.1 && p.y > -0.4, "parked at {p}");
        assert!((pointing_heading(pose.orientation).unwrap().to_degrees() + 10.0).abs() < 1.0);
        assert!(!pose.position_tracked);
        // It does not follow the physical controller's turn.
        std::thread::sleep(Duration::from_millis(1100).saturating_sub(source.elapsed()));
        let later = manager.snapshot(Instant::now(), &looking)[1].unwrap().pose.unwrap();
        assert!((later.position - pose.position).length() < 1e-4 && later.orientation.angle_between(pose.orientation) < 1e-3);
        // It trails a head turn smoothly and ends up in front of the head again.
        let turned = head(50.0);
        let mut last = later.position;
        let mut max_step = 0.0f32;
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(1500) {
            std::thread::sleep(Duration::from_millis(11));
            let p = manager.snapshot(Instant::now(), &turned)[1].unwrap().pose.unwrap().position;
            max_step = max_step.max((p - last).length());
            last = p;
        }
        let p = in_head(last, &turned);
        assert!((p - Vec3::new(0.22, -0.22, -0.5)).length() < 0.02, "settled at {p}");
        assert!(max_step < 0.06, "largest step per frame {max_step} m");
        // Aligned while pointing straight ahead and looking ahead: it follows from now on.
        let ahead = head(0.0);
        // (Its filter started at heading 0 while it pointed backwards, so the correction is
        // half a turn.)
        let change = manager.align_heading(Hand::Right, Instant::now(), &ahead).unwrap();
        assert!((change.abs().to_degrees() - 180.0).abs() < 1.0, "{}", change.to_degrees());
        let yaw = |m: &ControllerManager, h: &Pose| {
            pointing_heading(m.snapshot(Instant::now(), h)[1].unwrap().pose.unwrap().orientation).unwrap().to_degrees()
        };
        assert!(yaw(&manager, &ahead).abs() < 1.0);
        let view = manager.snapshot(Instant::now(), &ahead)[1].unwrap();
        assert_eq!(view.heading, HeadingAlignment::Aligned);
        // The stand-in position is in front on the right.
        let p = in_head(view.pose.unwrap().position, &ahead);
        assert!(p.z < -0.15 && p.x > 0.0, "stand-in at {p}");
        // The head is recentred after turning 90 degrees left: the world turns right by
        // 90 degrees, and so does the controller.
        manager.turn_world(-FRAC_PI_2);
        assert!((yaw(&manager, &ahead) + 90.0).abs() < 1.0);
        assert_eq!(manager.align_heading(Hand::Left, Instant::now(), &ahead), Err(AlignError::NotTracking));
        assert_eq!(manager.stop()[1].alignments, 1);
    }

    struct SeesLeds;

    impl ControllerPositionSource for SeesLeds {
        fn tracked_pose(&self, query: &PositionQuery<'_>) -> Option<TrackedControllerPose> {
            // Measures the controller pointing 30 degrees to the left, in front of the head.
            Some(TrackedControllerPose {
                position: query.head.position + Vec3::new(0.1, -0.3, -0.4),
                orientation: Some(Quat::from_rotation_y(30f32.to_radians())),
                position_tracked: true,
                heading_measured: true,
            })
        }
    }

    #[test]
    fn leds_never_unpark_a_controller_or_turn_it_unless_asked() {
        let start = |optical_heading: bool| {
            let mut spec = SyntheticControllerSpec::new(Some(Hand::Left), "l");
            spec.calibration_time = Duration::from_millis(20);
            spec.orientation = Arc::new(|_| Quat::from_rotation_y(2.0));
            let source = Arc::new(SyntheticControllerSource::new(Instant::now(), vec![spec]));
            let manager = ControllerManager::start(source, ControllerManagerConfig { optical_heading, ..fast_config() }).unwrap();
            assert!(wait_for(Duration::from_secs(1), || manager
                .snapshot(Instant::now(), &head(0.0))[0]
                .is_some_and(|v| v.heading == HeadingAlignment::Parked)));
            manager.set_position_source(Some(Arc::new(SeesLeds)));
            manager
        };
        // The default: the LEDs do not un-park it, and are not even asked while it is parked.
        let manager = start(false);
        let view = manager.snapshot(Instant::now(), &head(0.0))[0].unwrap();
        assert_eq!(view.heading, HeadingAlignment::Parked);
        assert!(!view.pose.unwrap().position_tracked);
        // After the menu tap (here while it points 2 rad left and the head looks ahead) the
        // estimator supplies the position, but the orientation stays the tap-aligned one.
        manager.align_heading(Hand::Left, Instant::now(), &head(0.0)).unwrap();
        let view = manager.snapshot(Instant::now(), &head(0.0))[0].unwrap();
        assert_eq!(view.heading, HeadingAlignment::Aligned);
        let pose = view.pose.unwrap();
        assert!(pose.position_tracked);
        assert!(pointing_heading(pose.orientation).unwrap().abs() < 0.02, "{:?}", pointing_heading(pose.orientation));
        assert!(!manager.take_notices().iter().any(|n| matches!(n, ControllerNotice::AlignedByLeds { .. })));
        // With optical headings switched on (tests): aligned by the LEDs, no button.
        let manager = start(true);
        let view = manager.snapshot(Instant::now(), &head(0.0))[0].unwrap();
        assert_eq!(view.heading, HeadingAlignment::Optical);
        assert!(view.pose.unwrap().position_tracked);
        assert!(manager.take_notices().iter().any(|n| matches!(n, ControllerNotice::AlignedByLeds { hand: Hand::Left, .. })));
        manager.set_position_source(None);
        let pose = manager.snapshot(Instant::now(), &head(0.0))[0].unwrap().pose.unwrap();
        assert!((pointing_heading(pose.orientation).unwrap().to_degrees() - 30.0).abs() < 1.0);
    }

    #[test]
    fn pointing_straight_down_cannot_be_aligned() {
        let mut spec = SyntheticControllerSpec::new(Some(Hand::Left), "down");
        spec.calibration_time = Duration::from_millis(20);
        spec.orientation = Arc::new(|_| Quat::from_rotation_x(-FRAC_PI_2 + 0.1));
        let source = Arc::new(SyntheticControllerSource::new(Instant::now(), vec![spec]));
        let manager = ControllerManager::start(source, fast_config()).unwrap();
        assert!(wait_for(Duration::from_secs(1), || manager
            .snapshot(Instant::now(), &head(0.0))[0]
            .is_some_and(|v| v.pose.is_some())));
        assert_eq!(manager.align_heading(Hand::Left, Instant::now(), &head(0.0)), Err(AlignError::PointingVertically));
    }

    /// A position source that judges taps as told and records what it was asked.
    struct Judge {
        verdict: Mutex<TapJudgement>,
        queries: Mutex<Vec<TapQuery>>,
        activated: Mutex<Vec<Hand>>,
    }

    impl ControllerPositionSource for Judge {
        fn tracked_pose(&self, _query: &PositionQuery<'_>) -> Option<TrackedControllerPose> {
            None
        }
        fn judge_tap(&self, query: &TapQuery) -> TapJudgement {
            self.queries.lock().unwrap().push(*query);
            *self.verdict.lock().unwrap()
        }
        fn controller_activated(&self, hand: Hand) {
            self.activated.lock().unwrap().push(hand);
        }
        fn ghost_pose(&self, _query: &TapQuery) -> Option<GhostPose> {
            Some(GhostPose { position: Vec3::new(9.0, 9.0, 9.0), orientation: Quat::from_rotation_x(1.0), fade: 1.0 })
        }
    }

    /// The menu button alignment rule in the manager: with a position source a tap is
    /// judged (against the parked place shown); a refused tap changes nothing; an accepted
    /// one aligns, to the measured heading when one is given, and starts the source's
    /// tracking afresh; without a source (position tracking off) the tap aligns to the
    /// head's heading as before.
    #[test]
    fn a_menu_tap_is_judged_and_a_refused_one_changes_nothing() {
        let mut spec = SyntheticControllerSpec::new(Some(Hand::Right), "r");
        spec.orientation = Arc::new(|_| Quat::from_rotation_y(0.3));
        let source = Arc::new(SyntheticControllerSource::new(Instant::now(), vec![spec]));
        let manager = ControllerManager::start(source, fast_config()).unwrap();
        assert!(wait_for(Duration::from_secs(1), || manager.snapshot(Instant::now(), &head(0.0))[1].is_some_and(|v| v.pose.is_some())));
        let refusal = TapRefusal { reason: TapRefusalReason::TooFar, leds: 14, rms_px: 0.4, age_ms: Some(20.0), distance_cm: Some(23.0), offset_cm: Some([0.0, -20.0, 5.0]), heading_deg: Some(4.0), tilt_deg: Some(2.0) };
        let judge = Arc::new(Judge { verdict: Mutex::new(TapJudgement::Refused(refusal)), queries: Mutex::default(), activated: Mutex::default() });
        manager.set_position_source(Some(judge.clone()));
        let h = head(10.0);
        // The ghost is shown beside the parked pose, never as the controller's pose.
        let view = manager.snapshot(Instant::now(), &h)[1].unwrap();
        assert!(view.ghost.is_some_and(|g| g.position == Vec3::new(9.0, 9.0, 9.0)));
        let parked_at = view.pose.unwrap();
        assert!(!parked_at.position_tracked && (parked_at.position - Vec3::new(9.0, 9.0, 9.0)).length() > 1.0);
        // The ready cue follows the judgement, each frame, while parked.
        assert!(!manager.snapshot(Instant::now(), &h)[1].unwrap().tap_ready);
        *judge.verdict.lock().unwrap() = TapJudgement::Accepted { heading: None };
        assert!(manager.snapshot(Instant::now(), &h)[1].unwrap().tap_ready);
        *judge.verdict.lock().unwrap() = TapJudgement::Refused(refusal);
        assert!(!manager.snapshot(Instant::now(), &h)[1].unwrap().tap_ready);
        judge.queries.lock().unwrap().clear();
        match manager.align_heading(Hand::Right, Instant::now(), &h) {
            Err(AlignError::Refused(r)) => assert_eq!(r.reason, TapRefusalReason::TooFar),
            other => panic!("{other:?}"),
        }
        assert_eq!(manager.snapshot(Instant::now(), &h)[1].unwrap().heading, HeadingAlignment::Parked);
        assert!(judge.activated.lock().unwrap().is_empty());
        assert_eq!(manager.summary()[1].refused_taps, 1);
        assert_eq!(manager.summary()[1].alignments, 0);
        // It was judged against the parked place shown.
        let q = judge.queries.lock().unwrap()[0];
        let yaw = manager.shared.lock().unwrap().park[1].map(|p| p.0).unwrap();
        let (p, o) = parked_pose(Hand::Right, &h, yaw);
        assert!((q.shown_position - p).length() < 1e-4 && q.shown_orientation.angle_between(o) < 1e-3);
        // Accepted with a measured heading: aligned to it, the source told.
        *judge.verdict.lock().unwrap() = TapJudgement::Accepted { heading: Some(0.5) };
        manager.align_heading(Hand::Right, Instant::now(), &h).unwrap();
        let view = manager.snapshot(Instant::now(), &h)[1].unwrap();
        assert_eq!(view.heading, HeadingAlignment::Aligned);
        assert!((pointing_heading(view.pose.unwrap().orientation).unwrap() - 0.5).abs() < 0.02);
        assert_eq!(*judge.activated.lock().unwrap(), vec![Hand::Right]);
        // Aligned: no ready cue, no ghost.
        let view = manager.snapshot(Instant::now(), &h)[1].unwrap();
        assert!(!view.tap_ready && view.ghost.is_none());
        assert!((view.pose.unwrap().position - Vec3::new(9.0, 9.0, 9.0)).length() > 1.0);
        // Accepted without one: aligned to the head's heading.
        *judge.verdict.lock().unwrap() = TapJudgement::Accepted { heading: None };
        manager.align_heading(Hand::Right, Instant::now(), &h).unwrap();
        let view = manager.snapshot(Instant::now(), &h)[1].unwrap();
        assert!((pointing_heading(view.pose.unwrap().orientation).unwrap() - 10f32.to_radians()).abs() < 0.02);
        // Position tracking off (no source): as before.
        manager.set_position_source(None);
        manager.align_heading(Hand::Right, Instant::now(), &head(-20.0)).unwrap();
        let view = manager.snapshot(Instant::now(), &head(-20.0))[1].unwrap();
        assert!((pointing_heading(view.pose.unwrap().orientation).unwrap() + 20f32.to_radians()).abs() < 0.02);
        assert_eq!(judge.activated.lock().unwrap().len(), 2);
    }

    struct FixedPosition(Vec3);

    impl ControllerPositionSource for FixedPosition {
        fn tracked_pose(&self, query: &PositionQuery<'_>) -> Option<TrackedControllerPose> {
            (query.hand == Hand::Right && !query.calibration.leds.is_empty())
                .then_some(TrackedControllerPose { position: self.0, orientation: None, position_tracked: true, heading_measured: false })
        }
    }

    #[test]
    fn a_position_source_supplies_tracked_positions() {
        let specs = vec![
            SyntheticControllerSpec::new(Some(Hand::Left), "l"),
            SyntheticControllerSpec::new(Some(Hand::Right), "r"),
        ];
        let source = Arc::new(SyntheticControllerSource::new(Instant::now(), specs));
        let manager = ControllerManager::start(source, fast_config()).unwrap();
        manager.set_position_source(Some(Arc::new(FixedPosition(Vec3::new(0.3, 1.1, -0.4)))));
        assert!(wait_for(Duration::from_secs(1), || manager
            .snapshot(Instant::now(), &head(0.0))
            .iter()
            .all(|v| v.is_some_and(|v| v.pose.is_some()))));
        // Parked controllers do not use it; aligned ones do.
        assert!(!manager.snapshot(Instant::now(), &head(0.0))[1].unwrap().pose.unwrap().position_tracked);
        for hand in [Hand::Left, Hand::Right] {
            manager.align_heading(hand, Instant::now(), &head(0.0)).unwrap();
        }
        let frame = manager.snapshot(Instant::now(), &head(0.0));
        let right = frame[1].unwrap().pose.unwrap();
        assert!(right.position_tracked);
        assert_eq!(right.position, Vec3::new(0.3, 1.1, -0.4));
        assert!(!frame[0].unwrap().pose.unwrap().position_tracked);
        manager.set_position_source(None);
        assert!(!manager.snapshot(Instant::now(), &head(0.0))[1].unwrap().pose.unwrap().position_tracked);
    }

    #[test]
    fn silent_controllers_are_shown_then_dropped() {
        let mut spec = SyntheticControllerSpec::new(Some(Hand::Left), "quiet");
        spec.calibration_time = Duration::from_millis(20);
        spec.silent_from = Some(0.4);
        let source = Arc::new(SyntheticControllerSource::new(Instant::now(), vec![spec]));
        let config = ControllerManagerConfig {
            silent_after: Duration::from_millis(150),
            drop_after: Duration::from_millis(500),
            retry_after_failure: Duration::from_secs(30),
            ..fast_config()
        };
        let manager = ControllerManager::start(source, config).unwrap();
        assert!(wait_for(Duration::from_secs(1), || manager
            .snapshot(Instant::now(), &head(0.0))[0]
            .is_some_and(|v| v.phase == ControllerPhase::Silent)));
        assert!(wait_for(Duration::from_secs(2), || manager.snapshot(Instant::now(), &head(0.0))[0].is_none()));
        let notices = manager.take_notices();
        assert!(
            notices.iter().any(|n| matches!(n, ControllerNotice::Lost { reason, .. } if reason.contains("no motion data"))),
            "{notices:?}"
        );
    }

    #[test]
    fn taps_are_short_presses_counted_once() {
        let t0 = Instant::now();
        let ms = |m: u64| t0 + Duration::from_millis(m);
        let menu = ControllerInput { buttons: ButtonSet::EMPTY.with(ControllerButton::Menu, true), ..Default::default() };
        let none = ControllerInput::default();
        let mut tap = ButtonTap::new(ControllerButton::Menu, Duration::from_millis(600));
        // Feeds the input every 5 ms over [from, to) and counts the taps.
        let run = |tap: &mut ButtonTap, from: u64, to: u64, input: &ControllerInput| {
            (from..to).step_by(5).filter(|&m| tap.update(Some(input), ms(m))).count()
        };
        assert_eq!(run(&mut tap, 0, 10, &none), 0);
        // A plain tap: counted once, after the release has settled.
        assert_eq!(run(&mut tap, 10, 200, &menu) + run(&mut tap, 200, 600, &none), 1);
        // Seen on the hardware: a press whose report briefly shows the button up (here for
        // 40 ms) is one tap, not two.
        let n = run(&mut tap, 600, 700, &menu) + run(&mut tap, 700, 740, &none) + run(&mut tap, 740, 900, &menu)
            + run(&mut tap, 900, 1300, &none);
        assert_eq!(n, 1);
        // A long hold is not a tap.
        assert_eq!(run(&mut tap, 1300, 2100, &menu) + run(&mut tap, 2100, 2500, &none), 0);
        // Losing the controller while pressed is not a tap either.
        assert_eq!(run(&mut tap, 2500, 2600, &menu), 0);
        assert!(!tap.update(None, ms(2600)));
        assert_eq!(run(&mut tap, 2605, 3000, &none), 0);
        // Another button does not count; with several, any of them does.
        let system = ControllerInput { buttons: ButtonSet::EMPTY.with(ControllerButton::System, true), ..Default::default() };
        assert_eq!(run(&mut tap, 3000, 3200, &system) + run(&mut tap, 3200, 3600, &none), 0);
        let mut either = ButtonTap::any(&[ControllerButton::Menu, ControllerButton::System], Duration::from_millis(600));
        assert_eq!(run(&mut either, 3600, 3800, &system) + run(&mut either, 3800, 4200, &none), 1);
    }

    #[test]
    fn both_windows_buttons_together_make_one_chord() {
        let t0 = Instant::now();
        let ms = |m: u64| t0 + Duration::from_millis(m);
        let win = ControllerInput { buttons: ButtonSet::EMPTY.with(ControllerButton::System, true), ..Default::default() };
        let none = ControllerInput::default();
        // Feeds left and right inputs every 5 ms over [from, to) and counts the chords.
        let run = |chord: &mut BothButtonsTap, from: u64, to: u64, l: &ControllerInput, r: &ControllerInput| {
            (from..to).step_by(5).filter(|&m| chord.update([Some(l), Some(r)], ms(m))).count()
        };
        let mut chord = BothButtonsTap::new(ControllerButton::System);
        // Both pressed 100 ms apart, released after 400 ms: one chord, on release.
        let n = run(&mut chord, 0, 100, &win, &none) + run(&mut chord, 100, 400, &win, &win) + run(&mut chord, 400, 450, &none, &win);
        assert_eq!(n, 0);
        assert_eq!(run(&mut chord, 450, 900, &none, &none), 1);
        // One alone: nothing.
        assert_eq!(run(&mut chord, 900, 1200, &win, &none) + run(&mut chord, 1200, 1700, &none, &none), 0);
        // Pressed 500 ms apart: nothing.
        assert_eq!(run(&mut chord, 1700, 2200, &win, &none) + run(&mut chord, 2200, 2400, &win, &win) + run(&mut chord, 2400, 2900, &none, &none), 0);
        // Held 1.5 s (a controller switching off): nothing.
        assert_eq!(run(&mut chord, 2900, 4400, &win, &win) + run(&mut chord, 4400, 4900, &none, &none), 0);
        // A report briefly showing one button up is still one chord.
        let n = run(&mut chord, 4900, 5100, &win, &win) + run(&mut chord, 5100, 5130, &none, &win) + run(&mut chord, 5130, 5300, &win, &win)
            + run(&mut chord, 5300, 5800, &none, &none);
        assert_eq!(n, 1);
        // A controller lost meanwhile: nothing.
        assert_eq!(run(&mut chord, 5800, 6000, &win, &win), 0);
        assert!(!chord.update([Some(&win), None], ms(6000)));
        assert_eq!(run(&mut chord, 6005, 6500, &none, &none), 0);
    }

    #[test]
    fn headings_wrap_and_vertical_pointing_has_none() {
        assert!((wrap(3.5) - (3.5 - std::f32::consts::TAU)).abs() < 1e-6);
        assert!((pointing_heading(Quat::from_rotation_y(0.5)).unwrap() - 0.5).abs() < 1e-6);
        assert!(pointing_heading(Quat::from_rotation_x(1.4)).is_none());
        let pitched = Quat::from_rotation_y(-1.0) * Quat::from_rotation_x(-0.6) * Quat::from_rotation_z(0.7);
        assert!((pointing_heading(pitched).unwrap() + 1.0).abs() < 1e-5);
    }
}
