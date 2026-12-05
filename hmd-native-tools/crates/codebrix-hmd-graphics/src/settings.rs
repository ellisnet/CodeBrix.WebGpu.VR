//! The plain-data types of the scene's interface: eye cameras, lighting, sky, fog, fade, the
//! ground, quality settings, levels of detail, instance looks and per-frame statistics.
//!
//! CONVENTIONS. World space is right-handed, metres, +Y up, -Z "north" (the direction the head
//! faces at heading 0). Colours of light and of the sky are LINEAR RGB (not sRGB-encoded), and
//! may exceed 1; base colours of materials are linear too. Projections map depth to 0 (near) ..
//! 1 (far), as wgpu does.

use glam::{Mat4, Vec2, Vec3, Vec4};

use crate::bounds::Frustum;
use crate::ids::{ModelId, TextureId};

/// What one eye sees from where, for one frame. The runtime supplies one per eye from the
/// tracked head pose and the lens calibration (`EyeView`: `EyeCamera::new(view.view,
/// view.projection)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EyeCamera {
    /// World to eye (view) matrix.
    pub view: Mat4,
    /// Eye to clip (projection) matrix, depth range 0 to 1 (near at 0); asymmetric for a
    /// headset's eye.
    pub projection: Mat4,
    /// The eye's position in the world (for distances: level of detail, fog, specular).
    pub position: Vec3,
}

impl EyeCamera {
    /// An eye camera from a view and a projection matrix; the position is read from the view.
    pub fn new(view: Mat4, projection: Mat4) -> EyeCamera {
        EyeCamera { view, projection, position: view.inverse().w_axis.truncate() }
    }

    /// World to clip.
    pub fn view_projection(&self) -> Mat4 {
        self.projection * self.view
    }

    /// The eye's view volume.
    pub fn frustum(&self) -> Frustum {
        Frustum::from_view_projection(&self.view_projection())
    }
}

/// Distance fog towards the fog colour (which is also the sky's colour at the horizon): the
/// share of fog rises from 0 at `start` to `max_amount` at `end` metres from the eye (smoothly),
/// so distant things melt into the sky and the draw distance is hidden. Fog applies to models,
/// meshes and the ground alike.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    /// The fog colour (linear RGB); also the sky's colour at the horizon and the colour the eye
    /// images are cleared to.
    pub color: Vec3,
    /// Where the fog starts (metres from the eye).
    pub start: f32,
    /// Where it reaches `max_amount` (metres).
    pub end: f32,
    /// The most fog there is, 0 to 1 (1: far things vanish into the fog colour; 0: no fog).
    pub max_amount: f32,
}

impl Default for Fog {
    fn default() -> Fog {
        Fog { color: Vec3::new(0.56, 0.65, 0.74), start: 25.0, end: 140.0, max_amount: 1.0 }
    }
}

impl Fog {
    /// No fog (the horizon colour stays the default fog colour).
    pub const NONE: Fog = Fog { color: Vec3::new(0.56, 0.65, 0.74), start: 0.0, end: 1.0, max_amount: 0.0 };
}

/// The light of the scene: one directional sun and a hemisphere ambient (sky colour from above,
/// ground colour from below), with an exposure.
///
/// The C# `SceneLighting` maps onto it as: `LightDirection` -> `sun_direction`;
/// `LightColor * LightIntensity` -> `sun_color`; `AmbientColor` -> `sky_ambient`;
/// `AmbientGroundColor` (or `AmbientColor` when it has none) -> `ground_ambient`; `AmbientUp` ->
/// `ambient_up`; `Exposure` -> `exposure`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting {
    /// The direction the sunlight TRAVELS (world, need not be unit length): the default
    /// (0.55, -0.8, 0.45) is an afternoon sun from the north-west, about 48 degrees up.
    pub sun_direction: Vec3,
    /// The sun's colour times intensity (linear RGB; around 2.3 for daylight with exposure 0.9).
    pub sun_color: Vec3,
    /// The ambient light from the sky (linear RGB).
    pub sky_ambient: Vec3,
    /// The ambient light bounced from the ground (linear RGB).
    pub ground_ambient: Vec3,
    /// A multiplier on the final colour of models, the ground and the sky before their tone
    /// curve (meshes are lit without a tone curve, as source A's mesh renderer is, and ignore
    /// it).
    pub exposure: f32,
    /// The direction the hemisphere ambient's sky colour comes from (world; normalised when
    /// used; zero counts as +Y). Default +Y.
    pub ambient_up: Vec3,
}

