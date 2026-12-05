//! `libcodebrix_hmd.so`: the native library an application loads to run VR.
//!
//! This crate is ONLY the C interface: `extern "C"`
//! functions named `cbhmd_*`, the structs of [`types`], panics caught at the boundary, and
//! the calling thread's last error. Everything behind it is `codebrix-hmd-session` (the
//! retained scene, sessions, commands, frames, events) on `codebrix-hmd-runtime` (the headset,
//! its display and lens correction, tracking, the controllers, the frame loop). The header
//! is `include/codebrix_hmd.h`; the exact set of exported symbols is
//! `specs/expected-exports.txt` (the build's gate compares the shipped file with it). The
//! managed side (CodeBrix.WebGpu.VR.Core) is the one caller this interface is written for; it
//! declares the same structs and numbers.
//!
//! Nothing here is specific to one headset model: a live session is opened with the JSON
//! headset profile of the device (`specs/headset-profile-schema.md`), and everything about the
//! device - identities, calibration, LEDs, cameras, display mode - comes from that profile and
//! the crates behind the session.
//!
//! # The crate in reading order
//!
//! * this file: the rules below, the status codes, the conversions between the C structs and the
//!   session's types, and the core functions (#1-#32 of the header's function list: the library,
//!   sessions, frames, events, statistics, batches, the play space and locomotion, controllers,
//!   activation and the menu; #96-#99a panels showing pictures; #122 the headless step);
//! * [`types`]: the structs of those functions, byte for byte as the header declares them;
//! * [`scene_api`] with [`types_scene`] (ABI 1.1): fonts and text, textures, models, instances,
//!   levels of detail, animation, meshes and materials, the scene's look, text panels;
//! * [`effects_api`] with [`types_effects`] (ABI 1.2): animated textures, lights, shadows,
//!   environments, bloom, glows, particles, water, sprite lists, ray casts;
//! * [`drawing_api`] with [`types_drawing`] (ABI 1.3, 1.5, 1.6): 2D drawings on panels and the
//!   synchronous 2D services;
//! * [`loading_api`] (ABI 1.4): the loading display, the font of the library's own text, a
//!   font's axes (its structs are in the module);
//! * `tests.rs`: the interface called as a C caller would, on headless sessions.
//!
//! `build.rs` stamps the build information (#2) and sets the shared library's link options;
//! `examples/link_probe.rs` links the whole runtime as a program for the build's gate.
//!
//! # How a caller drives a session
//!
//! 1. [`cbhmd_abi_version`]: refuse a library whose major differs or whose minor is lower than
//!    the caller's own. [`cbhmd_profile_validate`] checks a headset profile without opening
//!    anything.
//! 2. [`cbhmd_session_open`] with the options and the profile's JSON: it returns once the
//!    display is up and tracking has started (one live session per process), or with `DEVICE`
//!    / `PROFILE` and the reason. [`cbhmd_session_open_headless`] opens a session with no device
//!    (tests, offscreen pictures).
//! 3. From then on the session's FRAME LOOP runs on a render thread of its own, paced by the
//!    display's refresh. The caller never runs on that path, and the library never calls back:
//!    the caller's threads paced by [`cbhmd_frame_wait`] read one `CbhmdFrame` per display
//!    frame (the head and the hands for that frame, the buttons, the play space, the menu),
//!    drain the events with [`cbhmd_events_poll`] and read [`cbhmd_statistics_get`]. A slow
//!    caller costs a late update of the scene, never a missed refresh.
//! 4. Everything that changes the scene, a resource or a setting is a COMMAND: validated and
//!    copied on the calling thread (a bad argument fails at once with its status), queued, and
//!    applied by the frame loop between frames. A creating call returns its handle at once,
//!    usable in further commands before the frame loop has seen it. [`cbhmd_batch_begin`] /
//!    [`cbhmd_batch_commit`] make several commands land together in one frame.
//! 5. [`cbhmd_session_end`] ends the session and keeps its event queue readable (the
//!    close-down's own lines arrive as `Log` events during it); [`cbhmd_session_close`] frees
//!    it. A headless session has no frame loop of its own: each [`cbhmd_headless_step`] runs one
//!    simulated frame on the calling thread.
//!
//! # Rules every function follows
//!
//! * The return value is a status ([`status`]): 0 OK, 1 time-out, negative an error; after
//!   an error `cbhmd_last_error` gives a UTF-8 explanation for the CALLING thread.
//!   [`cbhmd_abi_version`] is the one pure getter.
//! * No panic crosses the boundary: every function runs inside `catch_unwind`; a panic
//!   becomes [`status::INTERNAL`] with the panic's message as the last error.
//! * Strings in are UTF-8 with an explicit length (not NUL-terminated); strings out are
//!   copied into the caller's buffer (`buf`, `cap`, `len_out`): too small is
//!   [`status::BUFFER_TOO_SMALL`] with the needed length written to `len_out`.
//! * Input pointers are read during the call only; whatever the library keeps is copied
//!   before the call returns. Nothing the library allocates is ever handed out (except the
//!   session, which `cbhmd_session_close` frees).
//! * No call ever comes back into the application, from any thread.
//! * A session pointer must come from `cbhmd_session_open`/`_open_headless` and must not
//!   be used after `cbhmd_session_close` (the managed side guarantees this with a safe
//!   handle); calls on one session from several threads at once are allowed. Commands of one
//!   thread keep their order; a batch belongs to the thread that opened it.
//! * Structs that may grow start with `size`, set by the caller to the size it knows: the
//!   library reads only that many bytes of an input struct (zero for the rest) and writes at
//!   most that many of an output struct, so a caller built against an older header of the same
//!   major version keeps working.
//! * Fonts and drawing fonts are process-wide (no session; `cbhmd_destroy(NULL, font)`); every
//!   other handle belongs to its session and is invalid once destroyed or once the session ends.

#![warn(missing_docs)]
// The session holds the GPU device and queue: documenting the crate proves it Sync, which needs
// deeper trait checks than the default limit.
#![recursion_limit = "256"]

pub mod drawing_api;
pub mod effects_api;
pub mod loading_api;
pub mod scene_api;
pub mod types;
pub mod types_drawing;
pub mod types_effects;
pub mod types_scene;

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::time::Duration;

use codebrix_hmd_session::codebrix_hmd_runtime as runtime;
use codebrix_hmd_session::{ErrorKind, Handle, HandleKind, HeadlessOptics, Session, SessionError};
use runtime::codebrix_hmd_core::glam::{Quat, Vec2 as GVec2, Vec3 as GVec3};
use runtime::codebrix_hmd_core::{Hand as CoreHand, Pose as CorePose};
use runtime::scale::DynamicScale;
use runtime::settings::EyeSeparation;
use runtime::{Anchor, HandStatus, LocomotionSettings, MenuEntry, PanelLayer, RenderScale, WalkArea as RtWalkArea, WalkBounds, WalkCollider, WalkGrid};

use codebrix_hmd_session::codebrix_hmd_display as codebrix_hmd_display_types;
use types::*;

/// The ABI major version: a library and a caller of different majors do not work together.
pub const ABI_MAJOR: u32 = 1;
/// The ABI minor version: a library accepts callers of its major with this minor or older.
pub const ABI_MINOR: u32 = 8;
/// `(major << 16) | minor`, what [`cbhmd_abi_version`] returns.
pub const ABI_VERSION: u32 = (ABI_MAJOR << 16) | ABI_MINOR;

/// Status codes (`int32_t` return values).
pub mod status {
    /// Success.
    pub const OK: i32 = 0;
    /// A wait ran out (no new frame in time).
    pub const TIMEOUT: i32 = 1;
    /// An argument is out of range or malformed.
    pub const INVALID_ARGUMENT: i32 = -1;
    /// A handle is 0, destroyed or of the wrong kind.
    pub const INVALID_HANDLE: i32 = -2;
    /// The call does not fit the session's state.
    pub const WRONG_STATE: i32 = -3;
    /// Something named does not exist.
    pub const NOT_FOUND: i32 = -4;
    /// The headset, its cameras, its controllers or its display.
    pub const DEVICE: i32 = -5;
    /// The headset profile.
    pub const PROFILE: i32 = -6;
    /// The GPU.
    pub const GPU: i32 = -7;
    /// This build cannot do it.
    pub const UNSUPPORTED: i32 = -8;
    /// The output buffer is too small (the needed length is in the length out-parameter).
    pub const BUFFER_TOO_SMALL: i32 = -9;
    /// The caller's ABI version does not match.
    pub const ABI_MISMATCH: i32 = -10;
    /// The command queue is full and nothing drains it.
    pub const QUEUE_FULL: i32 = -11;
    /// A bug (a panic was caught).
    pub const INTERNAL: i32 = -12;
}

/// The opaque session type of the C interface (`CbhmdSession`).
pub struct CbhmdSession {
    session: Session,
}

/// The build information text, made at compile time.
const BUILD_INFO: &str = concat!(
    "codebrix-hmd ",
    env!("CARGO_PKG_VERSION"),
    "; wgpu ",
    env!("CODEBRIX_HMD_WGPU_VERSION"),
    "; target ",
    env!("CODEBRIX_HMD_TARGET"),
    "; profile ",
    env!("CODEBRIX_HMD_PROFILE"),
    "; build ",
    env!("CODEBRIX_HMD_BUILD_STAMP")
);

