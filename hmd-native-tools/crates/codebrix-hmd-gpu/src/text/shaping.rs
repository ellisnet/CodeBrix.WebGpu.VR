//! [`shape_text`]: one line of text shaped through harfrust into positioned glyphs
//! ([`ShapedText`]): kerning, ligatures, contextual forms and marks, in the direction and script
//! of the line's first strong character. Measuring ([`measure_text`](crate::text::measure_text)),
//! laying out (the atlas's quads and paragraphs) and so every picture of text start here.

use harfrust::{Buffer, Direction, Feature, ShaperFont, Tag};

use crate::text::font::{is_default_ignorable, Font, MissingCharacter};

/// How a line is shaped. Write literals with `..ShapingOptions::default()`: the struct gains
/// fields as the crate grows.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapingOptions {
    /// The font's kerning (its `kern` feature). Default true.
    pub kerning: bool,
    /// Extra space added after every cluster (a character, or the characters a ligature joins),
    /// in pixels; negative tightens. Default 0.
    pub letter_spacing: f32,
}

impl Default for ShapingOptions {
    /// Kerning on, no extra spacing.
    fn default() -> ShapingOptions {
        ShapingOptions { kerning: true, letter_spacing: 0.0 }
    }
}

/// One glyph of a shaped line, in drawing order (left to right, also on a right-to-left line).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapedGlyph {
    /// The glyph in the font (0 is `.notdef`, what a character the font lacks becomes).
    pub glyph_id: u32,
    /// Where the glyph's origin is, in pixels to the right of the line's start (the pen position
    /// plus the glyph's own offset).
    pub x: f32,
    /// The glyph's offset in pixels DOWN from the baseline (marks placed above a letter have a
    /// negative value; most glyphs 0).
    pub y: f32,
    /// How far this glyph moves the pen, in pixels (letter spacing included on the last glyph of
    /// a cluster).
    pub advance: f32,
    /// The UTF-8 byte offset in the text of the cluster the glyph belongs to.
    pub text_index: usize,
    /// True for glyph 0 of a character the font lacks.
    pub is_missing: bool,
}

/// One shaped line: its glyphs in drawing order, its width, its direction and the characters the
/// font lacks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapedText {
    /// The em size it was shaped at, in pixels.
    pub size: f32,
    /// The glyphs, left to right.
    pub glyphs: Vec<ShapedGlyph>,
    /// The line's advance width in pixels (where the pen ends).
    pub width: f32,
    /// True when the line was shaped right to left (its first strong character is Arabic,
    /// Hebrew or another right-to-left script).
    pub right_to_left: bool,
    /// The characters the font lacks, in text order (each drawn as glyph 0, `.notdef`).
    pub missing: Vec<MissingCharacter>,
}

/// Shapes ONE LINE of `text` in `font` at an em size in pixels: harfrust's shaping (kerning
/// unless switched off, ligatures, contextual forms, marks), as ONE run in the direction and
/// script of the first strong character (no bidirectional reordering). A line break in the text
/// is shaped as any other character: split lines first ([`GlyphAtlas::layout_text`] and
/// [`measure_text`] do).
///
/// A character the font lacks becomes glyph 0 (`.notdef`) with a sensible advance (the
/// `.notdef` glyph's own, else the space's, else half an em) and is listed in
/// [`ShapedText::missing`]. A size that is not a positive number gives an empty result.
///
/// [`GlyphAtlas::layout_text`]: crate::text::GlyphAtlas::layout_text
/// [`measure_text`]: crate::text::measure_text
pub fn shape_text(font: &Font, text: &str, size: f32, options: &ShapingOptions) -> ShapedText {
    if text.is_empty() || !size.is_finite() || size <= 0.0 {
        return ShapedText { size: if size.is_finite() && size > 0.0 { size } else { 0.0 }, ..ShapedText::default() };
    }
    let scale = size / font.units_per_em();
    let shaper = ShaperFont::new(font.face());
    let mut buffer = Buffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    let direction = buffer.direction();
    let plan = font.plan(direction, buffer.script(), options.kerning);
    let features: Vec<Feature> = if options.kerning { Vec::new() } else { vec![Feature::new(Tag::new(b"kern"), 0, ..)] };
    if harfrust::shape(&shaper, &mut buffer, harfrust::ShapeOptions::new().plan(Some(&plan)).features(&features)).is_err() {
        return ShapedText { size, ..ShapedText::default() };
    }
    let missing_advance = font.missing_advance_units() * scale;
    let spacing = if options.letter_spacing.is_finite() { options.letter_spacing } else { 0.0 };
    let infos = buffer.glyph_infos();
    let positions = buffer.glyph_positions();
    let mut shaped = ShapedText { size, right_to_left: direction == Direction::RightToLeft, ..ShapedText::default() };
    let mut pen = 0.0f32;
    for (i, (info, position)) in infos.iter().zip(positions).enumerate() {
        let is_missing = info.glyph_id == 0;
        let mut advance = if is_missing { missing_advance } else { position.x_advance as f32 * scale };
        // The spacing goes after the last glyph of each cluster.
        if infos.get(i + 1).is_none_or(|next| next.cluster != info.cluster) {
            advance += spacing;
        }
        shaped.glyphs.push(ShapedGlyph { glyph_id: info.glyph_id, x: pen + position.x_offset as f32 * scale, y: -(position.y_offset as f32) * scale, advance, text_index: info.cluster as usize, is_missing });
        pen += advance;
    }
    shaped.width = pen;
    shaped.missing = missing_in_clusters(font, text, &shaped.glyphs);
    shaped
}

/// The characters the font lacks in the clusters shaped to glyph 0, in text order: those the
/// character map does not hold (the cluster's first character when it holds them all).
fn missing_in_clusters(font: &Font, text: &str, glyphs: &[ShapedGlyph]) -> Vec<MissingCharacter> {
    let mut starts: Vec<usize> = glyphs.iter().map(|g| g.text_index).collect();
    starts.sort_unstable();
    starts.dedup();
    let mut missing_starts: Vec<usize> = glyphs.iter().filter(|g| g.is_missing).map(|g| g.text_index).collect();
    missing_starts.sort_unstable();
    missing_starts.dedup();
    let mut missing = Vec::new();
    for start in missing_starts {
        let next = starts.partition_point(|s| *s <= start);
        let end = starts.get(next).copied().unwrap_or(text.len()).max(start);
        let piece = text.get(start..end).unwrap_or("");
        let before = missing.len();
        for (offset, character) in piece.char_indices() {
            if !font.has_char(character) && !is_default_ignorable(character) {
                missing.push(MissingCharacter { text_index: start + offset, character });
            }
        }
        if missing.len() == before {
            if let Some(character) = piece.chars().next() {
                missing.push(MissingCharacter { text_index: start, character });
            }
        }
    }
    missing
}
