//! Fonts: process-wide native font objects, made from the BYTES an application hands over
//! (never a system font), and the pictures of text that text panels and text textures show.
//!
//! A variable font is used at the location of its design space it was made with (its default
//! instance when none was given): shaping, advances, outlines and metrics all follow it.
//!
//! A font is not tied to a session (the C interface's font functions take no session): its
//! handle stays valid until it is destroyed, in any session. Handle 1 ([`DOT_FONT`]) is always
//! the built-in 5 x 7 dot font of the runtime (`codebrix_hmd_runtime::text`), the fallback
//! wherever no font is given; it has no outlines and is not shaped, so it serves text panels
//! (and the library's own prompts and menu) only. Every other font is a
//! `codebrix_hmd_gpu::text::Font` (TrueType/OpenType through harfrust), shared by `Arc`: a
//! destroyed font stays alive inside the pictures and panels already made with it.
//!
//! MEASURING AND DRAWING ARE ONE ENGINE: what an application measures with
//! [`codebrix_hmd_gpu::text::layout_paragraph`] (through the C interface) is exactly what a
//! text panel or a text texture draws ([`render_text`], built on the same layout and on
//! `codebrix_hmd_gpu::text::render_paragraph`).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use codebrix_hmd_gpu::text::{Font, Paragraph, ParagraphOptions, TextAlign, TextImageOptions, layout_paragraph, render_paragraph};
use codebrix_hmd_runtime::{PixelRect, RgbaImage};

use crate::handles::{Handle, HandleKind, HandleTable};

/// The handle of the built-in 5 x 7 dot font.
pub const DOT_FONT: Handle = Handle(1);

/// A font as the session uses it.
#[derive(Clone, Debug)]
pub enum FontRef {
    /// The built-in dot font.
    Dot,
    /// A font made from bytes, with the family name the application may have given it.
    Font(Font, Option<String>),
}

impl FontRef {
    /// The family name (the application's override, else the font's own).
    pub fn family_name(&self) -> String {
        match self {
            FontRef::Dot => "Built-in dot font".to_string(),
            FontRef::Font(f, family) => family.clone().unwrap_or_else(|| f.family_name().to_string()),
        }
    }
}

struct Registry {
    table: HandleTable,
    fonts: Mutex<HashMap<Handle, (Font, Option<String>)>>,
}

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let table = HandleTable::default();
    Registry { table, fonts: Mutex::new(HashMap::new()) }
});

/// Makes a font from the bytes of a TrueType/OpenType file (face `index` of a collection) at the
/// location `variations` names in its design space (empty: its default instance; see
/// `codebrix_hmd_gpu::text::Font::from_collection_with_variations`); `family` overrides its
/// family name. The bytes are kept by the font.
pub fn create(bytes: Vec<u8>, index: u32, family: Option<String>, variations: &[codebrix_hmd_gpu::text::FontVariation]) -> Result<Handle, String> {
    let font = Font::from_collection_with_variations(bytes, index, variations)?;
    let h = REGISTRY.table.allocate(HandleKind::Font);
    REGISTRY.fonts.lock().unwrap_or_else(|e| e.into_inner()).insert(h, (font, family));
    Ok(h)
}

/// The font a handle names (`None`: not a live font).
pub fn get(h: Handle) -> Option<FontRef> {
    if h == DOT_FONT {
        return Some(FontRef::Dot);
    }
    REGISTRY.fonts.lock().unwrap_or_else(|e| e.into_inner()).get(&h).map(|(f, family)| FontRef::Font(f.clone(), family.clone()))
}

/// The TrueType/OpenType font a handle names; Err says why not (the dot font, or no font).
pub fn outline_font(h: Handle) -> Result<Font, String> {
    match get(h) {
        Some(FontRef::Font(f, _)) => Ok(f),
        Some(FontRef::Dot) => Err("the built-in dot font (handle 1) has no outlines and is not shaped: it is drawn by text panels only; make a font from the bytes of a TrueType or OpenType file to measure text".to_string()),
        None => Err(format!("font handle {:#x} is not a live font", h.0)),
    }
}