impl Lighting {
    /// The hemisphere's up direction, unit length (+Y for a zero or non-finite vector).
    pub fn up(&self) -> Vec3 {
        if self.ambient_up.is_finite() { self.ambient_up.normalize_or(Vec3::Y) } else { Vec3::Y }
    }

    /// The up direction folded onto two numbers (an octahedral map around +Y: +Y is (0, 0)),
    /// for the frame blocks' spare `w` places (shading.wgsl `ambient_up`).
    pub(crate) fn up_folded(&self) -> [f32; 2] {
        let v = self.up();
        let sum = v.x.abs() + v.y.abs() + v.z.abs();
        let (x, z) = (v.x / sum, v.z / sum);
        if v.y >= 0.0 {
            [x, z]
        } else {
            let sign = |a: f32| if a >= 0.0 { 1.0 } else { -1.0 };
            [(1.0 - z.abs()) * sign(x), (1.0 - x.abs()) * sign(z)]
        }
    }
}

impl Default for Lighting {
    fn default() -> Lighting {
        Lighting { sun_direction: Vec3::new(0.55, -0.8, 0.45), sun_color: Vec3::new(2.3, 2.2, 2.0), sky_ambient: Vec3::new(0.40, 0.48, 0.60), ground_ambient: Vec3::new(0.16, 0.17, 0.12), exposure: 0.9, ambient_up: Vec3::Y }
    }
}

/// What is drawn behind everything.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SkyMode {
    /// A gradient from the fog colour at the horizon to `zenith` straight up, with a sun disc
    /// and glow in the sun's direction.
    Gradient,
    /// Nothing: the eye images keep the colour they were cleared to (the fog colour).
    None,
}

/// The sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkySettings {
    /// Gradient or none.
    pub mode: SkyMode,
    /// The sky's colour straight up (linear RGB).
    pub zenith: Vec3,
    /// The sky's colour at the horizon (linear RGB); None: the fog colour, so that distant
    /// things fade into the sky behind them.
    pub horizon: Option<Vec3>,
    /// Draw the sun's disc and glow in the sun's direction.
    pub sun_disc: bool,
}

impl Default for SkySettings {
    fn default() -> SkySettings {
        SkySettings { mode: SkyMode::Gradient, zenith: Vec3::new(0.22, 0.40, 0.75), horizon: None, sun_disc: true }
    }
}

/// The tone curve models, the ground and the sky go through after their exposure (lit meshes
/// never have one). The eye targets are 8-bit sRGB, so a curve is what keeps bright sunlit
/// colours from clipping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToneMapOperator {
    /// A filmic curve (Narkowicz's fit of ACES; C#: `AcesNarkowicz`): the look the models were
    /// tuned with.
    #[default]
    Filmic,
    /// None: the exposed linear colour, clamped to 1 (for scenes lit like the runtime's box
    /// renderer, whose colours are written as they are). (C#: `Clamp`.)
    None,
    /// Stephen Hill's fit of the ACES reference rendering and output transforms (C#:
    /// `AcesFitted`): filmic contrast, highlights roll off to white, slight hue shifts.
    AcesFitted,
    /// Khronos PBR Neutral (C#: `KhronosPbrNeutral`): colours up to about 0.8 pass unchanged,
    /// highlights compress and desaturate.
    KhronosPbrNeutral,
    /// Reinhard, c / (1 + c) per channel (C#: `Reinhard`): cheap and flat.
    Reinhard,
}

/// A colour mixed over the whole view, for fades (a transport, a level change). At `amount` 1
/// the scene is not drawn at all: the eye images are cleared to `color` (a full fade costs
/// nothing).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FadeSettings {
    /// The colour faded to (linear RGB; mixed over the finished image in linear light, as the
    /// runtime's box renderer mixes its overlay).
    pub color: Vec3,
    /// 0 (no fade) to 1 (only the colour).
    pub amount: f32,
}

impl Default for FadeSettings {
    fn default() -> FadeSettings {
        FadeSettings { color: Vec3::ZERO, amount: 0.0 }
    }
}

/// One tiled PBR ground material: textures made with
/// [`Scene::create_texture`](crate::Scene::create_texture) (decoded by the managed side; Poly
/// Haven's layout), or plain colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundMaterial {
    /// The base colour texture (an sRGB texture), or None for plain `tint`.
    pub base_color: Option<TextureId>,
    /// The OpenGL-convention normal map (a linear texture), or None.
    pub normal: Option<TextureId>,
    /// The packed ambient occlusion (R) / roughness (G) / metallic (B) texture (linear), or
    /// None.
    pub arm: Option<TextureId>,
    /// The size in metres one repetition of the textures covers.
    pub tile_size: f32,
    /// Multiplies the base colour (linear RGB; `Vec3::ONE` keeps the texture's colour; with no
    /// texture it IS the colour).
    pub tint: Vec3,
}

