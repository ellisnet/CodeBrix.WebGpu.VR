//! The C interface's structs of fonts and text, textures, meshes and materials, models,
//! instances, levels of detail, animation and the scene's look (ABI 1.1), exactly as
//! `include/codebrix_hmd.h` declares them. The same rules as [`crate::types`]: `#[repr(C)]`,
//! natural alignment with every padding byte written out, `u8` booleans, `size` first in every
//! struct that may grow. The layouts are pinned by the tests at the end of this file, the
//! header's `_Static_assert`s and the managed side's layout test.

#![allow(missing_docs)] // Every field is documented in include/codebrix_hmd.h.

use crate::types::{Vec2, Vec3, Vec4, Zeroable};

/// `CbhmdMat4`: 16 floats in System.Numerics memory order (M11, M12, ..., M44), which is
/// glam's column-major order for the same transform.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4 {
    pub m: [f32; 16],
}

/// `CbhmdMat3x2`: System.Numerics Matrix3x2 order (M11, M12, M21, M22, M31, M32).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Mat3x2 {
    pub m: [f32; 6],
}

/// `CbhmdNodeTransform` (40 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NodeTransform {
    pub translation: Vec3,
    pub rotation: Vec4,
    pub scale: Vec3,
}

/// `CbhmdSampler` (24 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sampler {
    pub address_u: u32,
    pub address_v: u32,
    pub mag_filter: u32,
    pub min_filter: u32,
    pub mipmap_filter: u32,
    pub max_anisotropy: f32,
}

/// `CbhmdImageDesc` (input; 28 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ImageDesc {
    pub size: u32,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: u32,
    pub color_space: u32,
    pub mipmaps: u8,
    pub premultiply: u8,
    pub pad: [u8; 2],
}

/// `CbhmdFontVariation` (8 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FontVariation {
    pub tag: u32,
    pub value: f32,
}

/// `CbhmdFontInfo` (output; 20 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FontInfo {
    pub size: u32,
    pub units_per_em: f32,
    pub glyph_count: u32,
    pub axis_count: u32,
    pub named_instance_count: u32,
}

/// `CbhmdFontMetrics` (output; 32 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FontMetrics {
    pub size: u32,
    pub em_size: f32,
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
    pub line_height: f32,
    pub cap_height: f32,
    pub x_height: f32,
}

/// `CbhmdGlyphInfo` (16 bytes): one character of a text.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GlyphInfo {
    pub text_index: u32,
    pub codepoint: u32,
    pub glyph: i32,
    pub advance: f32,
}

/// `CbhmdShaping` (input; 12 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shaping {
    pub size: u32,
    pub letter_spacing: f32,
    pub kerning: u8,
    pub pad: [u8; 3],
}

/// `CbhmdShapedGlyph` (24 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ShapedGlyph {
    pub glyph: u32,
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    pub text_index: u32,
    pub missing: u8,
    pub pad: [u8; 3],
}

/// `CbhmdTextMetrics` (output; 44 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TextMetrics {
    pub size: u32,
    pub em_size: f32,
    pub width: f32,
    pub height: f32,
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
    pub line_height: f32,
    pub line_count: u32,
    pub glyph_count: u32,
    pub right_to_left: u8,
    pub pad: [u8; 3],
}

/// `CbhmdParagraphOptions` (input; 28 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParagraphOptions {
    pub size: u32,
    pub width: f32,
    pub align: u32,
    pub max_lines: i32,
    pub max_height: f32,
    pub letter_spacing: f32,
    pub break_anywhere: u8,
    pub kerning: u8,
    pub pad: [u8; 2],
}

/// `CbhmdParagraphGlyph` (28 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParagraphGlyph {
    pub glyph: u32,
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    pub text_index: u32,
    pub line: u32,
    pub missing: u8,
    pub pad: [u8; 3],
}

/// `CbhmdParagraphLine` (40 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParagraphLine {
    pub text_start: u32,
    pub text_end: u32,
    pub next_start: u32,
    pub width: f32,
    pub x: f32,
    pub baseline: f32,
    pub first_glyph: u32,
    pub glyph_count: u32,
    pub end_kind: u32,
    pub right_to_left: u8,
    pub pad: [u8; 3],
}