thread_local! {
    static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

/// A failure on its way out: a status and the text for `cbhmd_last_error`.
struct Fail {
    code: i32,
    message: String,
}

impl Fail {
    fn new(code: i32, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }

    fn arg(message: impl Into<String>) -> Self {
        Self::new(status::INVALID_ARGUMENT, message)
    }
}

impl From<SessionError> for Fail {
    fn from(e: SessionError) -> Self {
        let code = match e.kind {
            ErrorKind::InvalidArgument => status::INVALID_ARGUMENT,
            ErrorKind::InvalidHandle => status::INVALID_HANDLE,
            ErrorKind::WrongState => status::WRONG_STATE,
            ErrorKind::NotFound => status::NOT_FOUND,
            ErrorKind::Device => status::DEVICE,
            ErrorKind::Profile => status::PROFILE,
            ErrorKind::Gpu => status::GPU,
            ErrorKind::Unsupported => status::UNSUPPORTED,
            ErrorKind::QueueFull => status::QUEUE_FULL,
            ErrorKind::Internal => status::INTERNAL,
        };
        Fail::new(code, e.message)
    }
}

type Outcome = Result<i32, Fail>;

/// Runs `f` with panics caught; records the last error of a failure.
fn guard(f: impl FnOnce() -> Outcome) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(code)) => code,
        Ok(Err(fail)) => {
            LAST_ERROR.with(|e| *e.borrow_mut() = fail.message);
            fail.code
        }
        Err(panic) => {
            let what = panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| "a panic".to_string());
            LAST_ERROR.with(|e| *e.borrow_mut() = format!("internal error in libcodebrix_hmd: {what}"));
            status::INTERNAL
        }
    }
}

/// The session behind `s`.
///
/// # Safety
///
/// `s` is null or a live pointer from `cbhmd_session_open`/`_open_headless`.
unsafe fn session<'a>(s: *mut CbhmdSession) -> Result<&'a Session, Fail> {
    if s.is_null() {
        return Err(Fail::arg("the session is null"));
    }
    // SAFETY: the caller's contract.
    Ok(unsafe { &(*s).session })
}

/// Reads an input struct that starts with `size`: at most `size` bytes, zero for the rest.
///
/// # Safety
///
/// `p` is null or points to at least `size` readable bytes (its first field).
unsafe fn read_in<T: Zeroable>(p: *const T, what: &str) -> Result<T, Fail> {
    if p.is_null() {
        return Err(Fail::arg(format!("{what} is null")));
    }
    // SAFETY: `p` is not null and the struct starts with a u32 `size`.
    let size = unsafe { (p as *const u32).read_unaligned() } as usize;
    if size < 4 {
        return Err(Fail::arg(format!("{what}.size is {size}: set it to the size of the struct")));
    }
    let mut out = T::zeroed();
    let n = size.min(std::mem::size_of::<T>());
    // SAFETY: `n` bytes are readable at `p` (the caller says `size` are) and fit `out`.
    unsafe { std::ptr::copy_nonoverlapping(p as *const u8, &mut out as *mut T as *mut u8, n) };
    Ok(out)
}

/// Writes an output struct that starts with `size`: at most the `size` the caller set.
///
/// # Safety
///
/// `p` is null or points to at least `size` writable bytes (its first field, set by the
/// caller).
unsafe fn write_out<T: Copy>(p: *mut T, value: &T, what: &str) -> Result<(), Fail> {
    if p.is_null() {
        return Err(Fail::arg(format!("{what} is null")));
    }
    // SAFETY: as above.
    let size = unsafe { (p as *const u32).read_unaligned() } as usize;
    if size < 4 {
        return Err(Fail::arg(format!("{what}.size is {size}: set it to the size of the struct")));
    }
    let n = size.min(std::mem::size_of::<T>());
    // SAFETY: the caller has `size` writable bytes; the first 4 (size) are written back too.
    unsafe { std::ptr::copy_nonoverlapping(value as *const T as *const u8, p as *mut u8, n) };
    // Keep the caller's size field (it describes the caller's struct).
    // SAFETY: as above.
    unsafe { (p as *mut u32).write_unaligned(size as u32) };
    Ok(())
}

/// A UTF-8 text given as pointer and length.
///
/// # Safety
///
/// `ptr` is null (with `len` 0) or points to `len` readable bytes.
unsafe fn text_in<'a>(ptr: *const u8, len: u32, what: &str) -> Result<&'a str, Fail> {
    if len == 0 {
        return Ok("");
    }
    if ptr.is_null() {
        return Err(Fail::arg(format!("{what} is null but its length is {len}")));
    }
    // SAFETY: the caller's contract.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    std::str::from_utf8(bytes).map_err(|e| Fail::arg(format!("{what} is not UTF-8: {e}")))
}

/// Bytes given as pointer and length.
///
/// # Safety
///
/// `ptr` is null (with `len` 0) or points to `len` readable bytes.
unsafe fn bytes_in<'a>(ptr: *const u8, len: u64, what: &str) -> Result<&'a [u8], Fail> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err(Fail::arg(format!("{what} is null but its length is {len}")));
    }
    // SAFETY: the caller's contract.
    Ok(unsafe { std::slice::from_raw_parts(ptr, len as usize) })
}

/// Copies `text` into the caller's buffer.
///
/// # Safety
///
/// `buf` is null (with `cap` 0) or points to `cap` writable bytes; `len_out` is null or
/// writable.
unsafe fn text_out(text: &str, buf: *mut u8, cap: u32, len_out: *mut u32) -> Outcome {
    let n = text.len() as u32;
    if !len_out.is_null() {
        // SAFETY: the caller's contract.
        unsafe { len_out.write(n) };
    }
    if n > cap || (n > 0 && buf.is_null()) {
        return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("the buffer holds {cap} bytes; {n} are needed")));
    }
    // SAFETY: `n <= cap` bytes are writable at `buf`.
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), buf, n as usize) };
    Ok(status::OK)
}

fn flag(b: u8) -> bool {
    b != 0
}

fn pose_in(p: &Pose) -> CorePose {
    let q = Quat::from_xyzw(p.orientation.x, p.orientation.y, p.orientation.z, p.orientation.w);
    let q = if q.length_squared() > 1e-12 && q.is_finite() { q.normalize() } else { Quat::IDENTITY };
    CorePose::new(q, GVec3::new(p.position.x, p.position.y, p.position.z))
}

fn pose_out(p: &CorePose) -> Pose {
    let q = p.orientation;
    Pose { orientation: Vec4 { x: q.x, y: q.y, z: q.z, w: q.w }, position: Vec3 { x: p.position.x, y: p.position.y, z: p.position.z } }
}

fn finite(values: &[f32], what: &str) -> Result<(), Fail> {
    if values.iter().all(|v| v.is_finite()) { Ok(()) } else { Err(Fail::arg(format!("{what} holds a value that is not a finite number"))) }
}

fn render_scale_in(mode: u32, fixed: f32, min: f32, max: f32, start: f32, target_ms: f32) -> Result<RenderScale, Fail> {
    match mode {
        0 => Ok(RenderScale::Fixed(fixed)),
        1 => Ok(RenderScale::Dynamic(DynamicScale { min, max, start, target_ms })),
        m => Err(Fail::arg(format!("render_scale_mode {m} must be 0 (fixed) or 1 (dynamic)"))),
    }
}

fn eye_separation_in(mode: u32, mm: f32) -> Result<EyeSeparation, Fail> {
    match mode {
        0 => Ok(EyeSeparation::FollowLenses),
        1 => Ok(EyeSeparation::Calibration),
        2 => Ok(EyeSeparation::Fixed(mm / 1000.0)),
        m => Err(Fail::arg(format!("eye_separation_mode {m} must be 0 (follow the lenses), 1 (calibration) or 2 (fixed)"))),
    }
}

fn distortion_in(d: u32) -> Result<codebrix_hmd_display_types::DistortionMethod, Fail> {
    match d {
        0 => Ok(codebrix_hmd_display_types::DistortionMethod::PerPixel),
        1 => Ok(codebrix_hmd_display_types::DistortionMethod::Mesh),
        m => Err(Fail::arg(format!("distortion {m} must be 0 (per pixel) or 1 (mesh)"))),
    }
}

fn late_latch_in(ms: f32) -> Option<Duration> {
    (ms > 0.0).then(|| Duration::from_secs_f64(f64::from(ms) / 1000.0))
}

fn settings_in(s: &RuntimeSettings) -> Result<codebrix_hmd_session::RuntimeSettings, Fail> {
    finite(&[s.eye_separation_mm, s.render_scale, s.dyn_min, s.dyn_max, s.dyn_start, s.dyn_target_ms, s.late_latch_ms], "the settings")?;
    Ok(codebrix_hmd_session::RuntimeSettings {
        eye_separation: eye_separation_in(s.eye_separation_mode, s.eye_separation_mm)?,
        render_scale: render_scale_in(s.render_scale_mode, s.render_scale, s.dyn_min, s.dyn_max, s.dyn_start, s.dyn_target_ms)?,
        late_latch: late_latch_in(s.late_latch_ms),
        distortion: distortion_in(s.distortion)?,
        reproject: flag(s.reproject),
        recentre_on_put_on: flag(s.recentre_on_put_on),
        hold_to_straighten: flag(s.hold_to_straighten),
        straighten_on_return: flag(s.straighten_on_return),
        multiview: s.multiview,
    })
}