impl GroundMaterial {
    /// A material of one plain colour (linear RGB).
    pub fn color(tint: Vec3) -> GroundMaterial {
        GroundMaterial { base_color: None, normal: None, arm: None, tile_size: 1.0, tint }
    }
}

/// A flat square ground at height `height`, centred on `center`, `size` metres on a side,
/// covered with `primary`, and - where a smooth noise pattern says so - `secondary` (a moss or
/// leaf-litter patchwork). Distant ground fades into the fog like everything else. A `size` of
/// 0 or less makes an ENDLESS ground: a square of 2 x the fog's end centred under the eyes
/// every frame, so it never shows an edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundSettings {
    /// The centre (x, z) of the square.
    pub center: Vec2,
    /// The side length in metres (0 or less: endless).
    pub size: f32,
    /// The height (y) of the ground plane.
    pub height: f32,
    /// The main material.
    pub primary: GroundMaterial,
    /// A second material in patches, or None.
    pub secondary: Option<GroundMaterial>,
    /// The size of the patches in metres (the noise's feature size).
    pub patch_size: f32,
}

/// One level of a level-of-detail model: `model` is drawn while the instance's distance (eye to
/// its bounds centre, times [`QualitySettings::lod_distance_scale`]) is below `max_distance`;
/// beyond the last level's `max_distance` nothing is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodLevel {
    /// The model of this level (a plain model, not another level-of-detail model).
    pub model: ModelId,
    /// The distance up to which it is drawn, metres (`f32::INFINITY` for the last level of
    /// something always drawn).
    pub max_distance: f32,
}

/// What a level-of-detail instance drew in the last frame ([`crate::Scene::lod_state`]; C#:
/// `LodState`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum LodState {
    /// Not drawn: hidden, its model not ready, or not prepared yet.
    #[default]
    NotDrawn,
    /// Outside both eyes' views (culled).
    Culled,
    /// Farther than its last level's distance, or than the draw distance.
    BeyondCutOff,
    /// One level drawn whole.
    Whole(usize),
    /// In a fade band: `level` covers `1 - progress` of the pixels while `next` covers
    /// `progress` (complementary dither patterns); `next` None: the last level fading out at
    /// the cut-off. `progress` in steps of 1/64.
    Fading {
        /// The nearer level, fading out.
        level: usize,
        /// The farther level, fading in (None at the final cut-off).
        next: Option<usize>,
        /// How far through the fade, 0 to 1.
        progress: f32,
    },
}

/// Quality and cost settings, changeable at any time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QualitySettings {
    /// Multiplies every level-of-detail switch distance (below 1: the cheaper level sooner).
    pub lod_distance_scale: f32,
    /// Instances whose bounds are farther than this (metres) are not drawn. Keep it within the
    /// fog's end so that nothing pops.
    pub draw_distance: f32,
    /// Animated instances farther than this (metres) are drawn in their rest pose, with no
    /// per-frame pose (their clips' time still runs, so they move on in step when they come
    /// near).
    pub animation_distance: f32,
    /// Use normal maps (off: the geometric normal; saves a texture read per pixel).
    pub normal_maps: bool,
    /// Specular highlights (the GGX lobe) on non-foliage materials (off: diffuse only).
    pub specular: bool,
    /// Draw the opaque and alpha-tested model parts twice: first depth only (alpha tested),
    /// then shaded where they are the nearest surface, so that every pixel is shaded once
    /// whatever the overdraw - at the cost of their geometry twice. Worth it where hidden
    /// surfaces are many and geometry is cheap (measured: inside a temple at full render scale
    /// it saved 0.4 to 0.8 ms; outside, and in the forest, it cost 1.1 to 1.5 ms).
    pub depth_prepass: bool,
    /// Instances outside both eyes' views are not drawn (off: everything within the draw
    /// distance is drawn; for measuring).
    pub frustum_culling: bool,
    /// Blended double-sided parts are drawn in two passes, back faces then front faces (true;
    /// their own far side shows correctly through them), or in one pass with both faces (false:
    /// half the draws; the faces of one part then blend in triangle order). The one-pass
    /// pipelines are made when first needed.
    pub two_pass_double_sided: bool,
    /// Blended parts are sorted far to near by where the CURRENT pose puts them (true), or by
    /// their rest pose (false: cheaper with many animated blended parts; a moving part may then
    /// sort wrongly).
    pub sort_blended_by_current_pose: bool,
}

