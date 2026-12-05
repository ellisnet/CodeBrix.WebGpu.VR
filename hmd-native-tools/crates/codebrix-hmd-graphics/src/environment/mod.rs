//! Environments: a panorama or an analytic sky baked on the GPU into three
//! cube maps - the radiance (the environment itself, drawn as a skybox), the diffuse irradiance and
//! the GGX-prefiltered specular - that light models and the ground (image-based light) and can be
//! shown behind everything ([`Skybox`]).
//!
//! The baking is the WebPlatform environment baker's (its shaders unchanged: the equirectangular
//! and procedural-sky sources, the solid-angle-weighted irradiance integral, the filtered GGX
//! importance sampling, the BRDF table), written against wgpu directly. An environment is baked
//! once, when it is made, for both eyes: nothing of it depends on the eye.

mod baker;

pub(crate) use baker::{EnvironmentBaker, GpuEnvironment};

use glam::Vec3;

use crate::color4::Color4;
use crate::error::GraphicsError;
use crate::ids::EnvironmentId;

/// A linear-light floating-point RGB image: three floats (R, G, B) per pixel, rows from the top
/// (C#: `FloatImage`): a high-dynamic-range panorama (equirectangular, 2:1) before it becomes an
/// environment. 1 is "white"; the sun in an outdoor panorama may be thousands.
#[derive(Clone, Debug, PartialEq)]
pub struct FloatImage {
    width: u32,
    height: u32,
    pixels: Vec<f32>,
}

impl FloatImage {
    /// An image over an RGB buffer; an error when a size is 0 or the buffer does not hold
    /// width x height x 3 floats.
    pub fn new(width: u32, height: u32, pixels: Vec<f32>) -> Result<FloatImage, GraphicsError> {
        if width == 0 || height == 0 || pixels.len() != width as usize * height as usize * 3 {
            return Err(GraphicsError::new(format!("A float image of {width} x {height} needs {} floats; {} were given.", width as usize * height as usize * 3, pixels.len())));
        }
        Ok(FloatImage { width, height, pixels })
    }

    /// An image from RGBA floats (alpha dropped), as the C# side sends RGBA32F pictures.
    pub fn from_rgba(rgba: &[f32], width: u32, height: u32) -> Result<FloatImage, GraphicsError> {
        if rgba.len() != width as usize * height as usize * 4 {
            return Err(GraphicsError::new(format!("RGBA floats of {width} x {height} are {} values; {} were given.", width as usize * height as usize * 4, rgba.len())));
        }
        FloatImage::new(width, height, rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect())
    }

    /// The width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The RGB floats, rows from the top.
    pub fn pixels(&self) -> &[f32] {
        &self.pixels
    }
}

/// How an environment is built (C#: `EnvironmentOptions`, the same fields and defaults): the
/// sizes of its three cube maps and the sample count of the specular filtering. Every value is
/// clamped to a sensible range when the environment is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvironmentOptions {
    /// The radiance cube's face size (what a skybox shows), a power of two 16 to 4096. Default
    /// 512 (a 2048 x 1024 panorama about one to one); each doubling costs four times the memory
    /// (six half-float faces with mips: about 17 MB at 512).
    pub cube_size: u32,
    /// The diffuse irradiance cube's face size, a power of two 4 to 128. Default 32.
    pub irradiance_size: u32,
    /// The face size of the radiance mip the irradiance integrates (every texel of it), 4 to
    /// 64. Default 32.
    pub irradiance_source_size: u32,
    /// Mip 0 of the prefiltered cube (roughness 0), 16 to the cube size, or 0 for half the cube
    /// size (at most 256). Default 0.
    pub prefiltered_size: u32,
    /// The prefiltered cube's mips (mip m holds roughness m / (levels - 1)), 2 to 8, none below
    /// 4 x 4. Default 6.
    pub prefiltered_mip_levels: u32,
    /// GGX importance samples per texel of each rough prefiltered mip, 8 to 4096. Default 128.
    pub specular_sample_count: u32,
    /// The widest panorama the GPU receives; wider ones are halved on the CPU first. Default 8192.
    pub max_source_width: u32,
}