fn settings_out(s: &codebrix_hmd_session::RuntimeSettings) -> RuntimeSettings {
    let (eye_mode, eye_mm) = match s.eye_separation {
        EyeSeparation::FollowLenses => (0, 0.0),
        EyeSeparation::Calibration => (1, 0.0),
        EyeSeparation::Fixed(m) => (2, m * 1000.0),
    };
    let (scale_mode, fixed, d) = match s.render_scale {
        RenderScale::Fixed(f) => (0, f, DynamicScale { min: f, max: f, start: f, target_ms: 0.0 }),
        RenderScale::Dynamic(d) => (1, d.start, d),
    };
    RuntimeSettings {
        size: std::mem::size_of::<RuntimeSettings>() as u32,
        eye_separation_mode: eye_mode,
        eye_separation_mm: eye_mm,
        render_scale_mode: scale_mode,
        render_scale: fixed,
        dyn_min: d.min,
        dyn_max: d.max,
        dyn_start: d.start,
        dyn_target_ms: d.target_ms,
        late_latch_ms: s.late_latch.map_or(0.0, |d| d.as_secs_f32() * 1000.0),
        distortion: u32::from(s.distortion == codebrix_hmd_display_types::DistortionMethod::Mesh),
        reproject: s.reproject.into(),
        recentre_on_put_on: s.recentre_on_put_on.into(),
        hold_to_straighten: s.hold_to_straighten.into(),
        straighten_on_return: s.straighten_on_return.into(),
        multiview: s.multiview,
        pad: [0; 3],
    }
}

/// The session options from the C struct.
///
/// # Safety
///
/// The struct's string pointers are null or point to their lengths in bytes.
unsafe fn options_in(o: &SessionOptions) -> Result<codebrix_hmd_session::SessionOptions, Fail> {
    finite(&[o.render_scale, o.dyn_min, o.dyn_max, o.dyn_start, o.dyn_target_ms, o.late_latch_ms, o.eye_separation_mm, o.calibrated_eye_height, o.display_hz, o.record_minutes], "the session options")?;
    // SAFETY: the caller's contract.
    let folder = unsafe { text_in(o.output_folder, o.output_folder_len, "output_folder") }?;
    // SAFETY: as above.
    let record = unsafe { text_in(o.record_name, o.record_name_len, "record_name") }?;
    Ok(codebrix_hmd_session::SessionOptions {
        settings: codebrix_hmd_session::RuntimeSettings {
            eye_separation: eye_separation_in(o.eye_separation_mode, o.eye_separation_mm)?,
            render_scale: render_scale_in(o.render_scale_mode, o.render_scale, o.dyn_min, o.dyn_max, o.dyn_start, o.dyn_target_ms)?,
            late_latch: late_latch_in(o.late_latch_ms),
            distortion: distortion_in(o.distortion)?,
            reproject: flag(o.reproject),
            recentre_on_put_on: flag(o.recentre_on_put_on),
            hold_to_straighten: flag(o.hold_to_straighten),
            straighten_on_return: flag(o.straighten_on_return),
            multiview: o.multiview,
        },
        position_tracking: flag(o.position_tracking),
        controllers: flag(o.controllers),
        tap_heading_from_cameras: flag(o.tap_heading_from_cameras),
        controller_use: match o.controller_use {
            0 => runtime::ControllerUse::Tracked,
            1 => runtime::ControllerUse::InputsOnly,
            v => return Err(Fail::arg(format!("controller_use {v} must be 0 (tracked: aligned by a menu tap, ghosts shown) or 1 (inputs only)"))),
        },
        msaa: o.msaa,
        max_anisotropy: o.max_anisotropy,
        calibrated_eye_height: o.calibrated_eye_height,
        mode: (o.display_width > 0 && o.display_height > 0).then(|| codebrix_hmd_display_types::ModeRequest {
            width: o.display_width,
            height: o.display_height,
            refresh_hz: (o.display_hz > 0.0).then_some(f64::from(o.display_hz)),
        }),
        queue_bytes: if o.queue_bytes == 0 { codebrix_hmd_session::commands::DEFAULT_QUEUE_BYTES } else { o.queue_bytes },
        output_folder: (!folder.is_empty()).then(|| PathBuf::from(folder)),
        record: (!record.is_empty()).then(|| record.to_string()),
        record_minutes: (o.record_minutes > 0.0).then_some(f64::from(o.record_minutes)),
        record_room_every: o.record_room_every,
        loading_at_start: if o.loading_at_start.is_null() {
            None
        } else {
            // SAFETY: the caller's contract (a CbhmdLoadingOptions with its size set).
            let l = unsafe { read_in(o.loading_at_start, "the session options' loading_at_start") }?;
            // SAFETY: as above.
            Some(unsafe { loading_api::loading_options_in(&l) }?)
        },
        interface_font: match o.interface_font {
            0 => None,
            font => loading_api::lettering_of(font)?,
        },
    })
}

fn handle(h: u64) -> Handle {
    Handle(h)
}

fn placement_in(p: &PanelPlacement) -> Result<runtime::PanelPlacement, Fail> {
    finite(&[p.extent.x, p.extent.y, p.follow_slack, p.follow_turn_rate, p.pose.position.x, p.pose.position.y, p.pose.position.z], "the panel placement")?;
    if !(p.extent.x > 0.0 && p.extent.y > 0.0) {
        return Err(Fail::arg(format!("the panel's extent {} x {} m must be above zero both ways", p.extent.x, p.extent.y)));
    }
    let anchor = match p.anchor {
        0 => Anchor::World,
        1 => Anchor::Head,
        2 => Anchor::Hand(CoreHand::Left),
        3 => Anchor::Hand(CoreHand::Right),
        4 => {
            if p.follow_slack < 0.0 || p.follow_turn_rate <= 0.0 {
                return Err(Fail::arg("follow_slack must be 0 or more and follow_turn_rate above 0 for a panel that follows the gaze"));
            }
            Anchor::FollowGaze { slack: p.follow_slack, turn_rate: p.follow_turn_rate }
        }
        a => return Err(Fail::arg(format!("anchor {a} must be 0 (world), 1 (head), 2 (left hand), 3 (right hand) or 4 (follow gaze)"))),
    };
    let layer = match p.layer {
        0 => PanelLayer::Scene,
        1 => PanelLayer::Overlay,
        l => return Err(Fail::arg(format!("layer {l} must be 0 (scene) or 1 (overlay)"))),
    };
    Ok(runtime::PanelPlacement { anchor, pose: pose_in(&p.pose), size: GVec2::new(p.extent.x, p.extent.y), layer })
}

fn fixed_name(text: &str) -> [u8; 64] {
    let mut out = [0u8; 64];
    let mut n = text.len().min(63);
    while !text.is_char_boundary(n) {
        n -= 1;
    }
    out[..n].copy_from_slice(&text.as_bytes()[..n]);
    out
}

fn frame_out(f: &codebrix_hmd_session::FrameSnapshot) -> Frame {
    let mut flags = 0u32;
    // The header's frame flags: 1 head position tracked, 2 worn, 4 menu open, 8 realigning, 64
    // headless, 128 (ABI 1.4) the loading display is up. Bits 16 and 32 (a volume button held)
    // are reserved and never set: volume presses reach the caller as VolumeUp/VolumeDown events.
    for (on, bit) in [(f.head_position_tracked, 1), (f.worn, 2), (f.menu_open, 4), (f.realigning, 8), (f.headless, 64), (f.loading != 0, 128)] {
        if on {
            flags |= bit;
        }
    }
    let hand = |h: &codebrix_hmd_session::HandSnapshot| {
        let mut flags = 0u32;
        for (on, bit) in [(h.pose_valid, 1), (h.position_tracked, 2), (h.silent, 4), (h.trackpad_touched, 8)] {
            if on {
                flags |= bit;
            }
        }
        Hand {
            status: h.status,
            flags,
            pose_room: pose_out(&h.pose_room),
            pose_world: pose_out(&h.pose_world),
            trigger: h.trigger,
            grip: h.grip,
            thumbstick: Vec2 { x: h.thumbstick.x, y: h.thumbstick.y },
            trackpad: Vec2 { x: h.trackpad.x, y: h.trackpad.y },
            buttons: h.buttons,
            menu_hold_progress: h.menu_hold_progress,
            battery_percent: h.battery_percent,
        }
    };
    let o = f.play_space.offset;
    let m = f.locomotion.moved;
    Frame {
        size: std::mem::size_of::<Frame>() as u32,
        flags,
        frame: f.frame,
        time: f.time,
        dt: f.dt,
        render_scale: f.render_scale,
        head_room: pose_out(&f.head_room),
        head_world: pose_out(&f.head_world),
        hands: [hand(&f.hands[0]), hand(&f.hands[1])],
        lens_separation_mm: f.lens_separation_mm,
        eye_separation_mm: f.eye_separation_mm,
        playspace_yaw: f.play_space.yaw,
        playspace_offset: Vec3 { x: o.x, y: o.y, z: o.z },
        eye_height: f.play_space.eye_height(),
        loco_moved: Vec3 { x: m.x, y: m.y, z: m.z },
        loco_turned: f.locomotion.turned,
        loco_speed_fraction: f.locomotion.speed_fraction,
        menu_highlighted: f.menu_highlighted.unwrap_or(i32::MIN),
        events_pending: f.events_pending,
        render_width: f.render_size.0,
        render_height: f.render_size.1,
        altitude: f.play_space.altitude,
        pad: 0,
    }
}

