//! The C interface's structs, exactly as `include/codebrix_hmd.h` declares them.
//!
//! Rules: `#[repr(C)]`, x86-64 little-endian, natural
//! alignment with every padding byte written out as a field; `u8` for booleans; no pointers
//! inside a struct except the documented input-only ones. Every struct whose layout may grow
//! starts with `size` (the size the caller knows): the library reads only that many bytes of
//! an input struct and takes zero for the rest; it writes at most that many bytes of an
//! output struct. The sizes and field offsets are pinned three times over: by the tests at
//! the end of this file, by `_Static_assert`s in the header (compiled by the build's gate),
//! and by the managed side's layout test.

#![allow(missing_docs)] // Every field is documented in include/codebrix_hmd.h.

use std::ffi::c_void;

/// `CbhmdVec2`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

/// `CbhmdVec3`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// `CbhmdVec4` (also quaternions: x, y, z, w).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

/// `CbhmdPose`: a unit quaternion and a position (28 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pose {
    pub orientation: Vec4,
    pub position: Vec3,
}

/// `CbhmdPixelRect`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// `CbhmdSessionOptions` (input; 144 bytes, 136 before ABI 1.6, 128 before ABI 1.5, 120 before ABI 1.4).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SessionOptions {
    pub size: u32,
    pub render_scale_mode: u32,
    pub render_scale: f32,
    pub dyn_min: f32,
    pub dyn_max: f32,
    pub dyn_start: f32,
    pub dyn_target_ms: f32,
    pub reproject: u8,
    pub recentre_on_put_on: u8,
    pub position_tracking: u8,
    pub controllers: u8,
    /// Not read since ABI 1.6: the controllers' LEDs are tracked exactly when `controller_use` is
    /// 0 (tracked) and position tracking is on.
    pub controller_positions: u8,
    pub tap_heading_from_cameras: u8,
    /// Not read since ABI 1.6: whenever the cameras judge menu taps the ghosts are drawn.
    pub ghost_controllers: u8,
    pub hold_to_straighten: u8,
    pub straighten_on_return: u8,
    pub multiview: u8,
    pub msaa: u8,
    pub max_anisotropy: u8,
    pub distortion: u32,
    pub late_latch_ms: f32,
    pub eye_separation_mode: u32,
    pub eye_separation_mm: f32,
    pub calibrated_eye_height: f32,
    pub display_width: u32,
    pub display_height: u32,
    pub display_hz: f32,
    pub queue_bytes: u64,
    pub output_folder: *const u8,
    pub output_folder_len: u32,
    pub pad1: u32,
    pub record_name: *const u8,
    pub record_name_len: u32,
    pub record_minutes: f32,
    pub record_room_every: u32,
    pub pad2: u32,
    /// ABI 1.4: open with the loading display up (null: no).
    pub loading_at_start: *const crate::loading_api::LoadingOptions,
    /// ABI 1.5: the font of the library's own text from the first frame (a font handle of
    /// `cbhmd_font_create`; 0: the built-in dot font until `cbhmd_interface_font_set`).
    pub interface_font: u64,
    /// ABI 1.6: what the application uses the controllers for: 0 TRACKED (aligned by a menu tap
    /// with the ghosts always shown; the default), 1 INPUTS ONLY (no alignment, no pose, nothing
    /// drawn; buttons and sticks from the moment they connect).
    pub controller_use: u32,
    pub pad3: u32,
}

/// `CbhmdHeadlessOptions` (input; 40 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct HeadlessOptions {
    pub size: u32,
    pub gpu: u8,
    pub gpu_timing: u8,
    pub pad: [u8; 2],
    pub eye_width: u32,
    pub eye_height: u32,
    pub render_scale: f32,
    pub frame_rate: f32,
    pub optics: u32,
    pub pad2: u32,
    pub base: *const SessionOptions,
}

