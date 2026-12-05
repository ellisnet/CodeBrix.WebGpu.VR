//! The application's font for the LIBRARY'S OWN TEXT: the activation plate, refusal hints,
//! connection messages, the hold-MENU menu, the hold ring's words and the loading line. The
//! application hands the session one of its fonts (`cbhmd_interface_font_set`); the session wraps
//! it as the runtime's [`Lettering`] ([`FontLettering`]) and gives it to the runtime's interface
//! with the next frame's control (`codebrix_hmd_runtime::Control::lettering`). The built-in dot font
//! stays in use until then, and again when the application hands back the dot font (handle 1).
//!
//! The pictures are made by the same text engine that draws the application's text panels
//! (`codebrix_hmd_gpu::text`: shaping, the font's real advances and outlines, coverage rasterising,
//! composition in linear light), so a variable font's variation (made with the font) is honoured.
//!
//! LAYOUT: lines are centred, their baselines [`LINE_PITCH`] capital heights apart (the dot font's
//! 9 rows per 7: the runtime's messages are line-broken for that pitch), the block running from a
//! little above the first line's capitals to the last line's descent, so that a block of capitals
//! sits in the middle of its picture as the dot font's does.

use codebrix_hmd_gpu::text::{Font, ParagraphOptions, TextAlign, TextImageOptions, layout_paragraph, render_paragraph};
use codebrix_hmd_runtime::{Lettering, RgbaImage};

use crate::fonts::size_for_letter_height;

/// Baseline to baseline, in capital heights (the dot font's 9 rows per 7 letter rows).
pub const LINE_PITCH: f32 = 9.0 / 7.0;
/// Room kept above the first line's capitals, in capital heights (accents, a taller glyph).
const TOP_ROOM: f32 = 0.12;

/// A font as the runtime's lettering (see the [module documentation](self)).
#[derive(Clone, Debug)]
pub struct FontLettering {
    font: Font,
}

impl FontLettering {
    /// Lettering in `font`.
    pub fn new(font: Font) -> Self {
        FontLettering { font }
    }

    /// The font.
    pub fn font(&self) -> &Font {
        &self.font
    }

    /// The lines' widths at an em size, the em size, and the block's height and baseline
    /// distances for capitals `cap` pixels tall.
    fn layout(&self, text: &str, cap: f32) -> (Vec<f32>, f32, f32, f32, f32) {
        let size = size_for_letter_height(&self.font, cap.max(1.0));
        let options = ParagraphOptions { width: f32::INFINITY, align: TextAlign::Left, ..ParagraphOptions::default() };
        let widths: Vec<f32> = text.split('\n').map(|line| layout_paragraph(&self.font, line, size, &options).content_width).collect();
        let descent = self.font.metrics(size).descent;
        let pitch = cap * LINE_PITCH;
        let top = cap * (1.0 + TOP_ROOM);
        let height = top + pitch * (widths.len().max(1) - 1) as f32 + descent;
        (widths, size, height, top, pitch)
    }
}

impl Lettering for FontLettering {
    fn id(&self) -> u64 {
        self.font.id()
    }

    fn name(&self) -> String {
        self.font.family_name().to_string()
    }

    fn draw(&self, text: &str, cap: f32, color: [u8; 4]) -> RgbaImage {
        let (widths, size, height, top, pitch) = self.layout(text, cap);
        let width = widths.iter().copied().fold(0.0f32, f32::max).ceil().max(1.0) as u32;
        let height = height.ceil().max(1.0) as u32;
        let mut img = RgbaImage::filled(width, height, [0, 0, 0, 0]);
        let options = ParagraphOptions { width: f32::INFINITY, align: TextAlign::Left, ..ParagraphOptions::default() };
        for (i, line) in text.split('\n').enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let paragraph = layout_paragraph(&self.font, line, size, &options);
            let ink = render_paragraph(&self.font, &paragraph, &TextImageOptions { color, ..TextImageOptions::default() });
            // This line's baseline in the block, and its left edge (centred).
            let baseline = top + pitch * i as f32;
            let left = (width as f32 - widths[i]) * 0.5;
            let x = (left - ink.origin.0).round() as i64;
            let y = (baseline - ink.origin.1).round() as i64;
            img.blend_image(&RgbaImage { width: ink.width, height: ink.height, pixels: ink.pixels }, x, y);
        }
        img
    }

    fn measure(&self, text: &str, cap: f32) -> (u32, u32) {
        let (widths, _, height, _, _) = self.layout(text, cap);
        (widths.iter().copied().fold(0.0f32, f32::max).ceil().max(1.0) as u32, height.ceil().max(1.0) as u32)
    }
}
