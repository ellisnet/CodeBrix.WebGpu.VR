//! [`layout_paragraph`]: "this text, in this font, at this size, within this width, with this
//! alignment" - word wrap measured with the font's real shaping, alignment, an optional limit of
//! lines or height with what was cut ([`Paragraph`]); [`fit_paragraph`], the largest size at which
//! a whole text fits a box; and [`GlyphAtlas::paragraph_quads`], the laid-out paragraph as atlas
//! quads. No GPU is needed. The session's panel text and lettering and the C interface's
//! `cbhmd_text_paragraph` lay text out here.
//!
//! ONE LAYOUT, TWO WAYS TO DRAW IT. A [`Paragraph`] holds every glyph with its glyph id and its
//! EXACT pen position (unrounded): a caller that draws outlines ([`glyph_outline`] scaled by
//! `size / units_per_em`, y flipped, moved to the pen position) draws exactly what was measured.
//! [`GlyphAtlas::paragraph_quads`] turns the same glyphs into atlas quads by the module's subpixel
//! policy (baselines and pens snapped to the pixel grid), so the quads describe the same lines,
//! the same glyphs in the same order and the same places, to within the snapping.
//!
//! [`glyph_outline`]: crate::text::glyph_outline

use crate::text::atlas::{AtlasError, GlyphAtlas};
use crate::text::font::{Font, FontMetrics, MissingCharacter};
use crate::text::layout::{GlyphQuad, TextLine, TextQuads};
use crate::text::measure::{split_lines, TextMetrics};
use crate::text::shaping::{shape_text, ShapedText, ShapingOptions};

/// How each line of a paragraph sits in the box's width. More values (justified text) may be
/// added later, so a `match` on it needs a `_` arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextAlign {
    /// Each line starts at the box's left edge (the default).
    #[default]
    Left,
    /// Each line ends at the box's right edge: moved right by the space left over.
    Right,
    /// Each line is centred: moved right by half the space left over.
    Center,
}

/// How a paragraph is laid out. Write literals with `..ParagraphOptions::default()`: the struct
/// gains fields as the crate grows.
#[derive(Clone, Debug, PartialEq)]
pub struct ParagraphOptions {
    /// The box's width in pixels: lines wrap so that none is wider. `f32::INFINITY` (the
    /// default) wraps nothing (lines break at `\n` only, and are aligned within the widest line).
    /// Zero, a negative width or NaN is taken as 0: every line then holds one cluster (one
    /// character, or the characters a ligature or a mark joins).
    pub width: f32,
    /// How each line sits in the width. Default [`TextAlign::Left`].
    pub align: TextAlign,
    /// Allow a break between ANY two clusters, not only after spaces: for scripts written
    /// without spaces (Chinese, Japanese, Thai). Default false.
    pub break_anywhere: bool,
    /// At most this many lines; the rest of the text is cut ([`Paragraph::truncated`]). Default
    /// None (no limit).
    pub max_lines: Option<usize>,
    /// At most this height in pixels, from the box's top (`ascent` above the first baseline) to
    /// the last line's descent: a line that would end below it is cut, with the rest of the text
    /// ([`Paragraph::truncated`]). Default None (no limit). NaN or a negative height is taken as 0.
    pub max_height: Option<f32>,
    /// How each line is shaped (kerning, letter spacing).
    pub shaping: ShapingOptions,
}

impl Default for ParagraphOptions {
    /// No width limit, left-aligned, breaks only after spaces, no line or height limit, the
    /// default shaping.
    fn default() -> ParagraphOptions {
        ParagraphOptions { width: f32::INFINITY, align: TextAlign::Left, break_anywhere: false, max_lines: None, max_height: None, shaping: ShapingOptions::default() }
    }
}

/// Why a paragraph line ends.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineEnd {
    /// The text ends here.
    TextEnd,
    /// A `\n` in the text.
    LineBreak,
    /// Wrapped at a break opportunity (after spaces, or between clusters with
    /// [`ParagraphOptions::break_anywhere`]).
    Wrapped,
    /// Wrapped INSIDE a word, as a last resort: the word alone is wider than the box.
    WordBroken,
}

