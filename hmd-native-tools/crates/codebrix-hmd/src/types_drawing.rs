//! The structs of the 2D drawing functions added in ABI 1.3 ([`crate::drawing_api`]), exactly as
//! `include/codebrix_hmd.h` declares them (the rules of [`crate::types`] apply).

#![allow(missing_docs)] // Every field is documented in include/codebrix_hmd.h.

use crate::types::{Vec2, Zeroable};

/// `CbhmdDrawingLook` (inside `CbhmdDrawingAttach`; 64 bytes): how a drawing looks on one panel
/// (the managed `SessionRenderOptions`). Colours are RGBA8 packed R in the low byte, sRGB, straight
/// alpha.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DrawingLook {
    pub include_background: u8,
    pub effects: u8,
    pub has_line_fill: u8,
    /// The look's refraction: 0 none, else 1 + the index of the layer of the attach call's
    /// refraction description whose refraction it is.
    pub refraction_layer: u8,
    pub blend: u32,
    pub opacity: f32,
    pub paint: u32,
    pub line_width: f32,
    pub line_cap: u32,
    pub line_join: u32,
    pub line_miter_limit: f32,
    pub line_width_mode: u32,
    pub line_color: u32,
    pub line_fill: u32,
    /// The look's authored layers: a range of the attach call's name pool (names separated by NUL).
    pub authored_offset: u32,
    pub authored_len: u32,
    /// A dashed line paint: its dash offset and its pattern (a range of the attach call's dash array).
    pub line_dash_offset: f32,
    pub line_dash_first: u32,
    pub line_dash_count: u32,
}

/// `CbhmdDrawingAttach` (input; 224 bytes, 216 in ABI 1.5, 184 before): what a panel shows of drawings.
/// ABI 1.5 adds STEREO panels: `stereo` 0 mono, 1 a PAIR (`drawing`/`second` the left eye's,
/// `right`/`right_second` the right eye's), 2 a SHIFT (one drawing drawn per eye with the view
/// stepped sideways by `eye_separation` drawing units; `flags` bit 1: the default separation,
/// `viewing_distance` metres, 0 the panel's own); `flags` bit 0: a pair's right eye takes the left
/// eye's clocks; (shift) bit 2: no largest-disparity limit (only the eye-separation bound behind
/// the surface). ABI 1.6: `max_disparity_deg`, the largest disparity of any layer in degrees at
/// the viewing distance (0: the default, 2).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DrawingAttach {
    pub size: u32,
    pub width: u32,
    pub drawing: u64,
    pub second: u64,
    pub height: u32,
    pub wipe_edge: u32,
    pub wipe_progress: f32,
    pub wipe_angle: f32,
    pub wipe_center: Vec2,
    pub wipe_softness: f32,
    pub pad: u32,
    pub look: DrawingLook,
    pub second_look: DrawingLook,
    pub right: u64,
    pub right_second: u64,
    pub stereo: u32,
    pub flags: u32,
    pub eye_separation: f32,
    pub viewing_distance: f32,
    pub max_disparity_deg: f32,
    pub pad2: u32,
}

/// `CbhmdStereoState` (output; 48 bytes; the caller sets `size`): what a panel's stereo shift was
/// last drawn with (#103b). `limited` bits: 1 the largest-disparity setting, 2 the eye separation
/// behind the surface, 4 the panel's size not known when drawn; `frame` 0: not drawn yet.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StereoState {
    pub size: u32,
    pub limited: u32,
    pub frame: u64,
    pub requested: f32,
    pub applied: f32,
    pub behind_deg: f32,
    pub front_deg: f32,
    pub viewing_distance: f32,
    pub eye_separation: f32,
    pub metres_per_unit: f32,
    pub max_disparity_deg: f32,
}

/// `CbhmdDrawingClock` (input; 56 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DrawingClock {
    pub size: u32,
    pub mask: u32,
    pub time: f64,
    pub speed: f64,
    pub max_step: f64,
    pub duration: f64,
    pub frames_per_second: f64,
    pub playing: u8,
    pub looping: u8,
    pub pad: [u8; 6],
}