// ---------------------------------------------------------------------------------------
// Library (#1-5)
// ---------------------------------------------------------------------------------------

/// #1. The ABI version: `(major << 16) | minor` ([`ABI_VERSION`]). The one function that
/// returns a value rather than a status.
#[unsafe(no_mangle)]
pub extern "C" fn cbhmd_abi_version() -> u32 {
    ABI_VERSION
}

/// #2. One line about this build, five fields separated by "; ": crate version, wgpu version
/// (the one Cargo.lock pins), target triple, cargo profile, build stamp (the content hash of
/// the source a shipped library was built from; `unstamped` for a development build).
///
/// # Safety
///
/// `buf` points to `cap` writable bytes (or is null with `cap` 0); `len` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_build_info(buf: *mut u8, cap: u32, len: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    guard(|| unsafe { text_out(BUILD_INFO, buf, cap, len) })
}

/// #3. The calling thread's last error text (empty when none). A too-small buffer gives
/// `BUFFER_TOO_SMALL` with the needed length and keeps the text.
///
/// # Safety
///
/// As [`cbhmd_build_info`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_last_error(buf: *mut u8, cap: u32, len: *mut u32) -> i32 {
    let text = LAST_ERROR.with(|e| e.borrow().clone());
    // SAFETY: the caller's contract. (Not through `guard`: a too-small buffer must keep the
    // last error as it is.)
    match catch_unwind(AssertUnwindSafe(|| unsafe { text_out(&text, buf, cap, len) })) {
        Ok(Ok(code)) => code,
        Ok(Err(f)) => f.code,
        Err(_) => status::INTERNAL,
    }
}

/// #4. Parses and validates a headset profile without opening anything; `summary` gets its
/// name, id, protocol family, schema version and status, then one line per warning.
///
/// # Safety
///
/// `json` points to `len` readable bytes; `summary`/`summary_len` as [`cbhmd_build_info`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_profile_validate(json: *const u8, len: u32, summary: *mut u8, cap: u32, summary_len: *mut u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let text = unsafe { text_in(json, len, "the profile text") }?;
        let profile = codebrix_hmd_session::codebrix_hmd_profile::HeadsetProfile::parse(text).map_err(|e| Fail::new(status::PROFILE, e.to_string()))?;
        // SAFETY: the caller's contract.
        unsafe { text_out(&profile.summary(), summary, cap, summary_len) }
    })
}

/// #5. Which `Log` events are queued: those of `level` (0 error .. 4 trace) or below
/// (default 2, information).
#[unsafe(no_mangle)]
pub extern "C" fn cbhmd_log_level_set(level: u32) -> i32 {
    guard(|| {
        if level > 4 {
            return Err(Fail::arg(format!("log level {level} must be 0 (error) to 4 (trace)")));
        }
        codebrix_hmd_session::events::set_log_level(level);
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Sessions (#6-14)
// ---------------------------------------------------------------------------------------

/// #6. Opens the headset the profile describes (a live session). Returns once the display
/// is up and tracking has started, or with `DEVICE` / `PROFILE` and the reason. One live
/// session per process.
///
/// # Safety
///
/// `o` points to a `CbhmdSessionOptions` of at least `o->size` bytes; `profile_json` to
/// `len` bytes; `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_session_open(o: *const SessionOptions, profile_json: *const u8, len: u32, out: *mut *mut CbhmdSession) -> i32 {
    guard(|| {
        if out.is_null() {
            return Err(Fail::arg("out is null"));
        }
        // SAFETY: the caller's contract.
        let options = unsafe { read_in(o, "the session options") }?;
        // SAFETY: as above.
        let options = unsafe { options_in(&options) }?;
        // SAFETY: as above.
        let profile = unsafe { text_in(profile_json, len, "the profile text") }?;
        if profile.is_empty() {
            return Err(Fail::new(status::PROFILE, "a live session needs the headset's profile"));
        }
        let session = Session::open(options, profile)?;
        // SAFETY: `out` is writable.
        unsafe { out.write(Box::into_raw(Box::new(CbhmdSession { session }))) };
        Ok(status::OK)
    })
}

/// #7. Opens a headless session: no device; frames run on [`cbhmd_headless_step`]. `len` 0:
/// the built-in synthetic headset's profile.
///
/// # Safety
///
/// As [`cbhmd_session_open`]; `o->base` is null or a `CbhmdSessionOptions`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_session_open_headless(o: *const HeadlessOptions, profile_json: *const u8, len: u32, out: *mut *mut CbhmdSession) -> i32 {
    guard(|| {
        if out.is_null() {
            return Err(Fail::arg("out is null"));
        }
        // SAFETY: the caller's contract.
        let h = unsafe { read_in(o, "the headless options") }?;
        finite(&[h.render_scale, h.frame_rate], "the headless options")?;
        let base = if h.base.is_null() {
            codebrix_hmd_session::SessionOptions::default()
        } else {
            // SAFETY: as above.
            let b = unsafe { read_in(h.base, "the headless options' base") }?;
            // SAFETY: as above.
            unsafe { options_in(&b) }?
        };
        let options = codebrix_hmd_session::HeadlessOptions {
            gpu: flag(h.gpu),
            gpu_timing: flag(h.gpu_timing),
            eye_size: (h.eye_width > 0 && h.eye_height > 0).then_some((h.eye_width, h.eye_height)),
            render_scale: if h.render_scale > 0.0 { h.render_scale } else { 0.7 },
            frame_rate: if h.frame_rate > 0.0 { f64::from(h.frame_rate) } else { 90.0 },
            optics: match h.optics {
                0 => HeadlessOptics::Profile,
                1 => HeadlessOptics::Synthetic,
                v => return Err(Fail::arg(format!("optics {v} must be 0 (the profile's calibration) or 1 (synthetic)"))),
            },
            base,
        };
        // SAFETY: as above.
        let profile = unsafe { text_in(profile_json, len, "the profile text") }?;
        let session = Session::open_headless(options, (!profile.is_empty()).then_some(profile))?;
        // SAFETY: `out` is writable.
        unsafe { out.write(Box::into_raw(Box::new(CbhmdSession { session }))) };
        Ok(status::OK)
    })
}

/// #8a. Ends the session cleanly WITHOUT freeing it (idempotent): a live session's frame loop
/// stops, the display closes and the controllers are released, a headless session's engine
/// ends; every handle becomes invalid and every command is refused from now on, but the event
/// queue stays readable with [`cbhmd_events_poll`]. That is why it exists: the lines the
/// runtime writes while closing down (each controller's LED release, the run's summary) arrive
/// as `Log` events DURING the close, and a caller that frees the session in the same call
/// could never read them. Call [`cbhmd_session_close`] afterwards to free it (it does not end
/// the session a second time).
///
/// # Safety
///
/// `s` is a live session pointer (not yet freed by [`cbhmd_session_close`]).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_session_end(s: *mut CbhmdSession) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.close()?;
        Ok(status::OK)
    })
}

/// #8. Ends the session cleanly (when [`cbhmd_session_end`] has not already) and frees it;
/// every handle becomes invalid. `s` must not be used afterwards.
///
/// # Safety
///
/// `s` is a live session pointer, not in use by another thread's call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_session_close(s: *mut CbhmdSession) -> i32 {
    guard(|| {
        if s.is_null() {
            return Err(Fail::arg("the session is null"));
        }
        // SAFETY: the caller's contract: the pointer came from Box::into_raw.
        let boxed = unsafe { Box::from_raw(s) };
        boxed.session.close()?;
        drop(boxed);
        Ok(status::OK)
    })
}

/// #9. The state (0 starting, 1 running, 2 stopping, 3 failed, 4 closed) and, when failed,
/// the reason.
///
/// # Safety
///
/// `s` live; `state` writable; the reason buffer as [`cbhmd_build_info`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_session_state(s: *mut CbhmdSession, state: *mut u32, reason: *mut u8, cap: u32, len: *mut u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if state.is_null() {
            return Err(Fail::arg("state is null"));
        }
        let (st, why) = session.state();
        // SAFETY: as above.
        unsafe { state.write(st as u32) };
        // SAFETY: as above.
        unsafe { text_out(&why, reason, cap, len) }
    })
}