/// One glyph of a paragraph, with its exact place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParagraphGlyph {
    /// The glyph in the font (0 = `.notdef`, what a character the font lacks becomes).
    pub glyph_id: u32,
    /// The glyph's origin (pen position plus the glyph's own offset), pixels right of the box's
    /// left edge, alignment included. Unrounded.
    pub x: f32,
    /// The glyph's origin, pixels DOWN from the first line's baseline (its line's baseline plus
    /// the glyph's own offset; marks above a letter are higher). Unrounded.
    pub y: f32,
    /// How far the glyph moves the pen, pixels.
    pub advance: f32,
    /// The UTF-8 byte offset in the whole text of the cluster it belongs to.
    pub text_index: usize,
    /// The line it is on (0 = the first).
    pub line: usize,
    /// True for glyph 0 of a character the font lacks.
    pub is_missing: bool,
}

/// One line of a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct ParagraphLine {
    /// The line's first byte in the whole text.
    pub text_start: usize,
    /// One past its last laid-out byte: spaces at the end of the line, a `\r` and the `\n` are
    /// not part of it.
    pub text_end: usize,
    /// Where the next line's text starts (after the spaces and the `\n` that ended this one).
    pub next_start: usize,
    /// Its advance width in pixels, without the spaces at its end (they never count towards a
    /// line's width or its alignment).
    pub width: f32,
    /// How far alignment moved it right: 0 for [`TextAlign::Left`], the space left over for
    /// `Right`, half of it for `Center` (never negative: a line wider than the box starts at the
    /// left edge).
    pub x: f32,
    /// Its baseline, pixels DOWN from the first line's (`line * line_height`; unrounded).
    pub baseline: f32,
    /// Its first glyph in [`Paragraph::glyphs`].
    pub first_glyph: usize,
    /// How many glyphs it has.
    pub glyph_count: usize,
    /// True when the line was shaped right to left.
    pub right_to_left: bool,
    /// Why it ends.
    pub end: LineEnd,
}

/// A laid-out paragraph: every glyph with its exact place, the lines, the sizes, and what was cut.
/// Positions are from the paragraph's ORIGIN, as everywhere in [`crate::text`]: x from the box's
/// LEFT EDGE, y DOWN from the FIRST LINE'S BASELINE. The box's top is `ascent` above the origin:
/// to put the box's top-left corner at (left, top), draw at origin (left, top + ascent).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paragraph {
    /// The em size, pixels.
    pub size: f32,
    /// The box width it was laid out in (0 for a width that was not a positive number;
    /// `f32::INFINITY` when nothing wraps).
    pub box_width: f32,
    /// The alignment it was laid out with.
    pub align: TextAlign,
    /// The glyphs, line after line, left to right within a line.
    pub glyphs: Vec<ParagraphGlyph>,
    /// The lines laid out (at least one, unless a line or height limit allowed none).
    pub lines: Vec<ParagraphLine>,
    /// The widest line's width (without the spaces at line ends).
    pub content_width: f32,
    /// From the box's top to the last line's descent: `ascent + descent + (lines - 1) *
    /// line_height`; 0 when no line was laid out.
    pub height: f32,
    /// The font's ascent above each baseline.
    pub ascent: f32,
    /// The font's descent below each baseline (positive).
    pub descent: f32,
    /// The distance from one baseline to the next.
    pub line_height: f32,
    /// True when text was CUT by [`ParagraphOptions::max_lines`] or
    /// [`ParagraphOptions::max_height`]: the lines laid out end before the text does.
    pub truncated: bool,
    /// One past the last byte of text laid out: the text's length unless it was truncated (then
    /// the last line's `text_end`: where an ellipsis would go).
    pub text_end: usize,
    /// The characters the font lacks in the lines laid out, in text order, byte offsets in the
    /// whole text (each drawn as the font's `.notdef` glyph).
    pub missing: Vec<MissingCharacter>,
}

impl Paragraph {
    /// True when the WHOLE text fits the box: nothing was cut, no word had to be broken inside
    /// itself, and no line is wider than the box (a single cluster wider than the box makes one).
    pub fn fits(&self) -> bool {
        let limit = self.box_width + WIDTH_TOLERANCE;
        !self.truncated && self.lines.iter().all(|line| line.end != LineEnd::WordBroken && line.width <= limit)
    }

    /// True when any character was missing from the font.
    pub fn has_missing_characters(&self) -> bool {
        !self.missing.is_empty()
    }

    /// The glyphs of one line.
    pub fn line_glyphs(&self, line: usize) -> &[ParagraphGlyph] {
        self.lines.get(line).map_or(&[], |l| &self.glyphs[l.first_glyph..l.first_glyph + l.glyph_count])
    }
}

