//! Sparse optical flow: corner detection and pyramidal Lucas-Kanade
//! tracking.
//!
//! The implementation lives in the `codebrix-hmd-vision` crate, shared with the
//! visual-inertial tracker; this module re-exports the parts the
//! time-offset estimator ([`crate::time_offset`]) uses.

pub use codebrix_hmd_vision::{Image, Pyramid, TrackerConfig, detect_corners, track};
