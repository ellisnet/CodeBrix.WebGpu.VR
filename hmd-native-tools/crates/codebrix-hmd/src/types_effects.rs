//! The C interface's structs added in ABI 1.2 (local lights, shadows, environments, levels of
//! detail's published state, glow layers, particle systems, water, sprite lists, ray casts),
//! exactly as `include/codebrix_hmd.h` declares them. The same rules as [`crate::types`]:
//! `#[repr(C)]`, natural alignment with every padding byte written out, `u8` booleans, `size`
//! first in every input struct that may grow. The layouts are pinned by the tests at the end of
//! this file, the header's `_Static_assert`s and the managed side's layout test.

#![allow(missing_docs)] // Every field is documented in include/codebrix_hmd.h.

use crate::types::{Vec2, Vec3, Zeroable};
use crate::types_scene::Mat3x2;

/// `CbhmdLodState` (output; 16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LodState {
    pub kind: u32,
    pub level: i32,
    pub next_level: i32,
    pub progress: f32,
}

/// `CbhmdLocalLight` (60 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LocalLight {
    pub kind: u32,
    pub position: Vec3,
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f32,
    pub range: f32,
    pub inner_angle: f32,
    pub outer_angle: f32,
    pub casts_shadows: u8,
    pub pad: [u8; 3],
}

/// `CbhmdSunShadows` (input; 60 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SunShadows {
    pub size: u32,
    pub enabled: u8,
    pub pad: [u8; 3],
    pub map_size: u32,
    pub cascades: u32,
    pub region_min: Vec3,
    pub region_max: Vec3,
    pub softness: u32,
    pub strength: f32,
    pub cascade_reach: f32,
    pub split_weight: f32,
    pub cascade_blend: f32,
}

/// `CbhmdSpotShadows` (input; 16 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpotShadows {
    pub size: u32,
    pub map_size: u32,
    pub softness: u32,
    pub strength: f32,
}

/// `CbhmdEnvironmentOptions` (input; 32 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EnvironmentOptions {
    pub size: u32,
    pub cube_size: u32,
    pub irradiance_size: u32,
    pub irradiance_source_size: u32,
    pub prefiltered_size: u32,
    pub prefiltered_mip_levels: u32,
    pub specular_sample_count: u32,
    pub max_source_width: u32,
}

/// `CbhmdProceduralSky` (input; 96 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ProceduralSky {
    pub size: u32,
    pub sun_direction: Vec3,
    pub sun_color: Vec3,
    pub sun_intensity: f32,
    pub sun_angular_radius: f32,
    pub sun_glow: f32,
    pub zenith: Vec3,
    pub horizon: Vec3,
    pub ground: Vec3,
    pub turbidity: f32,
    pub intensity: f32,
    pub up: Vec3,
}

/// `CbhmdEnvironmentInfo` (output; 24 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EnvironmentInfo {
    pub size: u32,
    pub cube_size: u32,
    pub irradiance_size: u32,
    pub prefiltered_size: u32,
    pub prefiltered_mip_levels: u32,
    pub procedural: u8,
    pub pad: [u8; 3],
}

/// `CbhmdGlow` (72 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Glow {
    pub position: Vec3,
    pub size: f32,
    pub color: Vec3,
    pub intensity: f32,
    pub has_pulse: u8,
    pub facing: u8,
    pub pad: [u8; 2],
    pub pulse_rate: f32,
    pub pulse_depth: f32,
    pub pulse_phase: f32,
    pub right: Vec3,
    pub up: Vec3,
}

/// `CbhmdParticleOptions` (input; 20 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParticleOptions {
    pub size: u32,
    pub capacity: u32,
    pub seed: u32,
    pub blend: u32,
    pub max_step: f32,
}

/// `CbhmdParticleSettings` (input; 88 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParticleSettings {
    pub size: u32,
    pub acceleration: Vec3,
    pub drag: f32,
    pub size_birth: f32,
    pub size_death: f32,
    pub color_birth: Vec3,
    pub color_death: Vec3,
    pub opacity_birth: f32,
    pub opacity_death: f32,
    pub intensity: f32,
    pub fade_out: f32,
    pub stretch_factor: f32,
    pub stretch_max: f32,
    pub has_stretch: u8,
    pub lit: u8,
    pub visible: u8,
    pub pad: u8,
    pub texture: u64,
}

