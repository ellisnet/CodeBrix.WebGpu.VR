//! [`SpriteList`]: what C#'s `SpriteBatch.Begin` ... `End` collects - textured quads (whole
//! textures or atlas regions), rectangles, lines, circles, triangles, quads and text, with a
//! transform stack and a colour per item - kept as a list that a sprite canvas draws
//! ([`crate::Scene::set_sprites`]). The geometry is the WebPlatform sprite batch's (its builder's
//! formulas and C#'s segment rule); [`BlendPreset`] is copied for this one use.
//!
//! COORDINATES: pixels of the canvas, origin at its top-left corner, y pointing DOWN; rotations
//! turn clockwise as seen (y down). Colours: [`Color4`], LINEAR as every colour of this crate (an
//! sRGB canvas encodes them as it is written); textures are sampled as their format says.
//!
//! WHAT DIFFERS FROM THE BROWSER VERSION, and why: the list is RETAINED (C#'s `End()` sends it once;
//! the canvas draws it whenever it changes or an animated texture in it shows a new frame) instead
//! of being recorded into a pass each frame; textures are scene texture ids; `draw_text` takes a
//! font, a string and a size (the native text engine lays it out) instead of an atlas and quads;
//! drawing calls cannot be "outside begin/end" (a list is always open), so nothing is ignored.

use glam::{Affine2, Vec2};

use codebrix_hmd_gpu::text::Font;

use crate::color4::Color4;
use crate::ids::TextureId;
use crate::sprites::rectangle_f::RectangleF;

/// How a sprite list's items blend with what is under them (C#: `BlendPreset`, copied for the
/// sprite canvas).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlendPreset {
    /// No blending: the fragment replaces the pixel.
    Opaque,
    /// Straight (non-premultiplied) alpha: `src * a + dst * (1 - a)` (C#'s default).
    #[default]
    AlphaBlend,
    /// Premultiplied alpha: `src + dst * (1 - a)`.
    PremultipliedAlpha,
    /// Additive: `src * a + dst` (glows).
    Additive,
    /// Multiply: `src * dst`.
    Multiply,
    /// Additive for a PREMULTIPLIED source: `src + dst` (alpha too).
    PremultipliedAdditive,
    /// Multiply for a PREMULTIPLIED source: `src * dst + dst * (1 - a)` (a transparent texel leaves
    /// the pixel below as it is).
    PremultipliedMultiply,
}

impl BlendPreset {
    /// The `wgpu` blend state (None for `Opaque`).
    pub(crate) fn to_wgpu(self) -> Option<wgpu::BlendState> {
        use wgpu::{BlendComponent as C, BlendFactor as F, BlendOperation as O};
        let state = |color: C, alpha: C| Some(wgpu::BlendState { color, alpha });
        match self {
            BlendPreset::Opaque => None,
            BlendPreset::AlphaBlend => state(C { src_factor: F::SrcAlpha, dst_factor: F::OneMinusSrcAlpha, operation: O::Add }, C { src_factor: F::One, dst_factor: F::OneMinusSrcAlpha, operation: O::Add }),
            BlendPreset::PremultipliedAlpha => state(C { src_factor: F::One, dst_factor: F::OneMinusSrcAlpha, operation: O::Add }, C { src_factor: F::One, dst_factor: F::OneMinusSrcAlpha, operation: O::Add }),
            BlendPreset::Additive => state(C { src_factor: F::SrcAlpha, dst_factor: F::One, operation: O::Add }, C { src_factor: F::One, dst_factor: F::One, operation: O::Add }),
            BlendPreset::Multiply => state(C { src_factor: F::Dst, dst_factor: F::Zero, operation: O::Add }, C { src_factor: F::DstAlpha, dst_factor: F::Zero, operation: O::Add }),
            BlendPreset::PremultipliedAdditive => state(C { src_factor: F::One, dst_factor: F::One, operation: O::Add }, C { src_factor: F::One, dst_factor: F::One, operation: O::Add }),
            BlendPreset::PremultipliedMultiply => state(C { src_factor: F::Dst, dst_factor: F::OneMinusSrcAlpha, operation: O::Add }, C { src_factor: F::Zero, dst_factor: F::One, operation: O::Add }),
        }
    }
}

/// The defaulted arguments of [`SpriteList::draw_circle`] (C#: `thickness = 1`, `segments = 0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircleOptions {
    /// The outline's thickness in pixels.
    pub thickness: f32,
    /// The number of segments (0: chosen from the radius).
    pub segments: u32,
}

impl Default for CircleOptions {
    fn default() -> CircleOptions {
        CircleOptions { thickness: 1.0, segments: 0 }
    }
}

