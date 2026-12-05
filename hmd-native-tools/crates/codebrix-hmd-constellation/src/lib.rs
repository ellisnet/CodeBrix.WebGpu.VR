//! Optical tracking of hand-held motion controllers by the LEDs on their
//! rings, fused with each controller's own motion sensor.
//!
//! # What the crate does
//!
//! A first-generation Windows Mixed Reality motion controller (the kind sold with the
//! Samsung HMD Odyssey, 2017) carries a ring of 32 LEDs. The headset's two head-tracking
//! cameras see them as small bright spots. This crate finds the spots in each frame
//! ([`blobs`]), works out which spot is which LED of which controller ([`search`], with
//! [`blob_track`] carrying what was found from one frame to the next), solves the
//! controller's pose relative to the head from them ([`solver`], [`p3p`]), turns that into
//! a world pose with the head tracker's pose of the same moment ([`head`]) and fuses it
//! with the controller's own motion sensor ([`fusion`]); [`tracker`] does all of it per
//! frame set and decides whether a controller is tracked, coasting or lost. The motion
//! sensor matters at every step: its gravity direction (the controller's tilt) leaves only
//! the heading and the position for the search to find, it rejects poses of a few LEDs
//! that tilt the wrong way, and it carries the position between frames and through short
//! losses.
//!
//! # Where it sits
//!
//! The live path feeds it from `codebrix-hmd-tracking`'s `controller_position`
//! (`ControllerPositionCore`, on the thread `hmd-ctrl-optics`; with the search behind the
//! frames, [`tracker::SearchMode::Deferred`], on the thread `hmd-ctrl-search`):
//!
//! * the blobs of every camera frame set it uses (it runs [`detect_blobs`] on the frames of
//!   `codebrix-hmd-wmr`'s camera driver),
//! * each controller's calibrated motion samples (about 200 a second, read over Bluetooth
//!   by `codebrix-hmd-wmr`'s controller driver; `controller_position` maps their times
//!   onto the headset motion sensor's clock and shifts them by the controller-to-camera
//!   time offset, see [`time_offset`]),
//! * each controller's calibration (LED positions and normals, accelerometer position:
//!   [`model`]) and the headset's (camera poses and lens models: [`rig`]),
//! * the head tracker's outputs (`codebrix-hmd-vio`), made continuous by [`head::HeadTrack`].
//!
//! It hands back a pose per controller per frame set ([`tracker::ControllerFrameReport`],
//! [`ControllerEstimate`], the filter's [`NominalState`]), which `codebrix-hmd-tracking`
//! carries forward with the motion samples, smooths and predicts to the display's photon
//! time. Offline, `hmd-tool controller-track` (tools/codebrix-hmd-tool, ctrltrack.rs)
//! calls this crate directly over a recording, `hmd-tool led-eval` replays the live path,
//! and `codebrix-hmd-tracking`'s `led_session` uses [`detect_blobs`] alone.
//!
//! # Short (controller) frames and room frames
//!
//! At 90 frames per second the Odyssey's cameras repeat a 33.3 ms cycle of one room frame
//! (exposed for the head tracker) and two controller frames 11.1 ms apart (see
//! `codebrix_hmd_wmr::camera`), so there are 60 controller frames a second. The live path
//! gives the controller frames a short exposure (400 us, the reference driver's value;
//! gain 24, chosen) and times the LED pulses into them with the timesync packets
//! (`codebrix_hmd_wmr::controller::led`, each controller's phase found by
//! `codebrix-hmd-tracking`'s `led_sync`). In such a frame only light sources remain
//! (OBSERVED: with the LEDs out of phase the frames were empty) and the LEDs are sharp,
//! isolated spots: [`BlobConfig::short_exposure`] and [`SearchConfig::short_exposure`]
//! are for these frames.
//!
//! A DEAD END worth knowing: the LEDs were first looked for in the ordinary room frames
//! (milliseconds of exposure, no LED sync). There the LEDs are saturated dots, smeared
//! when the hand moves, and the room's lamps and reflections give many look-alikes.
//! OBSERVED on room-frame recordings: the search fitted the model to five or six bright
//! spots of the room a metre ahead, held a controller on a static pattern of the room that
//! fitted it to 1.5 to 2 pixels per LED, and identified rings turned by 20 to 180
//! degrees; in a game played that way the drawn controller positions were all over the
//! place. The safeguards built against those failures stay (the reach limit, the confirmed
//! acquisition, the chi-square error test, the heading gate: see [`tracker`] and
//! [`search`]), but the positions now come from the synchronised short frames. Room frames
//! remain selectable in `codebrix-hmd-tracking` (its neutral default for a model without
//! LED sync), with [`BlobConfig::room`] and [`SearchConfig::default`] (whose error bars
//! are wider than the short frames').
//!
//! # What is specific to the model
//!
//! No controller or headset unit is built in: the LED positions and normals and the
//! accelerometer's position come from each controller's own calibration, the camera poses
//! and lenses from the headset's. Specific to the first-generation ring controllers is the
//! ring's self-occlusion test ([`model::RING_FRUSTUM`], used only for models that look like
//! such a ring). The tuning values were set and checked on the Odyssey (two 640 x 480
//! cameras, 90 frames per second) with these controllers: the blob thresholds
//! ([`BlobConfig`]), the acceptance rules ([`SearchConfig`], [`TrackerConfig`]) and the
//! filter's noise model ([`FusionConfig`]). A sibling headset is described by its JSON
//! headset profile (specs/headset-profile-schema.md); these values would need checking
//! against its images and controllers.
//!
//! # The modules, in the order a frame goes through them
//!
//! * [`blobs`]: bright spots with sub-pixel centres in one camera image.
//! * [`blob_track`]: the blobs' identities from frame to frame, and the LED labels
//!   they carry (so that what a search found frames ago is used in the newest frame).
//! * [`rig`]: the head-tracking cameras posed in the head frame (the frame
//!   `codebrix-hmd-vio` reports head poses in), with their lens models.
//! * [`model`]: a controller's LED constellation from its calibration, and which LEDs a
//!   camera can see.
//! * [`solver`]: a two-point pose solver for a known vertical direction
//!   (the motion sensor gives the tilt) and a robust Levenberg-Marquardt
//!   refinement over all observations in all cameras, with a rotation
//!   prior and a covariance.
//! * [`p3p`]: the Lambda Twist P3P solver (ported), for the deep search's hypotheses.
//! * [`search`]: identification: following a controller from a predicted
//!   pose, a search from scratch over blob pairs and LED pairs, and both
//!   controllers at once (each with its own model and motion sensor, so
//!   left and right are told apart; blobs are claimed by one controller).
//! * [`fusion`]: an error-state Kalman filter per controller, propagated by
//!   its motion sensor and corrected by LED poses.
//! * [`tracker`]: all of it per frame set, with the states tracking,
//!   coasting and lost and the stand-in position while lost; with
//!   [`tracker::SearchMode::Deferred`] a fast path per frame set (the predicted
//!   pose, then the blobs labelled earlier) and the search from scratch behind the
//!   frames ([`tracker::run_search`], shallow first, deep after a second of failures).
//! * [`head`]: the head tracker's poses made continuous across its
//!   re-initialisations, with an honest position uncertainty.
//! * [`time_offset`]: the controller-to-camera time offset from the data.
//! * [`geometry`]: rigid transforms, rotation vectors and the small matrix type.
//! * [`sim`]: a simulator that renders LED observations of the real LED
//!   models from known poses (noise, occlusion by the LED normals and the ring,
//!   dropouts, outliers) and the controllers' motion samples, for tests
//!   with ground truth; [`sim_scenes`]: harder sessions (fast motion, arm's
//!   length, one controller hiding the other, fingers, lamps, pulsed LEDs).
//!
//! The tests (tests/) run the whole over these simulations: single-frame
//! identification, both controllers, loss and re-acquisition, the failure modes seen on
//! room-frame recordings, the scenes, the gyroscope bias teaching.
//!
//! # Frames
//!
//! All in `codebrix-hmd-core`'s right-handed axes (+X right, +Y up, -Z forward).
//!
//! * **Controller** (`K`): the frame of the LED model and of the calibrated motion
//!   samples: the controller calibration's frame (native Windows Mixed Reality axes, +X
//!   right, +Y down, +Z forward) turned half a turn about X by
//!   `codebrix_hmd_wmr::controller::config`, so native +Y becomes -Y and native +Z
//!   becomes -Z. In the development controllers' calibrations the ring lies around the
//!   origin, roughly in the X-Y plane, its axis along Z. That the LEDs and the motion
//!   sensor share this frame was measured (see `codebrix_hmd_wmr::controller::config`).
//! * **Head** (`H`): halfway between the eyes, as `codebrix-hmd-vio` and
//!   [`codebrix_hmd_core::StereoOptics`] define it.
//! * **Camera**: each head-tracking camera's frame, looking down -Z (+X right, +Y up;
//!   pixel x to the right, y down); on the Odyssey `HT0` (left) and `HT1` (right).
//! * **World**: the head tracker's world (gravity-aligned, +Y up, its heading
//!   arbitrary), made continuous by [`head::HeadTrack`].
//!
//! Poses are named `a_from_b` ([`geometry::Isometry`]): it maps coordinates in `b` to
//! `a` and is the pose of `b` in `a`.

#![warn(missing_docs)]

pub mod blob_track;
pub mod blobs;
pub mod fusion;
pub mod geometry;
pub mod head;
pub mod model;
pub mod p3p;
pub mod rig;
pub mod search;
pub mod sim;
pub mod sim_scenes;
pub mod solver;
pub mod time_offset;
pub mod tracker;

pub use blobs::{Blob, BlobConfig, GreyImage, detect_blobs};
pub use fusion::{ControllerFilter, FusionConfig, NominalState};
pub use geometry::Isometry;
pub use head::{ContinuousHead, HeadSample, HeadTrack, HeadTrackConfig};
pub use model::{LedModel, ModelLed};
pub use rig::{CameraRig, ViewCamera};
pub use search::{ControllerPrior, FrameBlobs, LedMatch, PoseSolution, SearchConfig, SolveMethod, solve_frame};
pub use tracker::{ConstellationTracker, ControllerEstimate, ControllerFrameReport, HeadPose, PositionState, TrackerConfig};
