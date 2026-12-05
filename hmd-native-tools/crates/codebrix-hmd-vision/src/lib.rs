//! Image processing shared by everything that follows points through the
//! head-tracking cameras' images: the offline time-offset estimator in
//! `codebrix-hmd-record` (through its `flow` module) and the visual-inertial
//! tracker's front end in `codebrix-hmd-vio` (`frontend.rs`).
//!
//! # Where it sits
//!
//! The input is one camera's 8-bit grey image, a
//! [`codebrix_hmd_core::CameraFrame`] as `codebrix-hmd-wmr` cuts it out of the
//! headset's combined frame (on the Samsung HMD Odyssey: two head-tracking
//! cameras of 640 x 480 pixels side by side under one metadata row, HT0 on
//! the left, HT1 on the right). The output is pixel positions: corners, and
//! where those corners went in another image. Turning pixels into viewing
//! rays (the lens model), and everything about time and motion, is the
//! callers' business; nothing here knows the headset model, and every
//! default setting is a CHOSEN tuning value (see each configuration type).
//! The controllers' LED tracking (`codebrix-hmd-constellation`) does not use
//! this crate: it finds bright blobs, not corners.
//!
//! Reading order: `image.rs` (images, pyramids, sampling), `corners.rs`
//! (detection), `lk.rs` (tracking).
//!
//! * [`Image`] and [`Pyramid`]: grey images with `f32` pixels and their
//!   successively halved copies; [`Image::smoothed`] (3 x 3 binomial),
//!   [`Image::noise_sigma`] (robust pixel-noise estimate) and
//!   [`Image::warped_patch`] (a neighbourhood resampled through a local
//!   linear map, for matching between two differently oriented cameras).
//! * [`detect_corners`]: one Shi-Tomasi corner per grid cell over a whole
//!   image (simple, used offline); [`detect_in_grid`]: the tracker's
//!   detector, which only looks in grid cells that hold too few tracked
//!   points, honours a mask and keeps a minimum distance to existing points
//!   ([`detect_in_grid_remembering`] also skips cells that recently held
//!   no corner).
//! * [`track`]: pyramidal Lucas-Kanade from a zero initial displacement
//!   (simple, used offline); [`track_guided`]: the tracker's version, which
//!   starts every point from a predicted position, compensates brightness
//!   and contrast differences between the two images per window, and
//!   reports how well the window matched.
//!
//! # Methods
//!
//! Corners follow J. Shi and C. Tomasi, "Good features to track", CVPR 1994
//! (the smaller eigenvalue of the gradient structure tensor). Tracking
//! follows B. D. Lucas and T. Kanade, "An iterative image registration
//! technique with an application to stereo vision", IJCAI 1981, run from
//! coarse to fine over an image pyramid as described by J.-Y. Bouguet,
//! "Pyramidal implementation of the Lucas Kanade feature tracker" (Intel,
//! 2000). The brightness compensation in [`track_guided`] normalises each
//! window to the template's mean and standard deviation before comparing
//! (the usual zero-mean, normalised form of the image difference).
//!
//! # Pixel coordinates
//!
//! Pixel `(x, y)` is the sample at column `x`, row `y` (integer coordinates
//! are pixel centres); x grows to the right, y downwards.

#![warn(missing_docs)]

mod corners;
mod image;
mod lk;

pub use corners::{GridDetectorConfig, detect_corners, detect_in_grid, detect_in_grid_remembering};
pub use image::{Image, Pyramid};
pub use lk::{GuidedTrack, GuidedTrackerConfig, TrackerConfig, track, track_guided};
