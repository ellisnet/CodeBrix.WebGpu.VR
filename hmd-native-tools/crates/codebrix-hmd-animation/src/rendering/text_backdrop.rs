//! [`TextBackdrop`]: what lies under a renderer's drawing where its own drawing is transparent -
//! the background coverage text corrects its edges for when nothing of the drawing is under it
//! ([`CoverageBackground::Auto`](crate::text::CoverageBackground::Auto)). Not in C#.

use crate::color::Color;

/// What lies under a renderer's drawing where the drawing itself leaves its target transparent
/// (Not in C#). It decides coverage text's edges where nothing drawn in the layer is under the
/// text ([`CoverageBackground::Auto`](crate::text::CoverageBackground::Auto)); nothing else uses
/// it.
///
/// The [`OffscreenRenderer`](crate::rendering::OffscreenRenderer) takes
/// [`Unknown`](TextBackdrop::Unknown) unless told
/// ([`OffscreenRenderer::set_text_backdrop`](crate::rendering::OffscreenRenderer::set_text_backdrop);
/// [`TextBackdrop::of_cleared_texture`] gives the value for a texture cleared to a colour). A
/// panel texture cleared to transparent is composited over the world later, in linear light, so
/// Unknown is right for it. (The browser version also worked the backdrop out from its page
/// canvas each frame - [`Page`](TextBackdrop::Page) for a transparent canvas over the page; a
/// headset has no page.) What other drawing in the texture puts under the text is not seen: tell
/// the renderer its colour, or pass a [`CoverageBackground`](crate::text::CoverageBackground)
/// with the text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextBackdrop {
    /// Plain coverage under the text, no correction (it has the weight of linear blending). In
    /// the browser version this was the PAGE through a transparent canvas, composited by the
    /// browser in sRGB-encoded values, where plain coverage is exact over any page colour; a
    /// headset has no page, and the renderer takes it only when told.
    Page,
    /// An opaque colour the drawing is composited over in LINEAR light: the colour the output
    /// texture was cleared to, or earlier drawing of one colour in it.
    Color(Color),
    /// Not known (the default of an offscreen renderer and a picture target's drawing): coverage
    /// text takes the background its colour implies (white for dark text, black for light text).
    #[default]
    Unknown,
}

impl TextBackdrop {
    /// What lies under the drawing in a texture the application CLEARED to `clear` (linear,
    /// premultiplied RGBA) before rendering into it: that colour where it is opaque, else not
    /// known (a panel texture cleared to transparent is composited over the world later, by the
    /// panel, in linear light: nothing about that background is known when the text is drawn).
    /// Hand the result to [`OffscreenRenderer::set_text_backdrop`](crate::rendering::OffscreenRenderer::set_text_backdrop).
    pub fn of_cleared_texture(clear: [f64; 4]) -> TextBackdrop {
        if clear[3] >= 1.0 { TextBackdrop::of_canvas(false, clear) } else { TextBackdrop::Unknown }
    }

    /// What lies under a drawing in a target cleared to `clear` (linear, premultiplied):
    /// `transparent` true for a target composited over something unknown later (the browser
    /// version's transparent canvas; [`Page`](TextBackdrop::Page) when cleared to transparent),
    /// false for one shown as it is (the clear colour, its alpha ignored).
    /// [`of_cleared_texture`](TextBackdrop::of_cleared_texture) passes false for an opaque clear.
    pub(crate) fn of_canvas(transparent: bool, clear: [f64; 4]) -> TextBackdrop {
        let a = clear[3];
        if transparent && a <= 0.0 {
            return TextBackdrop::Page;
        }
        if a >= 1.0 || !transparent {
            let enc = |c: f64| {
                let c = if a > 0.0 { (c / a).clamp(0.0, 1.0) } else { 0.0 };
                let v = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
                (v * 255.0).round() as u8
            };
            return TextBackdrop::Color(Color::from_rgb(enc(clear[0]), enc(clear[1]), enc(clear[2])));
        }
        TextBackdrop::Unknown
    }
}
