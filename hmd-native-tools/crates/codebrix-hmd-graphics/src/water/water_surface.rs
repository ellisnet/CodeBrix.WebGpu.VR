//! [`WaterSurface`]: one rectangle of water for a 3D scene - where it is, its grid, the wave field
//! and the open-water waves that shape it, its fine ripples and its look - with the mapping
//! between the world and a wave field's units for stirring ([`WaterSurface::field_point`]) and
//! the CPU passthroughs that float things ([`WaterSurface::height_at`], [`WaterSurface::normal_at`],
//! [`WaterSurface::opacity_at`]). [`WaterField`] lays a wave field's picture over the surface.
//!
//! WHAT DIFFERS FROM THE BROWSER VERSION, and why:
//! - [`WaterField`] NAMES its picture ([`WaterFieldSource`]: a wave field by
//!   [`crate::WaveFieldId`], or an application's scene texture by [`crate::TextureId`]) instead of
//!   holding a texture view, and the field's extent is given with it: the scene owns the GPU
//!   objects; the surface is plain data.
//! - [`WaterSurface::field_point`] takes a ray's origin and direction (as
//!   [`crate::Scene::ray_cast`] does; in VR a controller's ray) instead of the browser's `Ray`
//!   type, which this crate does not have.

use glam::{Vec2, Vec3};

use crate::ids::TextureId;
use crate::water::OpenWaterWaves;
use crate::water::water_ids::WaveFieldId;
use crate::water::water_look::{WaterDetail, WaterLook};
use crate::water::water_mask::WaterMask;
use crate::water::water_math::rotate_y;

/// Which picture a [`WaterField`] lays over the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WaterFieldSource {
    /// A wave field of the scene: its picture (`Rgba16Float`: height, dh/dx, dh/dy, Laplacian),
    /// rewritten every frame the field steps.
    WaveField(WaveFieldId),
    /// An application's scene texture read as a wave field's picture (filterable float: R the
    /// height in field units, G and B the slopes per field unit, A the Laplacian) - a baked or
    /// otherwise computed height picture.
    Texture(TextureId),
}

/// A wave field's picture laid over a whole [`WaterSurface`]: the field's column 0, row 0 at the
/// surface's corner of least local X and Z, its columns along local X, its rows along local Z,
/// stretched to the surface's size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterField {
    /// The field's picture.
    pub source: WaterFieldSource,
    /// The field's extent in field units (the wave field's [`crate::WaveFieldOptions::size`]):
    /// what [`WaterSurface::field_point`] maps to, and how the field's slopes are scaled onto the
    /// surface.
    pub size: Vec2,
    /// Multiplies the field's heights (and slopes) on the surface. 1
    pub height_scale: f32,
    /// Moves the grid's vertices by the heights too (else only the normals change). true
    pub displace: bool,
}

impl WaterField {
    /// The wave field `field` of extent `size` (its options' size) over the surface: height scale
    /// 1, displacement on. (The browser version reads the size from the field itself; here the
    /// field is the scene's, so the size is passed with its id.)
    pub fn of(field: WaveFieldId, size: Vec2) -> WaterField {
        WaterField { source: WaterFieldSource::WaveField(field), size, height_scale: 1.0, displace: true }
    }

    /// An application's height picture (`texture`, see [`WaterFieldSource::Texture`]) of extent
    /// `size` in field units over the surface: height scale 1, displacement on.
    pub fn of_texture(texture: TextureId, size: Vec2) -> WaterField {
        WaterField { source: WaterFieldSource::Texture(texture), size, height_scale: 1.0, displace: true }
    }
}

/// One rectangle of water in a 3D scene, drawn by the scene's water renderer. It is a
/// SURFACE, not a fluid: a grid of `grid` x `grid` quads at the still water level, moved by a wave
/// field's heights and by open-water waves, its normals from both plus fine ripples, and every
/// pixel's colour worked out from the scene captured behind it (see the renderer for the look's
/// parts and the limits). A [`WaterMask`] gives it another shape inside its rectangle; a `flow`
/// carries its fine detail along (a river).
#[derive(Clone, Debug, PartialEq)]
pub struct WaterSurface {
    /// The still surface's centre; its y is the water level. ZERO
    pub center: Vec3,
    /// The extent along local X and Z (before rotation), scene units. (10, 10)
    pub size: Vec2,
    /// The rotation about +Y, radians. 0
    pub rotation: f32,
    /// Quads per side of the drawn grid, 1 to [`WaterSurface::MAX_GRID`] (1: one flat quad). 64
    pub grid: u32,
    /// A wave field over the whole surface. None
    pub field: Option<WaterField>,
    /// Open-water waves (in WORLD x and z, so neighbouring surfaces share them). None
    pub open_waves: Option<OpenWaterWaves>,
    /// Fine procedural ripples everywhere.
    pub detail: WaterDetail,
    /// How it looks.
    pub look: WaterLook,
    /// Where inside the rectangle there is water (a round pool, a pond's outline); None: all of
    /// it. None
    pub mask: Option<WaterMask>,
    /// The flow, world units per second along world x and z (a river, a channel): it carries the
    /// detail ripples, the caustic net and the sheen's bands downstream (exact in time, no jump
    /// however long it runs). The wave field and the open-water waves do not flow: the field is
    /// a picture fixed to the surface and its shores, and the open-water waves travel at their
    /// own speeds in world space (shared by neighbouring surfaces). ZERO
    pub flow: Vec2,
}