/// #10. Facts about the session.
///
/// # Safety
///
/// `s` live; `out` a `CbhmdSessionInfo` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_session_info(s: *mut CbhmdSession, out: *mut SessionInfo) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let i = session.info();
        let mut gpu = [0u8; 128];
        let mut n = i.gpu_name.len().min(127);
        while !i.gpu_name.is_char_boundary(n) {
            n -= 1;
        }
        gpu[..n].copy_from_slice(&i.gpu_name.as_bytes()[..n]);
        let info = SessionInfo {
            size: std::mem::size_of::<SessionInfo>() as u32,
            headset_name: fixed_name(&i.headset_name),
            profile_name: fixed_name(&i.profile_name),
            gpu_name: gpu,
            display_width: i.display.0,
            display_height: i.display.1,
            display_hz: i.display.2,
            eye_texture_width: i.eye_texture.0,
            eye_texture_height: i.eye_texture.1,
            multiview: i.multiview.into(),
            headless: i.headless.into(),
            pad: [0; 2],
            abi_version: ABI_VERSION,
        };
        // SAFETY: as above.
        unsafe { write_out(out, &info, "info") }?;
        Ok(status::OK)
    })
}

/// #11. The run-time settings in force.
///
/// # Safety
///
/// `s` live; `out` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_settings_get(s: *mut CbhmdSession, out: *mut RuntimeSettings) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        unsafe { write_out(out, &settings_out(&session.settings()), "settings") }?;
        Ok(status::OK)
    })
}

/// #12. Command: changes the run-time settings. While a session runs the eye separation,
/// recentring on put-on and multiview change; a change of any other one is `UNSUPPORTED` (it is
/// fixed when the session opens). A caller whose struct ends before `multiview` (built against
/// ABI 1.1 or older; the field came with 1.2) keeps the multiview setting in force.
///
/// # Safety
///
/// `s` live; `settings` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_settings_set(s: *mut CbhmdSession, settings: *const RuntimeSettings) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let wanted = unsafe { read_in(settings, "settings") }?;
        let mut wanted_settings = settings_in(&wanted)?;
        // A caller built against ABI 1.1 knows no multiview field: it keeps the one in force.
        if (wanted.size as usize) < std::mem::offset_of!(RuntimeSettings, multiview) + 1 {
            wanted_settings.multiview = session.settings().multiview;
        }
        session.set_settings(wanted_settings)?;
        Ok(status::OK)
    })
}

/// #13. Command: destroys any handle (invalid at once). A FONT is process-wide: destroy it with
/// a null session (or any session); pictures and panels already made with it keep it. The
/// built-in dot font (handle 1) is never destroyed (`INVALID_HANDLE`).
///
/// # Safety
///
/// `s` live, or null for a font.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_destroy(s: *mut CbhmdSession, h: u64) -> i32 {
    guard(|| {
        if handle(h).kind() == Some(HandleKind::DrawingFont) {
            return drawing_api::destroy_drawing_font(h);
        }
        if handle(h).kind() == Some(HandleKind::Font) || h == codebrix_hmd_session::fonts::DOT_FONT.0 {
            if codebrix_hmd_session::fonts::destroy(handle(h)) {
                return Ok(status::OK);
            }
            return Err(Fail::new(status::INVALID_HANDLE, format!("font handle {h:#x} is not a live font (the built-in dot font is never destroyed)")));
        }
        // SAFETY: the caller's contract.
        unsafe { session(s) }?.destroy(handle(h))?;
        Ok(status::OK)
    })
}

/// #14. A resource's state: 0 pending (no content yet), 1 loading, 2 ready, 3 failed
/// (4 destroyed is reserved: a destroyed handle is `INVALID_HANDLE`).
///
/// # Safety
///
/// `s` live; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_resource_status(s: *mut CbhmdSession, h: u64, out: *mut u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let st = unsafe { session(s) }?.resource_status(handle(h))?;
        if out.is_null() {
            return Err(Fail::arg("out is null"));
        }
        // SAFETY: as above.
        unsafe { out.write(st) };
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Frames, events, statistics (#15-19)
// ---------------------------------------------------------------------------------------

/// #15. Waits until a frame newer than `after_frame` is published (`TIMEOUT` after
/// `timeout_ms`); copies it. A headless session publishes frames only in its steps: it
/// returns the newest at once (or `TIMEOUT`).
///
/// # Safety
///
/// `s` live; `out` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_frame_wait(s: *mut CbhmdSession, after_frame: u64, timeout_ms: u32, out: *mut Frame) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if out.is_null() {
            return Err(Fail::arg("out is null"));
        }
        match session.wait_frame(after_frame, Duration::from_millis(u64::from(timeout_ms)))? {
            Some(f) => {
                // SAFETY: as above.
                unsafe { write_out(out, &frame_out(&f), "frame") }?;
                Ok(status::OK)
            }
            None => Ok(status::TIMEOUT),
        }
    })
}

/// #16. A copy of the newest frame (`NOT_FOUND` before the first).
///
/// # Safety
///
/// `s` live; `out` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_frame_latest(s: *mut CbhmdSession, out: *mut Frame) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let f = unsafe { session(s) }?.latest_frame().ok_or_else(|| Fail::new(status::NOT_FOUND, "no frame has been published yet"))?;
        // SAFETY: as above.
        unsafe { write_out(out, &frame_out(&f), "frame") }?;
        Ok(status::OK)
    })
}

/// #17. Drains up to `cap` events, oldest first; `count` gets how many.
///
/// # Safety
///
/// `s` live; `buf` has room for `cap` events; `count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_events_poll(s: *mut CbhmdSession, buf: *mut Event, cap: u32, count: *mut u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if count.is_null() || (buf.is_null() && cap > 0) {
            return Err(Fail::arg("buf or count is null"));
        }
        let events = session.poll_events(cap as usize);
        for (i, e) in events.iter().enumerate() {
            let mut text = [0u8; EVENT_TEXT];
            let n = e.text.len().min(EVENT_TEXT - 1);
            text[..n].copy_from_slice(&e.text.as_bytes()[..n]);
            let out = Event { kind: e.kind as u32, hand: e.hand, handle: e.handle, frame: e.frame, time: e.time, i0: e.i0, i1: e.i1, f0: e.f0, f1: e.f1, text_len: n as u32, text, pad: 0 };
            // SAFETY: `i < cap` events fit `buf`.
            unsafe { buf.add(i).write(out) };
        }
        // SAFETY: as above.
        unsafe { count.write(events.len() as u32) };
        Ok(status::OK)
    })
}

/// #18. The statistics block.
///
/// # Safety
///
/// `s` live; `out` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_statistics_get(s: *mut CbhmdSession, out: *mut Statistics) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let st = unsafe { session(s) }?.statistics();
        let stats = Statistics {
            size: std::mem::size_of::<Statistics>() as u32,
            frames: st.frames,
            missed_frames: st.missed_frames,
            gpu_ms_last: st.gpu_ms_last,
            gpu_ms_mean: st.gpu_ms_mean,
            gpu_ms_max: st.gpu_ms_max,
            render_scale: st.render_scale,
            render_scale_lowest: if st.render_scale_lowest.is_finite() { st.render_scale_lowest } else { 0.0 },
            cpu_apply_ms: st.cpu_apply_ms,
            cpu_update_ms: st.cpu_update_ms,
            cpu_record_ms: st.cpu_record_ms,
            pass_ms: st.pass_ms,
            commands_applied: st.commands_applied,
            batches_waiting: st.batches_waiting,
            queue_bytes_used: st.queue_bytes_used,
            upload_bytes_last_second: st.upload_bytes_last_second,
            panels_count: st.panels,
            panels_texture_bytes: st.panel_texture_bytes,
            drawings_rendered: st.drawings.rendered,
            drawings_gpu_ms: st.drawings.gpu_ms,
            drawings_count: st.drawings.drawings,
            drawings_attached: st.drawings.attached,
            drawings_cpu_ms: st.drawings.cpu_ms,
            drawings_redraws_total: st.drawings.redraws_total,
            drawings_texture_bytes: st.drawings.texture_bytes,
            missed_frames_loading: st.missed_frames_loading,
            loading_phase: st.loading_phase,
            pass_flags: st.pass_flags,
            pass_frame: st.pass_frame,
            ..Statistics::default()
        };
        // The scene's last frame.
        // SAFETY: as above.
        let m = unsafe { session(s) }?.shared().tables.lock().unwrap_or_else(|e| e.into_inner()).stats;
        let stats = Statistics {
            models_instances: m.instances,
            models_drawn: m.instances_drawn,
            models_culled: m.instances_culled,
            models_too_far: m.instances_too_far,
            models_lod_near: m.lod_near,
            models_lod_far: m.lod_far,
            models_animated: m.instances_animated,
            models_draw_calls_per_eye: m.draw_calls_per_eye,
            models_triangles_per_eye: m.triangles_per_eye,
            models_cpu_prepare_ms: m.cpu_prepare_ms as f32,
            models_cpu_record_ms: m.cpu_record_ms as f32,
            ..stats
        };
        // The water of the scene's last frame.
        // SAFETY: as above.
        let w = unsafe { session(s) }?.shared().tables.lock().unwrap_or_else(|e| e.into_inner()).water;
        let stats = Statistics {
            water_surfaces: w.surfaces,
            water_captures: w.captures,
            water_vertices: w.vertices,
            water_capture_width: w.capture_width,
            water_capture_height: w.capture_height,
            water_local_lights: w.local_lights,
            ..stats
        };
        // SAFETY: as above.
        unsafe { write_out(out, &stats, "statistics") }?;
        Ok(status::OK)
    })
}

