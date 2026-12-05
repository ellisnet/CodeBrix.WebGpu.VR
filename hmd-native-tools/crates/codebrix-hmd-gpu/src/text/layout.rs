//! [`GlyphAtlas::layout_text`]: "this string, in this font, at this size" as a list of textured
//! quads out of the atlas ([`GlyphQuad`]: an atlas rectangle and where to draw it) with the
//! lines ([`TextLine`]) and metrics - what a renderer that draws text through a sprite batch needs.
//! Where the text goes, its alignment, colour, alpha, rotation and scale are the caller's.

use crate::text::atlas::{size_key, AtlasError, AtlasRect, GlyphAtlas};
use crate::text::font::{Font, MissingCharacter};
use crate::text::measure::{split_lines, TextMetrics};
use crate::text::shaping::{shape_text, ShapingOptions};

/// One glyph to draw: the atlas rectangle to take (in texels) and the rectangle to draw it into,
/// in pixels from the text's ORIGIN (the first line's pen start, on its baseline; x right, y down).
/// At the size it was laid out at, `width` and `height` equal the source rectangle's: draw it 1:1
/// for crisp text, or scale every quad's place and size about the origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphQuad {
    /// The glyph's bitmap in the atlas, texels.
    pub source: AtlasRect,
    /// The left edge to draw at, pixels right of the origin (a whole number).
    pub x: f32,
    /// The top edge to draw at, pixels DOWN from the origin (a whole number; negative above the
    /// first baseline).
    pub y: f32,
    /// The width to draw, pixels (the source's width).
    pub width: f32,
    /// The height to draw, pixels (the source's height).
    pub height: f32,
    /// The glyph in the font (0 = `.notdef`).
    pub glyph_id: u32,
    /// The UTF-8 byte offset in the whole text of the cluster the glyph belongs to.
    pub text_index: usize,
    /// The line it is on (0 = the first).
    pub line: usize,
    /// True for the `.notdef` glyph of a character the font lacks.
    pub is_missing: bool,
}

/// One line of laid-out text. Align a line by moving its quads: for centred text, shift
/// `quads[first_quad..first_quad + quad_count]` by `-width / 2`; for right-aligned, by `-width`.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLine {
    /// The line's first byte in the whole text.
    pub text_start: usize,
    /// One past its last byte (a `\r` before the line break excluded).
    pub text_end: usize,
    /// Its advance width, pixels.
    pub width: f32,
    /// Its baseline, pixels DOWN from the first line's (a whole number: `line * line_height`
    /// rounded).
    pub baseline: f32,
    /// Its first quad in [`TextQuads::quads`].
    pub first_quad: usize,
    /// How many quads it has (glyphs without ink - spaces - have none).
    pub quad_count: usize,
    /// True when the line was shaped right to left.
    pub right_to_left: bool,
}

/// A laid-out text: the quads to draw (every line's, in order; a glyph without ink has none), the
/// lines, the metrics and the characters the font lacks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextQuads {
    /// The em size it was laid out at (to the nearest 1/64 pixel), pixels.
    pub size: f32,
    /// The quads, line after line, left to right within a line.
    pub quads: Vec<GlyphQuad>,
    /// The lines (at least one).
    pub lines: Vec<TextLine>,
    /// The widths and vertical metrics, as [`measure_text`](crate::text::measure_text) gives them.
    pub metrics: TextMetrics,
    /// The characters the font lacks, in text order, byte offsets in the whole text (each drawn as
    /// the font's `.notdef` glyph).
    pub missing: Vec<MissingCharacter>,
}

impl TextQuads {
    /// The box round every quad (left, top, right, bottom; pixels from the origin), None when no
    /// glyph has ink. The ink's box, with the bitmaps' one-pixel margin.
    pub fn ink_bounds(&self) -> Option<(f32, f32, f32, f32)> {
        self.quads.iter().fold(None, |b, q| {
            let (l, t, r, bo) = (q.x, q.y, q.x + q.width, q.y + q.height);
            Some(match b {
                None => (l, t, r, bo),
                Some((bl, bt, br, bb)) => (bl.min(l), bt.min(t), br.max(r), bb.max(bo)),
            })
        })
    }

    /// True when any character was missing from the font.
    pub fn has_missing_characters(&self) -> bool {
        !self.missing.is_empty()
    }
}

impl GlyphAtlas {
    /// Lays out `text` in `font` at an em size in pixels: every line (lines break at `\n`) shaped
    /// with the options, every glyph with ink taken from the atlas - rasterised and placed the
    /// first time - and placed by THE SUBPIXEL POLICY ([`crate::text`]): baselines on whole pixels,
    /// pen positions on whole pixels or on the atlas's subpixel steps. Characters the font lacks
    /// are drawn as its `.notdef` glyph and listed in [`TextQuads::missing`].
    ///
    /// The atlas may have changed (new glyphs, or grown): upload it before drawing the quads
    /// ([`GlyphAtlas::take_dirty`]). Err when the size cannot be drawn, or when the atlas is full
    /// at its largest size ([`AtlasError::Full`]: [`clear`](GlyphAtlas::clear) it and lay out
    /// again - every text drawn from it must then be laid out again too).
    ///
    /// Laying out is shaping plus a lookup per glyph: keep the result while the text and size
    /// stay the same rather than laying it out every frame.
    pub fn layout_text(&mut self, font: &Font, text: &str, size: f32, options: &ShapingOptions) -> Result<TextQuads, AtlasError> {
        let Some(key) = size_key(size) else {
            return Err(AtlasError::InvalidSize { size });
        };
        let size = key as f32 / 64.0;
        let metrics = font.metrics(size);
        let steps = self.options().subpixel_positions;
        let mut result = TextQuads { size, ..TextQuads::default() };
        let mut widths = Vec::new();
        for (index, (start, line_text)) in split_lines(text).enumerate() {
            let shaped = shape_text(font, line_text, size, options);
            let baseline = (index as f32 * metrics.line_height).round();
            let first_quad = result.quads.len();
            for glyph in &shaped.glyphs {
                let pen = glyph.x;
                let mut whole = pen.floor();
                let mut step = ((pen - whole) * steps as f32).round() as u32;
                if step >= steps {
                    whole += 1.0;
                    step = 0;
                }
                let placed = self.glyph_at_step(font, glyph.glyph_id, size, step)?;
                if placed.rect.is_empty() {
                    continue;
                }
                result.quads.push(GlyphQuad {
                    source: placed.rect,
                    x: whole + placed.left as f32,
                    y: baseline + glyph.y.round() + placed.top as f32,
                    width: placed.rect.width as f32,
                    height: placed.rect.height as f32,
                    glyph_id: glyph.glyph_id,
                    text_index: start + glyph.text_index,
                    line: index,
                    is_missing: glyph.is_missing,
                });
            }
            result.missing.extend(shaped.missing.iter().map(|m| MissingCharacter { text_index: start + m.text_index, character: m.character }));
            result.lines.push(TextLine { text_start: start, text_end: start + line_text.len(), width: shaped.width, baseline, first_quad, quad_count: result.quads.len() - first_quad, right_to_left: shaped.right_to_left });
            widths.push(shaped.width);
        }
        let line_count = widths.len();
        result.metrics = TextMetrics {
            size,
            width: widths.iter().copied().fold(0.0, f32::max),
            height: metrics.ascent + metrics.descent + (line_count.saturating_sub(1)) as f32 * metrics.line_height,
            ascent: metrics.ascent,
            descent: metrics.descent,
            line_gap: metrics.line_gap,
            line_height: metrics.line_height,
            line_count,
            line_widths: widths,
        };
        Ok(result)
    }
}