/// Releases a font (false: not a live font; the dot font is never released). Pictures and
/// panels made with it keep it as long as they need it.
pub fn destroy(h: Handle) -> bool {
    if h == DOT_FONT || h.kind() != Some(HandleKind::Font) {
        return false;
    }
    if !REGISTRY.table.kill(h) {
        return false;
    }
    REGISTRY.fonts.lock().unwrap_or_else(|e| e.into_inner()).remove(&h);
    REGISTRY.table.release(h);
    true
}

/// How a text panel or a picture of text looks (the C interface's `CbhmdTextPanel`).
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    /// The height of a capital letter in pixels (the dot font: rounded down to a multiple of
    /// its 7 rows, at least 7).
    pub letter_height: f32,
    /// The text colour: sRGB bytes, straight alpha.
    pub color: [u8; 4],
    /// The plate behind the text (sRGB bytes, straight alpha; alpha 0: none).
    pub plate: [u8; 4],
    /// The plate's corner radius in pixels.
    pub corner_radius: u32,
    /// Empty pixels between the plate's edge and the text.
    pub padding: u32,
    /// How lines sit in the box (the dot font centres every line).
    pub align: TextAlign,
    /// Line spacing as a multiple of the font's line height (1: as the font says).
    pub line_spacing: f32,
    /// The picture's width in pixels (0: the text's width plus the padding). With a width, a
    /// TrueType text wraps to it.
    pub fixed_width: u32,
    /// The picture's height in pixels (0: the text's height plus the padding).
    pub fixed_height: u32,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle { letter_height: 28.0, color: [255, 255, 255, 255], plate: [0, 0, 0, 0], corner_radius: 0, padding: 0, align: TextAlign::Left, line_spacing: 1.0, fixed_width: 0, fixed_height: 0 }
    }
}

/// The em size of `font` at which a capital letter is `letter_height` pixels tall.
pub fn size_for_letter_height(font: &Font, letter_height: f32) -> f32 {
    let cap = font.metrics(1.0).cap_height;
    if cap > 0.0 { letter_height / cap } else { letter_height / 0.7 }
}

/// The sRGB transfer function, byte to linear 0..1.
fn to_linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Linear 0..1 to an sRGB byte.
fn to_srgb(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let e = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (e * 255.0).round() as u8
}

/// Puts `top` over `bottom` at (`x`, `y`) of `bottom`, in linear light (straight alpha in and
/// out), clipped to `bottom`.
fn composite(bottom: &mut RgbaImage, top: &RgbaImage, x: i64, y: i64) {
    for ty in 0..top.height as i64 {
        let by = y + ty;
        if by < 0 || by >= i64::from(bottom.height) {
            continue;
        }
        for tx in 0..top.width as i64 {
            let bx = x + tx;
            if bx < 0 || bx >= i64::from(bottom.width) {
                continue;
            }
            let ti = ((ty * i64::from(top.width) + tx) * 4) as usize;
            let a = f32::from(top.pixels[ti + 3]) / 255.0;
            if a <= 0.0 {
                continue;
            }
            let bi = ((by * i64::from(bottom.width) + bx) * 4) as usize;
            let ba = f32::from(bottom.pixels[bi + 3]) / 255.0;
            let out_a = a + ba * (1.0 - a);
            for c in 0..3 {
                let v = (to_linear(top.pixels[ti + c]) * a + to_linear(bottom.pixels[bi + c]) * ba * (1.0 - a)) / out_a.max(1e-6);
                bottom.pixels[bi + c] = to_srgb(v);
            }
            bottom.pixels[bi + 3] = (out_a * 255.0).round() as u8;
        }
    }
}