/// #19. The last rendered frame's eye image(s) as RGBA8 rows top first (which: 0 left, 1
/// right, 2 side by side); waits for the GPU. Headless sessions with a GPU only in this
/// build (`UNSUPPORTED` on a live session).
///
/// # Safety
///
/// `s` live; `out` has `cap` writable bytes; `width`, `height` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_capture_eyes(s: *mut CbhmdSession, which: u32, out: *mut u8, cap: u64, width: *mut u32, height: *mut u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let (w, h, pixels) = unsafe { session(s) }?.capture_eyes(which)?;
        if width.is_null() || height.is_null() {
            return Err(Fail::arg("width or height is null"));
        }
        // SAFETY: as above.
        unsafe {
            width.write(w);
            height.write(h);
        }
        if (pixels.len() as u64) > cap || out.is_null() {
            return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("the buffer holds {cap} bytes; {} are needed ({w} x {h} RGBA)", pixels.len())));
        }
        // SAFETY: `pixels.len() <= cap` bytes are writable.
        unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), out, pixels.len()) };
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Batches (#20-21)
// ---------------------------------------------------------------------------------------

/// #20. Opens (or nests) the calling thread's atomic batch.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_batch_begin(s: *mut CbhmdSession) -> i32 {
    // SAFETY: the caller's contract.
    guard(|| unsafe { session(s) }?.batch_begin().map(|_| status::OK).map_err(Fail::from))
}

/// #21. Closes one level of the calling thread's batch; the outermost commit publishes it
/// (applied whole, in one frame).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_batch_commit(s: *mut CbhmdSession) -> i32 {
    // SAFETY: the caller's contract.
    guard(|| unsafe { session(s) }?.batch_commit().map(|_| status::OK).map_err(Fail::from))
}

// ---------------------------------------------------------------------------------------
// Play space and locomotion (#22-27)
// ---------------------------------------------------------------------------------------

/// Queues `command` on `s`.
///
/// # Safety
///
/// `s` live.
unsafe fn queue(s: *mut CbhmdSession, command: codebrix_hmd_session::Command) -> Outcome {
    // SAFETY: the caller's contract.
    unsafe { session(s) }?.command(command)?;
    Ok(status::OK)
}

/// #22. Command: room to world: a turn about +Y (radians, positive left) and the room
/// origin's place in the world (metres; its y is the calibrated eye height above the play
/// space's floor). The altitude (#25a) is not changed.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_playspace_set(s: *mut CbhmdSession, yaw: f32, offset: Vec3) -> i32 {
    guard(|| {
        finite(&[yaw, offset.x, offset.y, offset.z], "the play space")?;
        // SAFETY: the caller's contract.
        unsafe { queue(s, codebrix_hmd_session::Command::PlaySpaceSet { yaw, offset: GVec3::new(offset.x, offset.y, offset.z) }) }
    })
}

/// #23. Command: puts the head (as of the frame it is applied in) above world x/z, facing
/// `heading` (radians, positive left, 0 = -Z), its height kept.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_playspace_place_head(s: *mut CbhmdSession, world_x: f32, world_z: f32, heading: f32) -> i32 {
    guard(|| {
        finite(&[world_x, world_z, heading], "the head's place")?;
        // SAFETY: the caller's contract.
        unsafe { queue(s, codebrix_hmd_session::Command::PlaceHead { at: GVec2::new(world_x, world_z), heading }) }
    })
}

/// #24. Command: recentre before the next frame (the world kept, the eye height re-calibrated,
/// the altitude kept).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_recentre(s: *mut CbhmdSession) -> i32 {
    // SAFETY: the caller's contract.
    guard(|| unsafe { queue(s, codebrix_hmd_session::Command::Recentre) })
}

/// #25. Command: the eye height (metres above the world floor) the floor is calibrated to
/// at every recentre.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_eye_height_set(s: *mut CbhmdSession, calibrated_eye_height: f32) -> i32 {
    guard(|| {
        if !(0.5..=2.5).contains(&calibrated_eye_height) {
            return Err(Fail::arg(format!("calibrated eye height {calibrated_eye_height} m is outside 0.5..=2.5 m")));
        }
        // SAFETY: the caller's contract.
        unsafe { queue(s, codebrix_hmd_session::Command::EyeHeight(calibrated_eye_height)) }
    })
}

/// The largest altitude (either way) [`cbhmd_playspace_altitude_set`] accepts, metres: far beyond
/// any scene (f32 still resolves millimetres there).
pub const ALTITUDE_LIMIT: f32 = 10_000.0;

/// #25a (ABI 1.8). Command: the play space's ALTITUDE - how far its floor is above the world
/// floor, metres (0: on the ground; negative: below it) - and nothing else. Native walking moves
/// x and z in the same frame's update, after the commands, so a walking step is never undone;
/// a recentre (#24), placing the head (#23) and setting the play space (#22) keep the altitude.
/// Applied at once in the frame it reaches; the frame reports it (`CbhmdFrame.altitude`).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_playspace_altitude_set(s: *mut CbhmdSession, altitude: f32) -> i32 {
    guard(|| {
        if !altitude.is_finite() || altitude.abs() > ALTITUDE_LIMIT {
            return Err(Fail::arg(format!("altitude {altitude} m is not a number within -{ALTITUDE_LIMIT}..={ALTITUDE_LIMIT} m")));
        }
        // SAFETY: the caller's contract.
        unsafe { queue(s, codebrix_hmd_session::Command::Altitude(altitude)) }
    })
}

/// #26. Command: native thumbstick locomotion (off until enabled).
///
/// # Safety
///
/// `s` live; `l` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_locomotion_set(s: *mut CbhmdSession, l: *const Locomotion) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let l = unsafe { read_in(l, "the locomotion") }?;
        finite(&[l.speed, l.snap_angle, l.snap_dead_time, l.snap_repeat, l.deadzone, l.snap_threshold, l.snap_rearm], "the locomotion")?;
        if l.move_hand > 1 || l.turn_hand > 1 {
            return Err(Fail::arg("move_hand and turn_hand must be 0 (left) or 1 (right)"));
        }
        if !(0.0..=10.0).contains(&l.speed) || !(0.0..1.0).contains(&l.deadzone) || l.snap_angle < 0.0 || l.snap_dead_time < 0.0 || l.snap_repeat < 0.0 || !(0.0..=1.0).contains(&l.snap_threshold) || !(0.0..=1.0).contains(&l.snap_rearm) {
            return Err(Fail::arg("locomotion: speed 0..=10 m/s, deadzone 0..1, snap threshold and rearm 0..=1, angles and times 0 or more"));
        }
        let config = codebrix_hmd_session::LocomotionConfig {
            enabled: flag(l.enabled),
            vignette: flag(l.vignette),
            move_hand: usize::from(l.move_hand),
            turn_hand: usize::from(l.turn_hand),
            settings: LocomotionSettings { speed: l.speed, snap_angle: l.snap_angle, snap_dead_time: l.snap_dead_time, snap_repeat: l.snap_repeat, deadzone: l.deadzone, snap_threshold: l.snap_threshold, snap_rearm: l.snap_rearm },
        };
        // SAFETY: as above.
        unsafe { queue(s, codebrix_hmd_session::Command::Locomotion(config)) }
    })
}

/// #27. Command: where the head may walk (bounds, round colliders, a grid of blocked
/// cells), replacing the previous walk area. Colliders as (x, z, radius); grid bits
/// row-major from the lowest z, `ceil(columns / 8)` bytes a row, bit `x % 8` of byte
/// `x / 8` set = blocked.
///
/// # Safety
///
/// `s` live; `a` with its `size` set; `colliders` has `collider_count` entries;
/// `grid_bits` has `rows * ceil(columns / 8)` bytes (or is null when either is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_walk_area_set(s: *mut CbhmdSession, a: *const WalkArea, colliders: *const Vec3, grid_bits: *const u8) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let a = unsafe { read_in(a, "the walk area") }?;
        finite(&[a.bounds_size, a.body_radius, a.grid_origin_x, a.grid_origin_z, a.grid_cell], "the walk area")?;
        if a.body_radius < 0.0 || a.bounds_size < 0.0 {
            return Err(Fail::arg("the body radius and the bounds' size must be 0 or more"));
        }
        let bounds = match a.bounds_kind {
            0 => WalkBounds::None,
            1 => WalkBounds::Square { half_size: a.bounds_size },
            2 => WalkBounds::Circle { radius: a.bounds_size },
            k => return Err(Fail::arg(format!("bounds_kind {k} must be 0 (none), 1 (square) or 2 (circle)"))),
        };
        if a.collider_count > 1_000_000 {
            return Err(Fail::arg("at most a million colliders"));
        }
        let list: &[Vec3] = if a.collider_count == 0 {
            &[]
        } else if colliders.is_null() {
            return Err(Fail::arg("colliders is null but collider_count is not 0"));
        } else {
            // SAFETY: the caller's contract.
            unsafe { std::slice::from_raw_parts(colliders, a.collider_count as usize) }
        };
        let mut walk_colliders = Vec::with_capacity(list.len());
        for c in list {
            finite(&[c.x, c.y, c.z], "a collider")?;
            if c.z < 0.0 {
                return Err(Fail::arg("a collider's radius must be 0 or more"));
            }
            walk_colliders.push(WalkCollider { center: GVec2::new(c.x, c.y), radius: c.z });
        }
        let grid = if a.grid_columns > 0 && a.grid_rows > 0 {
            if !(a.grid_cell > 0.0) {
                return Err(Fail::arg("grid_cell must be above 0"));
            }
            if u64::from(a.grid_columns) * u64::from(a.grid_rows) > 64 << 20 {
                return Err(Fail::arg("the grid holds at most 64 Mi cells"));
            }
            let row_bytes = a.grid_columns.div_ceil(8) as usize;
            // SAFETY: the caller's contract.
            let bits = unsafe { bytes_in(grid_bits, (row_bytes * a.grid_rows as usize) as u64, "grid_bits") }?;
            let mut blocked = Vec::with_capacity((a.grid_columns * a.grid_rows) as usize);
            for z in 0..a.grid_rows as usize {
                for x in 0..a.grid_columns as usize {
                    blocked.push(bits[z * row_bytes + x / 8] & (1 << (x % 8)) != 0);
                }
            }
            Some(WalkGrid { origin: GVec2::new(a.grid_origin_x, a.grid_origin_z), cell: a.grid_cell, columns: a.grid_columns as usize, rows: a.grid_rows as usize, blocked })
        } else {
            None
        };
        let area = RtWalkArea { bounds, colliders: walk_colliders, grid, body_radius: a.body_radius };
        // SAFETY: as above.
        unsafe { queue(s, codebrix_hmd_session::Command::WalkArea(area)) }
    })
}