/// `CbhmdParagraphInfo` (output; 48 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParagraphInfo {
    pub size: u32,
    pub em_size: f32,
    pub box_width: f32,
    pub glyph_count: u32,
    pub line_count: u32,
    pub content_width: f32,
    pub height: f32,
    pub ascent: f32,
    pub descent: f32,
    pub line_height: f32,
    pub truncated: u8,
    pub pad: [u8; 3],
    pub text_end: u32,
}

/// `CbhmdOutlineCommand` (28 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OutlineCommand {
    pub kind: u32,
    pub point: Vec2,
    pub control1: Vec2,
    pub control2: Vec2,
}

/// `CbhmdTextTextureOptions` (input; 28 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TextTextureOptions {
    pub size: u32,
    pub color: Vec4,
    pub padding: u32,
    pub premultiplied: u8,
    pub mipmaps: u8,
    pub srgb: u8,
    pub pad: u8,
}

/// `CbhmdTextTextureInfo` (output; 20 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TextTextureInfo {
    pub size: u32,
    pub width: u32,
    pub height: u32,
    pub origin: Vec2,
}

/// `CbhmdTextPanel` (input; 80 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TextPanel {
    pub size: u32,
    pub pad0: u32,
    pub font: u64,
    pub letter_height_px: f32,
    pub color: Vec4,
    pub plate_color: Vec4,
    pub corner_radius_px: f32,
    pub padding_px: f32,
    pub align: u32,
    pub line_spacing: f32,
    pub flash_rate_hz: f32,
    pub fixed_width_px: u32,
    pub fixed_height_px: u32,
}

/// `CbhmdModelOptions` (input; 24 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ModelOptions {
    pub size: u32,
    pub upload_pause_ms: u32,
    pub upload_bytes_per_step: u64,
    pub max_anisotropy: u32,
    pub pad: u32,
}

/// `CbhmdInstanceLook` (32 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct InstanceLook {
    pub tint: Vec3,
    pub alpha: f32,
    pub emissive_strength: f32,
    pub highlight: Vec3,
}

/// `CbhmdAnimCommand` (input; 52 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AnimCommand {
    pub size: u32,
    pub op: u32,
    pub state_id: u32,
    pub clip: i32,
    pub loop_mode: u32,
    pub speed: f32,
    pub start_time: f32,
    pub layer: i32,
    pub fade_duration: f32,
    pub weight: f32,
    pub set_mask: u32,
    pub time: f32,
    pub paused: u8,
    pub stop_when_zero: u8,
    pub pad: [u8; 2],
}

/// `CbhmdAnimState` (36 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AnimState {
    pub state_id: u32,
    pub clip: i32,
    pub layer: i32,
    pub flags: u32,
    pub time: f32,
    pub normalized_time: f32,
    pub weight: f32,
    pub speed: f32,
    pub loop_count: u32,
}

/// `CbhmdLitMaterial` (input; 104 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LitMaterial {
    pub size: u32,
    pub pad0: u32,
    pub base_color_texture: u64,
    pub base_color: Vec4,
    pub sampler: Sampler,
    pub shininess: f32,
    pub specular_strength: f32,
    pub alpha_cutoff: f32,
    pub alpha_mode: u32,
    pub texture_transform: Mat3x2,
    pub unlit: u8,
    pub double_sided: u8,
    pub has_sampler: u8,
    pub pad1: u8,
    pub pad2: u32,
}

/// `CbhmdDirectionalLight` (28 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DirectionalLight {
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f32,
}

/// `CbhmdLighting` (input; 336 bytes; 296 before ABI 1.2, still accepted).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Lighting {
    pub size: u32,
    pub light_direction: Vec3,
    pub light_color: Vec4,
    pub light_intensity: f32,
    pub ambient_color: Vec3,
    pub ambient_ground_color: Vec3,
    pub exposure: f32,
    pub has_ground_color: u8,
    pub pad: [u8; 3],
    pub additional_count: u32,
    pub additional: [DirectionalLight; 8],
    pub ambient_mode: u32,
    pub environment_intensity: f32,
    pub environment: u64,
    pub environment_rotation: f32,
    pub pad2: u32,
    pub ambient_up: Vec3,
    pub pad3: u32,
}

