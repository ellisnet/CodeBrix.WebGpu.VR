//! [`rasterize_glyph`] and [`rasterize_outline`]: an outline turned into COVERAGE - one byte a
//! pixel, 0 nothing to 255 fully inside - by ab_glyph_rasterizer (exact area coverage of line
//! segments; quadratic and cubic curves are drawn as short lines by the rasteriser; the signed
//! coverage it accumulates is taken by magnitude and clamped to 1, which fills overlapping
//! contours as fonts need), in a [`GlyphBitmap`] placed relative to the glyph's pen position.
//! Used by the glyph atlas, by [`render_paragraph`](crate::text::render_paragraph) and by the 2D
//! drawings' renderer (codebrix-hmd-animation) for outlines of its own.

use ab_glyph_rasterizer::{point, Point, Rasterizer};

use crate::text::font::Font;
use crate::text::outline::{glyph_outline, GlyphOutline, OutlineCommand};

/// The largest em size, in pixels, a glyph is rasterised at (a larger size gives an empty
/// bitmap): far beyond text on a screen, and a guard against a size that would ask for gigabytes.
pub const MAX_RASTER_SIZE: f32 = 2048.0;

/// A rasterised glyph: coverage, one byte a pixel (0 = nothing, 255 = fully inside), rows from the
/// top, and where the bitmap sits. A glyph without ink gives an empty bitmap (0 x 0).
///
/// THE BITMAP'S PLACE: its top-left corner is `left` pixels to the right of the glyph's pen
/// position and `top` pixels DOWN from the baseline (`top` is negative for ink above the baseline,
/// as nearly all of it is). The bitmap keeps one empty pixel on every side of the ink, so that a
/// linearly filtered quad of it fades to nothing at its edge.
#[derive(Clone, PartialEq, Eq)]
pub struct GlyphBitmap {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// From the pen position to the bitmap's left edge, pixels (right is positive).
    pub left: i32,
    /// From the baseline to the bitmap's top edge, pixels (DOWN is positive).
    pub top: i32,
    /// `width * height` bytes of coverage, row by row from the top.
    pub coverage: Vec<u8>,
}

impl GlyphBitmap {
    /// True when the bitmap has no pixels (a glyph without ink).
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// The empty bitmap.
    pub(crate) fn empty() -> GlyphBitmap {
        GlyphBitmap { width: 0, height: 0, left: 0, top: 0, coverage: Vec::new() }
    }
}

impl std::fmt::Debug for GlyphBitmap {
    /// The size and place (not the coverage).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlyphBitmap").field("width", &self.width).field("height", &self.height).field("left", &self.left).field("top", &self.top).finish_non_exhaustive()
    }
}

/// Rasterises glyph `glyph_id` of `font` at an em size in pixels, its pen position moved
/// `offset_x` pixels to the right (0 for a glyph on a whole pixel; a fraction for a subpixel
/// position). Glyph 0 is the font's `.notdef` glyph. An empty bitmap for a glyph without ink, a
/// size that is not a positive number or one above [`MAX_RASTER_SIZE`].
pub fn rasterize_glyph(font: &Font, glyph_id: u32, size: f32, offset_x: f32) -> GlyphBitmap {
    rasterize_outline(&glyph_outline(font, glyph_id), font.units_per_em(), size, offset_x)
}

/// Rasterises an outline in font units (y up) with `units_per_em` units to the em, at an em size
/// in pixels, moved `offset_x` pixels to the right - the step [`rasterize_glyph`] takes after
/// reading the outline, for an outline of the caller's own (or one changed by the caller). A
/// contour left open is closed.
pub fn rasterize_outline(outline: &GlyphOutline, units_per_em: f32, size: f32, offset_x: f32) -> GlyphBitmap {
    let Some(bounds) = outline.bounds else {
        return GlyphBitmap::empty();
    };
    if !size.is_finite() || size <= 0.0 || size > MAX_RASTER_SIZE || !units_per_em.is_finite() || units_per_em <= 0.0 {
        return GlyphBitmap::empty();
    }
    let offset_x = if offset_x.is_finite() { offset_x } else { 0.0 };
    let scale = size / units_per_em;
    // Pixels: x right, y DOWN from the baseline; one empty pixel round the ink.
    let left = (bounds.min_x * scale + offset_x).floor() as i32 - 1;
    let right = (bounds.max_x * scale + offset_x).ceil() as i32 + 1;
    let top = (-bounds.max_y * scale).floor() as i32 - 1;
    let bottom = (-bounds.min_y * scale).ceil() as i32 + 1;
    let (width, height) = ((right - left).max(0) as u32, (bottom - top).max(0) as u32);
    if width <= 2 || height <= 2 {
        return GlyphBitmap::empty();
    }
    let (ox, oy) = (offset_x - left as f32, -top as f32);
    let map = |x: f32, y: f32| -> Point { point(x * scale + ox, oy - y * scale) };

    let mut rasterizer = Rasterizer::new(width as usize, height as usize);
    let mut start: Option<Point> = None;
    let mut current = point(0.0, 0.0);
    let close = |rasterizer: &mut Rasterizer, from: Point, to: Option<Point>| {
        if let Some(to) = to {
            if from != to {
                rasterizer.draw_line(from, to);
            }
        }
    };
    for command in &outline.commands {
        match *command {
            OutlineCommand::MoveTo { x, y } => {
                close(&mut rasterizer, current, start);
                current = map(x, y);
                start = Some(current);
            }
            OutlineCommand::LineTo { x, y } => {
                let to = map(x, y);
                rasterizer.draw_line(current, to);
                current = to;
            }
            OutlineCommand::QuadTo { cx, cy, x, y } => {
                let to = map(x, y);
                rasterizer.draw_quad(current, map(cx, cy), to);
                current = to;
            }
            OutlineCommand::CurveTo { c0x, c0y, c1x, c1y, x, y } => {
                let to = map(x, y);
                rasterizer.draw_cubic(current, map(c0x, c0y), map(c1x, c1y), to);
                current = to;
            }
            OutlineCommand::Close => {
                close(&mut rasterizer, current, start);
                if let Some(s) = start.take() {
                    current = s;
                }
            }
        }
    }
    close(&mut rasterizer, current, start);

    let mut coverage = vec![0u8; (width * height) as usize];
    rasterizer.for_each_pixel(|index, alpha| {
        // The accumulated winding can exceed 1 where contours overlap (non-zero fill).
        coverage[index] = (alpha.abs().min(1.0) * 255.0 + 0.5) as u8;
    });
    GlyphBitmap { width, height, left, top, coverage }
}
