//! The error type of this crate.

use std::fmt;

/// Everything that can go wrong while finding, leasing or driving the headset's panel.
#[derive(Debug)]
pub enum DisplayError {
    /// Talking to the X server failed (connection, protocol or a RandR request).
    X11(String),
    /// The X server's RandR extension is missing or too old for output leasing (1.6 is needed).
    RandrUnsupported(String),
    /// No output matched the request (no non-desktop output, or no output with the given name).
    OutputNotFound(String),
    /// The output exists but has no usable kernel connector id.
    NoConnectorId(String),
    /// No CRTC that can drive the output is free of desktop outputs.
    NoFreeCrtc(String),
    /// The output does not offer the requested mode.
    ModeNotFound(String),
    /// RandR CreateLease failed or returned no DRM file descriptor.
    Lease(String),
    /// Creating the wgpu DRM surface failed.
    Surface(String),
    /// No wgpu adapter can present to the DRM surface.
    Adapter(String),
    /// Creating the wgpu device failed.
    Device(String),
    /// The surface cannot be configured as needed (format, present mode, size).
    SurfaceConfig(String),
    /// Acquiring the next panel image failed.
    Acquire(String),
    /// The frame-loop API was used out of order (for example `end_frame` without `begin_frame`).
    FrameOrder(String),
}

impl fmt::Display for DisplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::X11(m) => write!(f, "X11 error: {m}"),
            Self::RandrUnsupported(m) => write!(f, "RandR output leasing not available: {m}"),
            Self::OutputNotFound(m) => write!(f, "output not found: {m}"),
            Self::NoConnectorId(m) => write!(f, "no kernel connector id: {m}"),
            Self::NoFreeCrtc(m) => write!(f, "no free CRTC: {m}"),
            Self::ModeNotFound(m) => write!(f, "mode not found: {m}"),
            Self::Lease(m) => write!(f, "output lease failed: {m}"),
            Self::Surface(m) => write!(f, "DRM surface creation failed: {m}"),
            Self::Adapter(m) => write!(f, "no suitable GPU adapter: {m}"),
            Self::Device(m) => write!(f, "GPU device creation failed: {m}"),
            Self::SurfaceConfig(m) => write!(f, "surface configuration failed: {m}"),
            Self::Acquire(m) => write!(f, "acquiring the next panel image failed: {m}"),
            Self::FrameOrder(m) => write!(f, "frame loop misuse: {m}"),
        }
    }
}

impl std::error::Error for DisplayError {}

impl From<x11rb::errors::ConnectError> for DisplayError {
    fn from(e: x11rb::errors::ConnectError) -> Self {
        Self::X11(format!("cannot connect to the X server: {e}"))
    }
}

impl From<x11rb::errors::ConnectionError> for DisplayError {
    fn from(e: x11rb::errors::ConnectionError) -> Self {
        Self::X11(e.to_string())
    }
}

impl From<x11rb::errors::ReplyError> for DisplayError {
    fn from(e: x11rb::errors::ReplyError) -> Self {
        Self::X11(e.to_string())
    }
}

impl From<x11rb::errors::ReplyOrIdError> for DisplayError {
    fn from(e: x11rb::errors::ReplyOrIdError) -> Self {
        Self::X11(e.to_string())
    }
}