/// `CbhmdSky` (input; 56 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sky {
    pub size: u32,
    pub mode: u32,
    pub zenith: Vec3,
    pub blur: f32,
    pub intensity: f32,
    pub rotation: f32,
    pub environment: u64,
    pub horizon: Vec3,
    pub has_horizon: u8,
    pub sun_disc: u8,
    pub pad: [u8; 2],
}

/// `CbhmdFog` (input; 28 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Fog {
    pub enabled: u8,
    pub pad: [u8; 3],
    pub color: Vec3,
    pub start: f32,
    pub end: f32,
    pub max_amount: f32,
}

/// `CbhmdGroundMaterial` (40 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GroundMaterial {
    pub base_color: u64,
    pub normal: u64,
    pub arm: u64,
    pub tint: Vec3,
    pub tile_size: f32,
}

/// `CbhmdGround` (input; 112 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Ground {
    pub size: u32,
    pub patch_size: f32,
    pub center: Vec2,
    pub side: f32,
    pub height: f32,
    pub primary: GroundMaterial,
    pub secondary: GroundMaterial,
    pub has_secondary: u8,
    pub pad: [u8; 7],
}

/// `CbhmdQuality` (input; 24 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Quality {
    pub size: u32,
    pub draw_distance: f32,
    pub animation_distance: f32,
    pub lod_distance_scale: f32,
    pub normal_maps: u8,
    pub specular: u8,
    pub depth_prepass: u8,
    pub frustum_culling: u8,
    pub two_pass_double_sided: u8,
    pub sort_blended_by_current_pose: u8,
    pub hidden_area_mask: u8,
    pub pad: u8,
}