/// `CbhmdParticleEmitter` (72 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParticleEmitter {
    pub shape: u32,
    pub radius: f32,
    pub half_extents: Vec3,
    pub angle: f32,
    pub position: Vec3,
    pub direction: Vec3,
    pub spread: f32,
    pub rate: f32,
    pub speed_min: f32,
    pub speed_max: f32,
    pub life_min: f32,
    pub life_max: f32,
}

/// `CbhmdEffectState` (output; 32 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EffectState {
    pub simulated_time: f64,
    pub steps_taken: u64,
    pub spawned: u32,
    pub alive_at_most: u32,
    pub last_step_count: u32,
    pub pad: u32,
}

/// `CbhmdWaveFieldOptions` (input; 44 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WaveFieldOptions {
    pub size: u32,
    pub columns: u32,
    pub rows: u32,
    pub extent: Vec2,
    pub wave_speed: f32,
    pub damping: f32,
    pub edge_kind: u32,
    pub edge_width: u32,
    pub steps_per_second: f32,
    pub max_steps_per_frame: u32,
}

/// `CbhmdWaveDisturb` (input; 88 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WaveDisturb {
    pub size: u32,
    pub op: u32,
    pub slot_or_pointer: u32,
    pub has_point: u8,
    pub has_area: u8,
    pub pad: [u8; 2],
    pub position: Vec2,
    pub radius: f32,
    pub depth: f32,
    pub strength: f32,
    pub bob: f32,
    pub bob_rate: f32,
    pub wake_radius: f32,
    pub rain_rate: f32,
    pub radius_min: f32,
    pub radius_max: f32,
    pub depth_min: f32,
    pub depth_max: f32,
    pub area_min: Vec2,
    pub area_max: Vec2,
    pub seed: u32,
}

/// `CbhmdGerstner` (24 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Gerstner {
    pub direction: f32,
    pub wavelength: f32,
    pub amplitude: f32,
    pub steepness: f32,
    pub phase: f32,
    pub speed: f32,
}

/// `CbhmdWaterSurface` (input; 192 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WaterSurface {
    pub size: u32,
    pub center: Vec3,
    pub extent: Vec2,
    pub rotation: f32,
    pub grid: u32,
    pub field: u64,
    pub field_extent: Vec2,
    pub height_scale: f32,
    pub displace: u8,
    pub has_waves: u8,
    pub screen_reflections: u8,
    pub local_light_highlights: u8,
    pub gravity: f32,
    pub detail_strength: f32,
    pub detail_wavelength: f32,
    pub detail_speed: f32,
    pub detail_seed: u32,
    pub absorption: Vec3,
    pub scattering_color: Vec3,
    pub turbidity: f32,
    pub refraction: f32,
    pub reflectivity: f32,
    pub roughness: f32,
    pub sun_glint: f32,
    pub has_caustics: u8,
    pub receives_shadows: u8,
    pub pad: [u8; 2],
    pub caustics_strength: f32,
    pub caustics_scale: f32,
    pub caustics_speed: f32,
    pub caustics_focus: f32,
    pub caustics_depth_fade: f32,
    pub soft_shore: f32,
    pub sheen_strength: f32,
    pub sheen_scale: f32,
    pub sheen_drift: f32,
    pub sheen_slope_gain: f32,
    pub sheen_height_gain: f32,
    pub mask: u64,
    pub mask_threshold: f32,
    pub flow: Vec2,
    pub pad2: u32,
}

/// `CbhmdSprite` (152 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sprite {
    pub kind: u32,
    pub pad0: u32,
    pub texture: u64,
    pub dest: [f32; 4],
    pub source: [f32; 4],
    pub points: [Vec2; 4],
    pub color: [f32; 4],
    pub thickness: f32,
    pub segments: u32,
    pub transform: Mat3x2,
    pub font: u64,
    pub text_size: f32,
    pub text_offset: u32,
    pub text_len: u32,
    pub pad1: u32,
}