/// The largest size at which a text fits, and the paragraph laid out at it ([`fit_paragraph`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParagraphFit {
    /// The size chosen, pixels (a multiple of 1/64 pixel).
    pub size: f32,
    /// True when the whole text fits at that size ([`Paragraph::fits`]); false when it does not
    /// fit even at the minimum size (then `size` is the minimum and `paragraph` is cut or has
    /// broken words).
    pub fits: bool,
    /// The paragraph laid out at `size`.
    pub paragraph: Paragraph,
}

/// A line may be this much wider than the box (pixels) and still count as fitting: float noise.
const WIDTH_TOLERANCE: f32 = 1.0e-3;

/// Lays out `text` in `font` at an em size in pixels as a paragraph: lines break at `\n` and
/// WRAP so that none is wider than [`ParagraphOptions::width`] - after a run of spaces (or, with
/// `break_anywhere`, between any two clusters); a word wider than the box alone is broken inside
/// itself as a last resort ([`LineEnd::WordBroken`]; every line holds at least one cluster).
/// Widths are measured with the font's real shaping (kerning, ligatures): each line is shaped on
/// its own, and the widths and places of the result are those of that shaping. Spaces at the end
/// of a line never count towards its width or alignment, and a wrapped line's next line starts
/// after them. There is no hyphenation.
///
/// Each line is aligned in the box ([`TextAlign`]). A right-to-left line is shaped as
/// [`shape_text`] shapes it (its glyphs in drawing order); MIXED-DIRECTION TEXT ON ONE LINE IS NOT
/// REORDERED (no bidirectional algorithm). Characters the font lacks become its `.notdef` glyph
/// and are reported ([`Paragraph::missing`]).
///
/// With [`ParagraphOptions::max_lines`] or [`ParagraphOptions::max_height`], the lines that fit
/// are laid out and the rest is cut ([`Paragraph::truncated`], [`Paragraph::text_end`]). An empty
/// text gives one empty line. A size that is not a positive number gives an empty paragraph.
pub fn layout_paragraph(font: &Font, text: &str, size: f32, options: &ParagraphOptions) -> Paragraph {
    if !size.is_finite() || size <= 0.0 {
        return Paragraph::default();
    }
    let metrics = font.metrics(size);
    let box_width = box_width(options.width);
    let max_lines = line_limit(&metrics, options);
    let mut lines: Vec<Line> = Vec::new();
    let mut truncated = false;
    'hard: for (start, hard) in split_lines(text) {
        let pieces = wrap_hard_line(font, hard, size, box_width, options);
        let count = pieces.len();
        for (index, piece) in pieces.into_iter().enumerate() {
            if lines.len() >= max_lines {
                truncated = true;
                break 'hard;
            }
            let end = if index + 1 < count { piece.end } else if start + hard.len() < text.len() { LineEnd::LineBreak } else { LineEnd::TextEnd };
            let next_start = if index + 1 < count { start + piece.next } else { (start + hard.len() + 1).min(text.len()) };
            let next_start = if end == LineEnd::LineBreak { next_after_break(text, start + hard.len()) } else { next_start };
            lines.push(Line { text_start: start + piece.start, text_end: start + piece.content_end, next_start, shaped: piece.shaped, end });
        }
    }
    if truncated && lines.is_empty() && text.is_empty() {
        truncated = false;
    }
    assemble(text, size, box_width, &metrics, options.align, lines, truncated)
}

/// The largest size between `min_size` and `max_size` at which the whole of `text` fits the box
/// of `options` ([`Paragraph::fits`]: its width, and its `max_lines` / `max_height`), found by
/// halving to 1/64 pixel, with the paragraph laid out at it. When it does not fit even at
/// `min_size`, the result is laid out at `min_size` with `fits` false. Sizes that are not
/// positive numbers, or a minimum above the maximum, give `min_size`'s layout (or an empty one).
/// Assumes that a text that fits at a size fits at every smaller one (true but for rare kerning
/// effects at the edge of a break).
pub fn fit_paragraph(font: &Font, text: &str, min_size: f32, max_size: f32, options: &ParagraphOptions) -> ParagraphFit {
    let at = |size: f32| layout_paragraph(font, text, size, options);
    let low_key = (min_size * 64.0).ceil();
    let high_key = (max_size * 64.0).floor();
    if !low_key.is_finite() || !high_key.is_finite() || low_key <= 0.0 || high_key < low_key {
        let paragraph = at(min_size);
        let fits = paragraph.size > 0.0 && paragraph.fits();
        return ParagraphFit { size: paragraph.size, fits, paragraph };
    }
    let (mut low, mut high) = (low_key as u32, high_key as u32);
    let top = at(high as f32 / 64.0);
    if top.fits() {
        return ParagraphFit { size: top.size, fits: true, paragraph: top };
    }
    let bottom = at(low as f32 / 64.0);
    if !bottom.fits() {
        return ParagraphFit { size: bottom.size, fits: false, paragraph: bottom };
    }
    let mut best = bottom;
    // low fits, high does not.
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        let paragraph = at(middle as f32 / 64.0);
        if paragraph.fits() {
            low = middle;
            best = paragraph;
        } else {
            high = middle;
        }
    }
    ParagraphFit { size: best.size, fits: true, paragraph: best }
}

