//! [`render_paragraph`]: a laid-out [`Paragraph`] drawn into an RGBA image on the CPU - the
//! picture behind a text texture or a text panel. The image is made once when the text changes
//! (not per frame) and uploaded as an ordinary texture, so drawing text in the world costs what a
//! textured quad costs, in each eye.
//!
//! Why on the CPU and not as atlas quads on the GPU: text in VR is shown on panels and textures
//! that change rarely and are drawn in BOTH eyes at every frame; composing the glyphs once into a
//! picture keeps the per-frame cost at one quad, and the glyph coverage is the same
//! ab_glyph_rasterizer coverage the atlas holds (the glyphs are rasterised at their exact
//! subpixel x position, so spacing is what the layout measured).
//!
//! COLOUR: the colours are 8-bit sRGB-encoded RGBA, as a texture of format `Rgba8UnormSrgb`
//! takes them, with STRAIGHT (not premultiplied) alpha. Glyph coverage is composed over the
//! background with the "over" operator in linear light, so antialiased edges keep the right
//! weight on any background.

use crate::text::font::Font;
use crate::text::paragraph::Paragraph;
use crate::text::raster::rasterize_glyph;

/// How [`render_paragraph`] draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextImageOptions {
    /// The text colour: sRGB-encoded RGBA bytes, straight alpha.
    pub color: [u8; 4],
    /// The colour of the whole image behind the text (sRGB bytes, straight alpha;
    /// `[0, 0, 0, 0]`: transparent).
    pub background: [u8; 4],
    /// Empty pixels added on every side of the paragraph's box.
    pub padding: u32,
    /// The image width in pixels; None: the paragraph's content width (rounded up) plus the
    /// padding. With a width, lines are placed as the paragraph aligned them in its box.
    pub width: Option<u32>,
    /// The image height in pixels; None: the paragraph's height (rounded up) plus the padding.
    pub height: Option<u32>,
}

impl Default for TextImageOptions {
    /// White text on a transparent image, no padding, sized to the paragraph.
    fn default() -> Self {
        TextImageOptions { color: [255, 255, 255, 255], background: [0, 0, 0, 0], padding: 0, width: None, height: None }
    }
}

/// A picture of text: RGBA8 (sRGB, straight alpha), rows from the top.
#[derive(Clone, Debug, PartialEq)]
pub struct TextImage {
    /// Width in pixels (at least 1).
    pub width: u32,
    /// Height in pixels (at least 1).
    pub height: u32,
    /// `width * height * 4` bytes.
    pub pixels: Vec<u8>,
    /// Where the paragraph's ORIGIN (the first line's pen start, on its baseline) is in the
    /// image, pixels from the top-left corner.
    pub origin: (f32, f32),
}

impl TextImage {
    /// The pixel at (x, y), or None outside the image.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        (x < self.width && y < self.height).then(|| {
            let i = ((y * self.width + x) * 4) as usize;
            [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2], self.pixels[i + 3]]
        })
    }
}

/// The sRGB transfer function, encoded byte to linear 0..1.
fn to_linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Linear 0..1 to an sRGB-encoded byte.
fn to_srgb(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let e = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (e * 255.0).round() as u8
}

/// Draws `paragraph` (laid out with `font`) into a new image. Missing characters are drawn as
/// the font's `.notdef` glyph, as the layout placed them. Each glyph's coverage is rasterised at
/// the glyph's exact x (its fraction of a pixel becomes the rasteriser's offset) and at the
/// rounded baseline, so a line of text sits on whole pixel rows.
pub fn render_paragraph(font: &Font, paragraph: &Paragraph, options: &TextImageOptions) -> TextImage {
    let pad = options.padding as f32;
    let width = options.width.unwrap_or_else(|| (paragraph.content_width.max(0.0).ceil() as u32).saturating_add(2 * options.padding)).max(1);
    let height = options.height.unwrap_or_else(|| (paragraph.height.max(0.0).ceil() as u32).saturating_add(2 * options.padding)).max(1);
    // Without a box width the paragraph's own x positions start at its widest line's left edge;
    // with one they are relative to the box the layout aligned in.
    let origin = (pad, pad + paragraph.ascent);
    // Premultiplied linear accumulation, then encoded once at the end.
    let bg = options.background;
    let bg_alpha = f32::from(bg[3]) / 255.0;
    let bg_linear = [to_linear(bg[0]) * bg_alpha, to_linear(bg[1]) * bg_alpha, to_linear(bg[2]) * bg_alpha, bg_alpha];
    let mut accum: Vec<[f32; 4]> = vec![bg_linear; (width * height) as usize];
    let ink_alpha = f32::from(options.color[3]) / 255.0;
    let ink = [to_linear(options.color[0]), to_linear(options.color[1]), to_linear(options.color[2])];
    for glyph in &paragraph.glyphs {
        let x = origin.0 + glyph.x;
        let pen_x = x.floor();
        let baseline = (origin.1 + glyph.y).round();
        let bitmap = rasterize_glyph(font, glyph.glyph_id, paragraph.size, x - pen_x);
        if bitmap.is_empty() {
            continue;
        }
        for row in 0..bitmap.height {
            let py = baseline as i64 + i64::from(bitmap.top) + i64::from(row);
            if py < 0 || py >= i64::from(height) {
                continue;
            }
            for col in 0..bitmap.width {
                let px = pen_x as i64 + i64::from(bitmap.left) + i64::from(col);
                if px < 0 || px >= i64::from(width) {
                    continue;
                }
                let coverage = f32::from(bitmap.coverage[(row * bitmap.width + col) as usize]) / 255.0;
                if coverage <= 0.0 {
                    continue;
                }
                let a = coverage * ink_alpha;
                let dst = &mut accum[(py as u32 * width + px as u32) as usize];
                for c in 0..3 {
                    dst[c] = ink[c] * a + dst[c] * (1.0 - a);
                }
                dst[3] = a + dst[3] * (1.0 - a);
            }
        }
    }
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for p in accum {
        if p[3] <= 0.0 {
            pixels.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            pixels.extend_from_slice(&[to_srgb(p[0] / p[3]), to_srgb(p[1] / p[3]), to_srgb(p[2] / p[3]), (p[3].clamp(0.0, 1.0) * 255.0).round() as u8]);
        }
    }
    TextImage { width, height, pixels, origin }
}

#[cfg(test)]
mod tests {
    use super::{to_linear, to_srgb};

    #[test]
    fn the_srgb_transfer_round_trips_every_byte() {
        for b in 0..=255u8 {
            assert_eq!(to_srgb(to_linear(b)), b);
        }
    }
}