/// `CbhmdRayHit` (output; 40 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RayHit {
    pub kind: u32,
    pub pad: u32,
    pub handle: u64,
    pub pixel: Vec2,
    pub point: Vec3,
    pub distance: f32,
}

// SAFETY: numbers and byte arrays only.
unsafe impl Zeroable for SunShadows {}
// SAFETY: as above.
unsafe impl Zeroable for SpotShadows {}
// SAFETY: as above.
unsafe impl Zeroable for EnvironmentOptions {}
// SAFETY: as above.
unsafe impl Zeroable for ProceduralSky {}
// SAFETY: as above.
unsafe impl Zeroable for EnvironmentInfo {}
// SAFETY: as above.
unsafe impl Zeroable for ParticleOptions {}
// SAFETY: as above.
unsafe impl Zeroable for ParticleSettings {}
// SAFETY: as above.
unsafe impl Zeroable for WaveFieldOptions {}
// SAFETY: as above.
unsafe impl Zeroable for WaveDisturb {}
// SAFETY: as above.
unsafe impl Zeroable for WaterSurface {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn the_effect_structs_have_the_header_layouts() {
        assert_eq!(size_of::<LodState>(), 16);
        assert_eq!(size_of::<LocalLight>(), 60);
        assert_eq!(offset_of!(LocalLight, intensity), 40);
        assert_eq!(offset_of!(LocalLight, casts_shadows), 56);
        assert_eq!(size_of::<SunShadows>(), 60);
        assert_eq!(offset_of!(SunShadows, region_min), 16);
        assert_eq!(offset_of!(SunShadows, softness), 40);
        assert_eq!(size_of::<SpotShadows>(), 16);
        assert_eq!(size_of::<EnvironmentOptions>(), 32);
        assert_eq!(size_of::<ProceduralSky>(), 96);
        assert_eq!(offset_of!(ProceduralSky, zenith), 40);
        assert_eq!(offset_of!(ProceduralSky, up), 84);
        assert_eq!(size_of::<EnvironmentInfo>(), 24);
        assert_eq!(size_of::<Glow>(), 72);
        assert_eq!(offset_of!(Glow, has_pulse), 32);
        assert_eq!(offset_of!(Glow, right), 48);
        assert_eq!(size_of::<ParticleOptions>(), 20);
        assert_eq!(size_of::<ParticleSettings>(), 88);
        assert_eq!(offset_of!(ParticleSettings, has_stretch), 76);
        assert_eq!(offset_of!(ParticleSettings, texture), 80);
        assert_eq!(size_of::<ParticleEmitter>(), 72);
        assert_eq!(offset_of!(ParticleEmitter, position), 24);
        assert_eq!(size_of::<EffectState>(), 32);
        assert_eq!(size_of::<WaveFieldOptions>(), 44);
        assert_eq!(size_of::<WaveDisturb>(), 88);
        assert_eq!(offset_of!(WaveDisturb, position), 16);
        assert_eq!(offset_of!(WaveDisturb, area_min), 68);
        assert_eq!(size_of::<Gerstner>(), 24);
        assert_eq!(size_of::<WaterSurface>(), 192);
        assert_eq!(offset_of!(WaterSurface, field), 32);
        assert_eq!(offset_of!(WaterSurface, displace), 52);
        assert_eq!(offset_of!(WaterSurface, absorption), 76);
        assert_eq!(offset_of!(WaterSurface, has_caustics), 120);
        assert_eq!(offset_of!(WaterSurface, mask), 168);
        assert_eq!(offset_of!(WaterSurface, flow), 180);
        assert_eq!(size_of::<Sprite>(), 152);
        assert_eq!(offset_of!(Sprite, texture), 8);
        assert_eq!(offset_of!(Sprite, points), 48);
        assert_eq!(offset_of!(Sprite, color), 80);
        assert_eq!(offset_of!(Sprite, transform), 104);
        assert_eq!(offset_of!(Sprite, font), 128);
        assert_eq!(offset_of!(Sprite, text_len), 144);
        assert_eq!(size_of::<RayHit>(), 40);
        assert_eq!(offset_of!(RayHit, pixel), 16);
        assert_eq!(offset_of!(RayHit, point), 24);
    }
}