impl GlyphAtlas {
    /// The quads that draw a laid-out [`Paragraph`] through this atlas, by THE SUBPIXEL POLICY
    /// ([`crate::text`]): each line's baseline rounded to a whole pixel, each glyph's pen to a
    /// whole pixel or a subpixel step, as [`GlyphAtlas::layout_text`] does. The quads are from the
    /// paragraph's origin (the box's left edge, the first baseline), alignment included; each
    /// [`TextLine`] holds its line's width and rounded baseline. Glyphs without ink (spaces) have
    /// no quad. The same errors and upload rules as [`GlyphAtlas::layout_text`].
    pub fn paragraph_quads(&mut self, font: &Font, paragraph: &Paragraph) -> Result<TextQuads, AtlasError> {
        let size = paragraph.size;
        let steps = self.options().subpixel_positions.max(1);
        let mut result = TextQuads { size, ..TextQuads::default() };
        for (index, line) in paragraph.lines.iter().enumerate() {
            let baseline = line.baseline.round();
            let first_quad = result.quads.len();
            for glyph in &paragraph.glyphs[line.first_glyph..line.first_glyph + line.glyph_count] {
                let mut whole = glyph.x.floor();
                let mut step = ((glyph.x - whole) * steps as f32).round() as u32;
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
                    y: baseline + (glyph.y - line.baseline).round() + placed.top as f32,
                    width: placed.rect.width as f32,
                    height: placed.rect.height as f32,
                    glyph_id: glyph.glyph_id,
                    text_index: glyph.text_index,
                    line: index,
                    is_missing: glyph.is_missing,
                });
            }
            result.lines.push(TextLine { text_start: line.text_start, text_end: line.text_end, width: line.width, baseline, first_quad, quad_count: result.quads.len() - first_quad, right_to_left: line.right_to_left });
        }
        let line_widths: Vec<f32> = paragraph.lines.iter().map(|l| l.width).collect();
        result.metrics = TextMetrics {
            size,
            width: paragraph.content_width,
            height: paragraph.height,
            ascent: paragraph.ascent,
            descent: paragraph.descent,
            line_gap: font.metrics(size).line_gap,
            line_height: paragraph.line_height,
            line_count: paragraph.lines.len(),
            line_widths,
        };
        result.missing = paragraph.missing.clone();
        Ok(result)
    }
}

/// A line before alignment: its text range (in the whole text) and its shaping.
struct Line {
    text_start: usize,
    text_end: usize,
    next_start: usize,
    shaped: ShapedText,
    end: LineEnd,
}

/// One wrapped piece of a hard line (offsets in the hard line).
struct Piece {
    start: usize,
    content_end: usize,
    next: usize,
    shaped: ShapedText,
    end: LineEnd,
}

fn box_width(width: f32) -> f32 {
    if width.is_nan() || width <= 0.0 {
        0.0
    } else {
        width
    }
}

/// How many lines may be laid out: the line limit and the height limit, whichever is smaller.
fn line_limit(metrics: &FontMetrics, options: &ParagraphOptions) -> usize {
    let mut limit = options.max_lines.unwrap_or(usize::MAX);
    if let Some(height) = options.max_height {
        let height = if height.is_nan() || height < 0.0 { 0.0 } else { height };
        let first = metrics.ascent + metrics.descent;
        let by_height = if height + WIDTH_TOLERANCE < first {
            0
        } else if metrics.line_height > 0.0 && height.is_finite() {
            1 + ((height - first + WIDTH_TOLERANCE) / metrics.line_height).floor().max(0.0) as usize
        } else {
            usize::MAX
        };
        limit = limit.min(by_height);
    }
    limit
}

