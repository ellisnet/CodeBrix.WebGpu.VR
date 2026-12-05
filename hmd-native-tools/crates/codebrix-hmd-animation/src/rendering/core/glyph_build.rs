//! COVERAGE TEXT, THE CPU HALF (Not in C#; a child of build.rs): a recorded run of glyphs
//! becomes glyph instances - one quad per glyph (or per MERGED glyph, below) on WHOLE DEVICE
//! PIXELS, its texels in a page of the glyph atlas (glyph_pages.rs), its colour and how its edges
//! are made (coverage_blend.rs) - in ONE operation (`Op::Glyphs`) at the run's place in the
//! frame's operations, so draw order, clips and groups are those of every other draw. Or, where
//! coverage text does not apply, the run's glyphs are drawn as outlines exactly as text shapes
//! draw them.
//!
//! THE PLACEMENT (render time, in device pixels): the transform must be a finite uniform scale
//! `s > 0` with a quarter turn `q` and a finite move; a glyph's em size is `size x s` device
//! pixels (to 1/64, at most COVERAGE_TEXT_MAX_SIZE). Positions are rounded ONCE, from each
//! glyph's EXACT device pen: in the run's UPRIGHT frame (the device frame turned back by `q`) its
//! baseline is rounded to a whole pixel (half-way up) and its pen to the nearest
//! 1/COVERAGE_SUBPIXEL_STEPS pixel along the line - so no glyph is more than half a pixel across
//! and an eighth of a pixel along the line from its exact place, whatever the run's origin, and
//! separately drawn runs (a script against its base) keep their exact relation to that bound. The
//! whole part places the quad, the step picks the rasterised glyph. The
//! glyph is rasterised upright and drawn turned: a quarter turn maps whole pixels onto whole
//! pixels, so the turned mask is exactly the turned glyph's coverage. A glyph whose box misses the
//! output is skipped BEFORE it is rasterised; one at a position that is not a number is not drawn.
//!
//! MERGED GLYPHS: where the ink of glyphs of one run, in one colour, shares pixels (kerned pairs,
//! marks, tight letters at small sizes), drawing them one after the other would correct the
//! second glyph's edges as if the background were under it, where the first glyph's ink is. So
//! such glyphs become ONE mask: their coverages combined as glyphs drawn one over the other
//! combine (`a + b - a b`), rasterised once and kept in the atlas under a key made from its
//! members (glyph, step and place relative to the first). Corrected once, the merged mask gives
//! exactly a browser's glyph-by-glyph sRGB-value blend. Glyphs whose ink does not touch keep sharing the
//! atlas one glyph per entry. Overlap is looked for among the 16 glyphs before each glyph in the
//! run's order.

use std::ops::Range;

use codebrix_hmd_gpu::text::{rasterize_outline, GlyphBitmap, GlyphOutline, OutlineCommand};
use kurbo::{Affine, PathEl, Point, Rect};
use peniko::{Brush, Compose, Mix};

use super::{overlaps, Builder, Op};
use crate::rendering::core::coverage_blend::tint_background;
use crate::rendering::core::glyph_notes::Under;
use crate::rendering::core::glyph_pages::{GlyphKey, PlacedGlyph};
use crate::rendering::vector_scene::SceneGlyph;
use crate::rendering::TextBackdrop;
use crate::shapes::glyph_key;
use crate::text::font_face::FontFace;
use crate::text::{CoverageBackground, COVERAGE_SUBPIXEL_STEPS, COVERAGE_TEXT_MAX_SIZE};

/// The alpha from which a solid rectangle counts as the background of the text over it
/// (CoverageBackground::Auto): its own colour, what shows through it (at most a tenth) left out -
/// a tooltip's box of white at 0xF2, say.
pub(crate) const NEARLY_OPAQUE: f32 = 0.9;

/// How far back in a run a glyph's ink is compared for overlap (glyphs).
const OVERLAP_WINDOW: usize = 16;

/// The `back` of an instance written with plain coverage alpha (no correction): any negative
/// red. glyphs.wgsl tests `back.x < 0`.
pub(crate) const PLAIN: [f32; 3] = [-1.0, -1.0, -1.0];