/// What a quad of the list samples.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum QuadSource {
    /// A flat colour (a shape).
    Shape,
    /// A region of a scene texture, in texels (the texture coordinates are made when the canvas
    /// knows the texture's size).
    Texture(TextureId, RectangleF),
    /// Text, made into a picture by the canvas: index into [`SpriteList::texts`], and the
    /// picture's corner offsets are in the quad's corners already (sized when the canvas lays the
    /// text out, see [`SpriteText`]).
    Text(usize),
}

/// One quad of a list: its corners after the transform (clockwise from the top-left of its
/// source), what it samples and its packed colour (RGBA bytes, red lowest).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ListQuad {
    pub(crate) corners: [Vec2; 4],
    pub(crate) source: QuadSource,
    pub(crate) color: u32,
}

/// A piece of text of a list: laid out and drawn into a picture by the canvas, placed with its
/// ORIGIN (the first line's pen start, on its baseline) at `origin` under `transform`.
#[derive(Clone)]
pub(crate) struct SpriteText {
    pub(crate) font: Font,
    pub(crate) text: String,
    pub(crate) size: f32,
    pub(crate) origin: Vec2,
    pub(crate) transform: Affine2,
}

impl std::fmt::Debug for SpriteText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpriteText").field("font", &self.font.id()).field("text", &self.text).field("size", &self.size).field("origin", &self.origin).finish()
    }
}

/// A retained list of sprites and shapes for a sprite canvas (C#: what `SpriteBatch.Begin(panel,
/// transform, blend)` ... `End()` collects; see the module documentation). Items are drawn in the
/// order they were added (a later item covers an earlier one).
#[derive(Clone, Debug)]
pub struct SpriteList {
    pub(crate) blend: BlendPreset,
    pub(crate) nearest: bool,
    pub(crate) quads: Vec<ListQuad>,
    pub(crate) texts: Vec<SpriteText>,
    transforms: Vec<Affine2>,
}

impl Default for SpriteList {
    fn default() -> SpriteList {
        SpriteList::new(Affine2::IDENTITY, BlendPreset::AlphaBlend)
    }
}

impl SpriteList {
    /// An empty list with an initial transform (applied to every position) and a blend (C#:
    /// `Begin(panel, transform, blendPreset)`; defaults identity and straight alpha).
    pub fn new(transform: Affine2, blend: BlendPreset) -> SpriteList {
        SpriteList { blend, nearest: false, quads: Vec::new(), texts: Vec::new(), transforms: vec![transform] }
    }

    /// Samples textures with nearest-texel filtering (pixel art, exact atlases) instead of linear
    /// (C#: `UseNearestFiltering`).
    pub fn use_nearest_filtering(&mut self, nearest: bool) {
        self.nearest = nearest;
    }

    /// The number of quads (a triangle counts as one; text as one per piece).
    pub fn quad_count(&self) -> usize {
        self.quads.len()
    }

    /// The current transform (C#: `Transform`).
    pub fn transform(&self) -> Affine2 {
        self.transforms.last().copied().unwrap_or(Affine2::IDENTITY)
    }

    /// Pushes a transform combined with the current one: the new one applies FIRST (C#:
    /// `PushTransform`; `transform * Transform` in C#'s row-vector order).
    pub fn push_transform(&mut self, transform: Affine2) {
        let combined = self.transform() * transform;
        self.transforms.push(combined);
    }

    /// Replaces the current transform (for a caller that hands every item with the transform it
    /// was drawn under, such as the C interface's sprite records).
    pub fn set_transform(&mut self, transform: Affine2) {
        match self.transforms.last_mut() {
            Some(t) => *t = transform,
            None => self.transforms.push(transform),
        }
    }

    /// Draws a region of a texture (as [`SpriteList::draw_region`]) onto any convex quadrilateral:
    /// `corners` are where the region's top-left, top-right, bottom-right and bottom-left corners
    /// go (for a caller that placed a rotated, scaled sprite itself).
    pub fn draw_quad(&mut self, texture: TextureId, corners: [Vec2; 4], source: RectangleF, tint: Color4) {
        self.add(corners, QuadSource::Texture(texture, source), tint);
    }

    /// Pops the last pushed transform (C#: `PopTransform`); false when only the initial transform
    /// is left.
    pub fn pop_transform(&mut self) -> bool {
        if self.transforms.len() <= 1 {
            return false;
        }
        self.transforms.pop();
        true
    }

    fn add(&mut self, corners: [Vec2; 4], source: QuadSource, color: Color4) {
        let m = self.transform();
        self.quads.push(ListQuad { corners: corners.map(|c| m.transform_point2(c)), source, color: color.to_packed_rgba() });
    }