/// Where the text after a `\n` at `at` (the line's end, before any `\r` was dropped) starts.
fn next_after_break(text: &str, at: usize) -> usize {
    // split_lines dropped a '\r' before the '\n': the '\n' is at `at` or, with the '\r', after it.
    let bytes = text.as_bytes();
    let mut index = at;
    if bytes.get(index) == Some(&b'\r') {
        index += 1;
    }
    if bytes.get(index) == Some(&b'\n') {
        index += 1;
    }
    index.min(text.len())
}

/// A space a line may wrap after: whitespace, but never a no-break space.
fn is_break_space(character: char) -> bool {
    character.is_whitespace() && !matches!(character, '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\u{FEFF}')
}

/// The end of `text[..end]` without the break spaces at its end.
fn trim_end_spaces(text: &str, start: usize, end: usize) -> usize {
    let mut content_end = end;
    for (offset, character) in text[start..end].char_indices().rev() {
        if is_break_space(character) {
            content_end = start + offset;
        } else {
            break;
        }
    }
    content_end
}

/// Wraps one hard line (no `\n` in it) into pieces no wider than `width`.
fn wrap_hard_line(font: &Font, line: &str, size: f32, width: f32, options: &ParagraphOptions) -> Vec<Piece> {
    let whole = shape_text(font, line, size, &options.shaping);
    if line.is_empty() || !width.is_finite() {
        let content_end = if line.is_empty() { 0 } else { trim_end_spaces(line, 0, line.len()) };
        let shaped = if content_end == line.len() { whole } else { shape_text(font, &line[..content_end], size, &options.shaping) };
        return vec![Piece { start: 0, content_end, next: line.len(), shaped, end: LineEnd::TextEnd }];
    }
    // Cluster starts (in text order) and each cluster's advance, from the whole line's shaping.
    let mut clusters: Vec<(usize, f32)> = Vec::new();
    {
        let mut by_cluster: Vec<(usize, f32)> = whole.glyphs.iter().map(|g| (g.text_index, g.advance)).collect();
        by_cluster.sort_by_key(|(index, _)| *index);
        for (index, advance) in by_cluster {
            match clusters.last_mut() {
                Some((last, sum)) if *last == index => *sum += advance,
                _ => clusters.push((index, advance)),
            }
        }
    }
    if clusters.first().is_none_or(|(index, _)| *index != 0) {
        clusters.insert(0, (0, 0.0));
    }
    let boundaries: Vec<usize> = clusters.iter().map(|(index, _)| *index).skip(1).chain(std::iter::once(line.len())).collect();
    // The estimated width of text[from..to] (from and to are cluster boundaries).
    let prefix: Vec<f32> = std::iter::once(0.0).chain(clusters.iter().scan(0.0f32, |sum, (_, advance)| {
        *sum += advance;
        Some(*sum)
    })).collect();
    let cluster_at = |byte: usize| clusters.partition_point(|(index, _)| *index < byte);

    let mut pieces = Vec::new();
    let mut start = 0usize;
    while start < line.len() {
        // Break opportunities after `start`: the end of a run of spaces, every cluster boundary
        // with break_anywhere, and the line's end.
        let opportunities: Vec<usize> = boundaries
            .iter()
            .copied()
            .filter(|&b| b > start)
            .filter(|&b| b == line.len() || options.break_anywhere || ends_space_run(line, b))
            .collect();
        let fits = |end: usize| -> Option<(usize, ShapedText)> {
            let content_end = trim_end_spaces(line, start, end);
            let shaped = shape_text(font, &line[start..content_end], size, &options.shaping);
            (shaped.width <= width + WIDTH_TOLERANCE).then_some((content_end, shaped))
        };
        // Estimate with the whole line's advances, then check with real shaping both ways.
        let base = prefix[cluster_at(start)];
        let mut k = opportunities.partition_point(|&b| {
            let content_end = trim_end_spaces(line, start, b);
            prefix[cluster_at(content_end)] - base <= width + WIDTH_TOLERANCE
        });
        let mut chosen: Option<(usize, usize, ShapedText)> = None;
        if k > 0 {
            k -= 1;
            loop {
                if let Some((content_end, shaped)) = fits(opportunities[k]) {
                    chosen = Some((opportunities[k], content_end, shaped));
                    // A later opportunity may fit too (kerning across the break): take the last.
                    while k + 1 < opportunities.len() {
                        match fits(opportunities[k + 1]) {
                            Some((content_end, shaped)) => {
                                k += 1;
                                chosen = Some((opportunities[k], content_end, shaped));
                            }
                            None => break,
                        }
                    }
                    break;
                }
                if k == 0 {
                    break;
                }
                k -= 1;
            }
        } else if let Some(&first) = opportunities.first() {
            if let Some((content_end, shaped)) = fits(first) {
                chosen = Some((first, content_end, shaped));
            }
        }
        let (end, content_end, shaped, kind) = match chosen {
            Some((end, content_end, shaped)) => (end, content_end, shaped, if end == line.len() { LineEnd::TextEnd } else { LineEnd::Wrapped }),
            None => {
                // The last resort: break inside the word, after as many clusters as fit (at least one).
                let first = boundaries.iter().copied().find(|&b| b > start).unwrap_or(line.len());
                let mut end = first;
                let mut best = shape_text(font, &line[start..end], size, &options.shaping);
                for &b in boundaries.iter().filter(|&&b| b > first) {
                    let shaped = shape_text(font, &line[start..b], size, &options.shaping);
                    if shaped.width > width + WIDTH_TOLERANCE {
                        break;
                    }
                    end = b;
                    best = shaped;
                }
                let kind = if end == line.len() { LineEnd::TextEnd } else if options.break_anywhere { LineEnd::Wrapped } else { LineEnd::WordBroken };
                (end, end, best, kind)
            }
        };
        // The next line starts after the spaces at the break.
        let mut next = end;
        for (offset, character) in line[end..].char_indices() {
            if is_break_space(character) {
                next = end + offset + character.len_utf8();
            } else {
                break;
            }
        }
        pieces.push(Piece { start, content_end, next, shaped, end: kind });
        start = next;
    }
    if pieces.is_empty() {
        pieces.push(Piece { start: 0, content_end: 0, next: line.len(), shaped: shape_text(font, "", size, &options.shaping), end: LineEnd::TextEnd });
    }
    pieces
}