impl Default for WaterSurface {
    fn default() -> WaterSurface {
        WaterSurface { center: Vec3::ZERO, size: Vec2::new(10.0, 10.0), rotation: 0.0, grid: 64, field: None, open_waves: None, detail: WaterDetail::default(), look: WaterLook::default(), mask: None, flow: Vec2::ZERO }
    }
}

impl WaterSurface {
    /// The most quads per side.
    pub const MAX_GRID: u32 = 512;

    /// The extent of the field units [`WaterSurface::field_point`] maps to: the field's, or the
    /// surface's own size without a field.
    fn field_size(&self) -> Vec2 {
        self.field.as_ref().map_or(self.size, |field| field.size)
    }

    /// Where a picking ray (from `origin` along `direction`; any length but zero) meets the STILL
    /// surface, in the field units of its [`WaterField`] (or of a field of the surface's own size
    /// without one), (0, 0) at the field's column 0, row 0 - for a wave field's stirring and drops;
    /// None when the ray misses the rectangle, runs parallel to it or meets it behind its origin, or
    /// meets it where a mask with CPU coverage leaves no water ([`WaterSurface::opacity_at`] 0; a
    /// mask without it is not consulted). In VR: a controller's aim ray.
    pub fn field_point(&self, origin: Vec3, direction: Vec3) -> Option<Vec2> {
        if direction.y.abs() < 1e-8 {
            return None;
        }
        let t = (self.center.y - origin.y) / direction.y;
        if t.is_nan() || t < 0.0 {
            return None;
        }
        let hit = origin + direction * t;
        let local = rotate_y(hit - self.center, -self.rotation);
        let half = self.size * 0.5;
        if local.x.abs() > half.x || local.z.abs() > half.y {
            return None;
        }
        if let Some(mask) = &self.mask {
            if mask.opacity_at(self.to_mask(hit)) <= 0.0 {
                return None;
            }
        }
        Some(self.to_field(hit))
    }

    /// A world point's place in field units (as [`WaterSurface::field_point`], without the bounds
    /// check; its height is ignored).
    pub fn to_field(&self, world: Vec3) -> Vec2 {
        let local = rotate_y(world - self.center, -self.rotation);
        let size = self.size.max(Vec2::splat(1e-6));
        (Vec2::new(local.x, local.z) + size * 0.5) / size * self.field_size()
    }

    /// A world point's place in the mask's 0..1 coordinates ([`crate::WaterCoverage`]: u along
    /// local X, v along local Z, (0, 0) at the corner of least local X and Z; its height is
    /// ignored; outside 0..1 off the rectangle).
    pub fn to_mask(&self, world: Vec3) -> Vec2 {
        let local = rotate_y(world - self.center, -self.rotation);
        let size = self.size.max(Vec2::splat(1e-6));
        (Vec2::new(local.x, local.z) + size * 0.5) / size
    }

    /// How much water is drawn above the world point (x, z), 0..1: 0 off the rectangle and where
    /// the mask leaves no water, the mask's edge fade, 1 elsewhere (everywhere on the rectangle
    /// without a mask, or with a mask without CPU coverage) - so as not to float things on land.
    /// The soft shore (which depends on the scene's depth) is not included.
    pub fn opacity_at(&self, x: f32, z: f32) -> f32 {
        let uv = self.to_mask(Vec3::new(x, self.center.y, z));
        if !(0.0..=1.0).contains(&uv.x) || !(0.0..=1.0).contains(&uv.y) {
            return 0.0;
        }
        self.mask.as_ref().map_or(1.0, |mask| mask.opacity_at(uv))
    }

    /// A field point's place in the world, on the still surface.
    pub fn to_world(&self, field: Vec2) -> Vec3 {
        let local = field / self.field_size().max(Vec2::splat(1e-6)) * self.size - self.size * 0.5;
        self.center + rotate_y(Vec3::new(local.x, 0.0, local.y), self.rotation)
    }

    /// The surface's height above the world point (x, z) at `seconds` (the scene time): the
    /// water level plus the open-water waves' height there - to float things. The WAVE FIELD's
    /// heights are not included: they live on the GPU (read its picture back if you need them).
    /// Neither the rectangle nor the mask is consulted: anywhere it answers the height the water
    /// would have there ([`WaterSurface::opacity_at`] says whether water is drawn); the flow does
    /// not move the open-water waves.
    pub fn height_at(&self, x: f32, z: f32, seconds: f64) -> f32 {
        self.center.y + self.open_waves.as_ref().map_or(0.0, |waves| waves.height_at(x, z, seconds))
    }

    /// The surface's unit normal above the world point (x, z) at `seconds`, from the open-water
    /// waves (+Y without them; the wave field is not included) - to tilt a floating thing. Like
    /// [`WaterSurface::height_at`], it does not consult the rectangle or the mask.
    pub fn normal_at(&self, x: f32, z: f32, seconds: f64) -> Vec3 {
        self.open_waves.as_ref().map_or(Vec3::Y, |waves| waves.normal_at(x, z, seconds))
    }

    /// One quad's side in scene units (the larger of the two), what decides which open-water
    /// waves move the vertices.
    pub fn grid_cell(&self) -> f32 {
        self.size.max_element() / self.grid.max(1) as f32
    }
}