/// One glyph as the GPU draws it (64 bytes, `#[repr(C)]` plain data): its device rectangle (x0 y0
/// x1 y1, whole pixels), its upright texels in its page (x0 y0 x1 y1), its straight sRGB-encoded
/// colour and alpha, and the sRGB-encoded background its edges are corrected for ([`PLAIN`]: no
/// correction) with the quarter turn in `w`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct GlyphInstance {
    pub(crate) rect: [f32; 4],
    pub(crate) texel: [f32; 4],
    pub(crate) color: [f32; 4],
    pub(crate) back: [f32; 4],
}

/// A run of instances drawn from one page: the page's serial (its content) and slot (its texture).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GlyphDraw {
    pub(crate) page: u64,
    pub(crate) slot: u64,
    pub(crate) instances: Range<u32>,
}

/// What a push does to a rectangle filled under it, for CoverageBackground::Auto: a rectangular
/// clip (its device box), a clip of another shape, or a group (whose level the notes keep).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ClipBox {
    Rect(Rect),
    Other,
    Group,
}

/// How a run's edges are made.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Edges {
    /// Corrected for this background (sRGB-encoded).
    For([f32; 3]),
    /// Corrected for the background each glyph's colour implies.
    Tint,
    /// Plain coverage alpha.
    Plain,
}

/// The quarter turn (0..3: 0, 90, 180, 270 degrees clockwise on the screen) and the uniform
/// scale of a transform, None when it is anything else (a skew, a non-uniform scale, another
/// angle, a mirror, no scale) or not finite (its move included).
pub(crate) fn quarter_turn(t: Affine) -> Option<(u8, f64)> {
    let k = t.as_coeffs();
    if !k.iter().all(|v| v.is_finite()) {
        return None;
    }
    let [a, b, c, d, _, _] = k;
    let s = (a * d - b * c).abs().sqrt();
    if s <= 1e-9 || !s.is_finite() {
        return None;
    }
    let eps = s * 1e-6;
    let near = |x: f64, y: f64| (x - y).abs() <= eps;
    if near(b, 0.0) && near(c, 0.0) {
        if near(a, s) && near(d, s) {
            return Some((0, s));
        }
        if near(a, -s) && near(d, -s) {
            return Some((2, s));
        }
    }
    if near(a, 0.0) && near(d, 0.0) {
        if near(b, s) && near(c, -s) {
            return Some((1, s));
        }
        if near(b, -s) && near(c, s) {
            return Some((3, s));
        }
    }
    None
}

/// A device point in the upright frame of a quarter turn (the device frame turned back).
pub(crate) fn to_upright(q: u8, p: Point) -> Point {
    match q {
        1 => Point::new(p.y, -p.x),
        2 => Point::new(-p.x, -p.y),
        3 => Point::new(-p.y, p.x),
        _ => p,
    }
}

/// An upright point on the device (the quarter turn applied).
pub(crate) fn from_upright(q: u8, p: Point) -> Point {
    match q {
        1 => Point::new(-p.y, p.x),
        2 => Point::new(-p.x, -p.y),
        3 => Point::new(p.y, -p.x),
        _ => p,
    }
}

/// Where a glyph's pen goes, in the upright frame: the whole pixel of the pen and baseline, and
/// the subpixel step of the pen along the line (rounding half-way up on both axes, so a position
/// snaps the same anywhere on the output).
pub(crate) fn snap_pen(upright: Point) -> (i64, i64, u32) {
    let steps = COVERAGE_SUBPIXEL_STEPS as i64;
    let u = (upright.x * steps as f64 + 0.5).floor() as i64;
    (u.div_euclid(steps), (upright.y + 0.5).floor() as i64, u.rem_euclid(steps) as u32)
}

/// The device rectangle of a glyph bitmap placed at an upright pen (whole pixels), turned.
pub(crate) fn device_rect(q: u8, pen_x: i64, pen_y: i64, left: i32, top: i32, width: u32, height: u32) -> Rect {
    let x0 = (pen_x + left as i64) as f64;
    let y0 = (pen_y + top as i64) as f64;
    let a = from_upright(q, Point::new(x0, y0));
    let b = from_upright(q, Point::new(x0 + width as f64, y0 + height as f64));
    Rect::from_points(a, b)
}

