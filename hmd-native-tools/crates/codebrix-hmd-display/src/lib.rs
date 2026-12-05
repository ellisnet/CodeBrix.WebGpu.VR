//! Owns a headset's panel on Linux/X11: leases the output from the X server, opens a GPU
//! surface directly on the leased DRM connector, and presents.
//!
//! The application only renders: each frame, [`HmdDisplay::begin_frame`] hands out the eye
//! render targets (one texture with two array layers, left = layer 0, right = layer 1) and
//! the moment the frame's light is expected to leave the panel ([`Frame::display_time`]);
//! the application renders each eye for the head orientation predicted for that moment
//! (with the field of view from [`Frame::eye_fov`]) and tells the frame which orientation it
//! used. [`HmdDisplay::end_frame`] then runs the library's compositing pass and presents with
//! Fifo at the panel's native refresh rate.
//!
//! With lens optics ([`DisplayOptions::optics`], derived from the headset's calibration by
//! [`codebrix_hmd_core::StereoOptics`]) the compositing pass corrects the lens distortion: for every
//! panel pixel and colour channel it samples the eye image in the direction that channel
//! shows through the lens (so colour fringing is corrected too), black outside the visible
//! area. Just before that it samples the newest predicted head orientation from the
//! orientation source ([`HmdDisplay::set_orientation_source`]) and turns the eye images by the
//! rotation since rendering (rotational reprojection; switchable, and per panel row on a
//! rolling-scan-out panel). The eye texture size is the panel half times a render scale
//! ([`DisplayOptions::render_scale`], changeable with [`HmdDisplay::set_render_setup`]). For
//! a dynamic render scale the eye texture is made at the largest scale
//! ([`DisplayOptions::max_render_scale`]) and each frame renders into its top-left part
//! ([`HmdDisplay::set_render_scale`], [`Frame::render_size`]), which is all the lens
//! correction samples: the scale changes from frame to frame without making a texture.
//! Without optics the pass copies each eye to its half of the panel.
//!
//! Frame timing: under Fifo with two swapchain images, `begin_frame` returns shortly after a
//! vertical blank; the library keeps the lower envelope of those times on the mode's exact
//! refresh grid to know the vblank phase, and computes from the mode timings when each row
//! of a frame lights up (top row after the vertical blanking lines, bottom row one refresh
//! period after the vblank; see `pacing`).
//!
//! The steps underneath:
//! 1. **Output lease** ([`OutputLease`]): through RandR 1.6 (pure-Rust `x11rb`), find the
//!    headset's output (by the EDID its profile names, [`options_for_profile`]; else the
//!    first non-desktop output, or one named explicitly), read its `CONNECTOR_ID`, pick a CRTC that
//!    drives no desktop output, and call CreateLease to get a DRM master file descriptor for
//!    just that CRTC and connector. The desktop is not touched. The lease is freed when the
//!    display is dropped (and the X server frees it by itself if the process dies).
//! 2. **GPU surface**: wgpu 29.0.3, Vulkan backend only, surface created from the lease's
//!    DRM file descriptor (`VK_EXT_acquire_drm_display` + `VK_KHR_display` inside wgpu-hal).
//! 3. **Frame loop**: [`HmdDisplay::begin_frame`] / [`HmdDisplay::end_frame`], with frame
//!    timing statistics ([`FrameStats`]) and, where the GPU supports timestamps, GPU times.
//! 4. **Compositing**: lens correction with reprojection, or the plain copy.
//!
//! The modules, in that order: `output` (RandR outputs, modes and EDIDs, read only),
//! `lease` ([`OutputLease`]), `surface` (the DRM surface), `display` ([`HmdDisplay`]: device,
//! eye texture, frame loop), `pacing` (vblank phase and row times), `timing` (frame
//! statistics, GPU timestamps), `compositor` (the copy pass and the reprojection's
//! rotations), `distortion` (the lens-correction pass), `profile` (the options a headset
//! profile decides) and `error`.
//!
//! Where it sits: the optics come from the headset's calibration
//! (`codebrix_hmd_wmr` reads it, [`codebrix_hmd_core::StereoOptics`] derives them), the
//! orientation source is the head tracking's predictor (a
//! [`codebrix_hmd_core::OrientationPredictor`], see `codebrix_hmd_core::tracking`), and
//! the renderer that fills the eye texture is the runtime's (`codebrix_hmd_runtime`).
//! What is specific to a headset model (the output's EDID, the native mode, the eye
//! layout, the scan-out) comes from its headset profile ([`options_for_profile`]).
//!
//! # Effect on the desktop
//!
//! The library changes nothing in the desktop's configuration: its only RandR requests that
//! are not queries are CreateLease and FreeLease, and the lease's file descriptor gives
//! access to the leased CRTC and connector only. Exactly one mode set happens per opened
//! display (at the first present, a black frame [`HmdDisplay::open`] presents so that the
//! mode set's time is spent while opening) and one switch-off (when the lease ends).
//!
//! Observed on the development laptop (Intel UHD 770, i915, laptop panel on eDP): switching
//! the headset's CRTC on or off at 2880x1600 @ 90 Hz (449.6 MHz pixel clock) makes the
//! kernel driver stop the laptop panel's CRTC too, for about one second each time (two
//! blinks per open/close cycle). At 2880x1600 @ 60 Hz and 1280x720 the laptop panel is not
//! affected. How sure this is: the blinks were observed during development, and
//! `hmd-display-test` reports them (its desktop watch times every vblank of the desktop's
//! CRTC and marks a stopped CRTC with its duration), but no log of such a run was kept, so
//! "about one second" is not a recorded figure. This is the driver's behaviour for that
//! mode, not something the library asks for; keeping one display open for a whole session
//! limits it to one blink at each end.
//!
//! # wgpu API used
//!
//! Every capability of wgpu 29.0.3 may be used here and by the renderers above (including
//! drawing both eyes in one pass). As it happens, everything an application touches here
//! (the device, queue, eye textures and views, timestamp writes) and the library's own
//! compositing passes use only API that the wgpu-native v29.0.1.1 C API (over the same
//! 29.0.3 engine) also exposes: the lens correction uses WGSL, a filtering sampler,
//! uniform, vertex and index buffers, viewport and scissor, and pass timestamp writes; the
//! frame-timing, optics and orientation types are plain data. The one exception is the
//! DRM surface below.
//!
//! Multiview: this crate enables `Features::MULTIVIEW` (with two views) when the GPU has it
//! (that is all [`DisplayInfo::multiview_enabled`] reports), and the eye texture is a
//! two-layer array so that a renderer can draw both eyes in one multiview pass into
//! [`Frame::eye_array_view`]; otherwise it renders each eye in its own pass into
//! [`Frame::eye_view`]. The compositing passes do not use multiview. (wgpu-native
//! v29.0.1.1 passes `multiview_mask: None` for every render pass and pipeline it creates,
//! so multiview rendering is available from Rust only.)
//!
//! # Exception (wgpu API used here that the wgpu-native C API does not expose)
//!
//! Private to this crate; no application-facing type exposes it.
//!
//! 1. **DRM surface creation**: `wgpu::Instance::create_surface_unsafe` with
//!    `wgpu::SurfaceTargetUnsafe::Drm { fd, plane, connector_id, width, height, refresh_rate }`
//!    (module `surface`). The C API has no DRM/KMS surface source.

#![warn(missing_docs)]

mod compositor;
mod display;
mod distortion;
mod error;
mod lease;
mod output;
mod pacing;
mod surface;
mod profile;
mod timing;

#[cfg(test)]
mod distortion_gpu_tests;

pub use display::{Capture, DisplayInfo, DisplayOptions, Eye, Frame, HmdDisplay};
pub use distortion::{DistortionMethod, MESH_CELL_PIXELS};
pub use error::DisplayError;
pub use lease::{OutputLease, verify_output_leasable};
pub use output::{
    EdidIdentity, KernelConnectorState, ModeRequest, ModeTimings, OutputDescription, OutputSelector,
    kernel_connector_state, list_outputs,
};
pub use profile::{options_for_profile, output_selector_for_profile};
pub use timing::{FrameStats, Summary};

/// The wgpu crate this library is built on (exactly 29.0.3), re-exported so applications
/// use the very same version.
pub use wgpu;

/// The model-independent headset crate this library takes its optics and orientation
/// types from, re-exported for convenience.
pub use codebrix_hmd_core;