/// The paragraph `text` makes in `font` for `style` (TrueType fonts only), with the line
/// spacing applied to the glyphs' and lines' heights.
pub fn style_paragraph(font: &Font, text: &str, style: &TextStyle) -> Paragraph {
    let size = size_for_letter_height(font, style.letter_height);
    let width = if style.fixed_width > 0 { (style.fixed_width.saturating_sub(2 * style.padding)) as f32 } else { f32::INFINITY };
    let options = ParagraphOptions { width, align: style.align, ..ParagraphOptions::default() };
    let mut paragraph = layout_paragraph(font, text, size, &options);
    let extra = (style.line_spacing - 1.0) * paragraph.line_height;
    if extra != 0.0 && paragraph.lines.len() > 1 {
        for g in &mut paragraph.glyphs {
            g.y += extra * g.line as f32;
        }
        for (i, line) in paragraph.lines.iter_mut().enumerate() {
            line.baseline += extra * i as f32;
        }
        paragraph.height = (paragraph.height + extra * (paragraph.lines.len() - 1) as f32).max(0.0);
    }
    paragraph
}

/// The picture of a text panel: `text` (lines separated by '\n') in `font`, on its plate.
pub fn render_text(font: &FontRef, text: &str, style: &TextStyle) -> RgbaImage {
    let pad = style.padding;
    match font {
        FontRef::Dot => {
            let scale = ((style.letter_height / codebrix_hmd_runtime::text::GLYPH.1 as f32).floor() as u32).max(1);
            let (w, h) = codebrix_hmd_runtime::text::text_pixels(text);
            let width = if style.fixed_width > 0 { style.fixed_width } else { (w as u32 * scale + 2 * pad).max(1) };
            let height = if style.fixed_height > 0 { style.fixed_height } else { (h as u32 * scale + 2 * pad).max(1) };
            let mut img = RgbaImage::filled(width, height, [0, 0, 0, 0]);
            if style.plate[3] > 0 {
                img.fill_rect(PixelRect { x: 0, y: 0, width, height }, style.corner_radius, style.plate);
            }
            let mut ink = RgbaImage::filled(width, height, [0, 0, 0, 0]);
            ink.draw_text(text, i64::from(width / 2), i64::from(height / 2), scale, style.color);
            composite(&mut img, &ink, 0, 0);
            img
        }
        FontRef::Font(f, _) => {
            let paragraph = style_paragraph(f, text, style);
            let options = TextImageOptions {
                color: style.color,
                background: [0, 0, 0, 0],
                padding: pad,
                width: (style.fixed_width > 0).then_some(style.fixed_width),
                height: (style.fixed_height > 0).then_some(style.fixed_height),
            };
            let ink = render_paragraph(f, &paragraph, &options);
            let mut img = RgbaImage::filled(ink.width, ink.height, [0, 0, 0, 0]);
            if style.plate[3] > 0 {
                img.fill_rect(PixelRect { x: 0, y: 0, width: ink.width, height: ink.height }, style.corner_radius, style.plate);
            }
            composite(&mut img, &RgbaImage { width: ink.width, height: ink.height, pixels: ink.pixels }, 0, 0);
            img
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dot_font_is_handle_one_and_never_released() {
        assert!(matches!(get(DOT_FONT), Some(FontRef::Dot)));
        assert!(!destroy(DOT_FONT));
        assert!(outline_font(DOT_FONT).is_err());
        assert!(create(vec![1, 2, 3], 0, None, &[]).is_err(), "not a font");
    }

    #[test]
    fn a_dot_font_panel_has_its_plate_and_letters() {
        let style = TextStyle { letter_height: 14.0, color: [255, 222, 40, 255], plate: [10, 14, 30, 215], corner_radius: 4, padding: 6, ..TextStyle::default() };
        let img = render_text(&FontRef::Dot, "HI", &style);
        // 2 letters: 11 x 7 font pixels at scale 2, plus 6 pixels on each side.
        assert_eq!((img.width, img.height), (11 * 2 + 12, 7 * 2 + 12));
        assert_eq!(img.get(0, 0), [0, 0, 0, 0], "rounded corner");
        assert_eq!(img.get(img.width / 2, 2), [10, 14, 30, 215], "plate");
        let yellow = img.pixels.chunks(4).filter(|p| p[0] == 255 && p[1] == 222).count();
        assert!(yellow > 20, "letters drawn: {yellow}");
    }
}
