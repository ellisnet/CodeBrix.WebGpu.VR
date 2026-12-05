//! The runtime's own text in an APPLICATION'S FONT: the activation plate, the refusal hints, the
//! connection messages, the hold-MENU menu (title, hint, entries, the ring's words) and the
//! loading line are drawn in the built-in 5 x 7 dot font ([`crate::text`]) until the application
//! hands the runtime a [`Lettering`] ([`crate::Control::lettering`]); from then on in that font.
//!
//! The runtime has no font engine of its own: a [`Lettering`] is supplied by whoever has one (the
//! session layer of `libcodebrix_hmd.so` makes one from a font the application handed over, on
//! the same text engine that draws the application's text panels). The dot font stays the
//! fallback: with no lettering, and for any text while none is set.
//!
//! SIZES are given as the height of a CAPITAL letter in picture pixels (`cap`), so that text in
//! either font is laid out by the same rules: the plate's letters stay
//! [`crate::activation::plate::LETTER_DEGREES`] tall whatever the font, and a picture of a fixed
//! size (a menu entry) is filled by measuring the real text in the real font.

use std::fmt;
use std::sync::Arc;

use crate::canvas::Rgba;
use crate::panels::RgbaImage;
use crate::text::{GLYPH, text_pixels};

/// Lettering in an application's font, for the runtime's own text (see the
/// [module documentation](self)).
pub trait Lettering: Send + Sync {
    /// A number that changes when the font changes (pictures made with another are drawn again).
    fn id(&self) -> u64;

    /// A name for logs (the font's family name).
    fn name(&self) -> String;

    /// The picture of `text`: lines separated by `\n`, each centred on the block's middle,
    /// capital letters `cap` pixels tall, in `color` (sRGB, straight alpha) on transparent pixels.
    /// The picture is the block's line boxes (the font's ascent and descent around each line), no
    /// margin; its size is what [`measure`](Self::measure) gives.
    fn draw(&self, text: &str, cap: f32, color: Rgba) -> RgbaImage;

    /// The size, pixels, of [`draw`](Self::draw)'s picture of `text` at `cap`.
    fn measure(&self, text: &str, cap: f32) -> (u32, u32);
}

/// A shared [`Lettering`] as the runtime keeps it ([`crate::Control::lettering`]): compared by
/// [`Lettering::id`].
#[derive(Clone)]
pub struct LetteringRef(pub Arc<dyn Lettering>);

impl fmt::Debug for LetteringRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LetteringRef").field("id", &self.0.id()).field("name", &self.0.name()).finish()
    }
}

impl PartialEq for LetteringRef {
    fn eq(&self, other: &Self) -> bool {
        self.0.id() == other.0.id()
    }
}

/// Which font the runtime's text is in now: the dot font (`None`) or the application's.
pub type Face<'a> = Option<&'a LetteringRef>;

/// The identity of a face (0: the dot font), to notice a change of font.
pub fn face_id(face: Face<'_>) -> u64 {
    face.map_or(0, |l| l.0.id())
}

/// The size, pixels, of `text` drawn by [`draw_block`] with capitals `cap` tall (the dot font:
/// at the whole scale nearest to `cap / 7`, at least 1).
pub fn measure_block(face: Face<'_>, text: &str, cap: f32) -> (u32, u32) {
    match face {
        Some(l) => l.0.measure(text, cap),
        None => {
            let scale = dot_scale(cap);
            let (w, h) = text_pixels(text);
            (w as u32 * scale, h as u32 * scale)
        }
    }
}

/// The dot font's whole scale for capitals `cap` pixels tall (7 font pixels each).
pub fn dot_scale(cap: f32) -> u32 {
    ((cap / GLYPH.1 as f32).round() as u32).max(1)
}