/// True when the boundary `at` ends a run of break spaces (the character before it is one and
/// the one at it is not).
fn ends_space_run(line: &str, at: usize) -> bool {
    let before = line[..at].chars().next_back();
    let after = line[at..].chars().next();
    before.is_some_and(is_break_space) && !after.is_some_and(is_break_space)
}

/// Aligns the lines and gathers the paragraph.
fn assemble(text: &str, size: f32, box_width: f32, metrics: &FontMetrics, align: TextAlign, lines: Vec<Line>, truncated: bool) -> Paragraph {
    let content_width = lines.iter().map(|l| l.shaped.width).fold(0.0, f32::max);
    let room = if box_width.is_finite() { box_width } else { content_width };
    let mut paragraph = Paragraph {
        size,
        box_width,
        align,
        content_width,
        ascent: metrics.ascent,
        descent: metrics.descent,
        line_height: metrics.line_height,
        truncated,
        ..Paragraph::default()
    };
    for (index, line) in lines.into_iter().enumerate() {
        let spare = (room - line.shaped.width).max(0.0);
        let x = match align {
            TextAlign::Left => 0.0,
            TextAlign::Right => spare,
            TextAlign::Center => spare / 2.0,
        };
        let baseline = index as f32 * metrics.line_height;
        let first_glyph = paragraph.glyphs.len();
        paragraph.glyphs.extend(line.shaped.glyphs.iter().map(|g| ParagraphGlyph { glyph_id: g.glyph_id, x: x + g.x, y: baseline + g.y, advance: g.advance, text_index: line.text_start + g.text_index, line: index, is_missing: g.is_missing }));
        paragraph.missing.extend(line.shaped.missing.iter().map(|m| MissingCharacter { text_index: line.text_start + m.text_index, character: m.character }));
        paragraph.lines.push(ParagraphLine {
            text_start: line.text_start,
            text_end: line.text_end,
            next_start: line.next_start,
            width: line.shaped.width,
            x,
            baseline,
            first_glyph,
            glyph_count: paragraph.glyphs.len() - first_glyph,
            right_to_left: line.shaped.right_to_left,
            end: line.end,
        });
    }
    let count = paragraph.lines.len();
    paragraph.height = if count == 0 { 0.0 } else { metrics.ascent + metrics.descent + (count - 1) as f32 * metrics.line_height };
    paragraph.text_end = if truncated { paragraph.lines.last().map_or(0, |l| l.text_end) } else { text.len() };
    paragraph
}