    /// Draws a whole texture into a rectangle (C#: `Draw(texture, destination, tint)`); the tint
    /// multiplies the texture (white leaves it unchanged). The texture's size is read when the
    /// canvas draws (`source` all of it).
    pub fn draw(&mut self, texture: TextureId, destination: RectangleF, tint: Color4) {
        self.draw_region(texture, destination, RectangleF::new(0.0, 0.0, f32::INFINITY, f32::INFINITY), tint);
    }

    /// Draws a region of a texture (texels; an infinite width or height means "to the texture's
    /// edge") into a rectangle (C#: `Draw(texture, destination, source, tint)`).
    pub fn draw_region(&mut self, texture: TextureId, destination: RectangleF, source: RectangleF, tint: Color4) {
        self.add(
            [Vec2::new(destination.left(), destination.top()), Vec2::new(destination.right(), destination.top()), Vec2::new(destination.right(), destination.bottom()), Vec2::new(destination.left(), destination.bottom())],
            QuadSource::Texture(texture, source),
            tint,
        );
    }

    /// Draws a region of a texture with its `origin` (texels from the region's top-left corner)
    /// at `position`, turned by `rotation` radians clockwise (y points down) and scaled (C#:
    /// `Draw(texture, position, source, tint, rotation, origin, scale)`). The region must be
    /// finite here (its size places the corners).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_rotated(&mut self, texture: TextureId, position: Vec2, source: RectangleF, tint: Color4, rotation: f32, origin: Vec2, scale: Vec2) {
        let local = sprite_transform(position, rotation, origin, scale);
        let corners = [Vec2::ZERO, Vec2::new(source.width, 0.0), Vec2::new(source.width, source.height), Vec2::new(0.0, source.height)].map(|corner| local.transform_point2(corner));
        self.add(corners, QuadSource::Texture(texture, source), tint);
    }

    /// Draws text (C#: `DrawText(font, text, size, origin, tint)`): laid out by the native text
    /// engine at `size` pixels per em (lines break at `\n`), its ORIGIN - the first line's pen
    /// start, on its baseline - at `origin`, in `tint`.
    pub fn draw_text(&mut self, font: &Font, text: &str, size: f32, origin: Vec2, tint: Color4) {
        let index = self.texts.len();
        self.texts.push(SpriteText { font: font.clone(), text: text.to_string(), size, origin, transform: self.transform() });
        // The corners are placed by the canvas once the picture's size is known.
        self.quads.push(ListQuad { corners: [Vec2::ZERO; 4], source: QuadSource::Text(index), color: tint.to_packed_rgba() });
    }

    /// Fills a convex quadrilateral, corners in order around it (C#: `FillQuad`).
    pub fn fill_quad(&mut self, a: Vec2, b: Vec2, c: Vec2, d: Vec2, color: Color4) {
        self.add([a, b, c, d], QuadSource::Shape, color);
    }

    /// Fills a rectangle (C#: `FillRectangle`).
    pub fn fill_rectangle(&mut self, rectangle: RectangleF, color: Color4) {
        self.fill_quad(Vec2::new(rectangle.left(), rectangle.top()), Vec2::new(rectangle.right(), rectangle.top()), Vec2::new(rectangle.right(), rectangle.bottom()), Vec2::new(rectangle.left(), rectangle.bottom()), color);
    }

    /// Outlines a rectangle; the outline lies inside it (C#: `DrawRectangle`; thickness default 1).
    pub fn draw_rectangle(&mut self, rectangle: RectangleF, color: Color4, thickness: f32) {
        let t = thickness.min(rectangle.width.min(rectangle.height) / 2.0);
        self.fill_rectangle(RectangleF::new(rectangle.left(), rectangle.top(), rectangle.width, t), color);
        self.fill_rectangle(RectangleF::new(rectangle.left(), rectangle.bottom() - t, rectangle.width, t), color);
        self.fill_rectangle(RectangleF::new(rectangle.left(), rectangle.top() + t, t, rectangle.height - 2.0 * t), color);
        self.fill_rectangle(RectangleF::new(rectangle.right() - t, rectangle.top() + t, t, rectangle.height - 2.0 * t), color);
    }

    /// Draws a line segment `thickness` pixels wide (C#: `DrawLine`; thickness default 1).
    pub fn draw_line(&mut self, from: Vec2, to: Vec2, color: Color4, thickness: f32) {
        let direction = to - from;
        let length = direction.length();
        if length <= f32::EPSILON {
            return;
        }
        let normal = Vec2::new(-direction.y, direction.x) / length * (thickness / 2.0);
        self.fill_quad(from + normal, to + normal, to - normal, from - normal, color);
    }

    /// Fills a triangle (C#: `FillTriangle`; one quad whose last two corners are the same).
    pub fn fill_triangle(&mut self, a: Vec2, b: Vec2, c: Vec2, color: Color4) {
        self.fill_quad(a, b, c, c, color);
    }

    /// Fills a circle of `segments` triangles, 0 to choose them from the radius (C#:
    /// `FillCircle`).
    pub fn fill_circle(&mut self, center: Vec2, radius: f32, color: Color4, segments: u32) {
        let count = segments_for(radius, segments);
        let mut previous = center + Vec2::new(radius, 0.0);
        for index in 1..=count {
            let angle = index as f32 * std::f32::consts::TAU / count as f32;
            let next = center + Vec2::new(angle.cos() * radius, angle.sin() * radius);
            self.fill_triangle(center, previous, next, color);
            previous = next;
        }
    }

    /// Outlines a circle; the outline is centred on the radius (C#: `DrawCircle`).
    pub fn draw_circle(&mut self, center: Vec2, radius: f32, color: Color4, options: CircleOptions) {
        let count = segments_for(radius, options.segments);
        let inner = (radius - options.thickness / 2.0).max(0.0);
        let outer = radius + options.thickness / 2.0;
        for index in 0..count {
            let a0 = index as f32 * std::f32::consts::TAU / count as f32;
            let a1 = (index + 1) as f32 * std::f32::consts::TAU / count as f32;
            let d0 = Vec2::new(a0.cos(), a0.sin());
            let d1 = Vec2::new(a1.cos(), a1.sin());
            self.fill_quad(center + d0 * outer, center + d1 * outer, center + d1 * inner, center + d0 * inner, color);
        }
    }
}