/// `CbhmdSessionInfo` (output; 288 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SessionInfo {
    pub size: u32,
    pub headset_name: [u8; 64],
    pub profile_name: [u8; 64],
    pub gpu_name: [u8; 128],
    pub display_width: u32,
    pub display_height: u32,
    pub display_hz: f32,
    pub eye_texture_width: u32,
    pub eye_texture_height: u32,
    pub multiview: u8,
    pub headless: u8,
    pub pad: [u8; 2],
    pub abi_version: u32,
}

/// `CbhmdRuntimeSettings` (input and output; 52 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RuntimeSettings {
    pub size: u32,
    pub eye_separation_mode: u32,
    pub eye_separation_mm: f32,
    pub render_scale_mode: u32,
    pub render_scale: f32,
    pub dyn_min: f32,
    pub dyn_max: f32,
    pub dyn_start: f32,
    pub dyn_target_ms: f32,
    pub late_latch_ms: f32,
    pub distortion: u32,
    pub reproject: u8,
    pub recentre_on_put_on: u8,
    pub hold_to_straighten: u8,
    pub straighten_on_return: u8,
    pub multiview: u8,
    pub pad: [u8; 3],
}

/// `CbhmdHand` (part of the frame; 100 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hand {
    pub status: u32,
    pub flags: u32,
    pub pose_room: Pose,
    pub pose_world: Pose,
    pub trigger: f32,
    pub grip: f32,
    pub thumbstick: Vec2,
    pub trackpad: Vec2,
    pub buttons: u32,
    pub menu_hold_progress: f32,
    pub battery_percent: i32,
}

/// `CbhmdFrame` (output; 360 bytes, 352 before ABI 1.8).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Frame {
    pub size: u32,
    pub flags: u32,
    pub frame: u64,
    pub time: f64,
    pub dt: f32,
    pub render_scale: f32,
    pub head_room: Pose,
    pub head_world: Pose,
    pub hands: [Hand; 2],
    pub lens_separation_mm: f32,
    pub eye_separation_mm: f32,
    pub playspace_yaw: f32,
    pub playspace_offset: Vec3,
    pub eye_height: f32,
    pub loco_moved: Vec3,
    pub loco_turned: f32,
    pub loco_speed_fraction: f32,
    pub menu_highlighted: i32,
    pub events_pending: u32,
    pub render_width: u32,
    pub render_height: u32,
    /// ABI 1.8: the play space's altitude (its floor above the world floor), metres.
    pub altitude: f32,
    pub pad: u32,
}

/// The size of an event's text buffer.
pub const EVENT_TEXT: usize = 256;

/// `CbhmdEvent` (output; 312 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Event {
    pub kind: u32,
    pub hand: i32,
    pub handle: u64,
    pub frame: u64,
    pub time: f64,
    pub i0: i32,
    pub i1: i32,
    pub f0: f32,
    pub f1: f32,
    pub text_len: u32,
    pub text: [u8; EVENT_TEXT],
    pub pad: u32,
}

