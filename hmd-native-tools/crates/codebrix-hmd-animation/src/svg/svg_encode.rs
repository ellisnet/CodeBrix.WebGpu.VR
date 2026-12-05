//! Crate-internal: the DRAWING HALF of SVG documents - a [`DrawingSvgShape`]'s draw list for the
//! session's time mapped, command by command, onto the renderer's [`VectorScene`] (groups with
//! opacity and blend modes, clips - several shapes as their UNION -, masks, fills and strokes
//! with solid, gradient and PATTERN paints (a pattern's tile is rendered into a picture before the
//! drawing, at the resolution it is shown at, and repeated), filter effects (the filtered content
//! rendered into a picture and every primitive run on the GPU; svg/svg_filter.rs), luminance and alpha masks, the one plain Gaussian blur, and images whose pixels the
//! application supplied).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kurbo::{Affine, Rect};
use peniko::{BlendMode, Brush, ColorStops, Compose, Fill, Gradient, ImageBrush, ImageQuality, ImageSampler, InterpolationAlphaSpace, Mix};

use crate::color::Color;
use crate::effects::effect_sizes::EffectParams;
use crate::effects::DrawingEffects;
use crate::rendering::{PictureTarget, VectorScene};
use crate::shapes::EncodeContext;
use crate::svg::drawing_svg_shape::DrawingSvgShape;
use crate::svg::svg_draw_command::{SvgClipShape, SvgDrawCommand, SvgDrawList};
use crate::svg::svg_group_node::{SvgBlendMode, SvgMaskKind};
use crate::svg::svg_filter::{self, FilterRaster, SvgFilter, SvgFilterKind};
use crate::svg::svg_paint::{SvgFillRule, SvgGradientStop, SvgPaint, SvgPattern, SvgSpread};

/// What a push left open, closed by its pop.
enum Open {
    /// This many renderer layers (groups, clips) to pop.
    Layers(usize),
    /// A clip of several shapes: the content is in a group of its own; at the pop the shapes
    /// are drawn into a destination-in group (their union keeps the content), then both close.
    Union(Vec<SvgClipShape>),
}

fn rule(r: SvgFillRule) -> Fill {
    match r {
        SvgFillRule::NonZero => Fill::NonZero,
        SvgFillRule::EvenOdd => Fill::EvenOdd,
    }
}

fn extend(s: SvgSpread) -> peniko::Extend {
    match s {
        SvgSpread::Pad => peniko::Extend::Pad,
        SvgSpread::Reflect => peniko::Extend::Reflect,
        SvgSpread::Repeat => peniko::Extend::Repeat,
    }
}

pub(crate) fn blend_mode(b: SvgBlendMode) -> BlendMode {
    let mix = match b {
        SvgBlendMode::Normal => Mix::Normal,
        SvgBlendMode::Multiply => Mix::Multiply,
        SvgBlendMode::Screen => Mix::Screen,
        SvgBlendMode::Overlay => Mix::Overlay,
        SvgBlendMode::Darken => Mix::Darken,
        SvgBlendMode::Lighten => Mix::Lighten,
        SvgBlendMode::ColorDodge => Mix::ColorDodge,
        SvgBlendMode::ColorBurn => Mix::ColorBurn,
        SvgBlendMode::HardLight => Mix::HardLight,
        SvgBlendMode::SoftLight => Mix::SoftLight,
        SvgBlendMode::Difference => Mix::Difference,
        SvgBlendMode::Exclusion => Mix::Exclusion,
        SvgBlendMode::Hue => Mix::Hue,
        SvgBlendMode::Saturation => Mix::Saturation,
        SvgBlendMode::Color => Mix::Color,
        SvgBlendMode::Luminosity => Mix::Luminosity,
        // plus-lighter is a compose mode (sum), not a mix.
        SvgBlendMode::PlusLighter => return BlendMode::new(Mix::Normal, Compose::Plus),
    };
    BlendMode::new(mix, Compose::SrcOver)
}

fn stops(list: &[SvgGradientStop], opacity: f32) -> ColorStops {
    let mut out = ColorStops::new();
    for s in list {
        out.0.push(peniko::ColorStop::from((s.offset, s.color.to_peniko(opacity))));
    }
    out
}