/// The transform of a positioned sprite (C#: `CreateTranslation(-origin) * CreateScale(scale) *
/// CreateRotation(rotation) * CreateTranslation(position)`, applied left to right; in glam the
/// same product reads right to left).
pub(crate) fn sprite_transform(position: Vec2, rotation: f32, origin: Vec2, scale: Vec2) -> Affine2 {
    Affine2::from_translation(position) * Affine2::from_angle(rotation) * Affine2::from_scale(scale) * Affine2::from_translation(-origin)
}

/// The texture coordinates of a region's top-left and bottom-right corners in a texture of
/// `size` texels (an infinite width or height reaches the texture's edge).
pub(crate) fn uvs(source: RectangleF, size: Vec2) -> (Vec2, Vec2) {
    let size = size.max(Vec2::ONE);
    let right = if source.width.is_finite() { source.right() } else { size.x };
    let bottom = if source.height.is_finite() { source.bottom() } else { size.y };
    (Vec2::new(source.left() / size.x, source.top() / size.y), Vec2::new(right / size.x, bottom / size.y))
}

/// C#'s segment rule: the count given when above 2, else 0.75 per pixel of radius, from 12 to 96.
pub(crate) fn segments_for(radius: f32, segments: u32) -> u32 {
    if segments > 2 { segments } else { ((radius * 0.75) as i32).clamp(12, 96) as u32 }
}

#[cfg(test)]
mod tests {
    use glam::{Affine2, Vec2};

    use super::*;

    fn near(a: Vec2, b: Vec2) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn a_region_maps_its_texels_to_texture_coordinates() {
        let (uv0, uv1) = uvs(RectangleF::new(32.0, 16.0, 32.0, 16.0), Vec2::new(128.0, 64.0));
        assert_eq!((uv0, uv1), (Vec2::new(0.25, 0.25), Vec2::new(0.5, 0.5)));
        let (uv0, uv1) = uvs(RectangleF::new(0.0, 0.0, f32::INFINITY, f32::INFINITY), Vec2::new(128.0, 64.0));
        assert_eq!((uv0, uv1), (Vec2::ZERO, Vec2::ONE), "a whole texture");
        let mut list = SpriteList::default();
        list.draw_region(TextureId::from_bits(1), RectangleF::new(10.0, 20.0, 30.0, 40.0), RectangleF::new(32.0, 16.0, 32.0, 16.0), Color4::WHITE);
        assert_eq!(list.quads[0].corners[0], Vec2::new(10.0, 20.0));
        assert_eq!(list.quads[0].corners[2], Vec2::new(40.0, 60.0));
        assert_eq!(list.quads[0].color, 0xFFFF_FFFF);
    }