// SAFETY: numbers and byte arrays only.
unsafe impl Zeroable for ImageDesc {}
// SAFETY: as above.
unsafe impl Zeroable for FontInfo {}
// SAFETY: as above.
unsafe impl Zeroable for FontMetrics {}
// SAFETY: as above.
unsafe impl Zeroable for Shaping {}
// SAFETY: as above.
unsafe impl Zeroable for TextMetrics {}
// SAFETY: as above.
unsafe impl Zeroable for ParagraphOptions {}
// SAFETY: as above.
unsafe impl Zeroable for ParagraphInfo {}
// SAFETY: as above.
unsafe impl Zeroable for TextTextureOptions {}
// SAFETY: as above.
unsafe impl Zeroable for TextTextureInfo {}
// SAFETY: as above.
unsafe impl Zeroable for TextPanel {}
// SAFETY: as above.
unsafe impl Zeroable for ModelOptions {}
// SAFETY: as above.
unsafe impl Zeroable for AnimCommand {}
// SAFETY: as above.
unsafe impl Zeroable for LitMaterial {}
// SAFETY: as above.
unsafe impl Zeroable for Lighting {}
// SAFETY: as above.
unsafe impl Zeroable for Sky {}
// SAFETY: as above.
unsafe impl Zeroable for Ground {}
// SAFETY: as above.
unsafe impl Zeroable for Quality {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    /// The sizes and offsets the header's `_Static_assert`s and the managed layout test pin
    /// too: change all three together.
    #[test]
    fn scene_struct_layouts_match_the_header() {
        assert_eq!(size_of::<Mat4>(), 64);
        assert_eq!(size_of::<Mat3x2>(), 24);
        assert_eq!(size_of::<NodeTransform>(), 40);
        assert_eq!(offset_of!(NodeTransform, scale), 28);
        assert_eq!(size_of::<Sampler>(), 24);
        assert_eq!(size_of::<ImageDesc>(), 28);
        assert_eq!(offset_of!(ImageDesc, mipmaps), 24);
        assert_eq!(size_of::<FontVariation>(), 8);
        assert_eq!(size_of::<FontInfo>(), 20);
        assert_eq!(size_of::<FontMetrics>(), 32);
        assert_eq!(size_of::<GlyphInfo>(), 16);
        assert_eq!(size_of::<Shaping>(), 12);
        assert_eq!(size_of::<ShapedGlyph>(), 24);
        assert_eq!(size_of::<TextMetrics>(), 44);
        assert_eq!(offset_of!(TextMetrics, right_to_left), 40);
        assert_eq!(size_of::<ParagraphOptions>(), 28);
        assert_eq!(offset_of!(ParagraphOptions, break_anywhere), 24);
        assert_eq!(size_of::<ParagraphGlyph>(), 28);
        assert_eq!(size_of::<ParagraphLine>(), 40);
        assert_eq!(offset_of!(ParagraphLine, end_kind), 32);
        assert_eq!(size_of::<ParagraphInfo>(), 48);
        assert_eq!(offset_of!(ParagraphInfo, truncated), 40);
        assert_eq!(offset_of!(ParagraphInfo, text_end), 44);
        assert_eq!(size_of::<OutlineCommand>(), 28);
        assert_eq!(size_of::<TextTextureOptions>(), 28);
        assert_eq!(offset_of!(TextTextureOptions, padding), 20);
        assert_eq!(size_of::<TextTextureInfo>(), 20);
        assert_eq!(size_of::<TextPanel>(), 80);
        assert_eq!(offset_of!(TextPanel, font), 8);
        assert_eq!(offset_of!(TextPanel, color), 20);
        assert_eq!(offset_of!(TextPanel, plate_color), 36);
        assert_eq!(offset_of!(TextPanel, fixed_height_px), 76);
        assert_eq!(size_of::<ModelOptions>(), 24);
        assert_eq!(offset_of!(ModelOptions, upload_bytes_per_step), 8);
        assert_eq!(size_of::<InstanceLook>(), 32);
        assert_eq!(offset_of!(InstanceLook, highlight), 20);
        assert_eq!(size_of::<AnimCommand>(), 52);
        assert_eq!(offset_of!(AnimCommand, paused), 48);
        assert_eq!(size_of::<AnimState>(), 36);
        assert_eq!(size_of::<LitMaterial>(), 104);
        assert_eq!(offset_of!(LitMaterial, base_color_texture), 8);
        assert_eq!(offset_of!(LitMaterial, base_color), 16);
        assert_eq!(offset_of!(LitMaterial, sampler), 32);
        assert_eq!(offset_of!(LitMaterial, shininess), 56);
        assert_eq!(offset_of!(LitMaterial, alpha_mode), 68);
        assert_eq!(offset_of!(LitMaterial, texture_transform), 72);
        assert_eq!(offset_of!(LitMaterial, unlit), 96);
        assert_eq!(size_of::<DirectionalLight>(), 28);
        assert_eq!(size_of::<Lighting>(), 336);
        assert_eq!(offset_of!(Lighting, ambient_up), 320);
        assert_eq!(offset_of!(Lighting, environment), 304);
        assert_eq!(offset_of!(Lighting, light_color), 16);
        assert_eq!(offset_of!(Lighting, ambient_color), 36);
        assert_eq!(offset_of!(Lighting, exposure), 60);
        assert_eq!(offset_of!(Lighting, has_ground_color), 64);
        assert_eq!(offset_of!(Lighting, additional), 72);
        assert_eq!(size_of::<Sky>(), 56);
        assert_eq!(offset_of!(Sky, environment), 32);
        assert_eq!(offset_of!(Sky, horizon), 40);
        assert_eq!(offset_of!(Sky, has_horizon), 52);
        assert_eq!(size_of::<Fog>(), 28);
        assert_eq!(size_of::<GroundMaterial>(), 40);
        assert_eq!(size_of::<Ground>(), 112);
        assert_eq!(offset_of!(Ground, primary), 24);
        assert_eq!(offset_of!(Ground, secondary), 64);
        assert_eq!(offset_of!(Ground, has_secondary), 104);
        assert_eq!(size_of::<Quality>(), 24);
    }
}