/// A face's outline in font units as the core rasteriser's commands.
fn outline_commands(elements: &[PathEl]) -> GlyphOutline {
    let p = |p: Point| (p.x as f32, p.y as f32);
    let commands = elements
        .iter()
        .map(|e| match *e {
            PathEl::MoveTo(a) => {
                let (x, y) = p(a);
                OutlineCommand::MoveTo { x, y }
            }
            PathEl::LineTo(a) => {
                let (x, y) = p(a);
                OutlineCommand::LineTo { x, y }
            }
            PathEl::QuadTo(c, a) => {
                let ((cx, cy), (x, y)) = (p(c), p(a));
                OutlineCommand::QuadTo { cx, cy, x, y }
            }
            PathEl::CurveTo(c0, c1, a) => {
                let ((c0x, c0y), (c1x, c1y), (x, y)) = (p(c0), p(c1), p(a));
                OutlineCommand::CurveTo { c0x, c0y, c1x, c1y, x, y }
            }
            PathEl::ClosePath => OutlineCommand::Close,
        })
        .collect();
    GlyphOutline::from_commands(commands)
}

/// A glyph of a face rasterised upright at an em size in device pixels, its pen moved `step /
/// COVERAGE_SUBPIXEL_STEPS` of a pixel to the right.
pub(crate) fn rasterize_face_glyph(face: &FontFace, key: u32, size: f32, step: u32) -> GlyphBitmap {
    let outline = face.outline(key);
    rasterize_outline(&outline_commands(&outline.elements), face.units_per_em, size, step as f32 / COVERAGE_SUBPIXEL_STEPS as f32)
}

/// The coverage of glyph bitmaps drawn one over the other, combined into one bitmap: each
/// member is (its coverage texels, its upright place: left, top, width, height) relative to a
/// common pen; texel by texel `a + b - a b`, rounded.
pub(crate) fn merge_coverage(members: &[(Vec<u8>, i64, i64, u32, u32)]) -> GlyphBitmap {
    let x0 = members.iter().map(|m| m.1).min().unwrap_or(0);
    let y0 = members.iter().map(|m| m.2).min().unwrap_or(0);
    let x1 = members.iter().map(|m| m.1 + m.3 as i64).max().unwrap_or(0);
    let y1 = members.iter().map(|m| m.2 + m.4 as i64).max().unwrap_or(0);
    let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let mut coverage = vec![0u8; (w * h) as usize];
    for (texels, left, top, mw, mh) in members {
        for row in 0..*mh as i64 {
            for col in 0..*mw as i64 {
                let b = texels[(row * *mw as i64 + col) as usize] as u32;
                let at = ((top - y0 + row) * w as i64 + (left - x0 + col)) as usize;
                let a = coverage[at] as u32;
                coverage[at] = ((a * 255 + b * 255 - a * b + 127) / 255) as u8;
            }
        }
    }
    GlyphBitmap { width: w, height: h, left: x0 as i32, top: y0 as i32, coverage }
}

/// One glyph of a run, placed (phase one of a run).
struct Placed {
    pen_x: i64,
    pen_y: i64,
    step: u32,
    size: u32,
    face: u64,
    glyph: u32,
    color: [f32; 4],
    at: PlacedGlyph,
    /// Its ink in the upright frame (the bitmap without its empty border): x0 y0 x1 y1.
    ink: [i64; 4],
}

impl Builder {
    /// The rectangular clips' box around a rectangle filled now (None: under a clip of another
    /// shape).
    fn opaque_clip(&self) -> Option<Rect> {
        let mut r = self.viewport;
        for c in &self.clip_boxes {
            match c {
                ClipBox::Rect(b) => r = r.intersect(*b),
                ClipBox::Other => return None,
                ClipBox::Group => {}
            }
        }
        (r.width() > 0.0 && r.height() > 0.0).then_some(r)
    }

