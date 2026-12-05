//! # codebrix-hmd-gpu
//!
//! The GPU base every renderer of a VR session is written on, and nothing particular to one of
//! them. Nothing in this crate knows the headset: it sits AFTER the device layer, on the picture
//! side of the path from device to picture. The display (codebrix-hmd-display) or the offscreen
//! runtime opens the `wgpu` device; this crate wraps it; the 3D scene (codebrix-hmd-graphics), the
//! 2D drawings on panels (codebrix-hmd-animation) and the session layer (codebrix-hmd-session)
//! draw with it; the C interface (codebrix-hmd) reaches its fonts and text directly.
//!
//! The modules, in reading order:
//!
//! - [`GpuContext`] wraps the device and queue the VR runtime opened (on the headset, the display
//!   opens them for its DRM surface; offscreen, the runtime opens one without a display; tests can
//!   open one with [`GpuContext::open_headless`]). It installs the device's ONE uncaptured-error
//!   handler and hands the errors to any number of readers ([`GpuContext::subscribe_errors`],
//!   [`GpuErrorSubscription`]): the session forwards them to the application as events.
//! - [`PassTimer`] measures the GPU time of each stage of a frame from timestamp marks, read back
//!   a few frames later without waiting ([`pass_timer`]). Its times are differences of the GPU's
//!   own timestamp counter, converted with the queue's timestamp period; they are never related
//!   to the host's clock.
//! - [`DrawingClock`] turns a time it is ticked with (meant to be the session's scene time) into
//!   a drawing's own time (pause, resume, speed, seek) with named points in time
//!   ([`TimePoints`]); [`ScaledTime`] gives one part its own time scale on top of a clock. (The
//!   session's 2D drawings are timed by codebrix-hmd-animation's own playback controller; of this
//!   module, that crate reads the [`TimePoints`] type.)
//! - [`math`] is the `glam` crate under its own names (`Vec3`, `Mat4`, `Quat`, ...).
//! - [`text`] is the native text facility: fonts from bytes ([`text::Font`]; never a system font,
//!   no fallback font), shaping, measuring, glyph outlines, coverage rasterising, a glyph atlas and
//!   its upload, paragraphs (wrapping, alignment, limits, shrink to fit) and pictures of text
//!   ([`text::render_paragraph`]). The session's panel text, the library's own lettering, the
//!   3D scene's sprite text and the C interface's font and text functions all use it.
//!
//! ## Conventions
//!
//! - Maths: glam, column vectors, right-handed; `a * b` applies `b` first (see [`math`]).
//!   Projections map depth to 0 (near) .. 1 (far), as wgpu does.
//! - Colours handed to the GPU are linear unless a type says it is sRGB-encoded; 8-bit images are
//!   sRGB-encoded RGBA with straight alpha unless said otherwise.
//! - Text sizes and positions are pixels of the picture the text is drawn into, y DOWN, from the
//!   first line's baseline.
//!
//! ## What came from the browser crate, and what did not
//!
//! The modules are this project's own code, made from the browser crate of the earlier
//! CodeBrix.WebPlatform.WebGpu project (wgpu 30, WebGPU in a page) for wgpu 29.0.3 on native
//! Vulkan: the context no longer asks a browser for an adapter
//! (the VR runtime owns the device); the error hub is process-wide instead of thread-local
//! (renderers run on several threads); fonts are `Send + Sync` (`Arc` and a mutex instead of
//! `Rc` and `RefCell`), because the session measures text on its command thread while the render
//! thread draws; the clock follows the session's scene time instead of browser timestamps and a
//! page timeline, and starts no sounds. The canvas host, the frame loop, CSS sizing, DOM input,
//! taps, page composition and the PNG and JPEG decoders are not here: the headset has no page, its
//! input is the controllers', and images arrive decoded from the managed side.

#![warn(missing_docs)]

mod clock;
mod context;
mod errors;
pub mod math;
pub mod pass_timer;
pub mod text;
mod time_points;

pub use clock::{ClockTick, DrawingClock, ScaledTime};
pub use context::{GpuContext, block_on};
pub use errors::{GpuError, GpuErrorKind, GpuErrorSubscription};
pub use pass_timer::{PassTimer, PassTimes};
pub use time_points::TimePoints;

/// The `glam` crate this crate was built with (vectors, matrices, quaternions); the same types
/// are in [`math`].
pub use glam;
/// The `wgpu` crate this crate was built with (exactly 29.0.3).
pub use wgpu;