impl Default for EnvironmentOptions {
    fn default() -> EnvironmentOptions {
        EnvironmentOptions { cube_size: 512, irradiance_size: 32, irradiance_source_size: 32, prefiltered_size: 0, prefiltered_mip_levels: 6, specular_sample_count: 128, max_source_width: 8192 }
    }
}

/// A simple analytic sky (C#: `ProceduralSkyOptions`, the same fields and defaults): a
/// zenith-to-horizon gradient, a ground colour below the horizon, a haze band and glow around the
/// sun set by `turbidity`, and an optional sun disc. Colours are linear radiance. Keep
/// `sun_intensity` 0 when the scene's sun (a directional light) lights the scene along
/// `sun_direction`; give it an intensity to light a scene from the environment alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProceduralSkyOptions {
    /// The direction the sunlight travels (from the sun).
    pub sun_direction: Vec3,
    /// The sun's colour.
    pub sun_color: Color4,
    /// The sun disc's irradiance (0: no disc).
    pub sun_intensity: f32,
    /// The disc's angular radius, radians (0.002 to 0.2).
    pub sun_angular_radius: f32,
    /// The strength of the glow around the sun.
    pub sun_glow: f32,
    /// The colour straight up.
    pub zenith_color: Color4,
    /// The colour at the horizon.
    pub horizon_color: Color4,
    /// The colour below the horizon.
    pub ground_color: Color4,
    /// Haze, 1 (clear) to 10 (hazy).
    pub turbidity: f32,
    /// A multiplier of everything.
    pub intensity: f32,
    /// The sky's up direction.
    pub up: Vec3,
}

impl Default for ProceduralSkyOptions {
    fn default() -> ProceduralSkyOptions {
        ProceduralSkyOptions {
            sun_direction: Vec3::new(-0.4, -1.0, -0.5).normalize(),
            sun_color: Color4::new(1.0, 0.95, 0.86, 1.0),
            sun_intensity: 0.0,
            sun_angular_radius: 0.0175,
            sun_glow: 1.0,
            zenith_color: Color4::new(0.12, 0.24, 0.52, 1.0),
            horizon_color: Color4::new(0.56, 0.64, 0.74, 1.0),
            ground_color: Color4::new(0.16, 0.14, 0.12, 1.0),
            turbidity: 2.5,
            intensity: 1.0,
            up: Vec3::Y,
        }
    }
}

/// What a baked environment is (C#: `EnvironmentMap`'s read-outs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvironmentInfo {
    /// The radiance cube's face size.
    pub size: u32,
    /// The irradiance cube's face size.
    pub irradiance_size: u32,
    /// The prefiltered cube's mip-0 face size.
    pub prefiltered_size: u32,
    /// The prefiltered cube's mips.
    pub prefiltered_mip_levels: u32,
    /// Made from a [`ProceduralSkyOptions`] (not a panorama).
    pub is_procedural: bool,
}

/// Image-based light (C#: `SceneLighting.Environment` with its intensity and rotation): the
/// ambient light of models and the ground comes from an environment instead of the sky and
/// ground ambient colours ([`crate::Lighting`]'s sun still lights as it does).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageLighting {
    /// The environment.
    pub environment: EnvironmentId,
    /// A multiplier of its light. Default 1.
    pub intensity: f32,
    /// Its turn about +Y, radians.
    pub rotation: f32,
}

impl ImageLighting {
    /// An environment's light at intensity 1, not turned.
    pub fn new(environment: EnvironmentId) -> ImageLighting {
        ImageLighting { environment, intensity: 1.0, rotation: 0.0 }
    }
}

/// An environment shown behind everything (C#: `SkySettings` with `Mode = Environment`, its
/// `Blur`, `Intensity`, `Rotation`). While set, it replaces the gradient sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skybox {
    /// The environment.
    pub environment: EnvironmentId,
    /// 0 sharp (the radiance cube) to 1 (the roughest prefiltered mip): a blurred backdrop.
    pub blur: f32,
    /// A multiplier of its colours. Default 1.
    pub intensity: f32,
    /// Its turn about +Y, radians (give the image light the same to keep them aligned).
    pub rotation: f32,
}

impl Skybox {
    /// An environment shown sharp at intensity 1, not turned.
    pub fn new(environment: EnvironmentId) -> Skybox {
        Skybox { environment, blur: 0.0, intensity: 1.0, rotation: 0.0 }
    }
}