    /// Before a fill is drawn in a frame with coverage text: when it is a SOLID fill at least
    /// [`NEARLY_OPAQUE`] opaque, tells the notes what it is - its colour, the part the rectangular
    /// clips show (its exact box for a rectangle), and for another shape its path in the scene
    /// (`path`: its elements' range, `transform`, `even_odd`) for the containment test - and the
    /// draw then notes it as such (glyph_notes.rs).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn note_opaque_fill(&mut self, els: &[PathEl], path: Range<u32>, transform: Affine, even_odd: bool, brush: &Brush, alpha: f32, tint: Option<[f32; 4]>) {
        self.notes.pending = None;
        let Brush::Solid(c) = brush else { return };
        if tint.is_some() || alpha * c.components[3] < NEARLY_OPAQUE {
            return;
        }
        let Some(clip) = self.opaque_clip() else { return };
        let color = [c.components[0], c.components[1], c.components[2]];
        let solid = match super::device_rect(els, transform) {
            Some(rect) => crate::rendering::core::glyph_notes::Solid { color, shown: rect.intersect(clip), path: None },
            None => crate::rendering::core::glyph_notes::Solid { color, shown: clip, path: Some((path, transform, even_odd)) },
        };
        if solid.shown.width() > 0.0 && solid.shown.height() > 0.0 {
            self.notes.pending = Some(solid);
        }
    }

    /// The clip-box stack's entry for a push (see [`ClipBox`]).
    pub(super) fn push_clip_box(&mut self, item: &crate::rendering::vector_scene::Item, els: &[PathEl], isolate: bool) {
        use crate::rendering::vector_scene::Item;
        let entry = match item {
            Item::PushClip { transform, .. } => super::device_rect(els, *transform).map_or(ClipBox::Other, ClipBox::Rect),
            Item::PushLayer { blend, alpha, transform, .. } if blend.mix == Mix::Normal && blend.compose == Compose::SrcOver && *alpha >= 1.0 && !isolate => super::device_rect(els, *transform).map_or(ClipBox::Other, ClipBox::Rect),
            _ => ClipBox::Group,
        };
        self.clip_boxes.push(entry);
    }

    /// How a run whose device box is `bbox` makes its edges (the arithmetic is coverage_blend.rs's).
    /// THE RULE: a run's own background colour wins; `FromTint` corrects for the colour the text's
    /// tint implies; `Page` keeps the plain coverage; `Auto` asks the frame's notes what lies under
    /// the run (glyph_notes.rs) - a solid fill that holds it (corrected for that colour), other
    /// content of the layer (corrected for the tint), or nothing of the layer, when the renderer's
    /// [`TextBackdrop`] decides (a page: plain; a colour: corrected for it; unknown: the tint).
    fn run_edges(&self, background: CoverageBackground, bbox: Rect, elements: &[PathEl]) -> Edges {
        let color = |c: crate::Color| [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0];
        match background {
            CoverageBackground::Color(c) => Edges::For(color(c)),
            CoverageBackground::FromTint => Edges::Tint,
            CoverageBackground::Page => Edges::Plain,
            CoverageBackground::Auto => match self.notes.under(bbox, elements) {
                // A solid fill holds the text: corrected for it.
                Under::Fill(c) => Edges::For(c),
                // Content of the layer under the text, no one known colour: still blended in
                // linear light - corrected for the colour the text's tint implies.
                Under::Something => Edges::Tint,
                // Nothing of the layer under it: what lies under the layer.
                Under::Nothing => match self.backdrop {
                    TextBackdrop::Page => Edges::Plain,
                    TextBackdrop::Color(c) => Edges::For(color(c)),
                    TextBackdrop::Unknown => Edges::Tint,
                },
            },
        }
    }

    /// A coverage-text run (see the module's text): instances in one operation, or the glyphs as
    /// outlines where coverage text does not apply.
    pub(super) fn draw_glyph_run(&mut self, glyphs: &[SceneGlyph], faces: &[std::rc::Rc<FontFace>], elements: &[PathEl], transform: Affine, background: CoverageBackground) {
        let placement = quarter_turn(transform).filter(|(_, s)| glyphs.iter().all(|g| {
            let size = g.size as f64 * s;
            size.is_finite() && size <= COVERAGE_TEXT_MAX_SIZE as f64
        }));
        let Some((q, s)) = placement else {
            if transform.as_coeffs().iter().all(|v| v.is_finite()) {
                self.stats.coverage_fallbacks += 1;
                self.draw_glyphs_as_outlines(glyphs, faces, transform);
            } else {
                self.stats.culled += 1;
            }
            return;
        };
        self.stats.draws += 1;
        // Positions are rounded ONCE: each glyph's exact device pen, then its baseline row and
        // pen step (no rounding of the run's origin before).
        let t = transform;
        // Phase one: every glyph that can show placed (rasterised the first time).
        let mut placed: Vec<Placed> = Vec::with_capacity(glyphs.len());
        for g in glyphs {
            let Some(face) = faces.get(g.face as usize) else { continue };
            let pen = t * Point::new(g.x as f64, g.y as f64);
            if !(pen.x.is_finite() && pen.y.is_finite()) {
                continue;
            }
            let size = g.size as f64 * s;
            let Some(em) = size_key(size as f32) else { continue };
            let (pen_x, pen_y, step) = snap_pen(to_upright(q, pen));
            // Culled BEFORE it is rasterised: its outline's box (font units) at the size, grown
            // by two pixels for the rasteriser's border and the step.
            let Some(b) = face.outline(g.key).bounds else { continue };
            let k = em as f64 / 64.0 / face.units_per_em as f64;
            let upright = Rect::new(pen_x as f64 + b.x0 * k - 2.0, pen_y as f64 - b.y1 * k - 2.0, pen_x as f64 + b.x1 * k + 3.0, pen_y as f64 - b.y0 * k + 2.0);
            let device = Rect::from_points(from_upright(q, Point::new(upright.x0, upright.y0)), from_upright(q, Point::new(upright.x1, upright.y1)));
            if !overlaps(&device, &self.viewport) {
                continue;
            }
            let key = GlyphKey { face: face.id, glyph: g.key, size: em, step, merged: 0 };
            let Some(at) = self.glyph_pages.glyph(key, || rasterize_face_glyph(face, g.key, em as f32 / 64.0, step)) else {
                // Larger than a page (an outline far beyond its em): this glyph as an outline.
                self.stats.coverage_fallbacks += 1;
                self.draw_glyphs_as_outlines(std::slice::from_ref(g), faces, transform);
                continue;
            };
            let r = at.glyph.rect;
            if r.is_empty() {
                continue;
            }
            let (x0, y0) = (pen_x + at.glyph.left as i64, pen_y + at.glyph.top as i64);
            let ink = [x0 + 1, y0 + 1, x0 + r.width as i64 - 1, y0 + r.height as i64 - 1];
            placed.push(Placed { pen_x, pen_y, step, size: em, face: face.id, glyph: g.key, color: g.color, at, ink });
        }
        // Phase two: glyphs of one colour whose ink shares pixels, grouped (each group a list of
        // indices, in the run's order).
        let mut group_of: Vec<usize> = (0..placed.len()).collect();
        for i in 0..placed.len() {
            for j in i.saturating_sub(OVERLAP_WINDOW)..i {
                let (a, b) = (&placed[i], &placed[j]);
                let meet = a.ink[0] < b.ink[2] && b.ink[0] < a.ink[2] && a.ink[1] < b.ink[3] && b.ink[1] < a.ink[3];
                if meet && a.color == b.color {
                    let (gi, gj) = (find(&mut group_of, i), find(&mut group_of, j));
                    if gi != gj {
                        group_of[gi.max(gj)] = gi.min(gj);
                    }
                }
            }
        }
        // Phase three: one instance per single glyph or merged group, in the run's order.
        let start = self.glyph_instances.len();
        let mut bbox: Option<Rect> = None;
        // A group's root is its first member (unions link to the smaller index).
        let mut groups: Vec<Vec<usize>> = vec![Vec::new(); placed.len()];
        for i in 0..placed.len() {
            let root = find(&mut group_of, i);
            groups[root].push(i);
        }
        for members in groups.iter().filter(|m| !m.is_empty()) {
            let first = &placed[members[0]];
            let (pen_x, pen_y, color) = (first.pen_x, first.pen_y, first.color);
            let at = if members.len() == 1 {
                first.at
            } else {
                match self.merged_glyph(&placed, members) {
                    Some(at) => at,
                    None => continue,
                }
            };
            let r = at.glyph.rect;
            let rect = device_rect(q, pen_x, pen_y, at.glyph.left, at.glyph.top, r.width, r.height);
            if !overlaps(&rect, &self.viewport) {
                continue;
            }
            bbox = Some(bbox.map_or(rect, |b| b.union(rect)));
            self.glyph_instances.push(GlyphInstance {
                rect: [rect.x0 as f32, rect.y0 as f32, rect.x1 as f32, rect.y1 as f32],
                texel: [r.x as f32, r.y as f32, (r.x + r.width) as f32, (r.y + r.height) as f32],
                color,
                back: [0.0, 0.0, 0.0, q as f32],
            });
            self.stats.coverage_glyphs += members.len();
            self.push_glyph_draw(at.page, at.slot);
        }
        let Some(bbox) = bbox else {
            self.stats.culled += 1;
            return;
        };
        let edges = self.run_edges(background, bbox, elements);
        for inst in &mut self.glyph_instances[start..] {
            let b = match edges {
                Edges::For(c) => c,
                Edges::Tint => tint_background(inst.color),
                Edges::Plain => PLAIN,
            };
            inst.back = [b[0], b[1], b[2], inst.back[3]];
        }
        self.grow_content(bbox.intersect(self.viewport));
        self.batch_boxes.clear();
    }

    /// The merged mask of a group of placed glyphs (see the module's text): taken from the atlas
    /// under its members' key, or combined from the members' coverage and placed there.
    fn merged_glyph(&mut self, placed: &[Placed], members: &[usize]) -> Option<PlacedGlyph> {
        let base = &placed[members[0]];
        let mut hash = crate::rendering::GeometryKey::new();
        hash.word(0x6d65_7267);
        for &j in members {
            let m = &placed[j];
            hash.word(m.face);
            hash.word(m.glyph as u64 | (m.step as u64) << 32 | (m.size as u64) << 40);
            hash.word((m.pen_x - base.pen_x) as u64);
            hash.word((m.pen_y - base.pen_y) as u64);
        }
        let key = GlyphKey { face: 0, glyph: 0, size: base.size, step: 0, merged: hash.finish() };
        if !self.glyph_pages.contains(&key) {
            let parts: Vec<(Vec<u8>, i64, i64, u32, u32)> = members
                .iter()
                .map(|&j| {
                    let m = &placed[j];
                    let r = m.at.glyph.rect;
                    (self.glyph_pages.coverage(&m.at), m.pen_x - base.pen_x + m.at.glyph.left as i64, m.pen_y - base.pen_y + m.at.glyph.top as i64, r.width, r.height)
                })
                .collect();
            let bitmap = merge_coverage(&parts);
            return self.glyph_pages.glyph(key, || bitmap);
        }
        self.glyph_pages.glyph(key, empty_bitmap)
    }

    /// Adds the newest instance to the frame's glyph draws: the open `Op::Glyphs` when it is the
    /// last operation (same page: the same draw), else a new operation.
    fn push_glyph_draw(&mut self, page: u64, slot: u64) {
        let i = self.glyph_instances.len() as u32 - 1;
        let draws = self.glyph_draws.len() as u32;
        if let Some(Op::Glyphs { draws: open }) = self.ops.last_mut() {
            if open.end == draws {
                if let Some(last) = self.glyph_draws.last_mut() {
                    if last.page == page && last.instances.end == i {
                        last.instances.end = i + 1;
                        return;
                    }
                }
                self.glyph_draws.push(GlyphDraw { page, slot, instances: i..i + 1 });
                open.end = draws + 1;
                return;
            }
        }
        self.glyph_draws.push(GlyphDraw { page, slot, instances: i..i + 1 });
        self.ops.push(Op::Glyphs { draws: draws..draws + 1 });
    }

    /// The run's glyphs as filled outlines, each as a text shape records it (the renderer's
    /// geometry cache keeps their flattened fans).
    fn draw_glyphs_as_outlines(&mut self, glyphs: &[SceneGlyph], faces: &[std::rc::Rc<FontFace>], transform: Affine) {
        for g in glyphs {
            let Some(face) = faces.get(g.face as usize) else { continue };
            let outline = face.outline(g.key);
            let s = (g.size / face.units_per_em) as f64;
            let local = Affine::translate((g.x as f64, g.y as f64)) * Affine::scale_non_uniform(s, -s);
            let brush = Brush::Solid(peniko::color::AlphaColor::new(g.color));
            self.draw(&outline.elements, glyph_key(face.id, g.key), None, false, transform * local, &brush, None, None, None);
        }
    }
}

/// The group a glyph is in (union-find with path halving).
fn find(group_of: &mut [usize], mut i: usize) -> usize {
    while group_of[i] != i {
        group_of[i] = group_of[group_of[i]];
        i = group_of[i];
    }
    i
}

/// An empty bitmap (a key that is held is never rasterised: this is never called for it).
fn empty_bitmap() -> GlyphBitmap {
    GlyphBitmap { width: 0, height: 0, left: 0, top: 0, coverage: Vec::new() }
}

/// The em size key of coverage text: the size to the nearest 1/64 device pixel; None for a size
/// that cannot be drawn.
pub(crate) fn size_key(size: f32) -> Option<u32> {
    if !size.is_finite() || size <= 0.0 || size > COVERAGE_TEXT_MAX_SIZE {
        return None;
    }
    Some(((size * 64.0 + 0.5).floor() as u32).max(1))
}