impl Default for QualitySettings {
    fn default() -> QualitySettings {
        QualitySettings {
            lod_distance_scale: 1.0,
            draw_distance: 160.0,
            animation_distance: 60.0,
            normal_maps: true,
            specular: true,
            depth_prepass: false,
            frustum_culling: true,
            two_pass_double_sided: true,
            sort_blended_by_current_pose: true,
        }
    }
}

/// What the water drew in the last frame ([`crate::Scene::water_stats`]; C#'s
/// `WaterRenderStats`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WaterStats {
    /// Water surfaces in the scene.
    pub surfaces: u32,
    /// Surfaces drawn (per eye).
    pub drawn: u32,
    /// Scene captures taken (one per eye while water is drawn).
    pub captures: u32,
    /// Vertices drawn per eye (six per grid quad).
    pub vertices: u64,
    /// The capture's width in pixels (the eye pass's viewport; 0 without a capture).
    pub capture_width: u32,
    /// The capture's height in pixels (0 without a capture).
    pub capture_height: u32,
    /// The local lights whose highlights the last surface drew.
    pub local_lights: u32,
}

/// What the scene drew in the last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    /// Model instances that exist.
    pub instances: u32,
    /// Model instances drawn (visible in either eye; each is drawn in both eye passes).
    pub instances_drawn: u32,
    /// Model instances left out because they were outside both eyes' views.
    pub instances_culled: u32,
    /// Model instances left out beyond the draw distance.
    pub instances_too_far: u32,
    /// Level-of-detail instances drawn with their first (nearest) level.
    pub lod_near: u32,
    /// Level-of-detail instances drawn with a farther level.
    pub lod_far: u32,
    /// Model instances posed this frame (animated and within the animation distance).
    pub instances_animated: u32,
    /// Mesh instances drawn.
    pub meshes_drawn: u32,
    /// Draw calls per eye pass (sky and ground included).
    pub draw_calls_per_eye: u32,
    /// Triangles per eye pass.
    pub triangles_per_eye: u64,
    /// Bytes of instance data and joint matrices uploaded this frame.
    pub upload_bytes: u64,
    /// CPU time of `prepare`: animation, culling, level of detail and uploads (milliseconds).
    pub cpu_prepare_ms: f64,
    /// CPU time spent recording the last eye pass (milliseconds).
    pub cpu_record_ms: f64,
}

/// A colour multiplier and an added glow for one model instance: for picking out the animal the
/// player can grab, say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InstanceLook {
    /// Multiplies the base colour (rgb) and the opacity (a; below 1 the instance is drawn
    /// blended). Each component 0 to 1 (stored with 8 bits).
    pub tint: Vec4,
    /// Light the instance gives off on top of its own emission (linear RGB; 0: none).
    pub highlight: Vec3,
}

impl Default for InstanceLook {
    fn default() -> InstanceLook {
        InstanceLook { tint: Vec4::ONE, highlight: Vec3::ZERO }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::Lighting;

    /// shading.wgsl `ambient_up`, in Rust: the fold undone.
    fn unfold(e: [f32; 2]) -> Vec3 {
        let mut v = Vec3::new(e[0], 1.0 - e[0].abs() - e[1].abs(), e[1]);
        if v.y < 0.0 {
            let s = |a: f32| if a >= 0.0 { 1.0 } else { -1.0 };
            v = Vec3::new((1.0 - e[1].abs()) * s(e[0]), v.y, (1.0 - e[0].abs()) * s(e[1]));
        }
        v.normalize()
    }

    #[test]
    fn the_ambient_up_direction_folds_and_unfolds() {
        let plain = Lighting::default();
        assert_eq!(plain.up_folded(), [0.0, 0.0], "+Y is (0, 0): a block written with zeros means +Y");
        for up in [Vec3::Y, Vec3::NEG_Y, Vec3::X, Vec3::NEG_Z, Vec3::new(0.3, 0.9, -0.2), Vec3::new(-0.5, -0.4, 0.7), Vec3::new(0.0, -1.0, 0.001)] {
            let l = Lighting { ambient_up: up, ..Lighting::default() };
            let back = unfold(l.up_folded());
            assert!(back.distance(up.normalize()) < 1e-5, "{up} -> {back}");
        }
        assert_eq!(Lighting { ambient_up: Vec3::ZERO, ..Lighting::default() }.up(), Vec3::Y);
        assert_eq!(Lighting { ambient_up: Vec3::NAN, ..Lighting::default() }.up(), Vec3::Y);
    }
}