/// A paint as a renderer brush and the brush's own transform (gradients: their
/// gradientTransform, in the path's coordinates). None for a paint that is not drawn.
pub(crate) fn brush(paint: &SvgPaint, opacity: f32) -> Option<(Brush, Option<Affine>)> {
    Some(match paint {
        SvgPaint::Solid(c) => (Brush::Solid(c.to_peniko(opacity)), None),
        SvgPaint::Linear(l) => {
            let g = Gradient::new_linear(l.start, l.end).with_extend(extend(l.spread));
            (Brush::Gradient(Gradient { stops: stops(&l.stops, opacity), interpolation_alpha_space: InterpolationAlphaSpace::Unpremultiplied, ..g }), Some(l.transform))
        }
        SvgPaint::Radial(r) => {
            let g = Gradient::new_two_point_radial(r.focal, r.focal_radius as f32, r.center, r.radius as f32).with_extend(extend(r.spread));
            (Brush::Gradient(Gradient { stops: stops(&r.stops, opacity), interpolation_alpha_space: InterpolationAlphaSpace::Unpremultiplied, ..g }), Some(r.transform))
        }
        // A pattern's brush needs its tile drawn first: DrawingSvgShape::pattern_brush.
        SvgPaint::Pattern(_) => return None,
    })
}

/// The largest side of a picture a shape renders before its drawing (a pattern tile), pixels: a
/// tile shown larger is rendered at this size and scaled up.
const MAX_PICTURE_SIDE: f64 = 2048.0;

/// What a picture rendered before a shape's drawing holds (crate-internal): the key under which
/// its texture is kept from frame to frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PictureKey {
    /// A pattern's tile (its content group) at a pixel size.
    Tile { content: usize, width: u32, height: u32 },
    /// A filtered group's picture: the `ordinal`-th filter met in the encode (depth first), its
    /// `role` (0 the source, 1 the result, 2 + k the k-th primitive's feImage picture), at a
    /// pixel size.
    Filter { ordinal: u32, role: u32, width: u32, height: u32 },
}

/// The pictures a shape renders before its drawing, kept between frames (crate-internal): an entry
/// not used in a frame is let go at the end of that frame's encode.
#[derive(Clone, Default)]
pub(crate) struct SvgPictureCache {
    inner: Arc<Mutex<HashMap<PictureKey, PictureTarget>>>,
}

impl std::fmt::Debug for SvgPictureCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.inner.lock().map(|m| m.len()).unwrap_or(0);
        write!(f, "SvgPictureCache({n} pictures)")
    }
}

/// One encode's use of the cache: the pictures taken (and which were already rendered in this
/// encode: one tile painted by two shapes of the same size is rendered once).
struct Pictures<'c> {
    cache: &'c SvgPictureCache,
    used: HashMap<PictureKey, PictureTarget>,
    /// The filters met so far in the encode.
    filters: u32,
}