/// `CbhmdStatistics` (output; 272 bytes, 248 before ABI 1.4, 216 before ABI 1.3).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Statistics {
    pub size: u32,
    pub pad: u32,
    pub frames: u64,
    /// FRAMES presented at least one refresh late (the present interval above 1.5 refresh
    /// periods; live sessions, from the 91st frame on), not refreshes missed: a frame several
    /// refreshes late counts once.
    pub missed_frames: u64,
    pub gpu_ms_last: f32,
    pub gpu_ms_mean: f32,
    pub gpu_ms_max: f32,
    pub render_scale: f32,
    pub render_scale_lowest: f32,
    pub cpu_apply_ms: f32,
    pub cpu_update_ms: f32,
    pub cpu_record_ms: f32,
    pub pass_ms: [f32; 8],
    pub commands_applied: u32,
    pub batches_waiting: u32,
    pub queue_bytes_used: u64,
    pub upload_bytes_last_second: u64,
    pub models_instances: u32,
    pub models_drawn: u32,
    pub models_culled: u32,
    pub models_too_far: u32,
    pub models_lod_near: u32,
    pub models_lod_far: u32,
    pub models_animated: u32,
    pub models_draw_calls_per_eye: u32,
    pub models_triangles_per_eye: u64,
    pub models_cpu_prepare_ms: f32,
    pub models_cpu_record_ms: f32,
    pub panels_count: u32,
    pub pad2: u32,
    pub panels_texture_bytes: u64,
    pub drawings_rendered: u32,
    pub drawings_gpu_ms: f32,
    pub water_captures: u32,
    pub water_surfaces: u32,
    pub water_vertices: u64,
    pub water_capture_width: u32,
    pub water_capture_height: u32,
    pub water_local_lights: u32,
    pub pad3: u32,
    pub drawings_count: u32,
    pub drawings_attached: u32,
    pub drawings_cpu_ms: f32,
    pub pad4: u32,
    pub drawings_redraws_total: u64,
    pub drawings_texture_bytes: u64,
    /// ABI 1.4: of `missed_frames`, the late frames while the loading display was up.
    pub missed_frames_loading: u64,
    /// ABI 1.4: the loading state's phase now (0 idle .. 4 fading out).
    pub loading_phase: u32,
    /// ABI 1.4: bit 0 `pass_ms` measured; bit 1 the eyes were ONE pass (multiview): `pass_ms[0]`
    /// is both eyes, `pass_ms[1]` is 0.
    pub pass_flags: u32,
    /// ABI 1.4: the frame `pass_ms` were measured in (they come back a few frames late).
    pub pass_frame: u64,
}

/// `CbhmdLocomotion` (input; 36 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Locomotion {
    pub size: u32,
    pub enabled: u8,
    pub vignette: u8,
    pub move_hand: u8,
    pub turn_hand: u8,
    pub speed: f32,
    pub snap_angle: f32,
    pub snap_dead_time: f32,
    pub snap_repeat: f32,
    pub deadzone: f32,
    pub snap_threshold: f32,
    pub snap_rearm: f32,
}

/// `CbhmdWalkArea` (input; 40 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WalkArea {
    pub size: u32,
    pub bounds_kind: u32,
    pub bounds_size: f32,
    pub body_radius: f32,
    pub collider_count: u32,
    pub grid_columns: u32,
    pub grid_rows: u32,
    pub grid_origin_x: f32,
    pub grid_origin_z: f32,
    pub grid_cell: f32,
}

/// `CbhmdActivation` (input; 8 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Activation {
    pub size: u32,
    pub show_controllers: u8,
    pub show_ghosts: u8,
    pub show_prompts: u8,
    pub show_pointer_rays: u8,
}

/// `CbhmdMenuEntry` (input; 12 bytes; no size field: an array element).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MenuEntry {
    pub id: i32,
    pub label_offset: u32,
    pub label_len: u32,
}

/// `CbhmdPanelPlacement` (input; 56 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PanelPlacement {
    pub size: u32,
    pub anchor: u32,
    pub pose: Pose,
    pub extent: Vec2,
    pub layer: u32,
    pub follow_slack: f32,
    pub follow_turn_rate: f32,
}

/// The size of a scripted refusal hint's buffer.
pub const REFUSE_TAP_TEXT: usize = 64;

/// `CbhmdScriptedHand` (part of the scripted frame; 168 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ScriptedHand {
    pub status: u32,
    pub flags: u32,
    pub pose_room: Pose,
    pub trigger: f32,
    pub grip: f32,
    pub thumbstick: Vec2,
    pub trackpad: Vec2,
    pub buttons: u32,
    pub ghost_pose: Pose,
    pub ghost_fade: f32,
    pub battery_percent: u32,
    pub refuse_tap_len: u32,
    pub refuse_tap: [u8; REFUSE_TAP_TEXT],
}