/// Draws `text` (lines separated by `\n`, each centred) with its block centred at (`cx`, `cy`)
/// of `img`, capitals `cap` pixels tall, in `color`: the dot font replaces pixels (as
/// [`RgbaImage::draw_text`]); an application's font is blended over what is there.
pub fn draw_block(img: &mut RgbaImage, face: Face<'_>, text: &str, cx: i64, cy: i64, cap: f32, color: Rgba) {
    match face {
        None => {
            img.draw_text(text, cx, cy, dot_scale(cap), color);
        }
        Some(l) => {
            let ink = l.0.draw(text, cap, color);
            img.blend_image(&ink, cx - i64::from(ink.width / 2), cy - i64::from(ink.height / 2));
        }
    }
}

/// The largest capital height (pixels, at most `max_cap`) at which `text` fits `width` x
/// `height` pixels in `face` (the dot font: whole scales, as [`RgbaImage::fit_scale`]), at least
/// one dot-font pixel's worth (7).
pub fn fit_cap(face: Face<'_>, text: &str, width: u32, height: u32, max_cap: f32) -> f32 {
    match face {
        None => {
            let scale = RgbaImage::fit_scale(text, width, height).min(dot_scale(max_cap)).max(1);
            (scale * GLYPH.1 as u32) as f32
        }
        Some(l) => {
            // Text scales linearly with its size: measure once at a reference size, then scale.
            let reference = 100.0;
            let (w, h) = l.0.measure(text, reference);
            let by_w = if w == 0 { f32::INFINITY } else { reference * width as f32 / w as f32 };
            let by_h = if h == 0 { f32::INFINITY } else { reference * height as f32 / h as f32 };
            // A little under the exact fit: rasterised sizes round up by a pixel here and there.
            (by_w.min(by_h) * 0.98).min(max_cap).max(GLYPH.1 as f32)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in font: every character a box `cap` tall and `cap * 0.75` wide, lines `cap * 1.5`
    /// apart.
    struct Boxes;

    impl Lettering for Boxes {
        fn id(&self) -> u64 {
            7
        }

        fn name(&self) -> String {
            "Boxes".into()
        }

        fn draw(&self, text: &str, cap: f32, color: Rgba) -> RgbaImage {
            let (w, h) = self.measure(text, cap);
            RgbaImage::filled(w, h, color)
        }

        fn measure(&self, text: &str, cap: f32) -> (u32, u32) {
            let widest = text.split('\n').map(|l| l.chars().count()).max().unwrap_or(0);
            ((widest as f32 * cap * 0.75).ceil() as u32, (text.split('\n').count() as f32 * cap * 1.5).ceil() as u32)
        }
    }

    #[test]
    fn the_dot_font_and_a_lettering_measure_and_fit_by_capital_height() {
        // The dot font: "HI" is 11 x 7 font pixels; capitals 28 pixels tall = scale 4.
        assert_eq!(measure_block(None, "HI", 28.0), (44, 28));
        assert_eq!(dot_scale(30.0), 4);
        let boxes = LetteringRef(Arc::new(Boxes));
        assert_eq!(measure_block(Some(&boxes), "HI", 40.0), (60, 60));
        // Fitting: the dot font by whole scales, a lettering by measuring.
        assert_eq!(fit_cap(None, "HI", 110, 100, 140.0), 70.0);
        let cap = fit_cap(Some(&boxes), "HI", 150, 1000, 1000.0);
        assert!((cap - 98.0).abs() < 0.5, "{cap}");
        assert_eq!(fit_cap(Some(&boxes), "HI", 150, 1000, 50.0), 50.0);
        // Drawing a lettering blends its picture, centred.
        let mut img = RgbaImage::filled(100, 100, [0, 0, 0, 255]);
        draw_block(&mut img, Some(&boxes), "H", 50, 50, 20.0, [255, 0, 0, 255]);
        assert_eq!(img.get(50, 50), [255, 0, 0, 255]);
        assert_eq!(img.get(10, 10), [0, 0, 0, 255]);
        assert_eq!(face_id(Some(&boxes)), 7);
        assert_eq!(face_id(None), 0);
    }
}