// ---------------------------------------------------------------------------------------
// Controllers, activation, menu (#28-32)
// ---------------------------------------------------------------------------------------

/// #28. Command: parks every controller for a new activation (REALIGN); the frame's
/// `realigning` flag stays set until none that is connected is parked.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_controllers_realign(s: *mut CbhmdSession) -> i32 {
    // SAFETY: the caller's contract.
    guard(|| unsafe { queue(s, codebrix_hmd_session::Command::Realign) })
}

/// #29. Command: what the runtime shows of the activation flow.
///
/// # Safety
///
/// `s` live; `a` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_activation_set(s: *mut CbhmdSession, a: *const Activation) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let a = unsafe { read_in(a, "the activation settings") }?;
        let settings = runtime::ActivationSettings {
            show_controllers: flag(a.show_controllers),
            show_ghosts: flag(a.show_ghosts),
            show_prompts: flag(a.show_prompts),
            show_pointer_rays: flag(a.show_pointer_rays),
        };
        // SAFETY: as above.
        unsafe { queue(s, codebrix_hmd_session::Command::Activation(settings)) }
    })
}

/// #30. Command: the menu's entries top to bottom (ids -1 RESUME, -2 REALIGN, -3 RECENTRE,
/// 0 or more the application's, whose labels come from the pool), its title and hint (an
/// empty one: the default "MENU" / "STICK OR POINT,\nTRIGGER: CHOOSE").
///
/// # Safety
///
/// `s` live; `entries` has `count` entries; the pool, title and hint have their lengths.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn cbhmd_menu_set(
    s: *mut CbhmdSession,
    entries: *const types::MenuEntry,
    count: u32,
    label_pool: *const u8,
    pool_len: u32,
    title: *const u8,
    title_len: u32,
    hint: *const u8,
    hint_len: u32,
) -> i32 {
    guard(|| {
        if count > 64 {
            return Err(Fail::arg(format!("{count} menu entries: at most 64")));
        }
        let list: &[types::MenuEntry] = if count == 0 {
            &[]
        } else if entries.is_null() {
            return Err(Fail::arg("entries is null but count is not 0"));
        } else {
            // SAFETY: the caller's contract.
            unsafe { std::slice::from_raw_parts(entries, count as usize) }
        };
        // SAFETY: as above.
        let pool = unsafe { bytes_in(label_pool, u64::from(pool_len), "label_pool") }?;
        let mut out = Vec::with_capacity(list.len());
        for e in list {
            if e.id < 0 {
                out.push(MenuEntry::built_in(e.id).ok_or_else(|| Fail::arg(format!("menu entry id {} is negative but not a built-in (-1, -2, -3)", e.id)))?);
                continue;
            }
            let end = e.label_offset as usize + e.label_len as usize;
            let bytes = pool.get(e.label_offset as usize..end).ok_or_else(|| Fail::arg(format!("menu entry {}'s label lies outside the pool", e.id)))?;
            let label = std::str::from_utf8(bytes).map_err(|_| Fail::arg(format!("menu entry {}'s label is not UTF-8", e.id)))?;
            if label.trim().is_empty() {
                return Err(Fail::arg(format!("menu entry {} has no label", e.id)));
            }
            out.push(MenuEntry::new(e.id, label));
        }
        let defaults = runtime::MenuSetup::default();
        // SAFETY: as above.
        let title = unsafe { text_in(title, title_len, "title") }?;
        // SAFETY: as above.
        let hint = unsafe { text_in(hint, hint_len, "hint") }?;
        let command = codebrix_hmd_session::Command::Menu {
            entries: out,
            title: if title.is_empty() { defaults.title } else { title.to_string() },
            hint: if hint.is_empty() { defaults.hint } else { hint.to_string() },
        };
        // SAFETY: as above.
        unsafe { queue(s, command) }
    })
}

/// #31. Command: whether a completed hold opens the menu (turning it off closes an open
/// menu).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_menu_enabled_set(s: *mut CbhmdSession, enabled: u8) -> i32 {
    // SAFETY: the caller's contract.
    guard(|| unsafe { queue(s, codebrix_hmd_session::Command::MenuEnabled(flag(enabled))) })
}

/// #32. Command: closes the menu without a choice.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_menu_close(s: *mut CbhmdSession) -> i32 {
    // SAFETY: the caller's contract.
    guard(|| unsafe { queue(s, codebrix_hmd_session::Command::MenuClose) })
}

// ---------------------------------------------------------------------------------------
// Panels (#96-99)
// ---------------------------------------------------------------------------------------

/// #96. A new panel (hidden until it has content); `out` gets its handle at once.
///
/// # Safety
///
/// `s` live; `p` with its `size` set; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_panel_create(s: *mut CbhmdSession, p: *const PanelPlacement, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let placement = placement_in(&unsafe { read_in(p, "the placement") }?)?;
        if out.is_null() {
            return Err(Fail::arg("out is null"));
        }
        let h = session.panel_create(placement)?;
        // SAFETY: as above.
        unsafe { out.write(h.0) };
        Ok(status::OK)
    })
}

/// #97. Command: moves a panel.
///
/// # Safety
///
/// `s` live; `p` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_panel_place(s: *mut CbhmdSession, panel: u64, p: *const PanelPlacement) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(panel), HandleKind::Panel)?;
        // SAFETY: as above.
        let placement = placement_in(&unsafe { read_in(p, "the placement") }?)?;
        session.command(codebrix_hmd_session::Command::PanelPlace { handle: handle(panel), placement })?;
        Ok(status::OK)
    })
}

/// #98. Command: shows or hides a panel (shown only once it has content).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_panel_visible_set(s: *mut CbhmdSession, panel: u64, visible: u8) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(panel), HandleKind::Panel)?;
        session.command(codebrix_hmd_session::Command::PanelVisible { handle: handle(panel), visible: flag(visible) })?;
        Ok(status::OK)
    })
}

/// The largest panel picture, pixels each way.
const MAX_PANEL_SIDE: u32 = 8192;

/// #99. Command: a panel's content as an RGBA8 picture (sRGB colour, straight alpha, rows
/// top first, `stride` bytes a row, 0 = tightly packed) of `width` x `height`. With `dirty`,
/// `rgba` holds only that rectangle (its rows `stride` apart) and only it is uploaded; a new
/// size makes a new texture (outside the rectangle transparent). The pixels are copied
/// before the call returns.
///
/// # Safety
///
/// `s` live; `dirty` null or readable; `rgba` has `len` readable bytes.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn cbhmd_panel_pixels_set(s: *mut CbhmdSession, panel: u64, width: u32, height: u32, dirty: *const PixelRect, rgba: *const u8, len: u64, stride: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(panel), HandleKind::Panel)?;
        if !(1..=MAX_PANEL_SIDE).contains(&width) || !(1..=MAX_PANEL_SIDE).contains(&height) {
            return Err(Fail::arg(format!("a panel picture of {width} x {height}: each side must be 1..={MAX_PANEL_SIDE} pixels")));
        }
        let rect = if dirty.is_null() {
            None
        } else {
            // SAFETY: as above.
            let r = unsafe { dirty.read_unaligned() };
            if r.width == 0 || r.height == 0 || r.x.checked_add(r.width).is_none_or(|e| e > width) || r.y.checked_add(r.height).is_none_or(|e| e > height) {
                return Err(Fail::arg(format!("the dirty rectangle {}, {} {} x {} does not lie inside the {width} x {height} picture", r.x, r.y, r.width, r.height)));
            }
            Some(r)
        };
        let (w, h) = rect.map_or((width, height), |r| (r.width, r.height));
        let row = w as usize * 4;
        let stride = if stride == 0 { row } else { stride as usize };
        if stride < row {
            return Err(Fail::arg(format!("stride {stride} is less than a row ({row} bytes)")));
        }
        let needed = stride * (h as usize - 1) + row;
        if (len as usize) < needed {
            return Err(Fail::arg(format!("{len} bytes of pixels; {needed} are needed for {w} x {h} with a stride of {stride}")));
        }
        // SAFETY: as above.
        let bytes = unsafe { bytes_in(rgba, needed as u64, "rgba") }?;
        let mut packed = Vec::with_capacity(row * h as usize);
        for y in 0..h as usize {
            packed.extend_from_slice(&bytes[y * stride..y * stride + row]);
        }
        let dirty = rect.map(|r| runtime::PixelRect { x: r.x, y: r.y, width: r.width, height: r.height });
        session.command(codebrix_hmd_session::Command::PanelPixels { handle: handle(panel), width, height, dirty, rgba: packed })?;
        Ok(status::OK)
    })
}