impl<'c> Pictures<'c> {
    fn new(cache: &'c SvgPictureCache) -> Pictures<'c> {
        Pictures { cache, used: HashMap::new(), filters: 0 }
    }

    /// The picture for `key` and whether it still has to be rendered in this encode.
    fn take(&mut self, key: PictureKey, width: u32, height: u32) -> Option<(PictureTarget, bool)> {
        if let Some(p) = self.used.get(&key) {
            return Some((p.clone(), false));
        }
        let kept = self.cache.inner.lock().ok().and_then(|m| m.get(&key).cloned());
        let picture = match kept {
            Some(p) if p.size() == (width, height) => p,
            _ => PictureTarget::new(width, height).ok()?,
        };
        self.used.insert(key, picture.clone());
        Some((picture, true))
    }

    /// Keeps exactly the pictures this encode used.
    fn finish(self) {
        if let Ok(mut m) = self.cache.inner.lock() {
            *m = self.used;
        }
    }
}

/// The index of the Pop (or MaskEnd) that closes the push at `start`.
fn matching_end(commands: &[SvgDrawCommand], start: usize) -> usize {
    let mut depth = 0usize;
    for (k, c) in commands.iter().enumerate().skip(start) {
        match c {
            SvgDrawCommand::PushGroup { .. } | SvgDrawCommand::PushClip { .. } | SvgDrawCommand::PushFilter { .. } | SvgDrawCommand::MaskBegin { .. } => depth += 1,
            SvgDrawCommand::Pop | SvgDrawCommand::MaskEnd => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    commands.len()
}

/// The scale of a transform's x and y columns (pixels per unit along each axis).
fn column_scales(m: Affine) -> (f64, f64) {
    let c = m.as_coeffs();
    ((c[0] * c[0] + c[1] * c[1]).sqrt(), (c[2] * c[2] + c[3] * c[3]).sqrt())
}

impl DrawingSvgShape {
    /// Records the shape at the session's time: `transform` takes the shape's calibrated
    /// coordinates to output pixels; `opacity` is the element's (the whole drawing fades as one).
    pub(crate) fn encode(&self, scene: &mut VectorScene, transform: Affine, opacity: f32, ctx: &EncodeContext<'_>) {
        let list = self.draw_list_at(ctx.time);
        if list.commands.is_empty() {
            return;
        }
        let area = ctx.area;
        let fading = opacity < 1.0;
        if fading {
            scene.push_layer(BlendMode::default(), opacity, Affine::IDENTITY, &area);
        }
        let mut pictures = Pictures::new(&self.pictures);
        self.encode_list(&list, scene, transform, ctx, &mut pictures, 0);
        pictures.finish();
        if fading {
            scene.pop_layer();
        }
    }

    /// Records one walked list (the document's, or a pattern tile's) under `transform`.
    fn encode_list(&self, list: &SvgDrawList, scene: &mut VectorScene, transform: Affine, ctx: &EncodeContext<'_>, pictures: &mut Pictures<'_>, depth: u32) {
        self.encode_commands(list, &list.commands, scene, transform, ctx, pictures, depth);
    }

    /// Records a balanced run of a list's commands under `transform` (`list` holds the content
    /// lists its pattern and feImage paints name).
    #[allow(clippy::too_many_arguments)]
    fn encode_commands(&self, list: &SvgDrawList, commands: &[SvgDrawCommand], scene: &mut VectorScene, transform: Affine, ctx: &EncodeContext<'_>, pictures: &mut Pictures<'_>, depth: u32) {
        let area = ctx.area;
        let white = Brush::Solid(Color::WHITE.to_peniko(1.0));
        let mut open: Vec<Open> = Vec::new();
        let mut i = 0;
        while i < commands.len() {
            let command = &commands[i];
            i += 1;
            match command {
                SvgDrawCommand::PushFilter { filter, transform: t } => {
                    // The filtered content (to the matching Pop) is drawn into the filter's
                    // source picture; the walk goes on after it.
                    let end = matching_end(commands, i - 1);
                    self.filter_group(list, &commands[i..end], filter, *t, scene, transform, ctx, pictures, depth);
                    i = end + 1;
                }
                SvgDrawCommand::PushGroup { alpha, blend, isolate: _, blur_std_deviation, transform: t } => {
                    // The renderer keeps a group offscreen whenever it must (another blend mode
                    // inside it, a mask composited into it); it folds the others.
                    let device = transform * *t;
                    let blur = blur_std_deviation.and_then(|s| DrawingEffects::blur(2.0 * s).ok()).and_then(|e| EffectParams::new(&e, device, ctx.scene_rotation));
                    match blur {
                        Some(params) => {
                            // SVG's stdDeviation is the Gaussian's sigma; the crate's blur radius
                            // is two sigma.
                            if *blend != SvgBlendMode::Normal {
                                scene.push_layer(blend_mode(*blend), *alpha, Affine::IDENTITY, &area);
                                scene.push_effects(params, 1.0);
                                open.push(Open::Layers(2));
                            } else {
                                scene.push_effects(params, *alpha);
                                open.push(Open::Layers(1));
                            }
                        }
                        None => {
                            scene.push_layer(blend_mode(*blend), *alpha, Affine::IDENTITY, &area);
                            open.push(Open::Layers(1));
                        }
                    }
                }
                SvgDrawCommand::PushClip { shapes } => match shapes.len() {
                    0 => {
                        // A clip path with nothing in it shows nothing.
                        scene.push_clip_layer(Affine::IDENTITY, &Rect::ZERO);
                        open.push(Open::Layers(1));
                    }
                    1 => {
                        let s = &shapes[0];
                        scene.push_clip_layer_with_rule(rule(s.rule), transform * s.transform, &*s.path);
                        open.push(Open::Layers(1));
                    }
                    _ => {
                        scene.push_layer(BlendMode::default(), 1.0, Affine::IDENTITY, &area);
                        open.push(Open::Union(shapes.clone()));
                    }
                },
                SvgDrawCommand::Fill { path, transform: t, rule: r, paint, opacity, anti_alias: _ } => {
                    let device = transform * *t;
                    let painted = match paint {
                        SvgPaint::Pattern(p) => self.pattern_brush(list, p, device, *opacity, scene, ctx, pictures, depth),
                        other => brush(other, *opacity),
                    };
                    if let Some((b, bt)) = painted {
                        scene.fill(rule(*r), device, &b, bt, &**path);
                    }
                }
                SvgDrawCommand::Stroke { path, transform: t, stroke, anti_alias: _ } => {
                    let device = transform * *t;
                    let painted = match &stroke.paint {
                        SvgPaint::Pattern(p) => self.pattern_brush(list, p, device, stroke.opacity, scene, ctx, pictures, depth),
                        other => brush(other, stroke.opacity),
                    };
                    if let Some((b, bt)) = painted {
                        if stroke.non_scaling {
                            scene.stroke_fixed_width(&stroke.to_kurbo(), device, ctx.drawing, &b, bt, &**path);
                        } else {
                            scene.stroke(&stroke.to_kurbo(), device, &b, bt, &**path);
                        }
                    }
                }
                SvgDrawCommand::Image { source, size, transform: t, smooth } => {
                    if let Some(pixels) = self.image(source) {
                        let (w, h) = (pixels.width().max(1) as f64, pixels.height().max(1) as f64);
                        let place = Affine::scale_non_uniform(size.0 / w, size.1 / h);
                        scene.fill_picture(transform * *t, pixels.image_data(), place, &Rect::new(0.0, 0.0, size.0, size.1), !*smooth, None, 1.0);
                    }
                }
                SvgDrawCommand::MaskBegin { kind, rect, transform: t } => {
                    // What follows is the mask's content, composited destination-in over what
                    // the group drew (outside the mask's region nothing stays): by its
                    // luminance times its alpha (`mask-type: luminance`, the default; Rec. 709
                    // weights on the sRGB-encoded colour, as the C# library's luma filter), or by
                    // its alpha alone (`mask-type: alpha`).
                    match kind {
                        SvgMaskKind::Luminance => scene.push_luminance_mask_layer(1.0, Affine::IDENTITY, &area),
                        SvgMaskKind::Alpha => scene.push_layer(Compose::DestIn, 1.0, Affine::IDENTITY, &area),
                    }
                    scene.push_clip_layer(transform * *t, rect);
                    open.push(Open::Layers(2));
                }
                SvgDrawCommand::MaskEnd | SvgDrawCommand::Pop => match open.pop() {
                    Some(Open::Layers(n)) => {
                        for _ in 0..n {
                            scene.pop_layer();
                        }
                    }
                    Some(Open::Union(shapes)) => {
                        scene.push_layer(Compose::DestIn, 1.0, Affine::IDENTITY, &area);
                        for s in &shapes {
                            scene.fill(rule(s.rule), transform * s.transform, &white, None, &*s.path);
                        }
                        scene.pop_layer();
                        scene.pop_layer();
                    }
                    None => {}
                },
            }
        }
        // A list is always balanced; close anything left open all the same.
        while let Some(o) = open.pop() {
            let n = match o {
                Open::Layers(n) => n,
                Open::Union(_) => 1,
            };
            for _ in 0..n {
                scene.pop_layer();
            }
        }
    }

    /// A FILTERED group: its content (`inner`, the commands up to the filter's Pop) rendered into
    /// a picture of the filter region aligned with the group's user space (`user`: that space to
    /// the walk's output; svg/svg_filter.rs FilterRaster), the feImage primitives' pictures
    /// likewise, the filter's passes run from them into a result picture before the drawing
    /// (rendering/core/filter_runner.rs), and the result drawn back through the same transform,
    /// smoothly sampled. A filter region with no area, or a degenerate transform, draws nothing
    /// (as SVG says for an empty filter region).
    #[allow(clippy::too_many_arguments)]
    fn filter_group(&self, list: &SvgDrawList, inner: &[SvgDrawCommand], filter: &Arc<SvgFilter>, user: Affine, scene: &mut VectorScene, transform: Affine, ctx: &EncodeContext<'_>, pictures: &mut Pictures<'_>, depth: u32) {
        let user_to_device = transform * user;
        let Some(raster) = FilterRaster::new(filter.region, user_to_device) else { return };
        if depth >= 8 || user.determinant().abs() < 1e-12 || transform.determinant().abs() < 1e-12 {
            return;
        }
        let ordinal = pictures.filters;
        pictures.filters += 1;
        let (w, h) = (raster.width, raster.height);
        let key = |role: u32| PictureKey::Filter { ordinal, role, width: w, height: h };
        let area = Rect::new(0.0, 0.0, w as f64, h as f64);
        // Walk output -> raster pixels, and device -> raster pixels (for fixed-width strokes).
        let raster_from_output = raster.raster_from_user * user.inverse();
        let raster_from_device = raster_from_output * transform.inverse();
        let sub_ctx = EncodeContext { time: ctx.time, area, scene_rotation: 0.0, layers: ctx.layers, drawing: raster_from_device * ctx.drawing, reports: ctx.reports, pixel_ratio: ctx.pixel_ratio, cull: None };
        let Some((source, _)) = pictures.take(key(0), w, h) else { return };
        let mut sub = VectorScene::new();
        self.encode_commands(list, inner, &mut sub, raster_from_output, &sub_ctx, pictures, depth + 1);
        scene.pre_render(source.clone(), sub);
        let mut images = Vec::with_capacity(filter.primitives.len());
        for (k, p) in filter.primitives.iter().enumerate() {
            let picture = match (&p.kind, list.pattern_tiles.get(&match p.kind { SvgFilterKind::Image { content } => content, _ => usize::MAX })) {
                (SvgFilterKind::Image { .. }, Some(content)) => pictures.take(key(2 + k as u32), w, h).map(|(picture, _)| {
                    let mut sub = VectorScene::new();
                    // usvg places an feImage's content relative to the primitive subregion's
                    // corner (an element reference as by a use there, a picture fitted into it).
                    let at = raster.raster_from_user * Affine::translate((p.subregion.x0, p.subregion.y0));
                    self.encode_list(content, &mut sub, at, &sub_ctx, pictures, depth + 1);
                    scene.pre_render(picture.clone(), sub);
                    picture
                }),
                _ => None,
            };
            images.push(picture);
        }
        let Some((output, _)) = pictures.take(key(1), w, h) else { return };
        scene.pre_render_filter(svg_filter::lower(filter, &raster, source, images, output.clone()));
        scene.fill_picture(user_to_device * raster.raster_from_user.inverse(), output.stand_in(), Affine::IDENTITY, &area, false, None, 1.0);
    }

    /// A PATTERN paint as an image brush (and the brush's transform in the painted path's space):
    /// the tile - the pattern's content walked in tile coordinates - is rendered before the
    /// drawing into a picture at the resolution the tile is shown at (`device`: the painted path's
    /// space to output pixels, times the pattern's transform; whole pixels, at most
    /// MAX_PICTURE_SIDE a side), and the picture is repeated over the path from the tile's
    /// corner, smoothly sampled (the four texels mixed premultiplied, each wrapped by the repeat,
    /// so the tile's edges meet without a seam), at `opacity`. None: a tile with no content.
    #[allow(clippy::too_many_arguments)]
    fn pattern_brush(&self, list: &SvgDrawList, pattern: &Arc<SvgPattern>, device: Affine, opacity: f32, scene: &mut VectorScene, ctx: &EncodeContext<'_>, pictures: &mut Pictures<'_>, depth: u32) -> Option<(Brush, Option<Affine>)> {
        let tile = list.pattern_tiles.get(&pattern.content)?;
        let (w, h) = (pattern.rect.width(), pattern.rect.height());
        if !(w > 0.0 && h > 0.0) || depth >= 8 {
            return None;
        }
        let (sx, sy) = column_scales(device * pattern.transform);
        let pw = (w * sx).ceil().clamp(1.0, MAX_PICTURE_SIDE) as u32;
        let ph = (h * sy).ceil().clamp(1.0, MAX_PICTURE_SIDE) as u32;
        let (picture, render) = pictures.take(PictureKey::Tile { content: pattern.content, width: pw, height: ph }, pw, ph)?;
        if render {
            let tile_scale = Affine::scale_non_uniform(pw as f64 / w, ph as f64 / h);
            let mut sub = VectorScene::new();
            let tile_ctx = EncodeContext { time: ctx.time, area: Rect::new(0.0, 0.0, pw as f64, ph as f64), scene_rotation: 0.0, layers: ctx.layers, drawing: tile_scale, reports: ctx.reports, pixel_ratio: ctx.pixel_ratio, cull: None };
            self.encode_list(tile, &mut sub, tile_scale, &tile_ctx, pictures, depth + 1);
            scene.pre_render(picture.clone(), sub);
        }
        let sampler = ImageSampler { x_extend: peniko::Extend::Repeat, y_extend: peniko::Extend::Repeat, quality: ImageQuality::Medium, alpha: opacity.clamp(0.0, 1.0) };
        let brush = Brush::Image(ImageBrush { image: picture.stand_in().clone(), sampler });
        // Tile pixels -> tile coordinates -> the pattern's space -> the path's space.
        let place = pattern.transform * Affine::translate((pattern.rect.x0, pattern.rect.y0)) * Affine::scale_non_uniform(w / pw as f64, h / ph as f64);
        Some((brush, Some(place)))
    }
}