/// `CbhmdDrawingClockState` (output; 32 bytes). flags: 1 a playback drives it, 2 playing, 4 at
/// the end, 8 published (a frame has run since the drawing was made).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DrawingClockState {
    pub size: u32,
    pub flags: u32,
    pub time: f64,
    pub frame: u64,
    pub redraws: u64,
}

/// `CbhmdDrawingRender` (input; 24 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DrawingRender {
    pub size: u32,
    pub width: u32,
    pub height: u32,
    pub what: u32,
    pub meaning: u32,
    pub include_background: u8,
    pub safe_area_overlay: u8,
    pub debug_overlay: u8,
    pub pad: u8,
}

/// `CbhmdDrawingResource` (input; 40 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DrawingResource {
    pub size: u32,
    pub kind: u32,
    pub id: u64,
    pub flags: u32,
    pub width: u32,
    pub height: u32,
    pub svg_features: u32,
    pub lottie_max_repeater_copies: u32,
    pub lottie_draw_solid_layers: u8,
    pub pad: [u8; 3],
}

/// `CbhmdDrawingCounts` (output; 56 bytes; the caller sets `size`): the process's 2D objects held
/// natively now (#121a), for leak checks.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DrawingCounts {
    pub size: u32,
    pub pad: u32,
    pub drawings_alive: u64,
    pub bound_parts_alive: u64,
    pub bound_parts_leaked: u64,
    pub drawing_fonts: u64,
    pub resources: u64,
    pub service_gpu: u8,
    pub pad2: [u8; 7],
}

// SAFETY: plain numbers; all zeros is a valid value of each.
unsafe impl Zeroable for DrawingAttach {}
// SAFETY: as above.
unsafe impl Zeroable for DrawingCounts {}
// SAFETY: as above.
unsafe impl Zeroable for DrawingClock {}
// SAFETY: as above.
unsafe impl Zeroable for DrawingRender {}
// SAFETY: as above.
unsafe impl Zeroable for DrawingResource {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn the_drawing_structs_have_the_headers_layout() {
        assert_eq!(size_of::<DrawingLook>(), 64);
        assert_eq!(offset_of!(DrawingLook, line_dash_offset), 52);
        assert_eq!(offset_of!(DrawingLook, line_fill), 40);
        assert_eq!(offset_of!(DrawingLook, authored_offset), 44);
        assert_eq!(size_of::<DrawingAttach>(), 224);
        assert_eq!(offset_of!(DrawingAttach, max_disparity_deg), 216);
        assert_eq!(size_of::<StereoState>(), 48);
        assert_eq!(offset_of!(StereoState, requested), 16);
        assert_eq!(offset_of!(StereoState, max_disparity_deg), 44);
        assert_eq!(offset_of!(DrawingAttach, right), 184);
        assert_eq!(offset_of!(DrawingAttach, stereo), 200);
        assert_eq!(offset_of!(DrawingAttach, eye_separation), 208);
        assert_eq!(offset_of!(DrawingAttach, drawing), 8);
        assert_eq!(offset_of!(DrawingAttach, height), 24);
        assert_eq!(offset_of!(DrawingAttach, wipe_center), 40);
        assert_eq!(offset_of!(DrawingAttach, look), 56);
        assert_eq!(offset_of!(DrawingAttach, second_look), 120);
        assert_eq!(size_of::<DrawingClock>(), 56);
        assert_eq!(offset_of!(DrawingClock, playing), 48);
        assert_eq!(size_of::<DrawingClockState>(), 32);
        assert_eq!(size_of::<DrawingRender>(), 24);
        assert_eq!(size_of::<DrawingResource>(), 40);
        assert_eq!(offset_of!(DrawingResource, lottie_draw_solid_layers), 36);
        assert_eq!(size_of::<DrawingCounts>(), 56);
        assert_eq!(offset_of!(DrawingCounts, service_gpu), 48);
    }
}