    #[test]
    fn the_drawing_order_is_kept() {
        let mut list = SpriteList::default();
        list.fill_rectangle(RectangleF::new(0.0, 0.0, 1.0, 1.0), Color4::RED);
        list.fill_rectangle(RectangleF::new(5.0, 0.0, 1.0, 1.0), Color4::GREEN);
        assert_eq!(list.quads[0].color, Color4::RED.to_packed_rgba());
        assert_eq!(list.quads[1].color, Color4::GREEN.to_packed_rgba());
        assert_eq!(list.quads[1].corners[0], Vec2::new(5.0, 0.0));
    }

    #[test]
    fn a_rotated_sprite_turns_clockwise_about_its_origin_and_scales() {
        let mut list = SpriteList::default();
        let source = RectangleF::new(0.0, 0.0, 10.0, 4.0);
        list.draw_rotated(TextureId::from_bits(1), Vec2::new(100.0, 50.0), source, Color4::WHITE, std::f32::consts::FRAC_PI_2, Vec2::new(5.0, 2.0), Vec2::splat(2.0));
        // The origin lands on the position; the top-left corner (-5, -2) from the origin, scaled
        // by 2 to (-10, -4), turned a quarter clockwise (y down) to (4, -10).
        assert!(near(list.quads[0].corners[0], Vec2::new(104.0, 40.0)), "{:?}", list.quads[0].corners[0]);
        assert!(near(sprite_transform(Vec2::new(100.0, 50.0), 0.3, Vec2::new(5.0, 2.0), Vec2::splat(2.0)).transform_point2(Vec2::new(5.0, 2.0)), Vec2::new(100.0, 50.0)));
    }

    #[test]
    fn pushed_transforms_apply_first_and_pop_back() {
        let mut list = SpriteList::new(Affine2::from_scale(Vec2::splat(2.0)), BlendPreset::AlphaBlend);
        list.push_transform(Affine2::from_translation(Vec2::new(10.0, 0.0)));
        list.fill_rectangle(RectangleF::new(1.0, 1.0, 1.0, 1.0), Color4::WHITE);
        // Translate first, then the initial scale: (1 + 10) * 2.
        assert_eq!(list.quads[0].corners[0], Vec2::new(22.0, 2.0));
        assert!(list.pop_transform());
        assert!(!list.pop_transform());
        list.fill_rectangle(RectangleF::new(1.0, 1.0, 1.0, 1.0), Color4::WHITE);
        assert_eq!(list.quads[1].corners[0], Vec2::new(2.0, 2.0));
    }

    #[test]
    fn shapes_have_the_csharp_geometry() {
        let mut list = SpriteList::default();
        list.draw_rectangle(RectangleF::new(0.0, 0.0, 10.0, 6.0), Color4::WHITE, 2.0);
        assert_eq!(list.quad_count(), 4);
        let mut list = SpriteList::default();
        list.draw_line(Vec2::ZERO, Vec2::new(10.0, 0.0), Color4::WHITE, 2.0);
        assert_eq!(list.quads[0].corners[0], Vec2::new(0.0, 1.0));
        assert_eq!(list.quads[0].corners[2], Vec2::new(10.0, -1.0));
        let mut list = SpriteList::default();
        list.draw_line(Vec2::ONE, Vec2::ONE, Color4::WHITE, 2.0);
        assert_eq!(list.quad_count(), 0);
        list.fill_circle(Vec2::ZERO, 10.0, Color4::WHITE, 0);
        assert_eq!(list.quad_count(), 12);
        let mut list = SpriteList::default();
        list.draw_circle(Vec2::ZERO, 200.0, Color4::WHITE, CircleOptions { thickness: 4.0, segments: 5 });
        assert_eq!(list.quad_count(), 5);
        assert!(near(list.quads[0].corners[0], Vec2::new(202.0, 0.0)));
        assert!(near(list.quads[0].corners[3], Vec2::new(198.0, 0.0)));
        assert_eq!(CircleOptions::default(), CircleOptions { thickness: 1.0, segments: 0 });
    }

    #[test]
    fn the_segment_count_follows_the_radius_within_limits() {
        assert_eq!(segments_for(4.0, 0), 12);
        assert_eq!(segments_for(40.0, 0), 30);
        assert_eq!(segments_for(1000.0, 0), 96);
        assert_eq!(segments_for(1000.0, 7), 7);
        assert_eq!(segments_for(10.0, 2), 12);
    }

    #[test]
    fn the_blend_presets_are_the_csharp_equations() {
        assert_eq!(BlendPreset::default(), BlendPreset::AlphaBlend);
        assert_eq!(BlendPreset::PremultipliedAlpha.to_wgpu(), Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING));
        assert_eq!(BlendPreset::Opaque.to_wgpu(), None);
    }
}