/// `CbhmdScriptedFrame` (input; 392 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ScriptedFrame {
    pub size: u32,
    pub flags: u32,
    pub head_room: Pose,
    pub volume: i32,
    pub teleport_x: f32,
    pub teleport_z: f32,
    pub teleport_heading: f32,
    pub pad: u32,
    pub hands: [ScriptedHand; 2],
}

/// Plain-old-data structs that may be zero-filled: what the library takes for the fields
/// of an input struct beyond the `size` its caller knows.
///
/// # Safety
///
/// Implemented only for the `#[repr(C)]` structs above, for which every bit pattern of
/// zeros is a valid value (numbers, byte arrays and nullable raw pointers).
pub unsafe trait Zeroable: Copy {
    /// All zeros.
    fn zeroed() -> Self {
        // SAFETY: the trait's contract.
        unsafe { std::mem::zeroed() }
    }
}

// SAFETY: numbers, byte arrays and raw pointers only.
unsafe impl Zeroable for SessionOptions {}
// SAFETY: as above.
unsafe impl Zeroable for HeadlessOptions {}
// SAFETY: as above.
unsafe impl Zeroable for SessionInfo {}
// SAFETY: as above.
unsafe impl Zeroable for RuntimeSettings {}
// SAFETY: as above.
unsafe impl Zeroable for Frame {}
// SAFETY: as above.
unsafe impl Zeroable for Statistics {}
// SAFETY: as above.
unsafe impl Zeroable for Locomotion {}
// SAFETY: as above.
unsafe impl Zeroable for WalkArea {}
// SAFETY: as above.
unsafe impl Zeroable for Activation {}
// SAFETY: as above.
unsafe impl Zeroable for PanelPlacement {}
// SAFETY: as above.
unsafe impl Zeroable for ScriptedFrame {}
// SAFETY: as above.
unsafe impl Zeroable for Event {}

