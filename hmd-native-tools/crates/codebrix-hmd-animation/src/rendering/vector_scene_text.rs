//! Text through the low-level door (Not in C#): [`VectorScene::draw_text_layout`] draws a laid-out
//! text - as filled glyph outlines or as COVERAGE TEXT ([`TextRendering`]) - and the
//! crate-internal recording of coverage-text runs that the text shapes use.

use std::rc::Rc;

use kurbo::Affine;
use peniko::{Brush, Fill};

use crate::rendering::vector_scene::{Item, SceneGlyph};
use crate::rendering::VectorScene;
use crate::shapes::glyph_key;
use crate::text::font_face::FontFace;
use crate::text::{CoverageBackground, TextLayoutResult, TextRendering};

/// One coverage-text run of a [`VectorScene`] (read-only; [`VectorScene::coverage_runs`]; Not in
/// C#): the transform from its units to output pixels, how many glyphs it holds and the
/// background its edges are made for.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CoverageRun {
    /// From the run's units to output pixels.
    pub transform: Affine,
    /// The glyphs it holds (each with ink, in a colour with alpha above 0).
    pub glyphs: usize,
    /// What its edges are made for.
    pub background: CoverageBackground,
}

impl VectorScene {
    /// Draws a laid-out text (a [`TextLayoutResult`] of [`TextLayoutEngine`](crate::text::TextLayoutEngine):
    /// its units, top-left origin, y down) under `transform` (those units to output pixels), in
    /// `color` - or in a run's own colour where the layout's runs give one ([`TextRunDescriptor`](crate::text::TextRunDescriptor)).
    /// [`TextRendering::Outlines`] fills each glyph's outline (the renderer keeps each glyph's
    /// flattened geometry, as for text shapes); [`TextRendering::Coverage`] draws the glyphs as
    /// coverage text, falling back to outlines by itself where coverage text does not apply (its
    /// rules: [`TextRendering`]). A run with a gradient or picture fill is drawn as outlines with
    /// that fill. Draw order, clips and groups are the scene's, as for any fill. Not in C#.
    pub fn draw_text_layout(&mut self, layout: &TextLayoutResult, transform: Affine, color: peniko::Color, rendering: TextRendering) {
        let coverage = match rendering {
            TextRendering::Coverage(background) if self.coverage_text_allowed() => Some(background),
            _ => None,
        };
        let mut run = coverage.map(|b| self.begin_glyph_run(b));
        for cluster in layout.clusters() {
            if cluster.glyphs.is_empty() {
                continue;
            }
            let own = &layout.runs()[cluster.run_index()];
            let fill = own.fill().map(|f| f.to_brush(color.components[3]));
            let solid = own.color().map_or(color, |c| c.to_peniko(color.components[3]));
            if run.is_some() && fill.is_none() {
                let size = cluster.scale * cluster.face.units_per_em;
                for g in &cluster.glyphs {
                    self.push_run_glyph(&cluster.face, g.key, g.x, g.y, size, solid.components);
                }
                continue;
            }
            // Outlines: the cluster's own fill, or its colour - after the run so far, so that the
            // order is kept.
            if let Some(start) = run {
                self.end_glyph_run(start, transform);
                run = coverage.map(|b| self.begin_glyph_run(b));
            }
            let (brush, gradient) = match fill {
                Some(f) => (f, true),
                None => (Brush::Solid(solid), false),
            };
            for g in &cluster.glyphs {
                let outline = cluster.face.outline(g.key);
                let local = cluster.glyph_transform(g);
                let brush_transform = if gradient { Some(local.inverse()) } else { None };
                self.fill_cached(Fill::NonZero, transform, local, &brush, brush_transform, &outline.elements, glyph_key(cluster.face.id, g.key));
            }
        }
        if let Some(start) = run {
            self.end_glyph_run(start, transform);
        }
    }

    /// The coverage-text runs recorded so far, in order: what a test (or a tool) can read of a
    /// scene's text without drawing it (Not in C#). Text recorded as outlines (the default, or a
    /// fallback decided when the scene is recorded - a paint look, a mask, a fill) is fills, not
    /// runs; the fallbacks decided when the scene is drawn (a transform, a size) are not known yet.
    pub fn coverage_runs(&self) -> Vec<CoverageRun> {
        self.items
            .iter()
            .filter_map(|i| match i {
                Item::Glyphs { transform, glyphs, background } => Some(CoverageRun { transform: *transform, glyphs: (glyphs.end - glyphs.start) as usize, background: *background }),
                _ => None,
            })
            .collect()
    }

    /// True when coverage text can be recorded here: outside a mask (a coverage group) and with
    /// no session paint look (line or flat drawing) - otherwise text is recorded as outlines,
    /// which those apply to.
    pub(crate) fn coverage_text_allowed(&self) -> bool {
        if self.coverage_depth > 0 {
            return false;
        }
        !matches!(&self.look, Some(look) if look.paint != crate::drawing_session_paint::SessionPaint::AsAuthored)
    }

    /// The text rendering a session's text uses: the session render's override, else its own.
    pub(crate) fn text_rendering_for(&self, own: TextRendering) -> TextRendering {
        self.text_override.unwrap_or(own)
    }

    /// Starts a coverage-text run; returns its first glyph's index (for [`end_glyph_run`]).
    pub(crate) fn begin_glyph_run(&mut self, background: CoverageBackground) -> (u32, CoverageBackground) {
        (self.glyphs.len() as u32, background)
    }

    /// Adds a glyph to the open run: its face, outline key, pen position on the baseline and em
    /// size in the run's units (y down), and its straight sRGB colour with alpha.
    pub(crate) fn push_run_glyph(&mut self, face: &Rc<FontFace>, key: u32, x: f32, y: f32, size: f32, color: [f32; 4]) {
        if color[3].is_nan() || color[3] <= 0.0 {
            return;
        }
        let index = match self.faces.iter().rposition(|f| Rc::ptr_eq(f, face)) {
            Some(i) => i,
            None => {
                self.faces.push(face.clone());
                self.faces.len() - 1
            }
        };
        self.glyphs.push(SceneGlyph { face: index as u32, key, x, y, size, color });
    }

    /// Ends a run: recorded when it holds a glyph, under `transform` (the run's units to output
    /// pixels).
    pub(crate) fn end_glyph_run(&mut self, start: (u32, CoverageBackground), transform: Affine) {
        let (first, background) = start;
        let end = self.glyphs.len() as u32;
        if end > first {
            self.items.push(Item::Glyphs { transform, glyphs: first..end, background });
        }
    }
}