/// One eye's change of #99a: its dirty rectangle (checked against the picture) and its pixels
/// packed tightly; None when the eye is not given (`rgba` null and `len` 0).
///
/// # Safety
///
/// `dirty` null or readable; `rgba` has `len` readable bytes (or is null with 0).
unsafe fn eye_pixels_in(eye: &str, width: u32, height: u32, dirty: *const PixelRect, rgba: *const u8, len: u64, stride: u32) -> Result<Option<(Option<runtime::PixelRect>, Vec<u8>)>, Fail> {
    if rgba.is_null() && len == 0 {
        if !dirty.is_null() {
            return Err(Fail::arg(format!("the {eye} eye has a dirty rectangle but no pixels")));
        }
        return Ok(None);
    }
    let rect = if dirty.is_null() {
        None
    } else {
        // SAFETY: the caller's contract.
        let r = unsafe { dirty.read_unaligned() };
        if r.width == 0 || r.height == 0 || r.x.checked_add(r.width).is_none_or(|e| e > width) || r.y.checked_add(r.height).is_none_or(|e| e > height) {
            return Err(Fail::arg(format!("the {eye} eye's dirty rectangle {}, {} {} x {} does not lie inside the {width} x {height} picture", r.x, r.y, r.width, r.height)));
        }
        Some(r)
    };
    let (w, h) = rect.map_or((width, height), |r| (r.width, r.height));
    let row = w as usize * 4;
    let stride = if stride == 0 { row } else { stride as usize };
    if stride < row {
        return Err(Fail::arg(format!("stride {stride} is less than a row of the {eye} eye ({row} bytes)")));
    }
    let needed = stride * (h as usize - 1) + row;
    if (len as usize) < needed {
        return Err(Fail::arg(format!("{len} bytes of pixels for the {eye} eye; {needed} are needed for {w} x {h} with a stride of {stride}")));
    }
    // SAFETY: as above.
    let bytes = unsafe { bytes_in(rgba, needed as u64, "rgba") }?;
    let mut packed = Vec::with_capacity(row * h as usize);
    for y in 0..h as usize {
        packed.extend_from_slice(&bytes[y * stride..y * stride + row]);
    }
    Ok(Some((rect.map(|r| runtime::PixelRect { x: r.x, y: r.y, width: r.width, height: r.height }), packed)))
}

/// #99a (ABI 1.5). Command: a STEREO panel's content - a picture for the LEFT eye and one for the
/// RIGHT eye on the same rectangle, both `width` x `height` RGBA8 (as #99: sRGB colour, straight
/// alpha, rows top first, `stride` bytes a row for both, 0 = tightly packed), so that what they show
/// seems to lie in front of or behind the panel's surface (the application makes them differ).
/// Each eye is given whole, as a dirty rectangle (`*_dirty`; its pixels hold just it, and only it
/// is uploaded), or not at all (`left`/`right` null with length 0: that eye's picture stays). A
/// panel that did not show stereo pictures of this size gets new ones, transparent where nothing
/// was given. #99 (one picture) makes the panel mono again. The pixels are copied before the call
/// returns.
///
/// # Safety
///
/// `s` live; each dirty rectangle null or readable; `left` has `left_len` readable bytes and
/// `right` has `right_len` (or null with 0).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn cbhmd_panel_pixels_stereo_set(
    s: *mut CbhmdSession,
    panel: u64,
    width: u32,
    height: u32,
    left_dirty: *const PixelRect,
    left: *const u8,
    left_len: u64,
    right_dirty: *const PixelRect,
    right: *const u8,
    right_len: u64,
    stride: u32,
) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(panel), HandleKind::Panel)?;
        if !(1..=MAX_PANEL_SIDE).contains(&width) || !(1..=MAX_PANEL_SIDE).contains(&height) {
            return Err(Fail::arg(format!("a stereo panel's pictures of {width} x {height}: each side must be 1..={MAX_PANEL_SIDE} pixels")));
        }
        // SAFETY: as above.
        let left = unsafe { eye_pixels_in("left", width, height, left_dirty, left, left_len, stride) }?;
        // SAFETY: as above.
        let right = unsafe { eye_pixels_in("right", width, height, right_dirty, right, right_len, stride) }?;
        if left.is_none() && right.is_none() {
            return Err(Fail::arg("a stereo panel's pictures: neither eye is given"));
        }
        session.command(codebrix_hmd_session::Command::PanelPixelsStereo { handle: handle(panel), width, height, left, right })?;
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Headless (#122)
// ---------------------------------------------------------------------------------------

fn scripted_hand(h: &ScriptedHand) -> Result<runtime::offscreen::ScriptedHand, Fail> {
    finite(&[h.trigger, h.grip, h.thumbstick.x, h.thumbstick.y, h.trackpad.x, h.trackpad.y, h.ghost_fade], "a scripted hand")?;
    let status = match h.status {
        0 => HandStatus::Absent,
        1 => HandStatus::Calibrating,
        2 => HandStatus::Parked,
        3 => HandStatus::Ready,
        v => return Err(Fail::arg(format!("hand status {v} must be 0 (absent), 1 (calibrating), 2 (parked) or 3 (ready)"))),
    };
    let refuse = if h.refuse_tap_len > 0 {
        let n = (h.refuse_tap_len as usize).min(REFUSE_TAP_TEXT);
        Some(std::str::from_utf8(&h.refuse_tap[..n]).map_err(|_| Fail::arg("refuse_tap is not UTF-8"))?.to_string())
    } else {
        None
    };
    let clamp = |v: types::Vec2| GVec2::new(v.x.clamp(-1.0, 1.0), v.y.clamp(-1.0, 1.0));
    Ok(runtime::offscreen::ScriptedHand {
        status,
        pose_room: (h.flags & 1 != 0).then(|| pose_in(&h.pose_room)),
        position_tracked: h.flags & 2 != 0,
        trigger: h.trigger.clamp(0.0, 1.0),
        grip: h.grip.clamp(0.0, 1.0),
        thumbstick: clamp(h.thumbstick),
        trackpad: (h.flags & 64 != 0).then(|| clamp(h.trackpad)),
        buttons: codebrix_hmd_session::frame::button_set(h.buttons),
        tap_ready: h.flags & 4 != 0,
        ghost: (h.flags & 8 != 0).then(|| (pose_in(&h.ghost_pose), h.ghost_fade.clamp(0.0, 1.0))),
        refuse_tap: refuse,
        silent: h.flags & 16 != 0,
        battery_percent: (h.flags & 32 != 0).then(|| h.battery_percent.min(100) as u8),
    })
}

/// #122. One simulated frame of a headless session: applies the scripted head and
/// controllers, runs the frame (commands, the runtime's input processing and interface,
/// update, rendering when the session has a GPU) and copies its snapshot (`out` null: not
/// copied). The scripted hand's flags and the frame's flags are listed with
/// `CbhmdScriptedHand` and `CbhmdScriptedFrame` in the header.
///
/// # Safety
///
/// `s` live; `f` with its `size` set; `out` null or with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_headless_step(s: *mut CbhmdSession, f: *const ScriptedFrame, out: *mut Frame) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let f = unsafe { read_in(f, "the scripted frame") }?;
        finite(&[f.teleport_x, f.teleport_z, f.teleport_heading], "the scripted frame")?;
        let scripted = runtime::offscreen::ScriptedFrame {
            head_room: pose_in(&f.head_room),
            head_position_tracked: f.flags & 1 != 0,
            hands: [scripted_hand(&f.hands[0])?, scripted_hand(&f.hands[1])?],
            recentre: f.flags & 2 != 0,
            volume: f.volume.signum(),
            teleport: (f.flags & 4 != 0).then(|| (GVec3::new(f.teleport_x, 0.0, f.teleport_z), f.teleport_heading)),
            worn: (f.flags & 8 != 0).then_some(f.flags & 16 != 0),
        };
        let snapshot = session.step(&scripted)?;
        if !out.is_null() {
            // SAFETY: as above.
            unsafe { write_out(out, &frame_out(&snapshot), "frame") }?;
        }
        Ok(status::OK)
    })
}

#[cfg(test)]
mod tests;
