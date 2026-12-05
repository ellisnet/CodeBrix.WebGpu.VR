//! [`measure_text`]: the width of each line of a text and its vertical metrics
//! ([`TextMetrics`]), without rasterising anything.

use crate::text::font::Font;
use crate::text::shaping::{shape_text, ShapingOptions};

/// The size of a text at an em size, in pixels. Lines break at `\n` (a `\r` before it is
/// dropped); each line is shaped on its own. Write literals never: read the fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextMetrics {
    /// The em size, in pixels.
    pub size: f32,
    /// The widest line's advance width.
    pub width: f32,
    /// From the top of the first line (its ascent) to the bottom of the last (its descent):
    /// `ascent + descent + (line_count - 1) * line_height`.
    pub height: f32,
    /// The font's ascent above each baseline.
    pub ascent: f32,
    /// The font's descent below each baseline (a positive number).
    pub descent: f32,
    /// The font's extra gap between lines.
    pub line_gap: f32,
    /// The distance from one baseline to the next.
    pub line_height: f32,
    /// How many lines the text has (1 for a text without a line break, also for an empty one).
    pub line_count: usize,
    /// Each line's advance width, first line first.
    pub line_widths: Vec<f32>,
}

/// Measures `text` in `font` at an em size in pixels: each line's advance width (shaped, with the
/// options' kerning and letter spacing), the widest, and the vertical metrics. The width is the
/// pen's advance, not the ink: a trailing space counts, a glyph's overhang does not. Lines break at
/// `\n` only.
pub fn measure_text(font: &Font, text: &str, size: f32, options: &ShapingOptions) -> TextMetrics {
    let metrics = font.metrics(size);
    let line_widths: Vec<f32> = split_lines(text).map(|(_, line)| shape_text(font, line, metrics.size, options).width).collect();
    let line_count = line_widths.len();
    TextMetrics {
        size: metrics.size,
        width: line_widths.iter().copied().fold(0.0, f32::max),
        height: metrics.ascent + metrics.descent + (line_count.saturating_sub(1)) as f32 * metrics.line_height,
        ascent: metrics.ascent,
        descent: metrics.descent,
        line_gap: metrics.line_gap,
        line_height: metrics.line_height,
        line_count,
        line_widths,
    }
}

/// The lines of a text with their byte offsets: split at `\n`, a `\r` before it dropped. Always at
/// least one line.
pub(crate) fn split_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut start = 0usize;
    text.split('\n').map(move |piece| {
        let at = start;
        start += piece.len() + 1;
        (at, piece.strip_suffix('\r').unwrap_or(piece))
    })
}
