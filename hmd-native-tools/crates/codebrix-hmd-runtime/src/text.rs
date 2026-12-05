//! Large, bold text made of boxes: a 5 x 7 bitmap font drawn with one box per run of lit
//! pixels, so text is real geometry in the world, seen by both eyes at its own depth.
//!
//! Meant for words a person without sharp vision must read: use a pixel size that makes
//! letters several degrees tall (for example 25 mm pixels at 2 m: letters 17.5 cm, five
//! degrees, tall).

use codebrix_hmd_core::glam::Vec3;

use crate::boxes::{Instance, oriented_box, unlit};

/// Glyph width and height, pixels.
pub const GLYPH: (usize, usize) = (5, 7);
/// Pixels from one character to the next (one blank column between).
pub const ADVANCE: usize = 6;
/// Pixels from one line to the next (two blank rows between).
pub const LINE: usize = 9;

/// The rows of a character's glyph, top first; bit 4 is the leftmost column. Upper and
/// lower case letters, digits and common punctuation; other characters are drawn as a
/// filled block (so a missing one is noticed).
pub fn glyph(c: char) -> [u8; 7] {
    match c {
        'a' => [0, 0, 0x0e, 0x01, 0x0f, 0x11, 0x0f],
        'b' => [0x10, 0x10, 0x16, 0x19, 0x11, 0x11, 0x1e],
        'c' => [0, 0, 0x0e, 0x10, 0x10, 0x11, 0x0e],
        'd' => [0x01, 0x01, 0x0d, 0x13, 0x11, 0x11, 0x0f],
        'e' => [0, 0, 0x0e, 0x11, 0x1f, 0x10, 0x0e],
        'f' => [0x06, 0x09, 0x08, 0x1c, 0x08, 0x08, 0x08],
        'g' => [0, 0x0f, 0x11, 0x11, 0x0f, 0x01, 0x0e],
        'h' => [0x10, 0x10, 0x16, 0x19, 0x11, 0x11, 0x11],
        'i' => [0x04, 0, 0x0c, 0x04, 0x04, 0x04, 0x0e],
        'j' => [0x02, 0, 0x06, 0x02, 0x02, 0x12, 0x0c],
        'k' => [0x10, 0x10, 0x12, 0x14, 0x18, 0x14, 0x12],
        'l' => [0x0c, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e],
        'm' => [0, 0, 0x1a, 0x15, 0x15, 0x11, 0x11],
        'n' => [0, 0, 0x16, 0x19, 0x11, 0x11, 0x11],
        'o' => [0, 0, 0x0e, 0x11, 0x11, 0x11, 0x0e],
        'p' => [0, 0x1e, 0x11, 0x11, 0x1e, 0x10, 0x10],
        'q' => [0, 0x0f, 0x11, 0x11, 0x0f, 0x01, 0x01],
        'r' => [0, 0, 0x16, 0x19, 0x10, 0x10, 0x10],
        's' => [0, 0, 0x0f, 0x10, 0x0e, 0x01, 0x1e],
        't' => [0x08, 0x08, 0x1c, 0x08, 0x08, 0x09, 0x06],
        'u' => [0, 0, 0x11, 0x11, 0x11, 0x13, 0x0d],
        'v' => [0, 0, 0x11, 0x11, 0x11, 0x0a, 0x04],
        'w' => [0, 0, 0x11, 0x11, 0x15, 0x15, 0x0a],
        'x' => [0, 0, 0x11, 0x0a, 0x04, 0x0a, 0x11],
        'y' => [0, 0x11, 0x11, 0x11, 0x0f, 0x01, 0x0e],
        'z' => [0, 0, 0x1f, 0x02, 0x04, 0x08, 0x1f],
        'A' => [0x0e, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'B' => [0x1e, 0x11, 0x11, 0x1e, 0x11, 0x11, 0x1e],
        'C' => [0x0e, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0e],
        'D' => [0x1e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1e],
        'E' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f],
        'F' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x10],
        'G' => [0x0e, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0f],
        'H' => [0x11, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'I' => [0x0e, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0c],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1f],
        'M' => [0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
        'O' => [0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'P' => [0x1e, 0x11, 0x11, 0x1e, 0x10, 0x10, 0x10],
        'Q' => [0x0e, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0d],
        'R' => [0x1e, 0x11, 0x11, 0x1e, 0x14, 0x12, 0x11],
        'S' => [0x0f, 0x10, 0x10, 0x0e, 0x01, 0x01, 0x1e],
        'T' => [0x1f, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0a, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0a],
        'X' => [0x11, 0x11, 0x0a, 0x04, 0x0a, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0a, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1f],
        // The zero has no stroke through it. In a play session a game's score, drawn
        // small (digits about 1.2 degrees tall) in a zero with a diagonal stroke (the
        // glyph this one replaced), was reported as 118 when the session log shows it was 110
        // (the score never reached 118; 110 was shown for 2.5 s): INFERRED to be the
        // stroked zero read as an 8. Its pointed top and bottom keep it apart from the
        // letter O, which has flat ones.
        '0' => [0x04, 0x0a, 0x11, 0x11, 0x11, 0x0a, 0x04],
        '1' => [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
        '2' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
        '3' => [0x1f, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0e],
        '4' => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
        '5' => [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
        '6' => [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e],
        '7' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
        '9' => [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
        ' ' => [0; 7],
        '.' => [0, 0, 0, 0, 0, 0x0c, 0x0c],
        ',' => [0, 0, 0, 0, 0x0c, 0x04, 0x08],
        ':' => [0, 0x0c, 0x0c, 0, 0x0c, 0x0c, 0],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0, 0x04],
        '?' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0, 0x04],
        '-' => [0, 0, 0, 0x1f, 0, 0, 0],
        '+' => [0, 0x04, 0x04, 0x1f, 0x04, 0x04, 0],
        '=' => [0, 0, 0x1f, 0, 0x1f, 0, 0],
        '/' => [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10],
        '\'' => [0x04, 0x04, 0x08, 0, 0, 0, 0],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
        '>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '&' => [0x0c, 0x12, 0x14, 0x08, 0x15, 0x12, 0x0d],
        _ => [0x1f; 7],
    }
}

/// Size of a (possibly multi-line) text in pixels: widest line and height.
pub fn text_pixels(text: &str) -> (usize, usize) {
    let lines: Vec<&str> = text.split('\n').collect();
    let widest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let width = if widest == 0 { 0 } else { widest * ADVANCE - 1 };
    (width, lines.len() * LINE - (LINE - GLYPH.1))
}

/// How text is placed: centred at `center`, along `right` and `up` (unit vectors; the
/// text faces along `right x up`), `pixel` metres per font pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextPlacement {
    /// Centre of the text block, world.
    pub center: Vec3,
    /// Reading direction.
    pub right: Vec3,
    /// Up on the page.
    pub up: Vec3,
    /// Metres per font pixel.
    pub pixel: f32,
}

impl TextPlacement {
    /// Width and height of `text` in metres.
    pub fn size(&self, text: &str) -> (f32, f32) {
        let (w, h) = text_pixels(text);
        (w as f32 * self.pixel, h as f32 * self.pixel)
    }
}

/// Appends the boxes of `text` (lines centred) in `colour`, unlit, to `out`.
pub fn text_boxes(text: &str, at: &TextPlacement, colour: [f32; 3], out: &mut Vec<Instance>) {
    let normal = at.right.cross(at.up).normalize();
    let (_, total_h) = text_pixels(text);
    let p = at.pixel;
    let top = at.center + at.up * (total_h as f32 * p * 0.5);
    for (line_index, line) in text.split('\n').enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let width = if chars.is_empty() { 0 } else { chars.len() * ADVANCE - 1 };
        let left = top - at.right * (width as f32 * p * 0.5) - at.up * ((line_index * LINE) as f32 * p);
        for (ci, &c) in chars.iter().enumerate() {
            let rows = glyph(c);
            for (ry, bits) in rows.iter().enumerate() {
                // Runs of lit pixels in the row become one box each.
                let mut x = 0;
                while x < GLYPH.0 {
                    if bits & (0x10 >> x) == 0 {
                        x += 1;
                        continue;
                    }
                    let start = x;
                    while x < GLYPH.0 && bits & (0x10 >> x) != 0 {
                        x += 1;
                    }
                    let run = (x - start) as f32;
                    let cx = (ci * ADVANCE + start) as f32 + run * 0.5;
                    let cy = ry as f32 + 0.5;
                    let center = left + at.right * (cx * p) - at.up * (cy * p);
                    out.push(unlit(oriented_box(center, at.right, at.up, normal, Vec3::new(run * p, p, p * 0.6), colour)));
                }
            }
        }
    }
}

