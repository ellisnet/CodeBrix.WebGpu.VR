//! COVERAGE TEXT'S EDGE CORRECTION (Not in C#): the arithmetic `fs_glyph` in glyphs.wgsl does
//! per pixel, in Rust - the CPU mirror the host tests check against a browser's blend (keep the
//! two in step) - and the choice of the background a text's colour implies.
//!
//! THE PROBLEM. A browser blends text in sRGB-ENCODED values: over a background `b` (encoded) a
//! pixel of coverage `a` (times the colour's alpha) becomes `R = c a + b (1 - a)` (encoded), per
//! channel. Where a pixel of the drawing is blended over what lies under it in LINEAR light - in
//! the renderer's own targets (`Rgba8UnormSrgb`), over the colour the output texture was cleared
//! to or earlier drawing in it, and when a panel's texture is composited over the world - the
//! same coverage used as alpha gives a lighter edge for dark text on a light background and a
//! darker one for light text on a dark background: small text looks thin. (The browser version
//! also drew over a PAGE through a transparent canvas, which the page composited in ENCODED
//! values - a pixel of colour `c` at alpha `A` arrived as `c A + page (1 - A)`, the browser's own
//! blend at `A` - so there the PLAIN coverage (`A = a`, `P = a lin(c)`) was already exact, for
//! any page colour; [`Page`](crate::text::CoverageBackground::Page) keeps that plain coverage.)
//!
//! THE CORRECTION, for a background `B` composited in linear light: the fragment writes
//! premultiplied linear colour `P` and alpha `A` such that the linear blend over `B`,
//! `P + lin(B) (1 - A)`, IS `lin(R)`:
//!   - `A` from the luminances `Y` (Rec. 709 weights, of linear values), `d = Y(lin c) - Y(lin B)`:
//!     `A_y = (Y(lin R) - Y(lin B)) d / (d^2 + 1e-6)` (the ratio of the luminance steps, made
//!     continuous where the two luminances meet), kept to `0..1` and to at most `2.4 a` (the
//!     largest a grey text's correction ever is: its steepest sRGB slope), then raised where a
//!     channel needs it to the smallest alpha that keeps every channel's `P` a valid
//!     premultiplied value - per channel `A >= 1 - lin(R) / lin(B)` and
//!     `A >= (lin(R) - lin(B)) / (1 - lin(B))` - and kept to 0..1;
//!   - `P = lin(R) - lin(B) (1 - A)` per channel (then within `0..A` by construction; clamped
//!     against rounding).
//!
//! Then over `B` the composite is exactly `lin(R)` in EVERY channel, for any text colour and any
//! background colour (the host tests check it within 1/255 for grey, coloured and mid
//! backgrounds). For grey text on a grey background the raise never acts. For black text over
//! white this is `A = 1 - lin(1 - a)`, `P = 0`; for a grey `c` over white `A = (1 - lin(1 - a (1 -
//! y))) / (1 - lin(y))`, `P = A lin(c)`; for light text over black `A = lin(a y) / lin(y)` - an
//! alpha curve with the text's own colour, for grey text. Over a background other than `B` the
//! edges are tuned for `B`: an approximation. WHICH OF THE TWO a run gets (and which `B`) is
//! decided per run by the builder (glyph_build.rs `run_edges`, whose text states the rule).

use crate::rendering::core::paint::srgb_to_linear;

/// The Rec. 709 luminance weights (linear values).
const LUMINANCE: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// sRGB encoding of a linear value (0..1).
pub(crate) fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.max(0.0).powf(1.0 / 2.4) - 0.055
    }
}

fn luminance(c: [f32; 3]) -> f32 {
    LUMINANCE[0] * c[0] + LUMINANCE[1] * c[1] + LUMINANCE[2] * c[2]
}

/// What `fs_glyph` writes for one pixel: the text's straight sRGB-encoded colour and alpha
/// (`color`), the sRGB-encoded background it is corrected for (`back`; a negative red: plain
/// coverage, no correction) and the glyph's coverage (0..1) -> premultiplied LINEAR colour and
/// alpha (the mirror the host tests check).
#[cfg(test)]
pub(crate) fn coverage_pixel(color: [f32; 4], back: [f32; 3], coverage: f32) -> [f32; 4] {
    let a = (coverage * color[3]).clamp(0.0, 1.0);
    if a <= 0.0 {
        return [0.0; 4];
    }
    if back[0] < 0.0 {
        return [srgb_to_linear(color[0]) * a, srgb_to_linear(color[1]) * a, srgb_to_linear(color[2]) * a, a];
    }
    let mut r = [0.0f32; 3];
    let mut b = [0.0f32; 3];
    let mut c = [0.0f32; 3];
    for i in 0..3 {
        r[i] = srgb_to_linear(color[i] * a + back[i] * (1.0 - a));
        b[i] = srgb_to_linear(back[i]);
        c[i] = srgb_to_linear(color[i]);
    }
    let (yc, yb, yr) = (luminance(c), luminance(b), luminance(r));
    let d = yc - yb;
    let mut alpha = ((yr - yb) * d / (d * d + 1e-6)).clamp(0.0, 1.0).min(2.4 * a);
    for i in 0..3 {
        if b[i] > 1e-6 {
            alpha = alpha.max(1.0 - r[i] / b[i]);
        }
        if b[i] < 1.0 - 1e-6 {
            alpha = alpha.max((r[i] - b[i]) / (1.0 - b[i]));
        }
    }
    let alpha = alpha.clamp(0.0, 1.0);
    let mut out = [0.0f32, 0.0, 0.0, alpha];
    for i in 0..3 {
        out[i] = (r[i] - b[i] * (1.0 - alpha)).clamp(0.0, alpha);
    }
    out
}

/// The renderer's own blend of a premultiplied linear pixel over an opaque sRGB-encoded
/// background, as sRGB-encoded values (what an sRGB view then shows; tests).
#[cfg(test)]
pub(crate) fn over(pixel: [f32; 4], back: [f32; 3]) -> [f32; 3] {
    let mut out = [0.0f32; 3];
    for i in 0..3 {
        out[i] = linear_to_srgb(pixel[i] + srgb_to_linear(back[i]) * (1.0 - pixel[3]));
    }
    out
}

/// The background a text colour implies (CoverageBackground::FromTint): white for dark text (an
/// sRGB-encoded luminance of one half or less), black for light text - sRGB-encoded.
pub(crate) fn tint_background(color: [f32; 4]) -> [f32; 3] {
    let y = linear_to_srgb(luminance([srgb_to_linear(color[0]), srgb_to_linear(color[1]), srgb_to_linear(color[2])]));
    if y <= 0.5 {
        [1.0; 3]
    } else {
        [0.0; 3]
    }
}