/// An untyped pointer, for documentation only.
pub type Bytes = *const c_void;

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    /// The layouts the header and the managed side declare. A change here is an ABI change:
    /// the header's `_Static_assert`s and the managed layout test change with it.
    #[test]
    fn struct_layouts_match_the_header() {
        assert_eq!(size_of::<Pose>(), 28);
        assert_eq!(size_of::<SessionOptions>(), 144);
        assert_eq!(offset_of!(SessionOptions, controller_use), 136);
        assert_eq!(offset_of!(SessionOptions, interface_font), 128);
        assert_eq!(offset_of!(SessionOptions, loading_at_start), 120);
        assert_eq!(offset_of!(SessionOptions, reproject), 28);
        assert_eq!(offset_of!(SessionOptions, distortion), 40);
        assert_eq!(offset_of!(SessionOptions, display_hz), 68);
        assert_eq!(offset_of!(SessionOptions, queue_bytes), 72);
        assert_eq!(offset_of!(SessionOptions, output_folder), 80);
        assert_eq!(offset_of!(SessionOptions, record_name), 96);
        assert_eq!(offset_of!(SessionOptions, record_room_every), 112);
        assert_eq!(size_of::<HeadlessOptions>(), 40);
        assert_eq!(offset_of!(HeadlessOptions, eye_width), 8);
        assert_eq!(offset_of!(HeadlessOptions, optics), 24);
        assert_eq!(offset_of!(HeadlessOptions, base), 32);
        assert_eq!(size_of::<SessionInfo>(), 288);
        assert_eq!(offset_of!(SessionInfo, gpu_name), 132);
        assert_eq!(offset_of!(SessionInfo, display_width), 260);
        assert_eq!(offset_of!(SessionInfo, multiview), 280);
        assert_eq!(offset_of!(SessionInfo, abi_version), 284);
        assert_eq!(size_of::<RuntimeSettings>(), 52);
        assert_eq!(offset_of!(RuntimeSettings, multiview), 48);
        assert_eq!(offset_of!(RuntimeSettings, distortion), 40);
        assert_eq!(offset_of!(RuntimeSettings, reproject), 44);
        assert_eq!(size_of::<Hand>(), 100);
        assert_eq!(offset_of!(Hand, pose_world), 36);
        assert_eq!(offset_of!(Hand, trigger), 64);
        assert_eq!(offset_of!(Hand, buttons), 88);
        assert_eq!(offset_of!(Hand, battery_percent), 96);
        assert_eq!(size_of::<Frame>(), 360);
        assert_eq!(offset_of!(Frame, altitude), 352);
        assert_eq!(offset_of!(Frame, frame), 8);
        assert_eq!(offset_of!(Frame, time), 16);
        assert_eq!(offset_of!(Frame, head_room), 32);
        assert_eq!(offset_of!(Frame, head_world), 60);
        assert_eq!(offset_of!(Frame, hands), 88);
        assert_eq!(offset_of!(Frame, lens_separation_mm), 288);
        assert_eq!(offset_of!(Frame, playspace_offset), 300);
        assert_eq!(offset_of!(Frame, loco_moved), 316);
        assert_eq!(offset_of!(Frame, menu_highlighted), 336);
        assert_eq!(offset_of!(Frame, render_height), 348);
        assert_eq!(size_of::<Event>(), 312);
        assert_eq!(offset_of!(Event, time), 24);
        assert_eq!(offset_of!(Event, text_len), 48);
        assert_eq!(offset_of!(Event, text), 52);
        assert_eq!(offset_of!(Statistics, pass_ms), 56);
        assert_eq!(offset_of!(Statistics, commands_applied), 88);
        assert_eq!(offset_of!(Statistics, queue_bytes_used), 96);
        assert_eq!(offset_of!(Statistics, models_triangles_per_eye), 144);
        assert_eq!(offset_of!(Statistics, panels_count), 160);
        assert_eq!(offset_of!(Statistics, panels_texture_bytes), 168);
        assert_eq!(offset_of!(Statistics, water_vertices), 192);
        assert_eq!(offset_of!(Statistics, water_capture_width), 200);
        assert_eq!(offset_of!(Statistics, water_local_lights), 208);
        assert_eq!(size_of::<Statistics>(), 272);
        assert_eq!(offset_of!(Statistics, missed_frames_loading), 248);
        assert_eq!(offset_of!(Statistics, loading_phase), 256);
        assert_eq!(offset_of!(Statistics, pass_flags), 260);
        assert_eq!(offset_of!(Statistics, pass_frame), 264);
        assert_eq!(offset_of!(Statistics, drawings_count), 216);
        assert_eq!(offset_of!(Statistics, drawings_redraws_total), 232);
        assert_eq!(size_of::<Locomotion>(), 36);
        assert_eq!(offset_of!(Locomotion, speed), 8);
        assert_eq!(size_of::<WalkArea>(), 40);
        assert_eq!(offset_of!(WalkArea, grid_cell), 36);
        assert_eq!(size_of::<Activation>(), 8);
        assert_eq!(size_of::<MenuEntry>(), 12);
        assert_eq!(size_of::<PanelPlacement>(), 56);
        assert_eq!(offset_of!(PanelPlacement, extent), 36);
        assert_eq!(offset_of!(PanelPlacement, layer), 44);
        assert_eq!(size_of::<ScriptedHand>(), 168);
        assert_eq!(offset_of!(ScriptedHand, trigger), 36);
        assert_eq!(offset_of!(ScriptedHand, buttons), 60);
        assert_eq!(offset_of!(ScriptedHand, ghost_pose), 64);
        assert_eq!(offset_of!(ScriptedHand, refuse_tap_len), 100);
        assert_eq!(offset_of!(ScriptedHand, refuse_tap), 104);
        assert_eq!(size_of::<ScriptedFrame>(), 392);
        assert_eq!(offset_of!(ScriptedFrame, volume), 36);
        assert_eq!(offset_of!(ScriptedFrame, hands), 56);
    }
}