/// Appends a flat plate (unlit) of `width` x `height` metres centred at `center`, facing
/// along `right x up`, `depth` metres behind that centre, to `out`: a backing for text.
#[allow(clippy::too_many_arguments)]
pub fn plate(center: Vec3, right: Vec3, up: Vec3, width: f32, height: f32, depth: f32, colour: [f32; 3], out: &mut Vec<Instance>) {
    let normal = right.cross(up).normalize();
    out.push(unlit(oriented_box(center - normal * depth, right, up, normal, Vec3::new(width, height, 0.01), colour)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_fit_their_grid_and_differ() {
        let chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.,:!?-+=/'()%><&";
        let mut seen = std::collections::HashSet::new();
        for c in chars.chars() {
            let g = glyph(c);
            assert!(g.iter().all(|r| *r < 0x20), "{c}");
            assert!(g.iter().any(|r| *r != 0), "{c} is blank");
            assert!(seen.insert(g), "{c} looks like another character");
        }
        assert_eq!(glyph(' '), [0; 7]);
        assert_ne!(glyph('a'), glyph('A'));
        assert_eq!(glyph('~'), [0x1f; 7]);
    }

    #[test]
    fn text_is_centred_and_sized() {
        assert_eq!(text_pixels("AB"), (11, 7));
        assert_eq!(text_pixels("AB\nC"), (11, 16));
        let at = TextPlacement { center: Vec3::new(0.0, 1.5, -2.0), right: Vec3::X, up: Vec3::Y, pixel: 0.02 };
        let mut out = Vec::new();
        text_boxes("HH", &at, [1.0, 1.0, 1.0], &mut out);
        assert!(!out.is_empty());
        let xs: Vec<f32> = out.iter().map(|b| b.model.w_axis.x).collect();
        let (min, max) = xs.iter().fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        assert!((min + max).abs() < 0.02, "centred: {min} {max}");
        assert!(out.iter().all(|b| b.colour.w == 0.0 && (b.model.w_axis.z + 2.0).abs() < 1e-6));
        let (w, h) = at.size("HI");
        assert!((w - 0.22).abs() < 1e-6 && (h - 0.14).abs() < 1e-6);
    }
}
