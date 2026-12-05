//! Water: the simulated wave field (the GPU `WaveField`, named by [`WaveFieldId`]; its CPU twin
//! [`CpuWaveField`]; [`WaveMask`], [`WaveRain`]), the open-water waves ([`OpenWaterWaves`]) and
//! the water surface's description for 3D scenes ([`WaterSurface`], [`WaterField`], [`WaterLook`]
//! and its parts, [`WaterMask`] and [`WaterCoverage`]) with the arithmetic and the shaders the
//! scene's water renderer uses.
//!
//! These are the browser graphics crate's water types and shaders, made for wgpu 29.0.3 on native
//! Vulkan with raw wgpu types: the maths, the defaults and the WGSL are the browser version's
//! (the shaders unchanged); what differs is said in each file where it differs. In short: the
//! scene owns the GPU objects and the surface names them by id; the wave field is driven by the
//! scene time (`prepare`) and records its compute passes into the frame's encoder (`record`);
//! stirring takes field points instead of canvas pointer events; masks are made from RGBA or
//! one-byte pixels or a function (this crate decodes no images).

mod gerstner_math;
mod open_water_waves;
mod renderer;
mod wave_field;
mod wave_mask;
mod wave_math;
mod wave_rain;
mod water_ids;
mod water_look;
mod water_mask;
mod water_math;
mod water_surface;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_shape_flow;
#[cfg(test)]
mod tests_surface;

pub use open_water_waves::{GerstnerWave, GerstnerWaveRecord, OpenWaterWaves};
pub use wave_field::{MAX_WAVE_DROPS_PER_UPDATE, MAX_WAVE_WAKES, WAVE_GRID_RANGE, WaveDrop, WaveEdge, WaveFieldInfo, WaveFieldOptions, WaveStir, WaveWake};
pub use wave_mask::WaveMask;
pub use wave_math::CpuWaveField;
pub use wave_rain::WaveRain;
pub use water_ids::{WaterMaskId, WaveFieldId};
pub use water_look::{WaterCaustics, WaterDetail, WaterLook, WaterSheen};
pub use water_mask::{WaterCoverage, WaterMask, WaterMaskSource};
pub use water_surface::{WaterField, WaterFieldSource, WaterSurface};

pub(crate) use renderer::WaterRenderer;
pub(crate) use wave_field::WaveField;
pub(crate) use water_mask::water_mask_texture;
pub(crate) use water_math::capture_plan;

/// The wave field's compute shader: entry points `disturb_field`, `step_field` and
/// `publish_field` (8 x 8 workgroups); one bind group: the uniform block (848 bytes), the two
/// height buffers, the mask buffer and the `Rgba16Float` storage picture.
pub(crate) const WAVE_FIELD: &str = include_str!("wave_field.wgsl");
/// The water surface with ONE sun map: entry points `vs_main` (the grid from the vertex index,
/// moved by the wave field and the open-water waves), `fs_main` and `fs_masked` (shaped by a
/// coverage mask, group 2 binding 2); the sun's map is one `texture_depth_2d` (group 3 binding 0).
/// The body is the browser's, then its one-map tail (`water_sun_map.wgsl`).
/// (The scene draws with [`SURFACE_CASCADED`] - its shadow maps are an array - and its own
/// capture, renderer.rs; this one-map form and [`CAPTURE`] are kept for the tests that check the
/// browser's shaders as they are.)
#[cfg(test)]
pub(crate) const SURFACE: &str = concat!(include_str!("water_surface.wgsl"), "\n", include_str!("water_sun_map.wgsl"));
/// The water surface for the sun's CASCADES: [`SURFACE`]'s body with the sun's map a
/// `texture_depth_2d_array` of one layer per cascade (`water_sun_cascades.wgsl`).
pub(crate) const SURFACE_CASCADED: &str = concat!(include_str!("water_surface.wgsl"), "\n", include_str!("water_sun_cascades.wgsl"));
/// The water's scene capture: `vs_main` (a full-screen triangle) with `fs_single` (a 1-sample
/// depth) and `fs_multi` (sample 0 of a 4-sample depth), writing the raw depth to `R32Float`.
#[cfg(test)]
pub(crate) const CAPTURE: &str = include_str!("water_capture.wgsl");

#[cfg(test)]
mod shader_tests {
    use super::{CAPTURE, SURFACE, SURFACE_CASCADED, WAVE_FIELD};

    #[test]
    fn every_water_shader_has_its_entry_points() {
        for entry in ["fn disturb_field(", "fn step_field(", "fn publish_field("] {
            assert!(WAVE_FIELD.contains(entry), "{entry}");
        }
        for surface in [SURFACE, SURFACE_CASCADED] {
            assert!(surface.contains("fn vs_main(") && surface.contains("fn fs_main(") && surface.contains("fn fs_masked("));
            assert_eq!(surface.matches("@group(3) @binding(0) var sun_map:").count(), 1);
        }
        assert!(SURFACE.contains("var sun_map: texture_depth_2d;") && SURFACE_CASCADED.contains("var sun_map: texture_depth_2d_array;"));
        for entry in ["fn vs_main(", "fn fs_single(", "fn fs_multi("] {
            assert!(CAPTURE.contains(entry), "{entry}");
        }
    }

    #[test]
    fn every_water_shader_parses_and_validates_with_naga() {
        for (name, source) in [("wave field", WAVE_FIELD), ("water surface", SURFACE), ("water surface cascaded", SURFACE_CASCADED), ("water capture", CAPTURE)] {
            let module = naga::front::wgsl::parse_str(source).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(source)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            // And with no capability beyond core WebGPU: nothing here needs a native extension.
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&module).unwrap_or_else(|e| panic!("{name} needs a capability: {e:?}"));
        }
    }
}
