//! Visual-inertial odometry for the head: position and orientation of the
//! headset from its head-tracking cameras and its motion sensor.
//!
//! [`Vio`] takes the events of a [`codebrix_hmd_record::SensorSource`] (a live
//! headset or a recording; [`Vio::handle_event`]) and produces, for every
//! motion sample, a [`VioOutput`]: the head's orientation, position,
//! velocity, the sensor biases, standard deviations, the camera time
//! offset estimate and a [`TrackingStatus`].
//!
//! # Where it sits
//!
//! Fed by `codebrix-hmd-record`: its `LiveHeadset` (the headset driver of
//! `codebrix-hmd-wmr` underneath) or a `Replay` of a recording, both
//! delivering the same [`codebrix_hmd_record::SensorEvent`]s: motion sensor
//! reports (calibrated samples) and camera frame sets (the head-tracking
//! cameras' images of one exposure, with the exposure midpoint already put
//! on the motion sensor's clock). Consumed by `codebrix-hmd-tracking`,
//! which runs one [`Vio`] on a thread of its own (`worker.rs`), takes the
//! head *position* from it into the pose fusion for rendering (`fusion.rs`;
//! the rendered orientation comes from the fast orientation path of
//! `codebrix-hmd-core`), hands the gyroscope bias estimate to that fast path
//! while tracking is good, and gives the head pose to the controller
//! tracking (`codebrix-hmd-runtime` and the applications get all this
//! through `codebrix-hmd-tracking`); and by several `hmd-tool` commands,
//! among them `vio` (`tools/codebrix-hmd-tool/src/vio.rs`), which runs it
//! over a recording and scores the result with [`eval`].
//!
//! Reading order: this page; [`Vio`] and [`VioConfig`] (`vio.rs`: the
//! per-frame cycle, health, initialisation); [`rig`] (frames and calibration);
//! [`frontend`] (images to rays, on `codebrix-hmd-vision`); [`imu`]
//! (propagation); [`filter`] (state layout, cloning, updates); [`msckf`]
//! (triangulation and feature Jacobians); [`linalg`] and [`geometry`]
//! (helpers); [`sim`] and [`eval`] (testing and scoring).
//!
//! # What the device delivers (Samsung HMD Odyssey)
//!
//! * Motion samples at 1000 per second (four per report, about 250 reports
//!   per second; counted on the development headset), already calibrated
//!   by the driver (m/s^2 and rad/s) and rotated into the head frame's axes
//!   (see `codebrix_hmd_core::optics`), time-stamped on the motion sensor's
//!   own clock in nanoseconds.
//! * Two head-tracking cameras (HT0 left, HT1 right), 640 x 480 pixels of
//!   8-bit grey, exposed together; the tracker uses only the room-tracking
//!   frames, 30 per second (at 90 frames per second the device interleaves
//!   two controller frames after each room frame; those are skipped here).
//! * The factory calibration (read from the headset, JSON; [`parse_calibration`]):
//!   each camera's pose and lens model, the accelerometer's position, the
//!   displays' poses that define the head frame.
//!
//! What a sibling headset of the family changes: the calibration (read
//! from the device, nothing to edit), the camera count and layout (any
//! number of head-tracking cameras is accepted; cross-camera matching works
//! on every pair), and in its headset profile (`specs/headset-profile-schema.md`)
//! `tracking.motionSensorNoise` and `tracking.cameraTimeOffsetMs`. The
//! thresholds and tuning values in [`VioConfig`] are model-independent
//! CHOSEN values, set on the Odyssey.
//!
//! # Time
//!
//! Camera frames carry no device timestamp on the Odyssey. The driver
//! estimates each exposure's midpoint on the host's clock from when the
//! frame arrived over USB, `codebrix-hmd-record` converts it to the motion
//! sensor's clock with the clock estimate kept from the motion sensor
//! reports and adds the profile's `tracking.cameraTimeOffsetMs` (0 on the
//! Odyssey), and the result is the frame set's "recorded" time
//! ([`codebrix_hmd_record::FrameSet::sensor_time_ns`]). What remains,
//! `t_d`, is estimated online (below); the Odyssey profile's notes put it
//! at about +0.5 ms on the development headset. Internally times are
//! seconds since the first motion sample the tracker saw; outputs are
//! stamped on the motion sensor's clock in nanoseconds.
//!
//! # Frames and conventions
//!
//! * **Axes** everywhere are the crate-wide ones of `codebrix_hmd_core`:
//!   +X right, +Y up, -Z forward, right-handed. Units: metres, seconds,
//!   radians.
//! * **World**: gravity-aligned, +Y up (gravity is `(0, -9.80665, 0)` m/s^2,
//!   so a motion sensor at rest reads a specific force of +9.81 m/s^2 along
//!   its up direction), right-handed; at the moment the tracker
//!   initialises, the head is at the origin and its forward direction (-Z),
//!   projected onto the horizontal plane, is -Z. (Yaw and position cannot
//!   be observed by any visual-inertial system; they are fixed by this
//!   convention, and kept across re-initialisations.)
//! * **Head** (`H`): halfway between the eyes, exactly as
//!   [`codebrix_hmd_core::StereoOptics`] defines it. Outputs are head poses.
//! * **Body** (`I`): what the filter tracks: the head frame's axes (the
//!   driver delivers motion samples in them) with the origin at the
//!   accelerometer, so the measured specific force needs no lever-arm
//!   correction. See [`rig`].
//! * **Cameras**: each camera's own frame, crate-wide axes (looking down
//!   -Z; the image's rows grow downwards, the lens model handles the
//!   flip), poses from the factory calibration, treated as rigidly mounted.
//! * **Rotations** are unit quaternions (`glam`, Hamilton convention) that
//!   map vectors of the frame they belong to into the world (an orientation
//!   `q` turns body coordinates into world coordinates, `q * v`); rotation
//!   vectors (axis times angle) convert through [`geometry::exp_so3`] and
//!   [`geometry::log_so3`]. Orientation errors are small rotation vectors in
//!   the world frame: true = `exp(dtheta) * estimate` ([`imu`]).
//! * **Yaw** is the first angle of the Y-X-Z Euler decomposition, about
//!   world +Y ([`geometry::yaw_of`]).
//!
//! # Estimator
//!
//! A multi-state-constraint Kalman filter (A. I. Mourikis and S. I.
//! Roumeliotis, ICRA 2007): an error-state extended Kalman filter whose
//! state ([`filter`]) holds
//!
//! * the body's orientation, position, velocity, gyroscope bias and
//!   accelerometer bias (15 error states; orientation errors in the world
//!   frame),
//! * the camera time offset `t_d` (true exposure midpoint = recorded
//!   midpoint + `t_d`), estimated online after M. Li and A. I. Mourikis,
//!   "Online temporal calibration for camera-IMU systems", IJRR 2014: each
//!   clone stands for the pose at the true exposure time, so its error
//!   depends on `t_d` through the body's angular and linear velocity,
//! * [`VioConfig::max_clones`] clones of the body pose at past exposures
//!   (one more while the update of the exposure that added it runs; both
//!   cameras expose together and share a clone),
//! * up to [`VioConfig::max_landmarks`] long-lived points ("landmarks"):
//!   a point tracked for as long as the clone window is promoted into the
//!   state and then constrains every later exposure that sees it, until
//!   its track ends (or it fails the gate three times).
//!
//! The noise model: white noise on the gyroscope and accelerometer
//! readings and a random walk on each bias (the four densities of
//! [`ImuNoise`], from the headset profile); no scale-factor or axis errors
//! are estimated; the camera time offset is a constant without process
//! noise; each viewing ray has an independent angular error of
//! [`FrontEndConfig::pixel_sigma`] pixels divided by the lens' pixels per
//! radian at that point.
//!
//! Inertial propagation ([`imu`]) integrates every motion sample; the
//! covariance is brought up to date once per camera exposure with the
//! transition matrix accumulated over the samples in between (and, once
//! vision has confirmed the state, every quarter second while no exposure
//! is processed).
//! First-estimates Jacobians (G. P. Huang, A. I. Mourikis, S. I.
//! Roumeliotis 2008; M. Li and A. I. Mourikis, IJRR 2013) keep the
//! unobservable directions unobservable, so the filter does not become
//! overconfident in yaw. In simulation the difference showed in a
//! development run of the ignored test `monte_carlo_consistency` in
//! `tests/simulation.rs` (twelve simulated one-minute walks): a mean NEES
//! of about 5.4 with them and 10.2 without (6 is consistent for the
//! 6-degree pose). That run's output was not kept; the test itself only
//! asserts a mean below 10 with them.
//!
//! Per exposure (a frame set is processed once motion samples reaching
//! 2 ms past its exposure have arrived, so the propagation never
//! extrapolates):
//!
//! 1. propagate to the exposure time (recorded time plus `t_d`);
//! 2. the [`frontend`] follows corners into the new images (predicted by
//!    the gyroscope's rotation, checked forward-backward and by a
//!    known-rotation epipolar consensus) and matches new corners between
//!    the two cameras along the epipolar curve;
//! 3. stillness check: motion samples (gyroscope and accelerometer
//!    spread) and the images (median motion beyond rotation) must both
//!    say "still"; then a zero-velocity update (velocity zero, gyroscope
//!    reading its bias) is tried, and the exposure adds no clone (whether
//!    the update was accepted or not: views from one place add nothing);
//! 4. otherwise a clone is added and the observations are filed;
//! 5. features whose track ended, and features reaching back to the
//!    clone about to leave the window (with at least
//!    [`VioConfig::min_track_views`] views from at least two clones; the
//!    longest first, at most [`VioConfig::max_features_per_update`]),
//!    are triangulated (linear start,
//!    inverse-depth Levenberg-Marquardt; [`msckf`]), linearised (angular
//!    residuals in the tangent plane of the observed ray, whitened by the
//!    lens' pixels per radian), projected onto the left null space of their
//!    position Jacobian (Givens rotations), gated by a chi-square test,
//!    stacked with the landmark observations, compressed by a QR
//!    factorisation and applied as one update;
//! 6. the oldest clone leaves when the window is full.
//!
//! # Initialisation
//!
//! * **Static**: the first [`VioConfig::static_init_seconds`] in which the
//!   motion samples and the images (when frames have arrived) show
//!   stillness give gravity (mean specific force) and the gyroscope bias
//!   (mean rate); the yaw is set by the convention above.
//! * **Dynamic** (no still period within
//!   [`VioConfig::dynamic_init_after`]): over a window of motion samples
//!   the integrated specific force, on the assumption that the head ends
//!   the window where and as fast as it started (true on average for a
//!   head or hand staying in one place), gives gravity and the velocity;
//!   their uncertainties are set accordingly and vision refines them.
//!
//! # Health
//!
//! * [`TrackingStatus::Initialising`]: no state yet, or vision has not yet
//!   brought the velocity uncertainty below
//!   [`VioConfig::max_velocity_sigma`]. No position. (Only before the
//!   first loss: after a re-initialisation the status stays
//!   [`TrackingStatus::Lost`] until vision confirms the new state.)
//! * [`TrackingStatus::Tracking`]: a visual (or zero-velocity) update
//!   within [`VioConfig::degraded_after`], velocity uncertain by less
//!   than its limit, speed plausible.
//! * [`TrackingStatus::Degraded`]: coasting on the motion sensor (no
//!   visual update for longer than [`VioConfig::degraded_after`]), or a
//!   velocity uncertainty between its limit and twice it: the position is
//!   still given, for at most [`VioConfig::max_coast`] without a visual
//!   update.
//! * [`TrackingStatus::Lost`]: coasting too long, position or velocity
//!   uncertainty too large (above [`VioConfig::max_position_sigma`], or
//!   twice [`VioConfig::max_velocity_sigma`]), implausible speed, a
//!   velocity that contradicts a headset at rest (the motion sensor and
//!   the images both show rest but the zero-velocity update is rejected
//!   for [`VioConfig::still_contradiction_frames`] frames), a state that
//!   vision did not confirm within [`VioConfig::max_coast`] plus 2 s of
//!   its initialisation, or a numerical failure. No position; the tracker
//!   re-initialises and continues from the head's last well-tracked
//!   position and current heading ([`VioOutput::resets`] counts this).
//!
//! # Assumptions and limits
//!
//! * Global-shutter cameras exposing together; their calibrated poses
//!   relative to each other and to the motion sensor are trusted (not
//!   estimated online); the gyroscope's and accelerometer's calibrated
//!   scale and axes are trusted.
//! * A static scene. Moving things (people, a live computer screen) are
//!   only rejected as far as the geometric checks and gates catch them.
//! * Without depth from the cross-camera matches, rotation-dominated
//!   motion leaves the velocity poorly observable; the status then falls
//!   back to degraded or lost rather than claim a position.
//! * Landmarks are kept only while their track lasts: a place seen again
//!   after looking away is not recognised (no relocalisation or loop
//!   closure), so drift accumulated in between remains.
//! * How accurate the head position is on the real headset has not been
//!   measured in centimetres: on the development headset (Samsung HMD
//!   Odyssey) head rotation and position were judged by eye while wearing
//!   it, in a lit room, and found to track very well (OBSERVED), but no
//!   recording with a known truth (a measured slide, a walk back to a
//!   marked spot; `hmd-tool vio --truth` scores such a recording) was
//!   made. The accuracy figures in the tests are from simulation and from
//!   rendered images.
//!
//! # Tools
//!
//! [`sim`] simulates feature observations with exact ground truth;
//! `codebrix_hmd_record::synthetic::generate_scene` renders full image recordings
//! of a moving headset; [`eval`] scores trajectories against truth models
//! (`hmd-tool vio` uses it).

#![warn(missing_docs)]

pub mod eval;
pub mod filter;
pub mod frontend;
pub mod geometry;
pub mod imu;
pub mod linalg;
pub mod msckf;
pub mod rig;
pub mod sim;
mod vio;

pub use frontend::{CameraReport, FrontEndConfig, TrackedPoint};
pub use rig::{BIAS_DRIFT_PER_MINUTE, ImuNoise, Rig, RigCamera, parse_calibration};
pub use vio::{FeatureFrame, FrameReport, TrackingStatus, Vio, VioConfig, VioOutput};
