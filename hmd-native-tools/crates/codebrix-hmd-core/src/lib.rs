//! Headset-model-independent building blocks for the headset driver.
//!
//! Everything in this crate is free of any particular headset protocol:
//!
//! * [`Headset`] is the small trait every headset driver implements.
//! * [`ImuSample`], [`HeadsetEvent`] are what a driver delivers while running.
//! * [`HeadsetCalibration`] and its parts describe the factory calibration
//!   (displays, lens distortion, cameras, inertial sensors).
//! * [`OrientationFilter`] turns a stream of IMU samples into an orientation
//!   (three degrees of freedom).
//! * [`CameraFrame`] is a grey-scale image from a tracking camera;
//!   [`CameraIntrinsics::project`] and [`CameraIntrinsics::unproject`] map
//!   between 3D points and pixels.
//! * [`ClockEstimator`] relates a device's clock to the host's clock.
//! * [`StereoOptics`] derives each eye's lens mapping, field of view and pose
//!   from the display calibration; [`StereoOptics::eye_poses_with_separation`]
//!   moves the eyes for a viewer whose eye separation differs from it.
//! * [`LensSeparation`] is a headset's lens-separation (IPD dial) reading
//!   (where the lenses physically are); [`SeparationSmoother`] smooths a
//!   distance that changes in steps.
//! * [`TrackingService`] runs a headset and its orientation filter on a thread
//!   of its own and predicts the head orientation for a given moment.
//! * [`captures_dir`] is the folder every program writes its recordings, logs and
//!   images into, decided at run time (`CODEBRIX_HMD_CAPTURES`, else the per-user data
//!   folder, else the system's temporary folder).
//! * [`Controller`] is the trait every motion-controller driver implements;
//!   [`ControllerTrackingService`] tracks one controller's orientation and
//!   input on a thread of its own (its positions are stand-ins; positions
//!   measured from the controllers' LEDs come from `codebrix-hmd-constellation`).
//!
//! The driver for the Windows Mixed Reality family (the Samsung HMD Odyssey and its
//! controllers among it) is `codebrix-hmd-wmr`; head position tracking is in
//! `codebrix-hmd-vio`, controller position tracking in `codebrix-hmd-constellation` and
//! `codebrix-hmd-tracking`.
//!
//! The modules, in reading order: `pose` and `imu` (the basic types), `headset` (the
//! driver trait and its events), `calibration` (what a headset stores about itself),
//! `camera` and `camera_model` (camera images and lens geometry), `clock` (device clocks
//! against the host's), `optics` and `lens` (lens mapping, field of view, eye poses, the
//! lens-separation dial), `orientation` (the orientation filter), `tracking` (the head
//! tracking thread and prediction), `controller` and `controller_tracking` (the same for
//! the motion controllers), `captures` (the run-time output folder) and `error`.
//!
//! # Coordinate convention
//!
//! All poses, vectors and orientations exposed by this crate use one
//! right-handed convention: +X right, +Y up, -Z forward (the viewer looks down
//! -Z). This is the convention used by OpenXR and by most graphics code.

#![warn(missing_docs)]

mod calibration;
mod camera;
mod captures;
mod camera_model;
mod clock;
mod controller;
mod controller_tracking;
mod error;
mod headset;
mod imu;
mod lens;
mod optics;
mod orientation;
mod pose;
mod tracking;

pub use calibration::{
    CameraCalibration, CameraIntrinsics, CameraPurpose, DisplayCalibration, DistortionModel, Eye,
    HeadsetCalibration, HeadsetIdentity, InertialSensorCalibration, InertialSensorKind,
};
pub use camera::{CameraFrame, CameraFrameKind, ImageStatistics};
pub use captures::{CAPTURES_ENV, CAPTURES_SUBDIR, captures_dir, captures_dir_from, set_captures_dir};
pub use camera_model::{LensModel, StereoPair};
pub use clock::ClockEstimator;
pub use controller::{
    BatteryLevel, ButtonSet, Controller, ControllerButton, ControllerCalibration, ControllerEvent,
    ControllerIdentity, ControllerInput, Hand, TrackingLed,
};
pub use controller_tracking::{
    ControllerPose, ControllerState, ControllerTrackingConfig, ControllerTrackingHandle,
    ControllerTrackingService, ControllerTrackingStats, PlaceholderPosition,
};
pub use error::{HmdError, HmdResult};
pub use headset::{Headset, HeadsetButton, HeadsetEvent};
pub use imu::{ImuSample, STANDARD_GRAVITY};
pub use lens::{LensSeparation, LensSeparationScale, SeparationSmoother};
pub use orientation::{OrientationFilter, OrientationFilterConfig, YawPitchRoll};
pub use pose::Pose;
pub use optics::{EyeOptics, Fov, PanelRect, PanelScanout, StereoOptics, view_matrix};
pub use tracking::{
    HeadsetState, MotionScript, OrientationPredictor, SyntheticHeadset, TrackedState, TrackingConfig,
    TrackingHandle, TrackingService, TrackingStats, yaw_pitch_roll,
};

/// Re-export of the `glam` maths types used in this crate's public interface.
pub use glam;
