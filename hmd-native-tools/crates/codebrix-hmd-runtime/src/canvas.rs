//! Drawing into [`RgbaImage`]s for bitmap panels: filled and outlined (rounded)
//! rectangles, a progress ring, and large bold text in the 5 x 7 font of [`crate::text`],
//! each font pixel drawn as a square block of `scale` x `scale` image pixels.
//!
//! Colours are sRGB with straight alpha, as panels take them. Drawing replaces pixels
//! (no blending) except where noted.

use crate::panels::{PixelRect, RgbaImage};
use crate::text::{ADVANCE, GLYPH, LINE, glyph, text_pixels};

/// An sRGB colour with straight alpha.
pub type Rgba = [u8; 4];

impl RgbaImage {
    /// Fills the whole image with `c`.
    pub fn clear(&mut self, c: Rgba) {
        for px in self.pixels.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&c);
        }
    }

    /// Sets the pixels `xa..xb` of row `y` (clipped to the image) to `c`.
    fn fill_span(&mut self, y: i64, xa: i64, xb: i64, c: Rgba) {
        if y < 0 || y >= i64::from(self.height) {
            return;
        }
        let (xa, xb) = (xa.max(0), xb.min(i64::from(self.width)));
        if xa >= xb {
            return;
        }
        let row = y as usize * self.width as usize * 4;
        for px in self.pixels[row + xa as usize * 4..row + xb as usize * 4].as_chunks_mut::<4>().0 {
            px.copy_from_slice(&c);
        }
    }

    /// How far row `y` (0 to `h - 1`) of a `h` rows tall rectangle with corners rounded by
    /// `r` is cut in at each end.
    fn corner_inset(y: i64, h: i64, r: i64) -> i64 {
        let dy = if y < r {
            (r - y) as f32 - 0.5
        } else if y >= h - r {
            (y - (h - r)) as f32 + 0.5
        } else {
            return 0;
        };
        let r = r as f32;
        (r - (r * r - dy * dy).max(0.0).sqrt()).round() as i64
    }

    /// Blends `top` (straight alpha) over this picture with its top-left corner at (`x`, `y`),
    /// clipped to the picture: source-over on the encoded values (as the panels' own pictures are
    /// composed), the result straight alpha.
    pub fn blend_image(&mut self, top: &RgbaImage, x: i64, y: i64) {
        for ty in 0..i64::from(top.height) {
            let by = y + ty;
            if by < 0 || by >= i64::from(self.height) {
                continue;
            }
            for tx in 0..i64::from(top.width) {
                let bx = x + tx;
                if bx < 0 || bx >= i64::from(self.width) {
                    continue;
                }
                let ti = ((ty * i64::from(top.width) + tx) * 4) as usize;
                let a = u32::from(top.pixels[ti + 3]);
                if a == 0 {
                    continue;
                }
                let bi = ((by * i64::from(self.width) + bx) * 4) as usize;
                let ba = u32::from(self.pixels[bi + 3]);
                // out alpha (x255) = a + ba (1 - a)
                let out_a = a * 255 + ba * (255 - a);
                if out_a == 0 {
                    continue;
                }
                for c in 0..3 {
                    let v = u32::from(top.pixels[ti + c]) * a * 255 + u32::from(self.pixels[bi + c]) * ba * (255 - a);
                    self.pixels[bi + c] = ((v + out_a / 2) / out_a).min(255) as u8;
                }
                self.pixels[bi + 3] = ((out_a + 127) / 255).min(255) as u8;
            }
        }
    }

    /// Fills a rectangle with `c`, its corners rounded by `radius` pixels.
    pub fn fill_rect(&mut self, rect: PixelRect, radius: u32, c: Rgba) {
        let r = i64::from(radius.min(rect.width / 2).min(rect.height / 2));
        let (x0, y0, w, h) = (i64::from(rect.x), i64::from(rect.y), i64::from(rect.width), i64::from(rect.height));
        for y in 0..h {
            let inset = Self::corner_inset(y, h, r);
            self.fill_span(y0 + y, x0 + inset, x0 + w - inset, c);
        }
    }

    /// Outlines a rectangle with a border `thickness` pixels wide, corners rounded by
    /// `radius`.
    pub fn stroke_rect(&mut self, rect: PixelRect, thickness: u32, radius: u32, c: Rgba) {
        let r = i64::from(radius.min(rect.width / 2).min(rect.height / 2));
        let t = i64::from(thickness);
        let (x0, y0, w, h) = (i64::from(rect.x), i64::from(rect.y), i64::from(rect.width), i64::from(rect.height));
        let (iw, ih, ir) = (w - 2 * t, h - 2 * t, (r - t).max(0));
        for y in 0..h {
            let outer = Self::corner_inset(y, h, r);
            let iy = y - t;
            if iw > 0 && ih > 0 && (0..ih).contains(&iy) {
                let inner = Self::corner_inset(iy, ih, ir.min(iw / 2).min(ih / 2));
                self.fill_span(y0 + y, x0 + outer, x0 + t + inner, c);
                self.fill_span(y0 + y, x0 + w - t - inner, x0 + w - outer, c);
            } else {
                self.fill_span(y0 + y, x0 + outer, x0 + w - outer, c);
            }
        }
    }

    /// Draws `text` (lines separated by `\n`, each centred) with its block centred at
    /// (`cx`, `cy`), each font pixel `scale` x `scale` image pixels; returns the rectangle
    /// drawn into.
    pub fn draw_text(&mut self, text: &str, cx: i64, cy: i64, scale: u32, c: Rgba) -> PixelRect {
        let s = i64::from(scale);
        let (_, h) = text_pixels(text);
        let top = cy - (h as i64 * s) / 2;
        let mut drawn: Option<PixelRect> = None;
        for (li, line) in text.split('\n').enumerate() {
            let chars: Vec<char> = line.chars().collect();
            let w = if chars.is_empty() { 0 } else { chars.len() * ADVANCE - 1 } as i64;
            let left = cx - (w * s) / 2;
            let y0 = top + (li * LINE) as i64 * s;
            for (ci, &ch) in chars.iter().enumerate() {
                let rows = glyph(ch);
                for (ry, bits) in rows.iter().enumerate() {
                    for rx in 0..GLYPH.0 {
                        if bits & (0x10 >> rx) != 0 {
                            let px = left + (ci * ADVANCE + rx) as i64 * s;
                            let py = y0 + ry as i64 * s;
                            for dy in 0..s {
                                self.fill_span(py + dy, px, px + s, c);
                            }
                        }
                    }
                }
            }
            if w > 0 {
                let r = PixelRect {
                    x: left.max(0) as u32,
                    y: y0.max(0) as u32,
                    width: (w * s) as u32,
                    height: (GLYPH.1 as i64 * s) as u32,
                };
                drawn = Some(drawn.map_or(r, |d| d.union(r)));
            }
        }
        drawn.unwrap_or(PixelRect { x: 0, y: 0, width: 0, height: 0 })
    }

    /// The largest font scale at which `text` fits in `width` x `height` pixels (at least 1).
    pub fn fit_scale(text: &str, width: u32, height: u32) -> u32 {
        let (w, h) = text_pixels(text);
        let sx = if w == 0 { u32::MAX } else { width / w as u32 };
        let sy = if h == 0 { u32::MAX } else { height / h as u32 };
        sx.min(sy).max(1)
    }

    /// Draws a ring centred at (`cx`, `cy`) between radii `inner` and `outer` (pixels):
    /// the part from the top clockwise up to `progress` (0 to 1) in `filled`, the rest in
    /// `empty`; edges smoothed over a pixel (blended over what is there).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_ring(&mut self, cx: f32, cy: f32, inner: f32, outer: f32, progress: f32, filled: Rgba, empty: Rgba) {
        let x0 = (cx - outer - 1.0).floor().max(0.0) as u32;
        let y0 = (cy - outer - 1.0).floor().max(0.0) as u32;
        let x1 = ((cx + outer + 1.0).ceil().max(0.0) as u32).min(self.width);
        let y1 = ((cy + outer + 1.0).ceil().max(0.0) as u32).min(self.height);
        let uniform = filled == empty || progress >= 1.0;
        let a = progress.clamp(0.0, 1.0) * std::f32::consts::TAU;
        let limit = pseudo_angle(a.sin(), a.cos());
        // Squared radii within which a pixel is wholly covered.
        let (full_in, full_out) = ((inner + 0.5).powi(2), (outer - 0.5).max(0.0).powi(2));
        let (any_in, any_out) = ((inner - 0.5).max(0.0).powi(2), (outer + 0.5).powi(2));
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - cx;
                let d2 = dx * dx + dy * dy;
                if d2 > any_out || d2 < any_in {
                    continue;
                }
                let coverage = if d2 >= full_in && d2 <= full_out {
                    1.0
                } else {
                    let d = d2.sqrt();
                    (outer - d + 0.5).clamp(0.0, 1.0) * (d - inner + 0.5).clamp(0.0, 1.0)
                };
                if coverage <= 0.0 {
                    continue;
                }
                // Clockwise from the top (screen y grows downwards).
                let c = if uniform || (progress > 0.0 && pseudo_angle(dx, -dy) <= limit) { filled } else { empty };
                blend(&mut self.pixels[((y * self.width + x) * 4) as usize..][..4], c, coverage);
            }
        }
    }
}

/// A number that grows with the angle clockwise from straight up (`x` right, `y` up),
/// from 0 to 4 over a full turn: monotonic like the angle, without trigonometry.
fn pseudo_angle(x: f32, y: f32) -> f32 {
    let s = x.abs() + y.abs();
    if s == 0.0 {
        return 0.0;
    }
    let p = x / s;
    let q = if y >= 0.0 { p } else if x >= 0.0 { 2.0 - p } else { -2.0 - p };
    if q < 0.0 { q + 4.0 } else { q }
}

/// Composites `c` (straight alpha) with `coverage` over the straight-alpha pixel `px`.
fn blend(px: &mut [u8], c: Rgba, coverage: f32) {
    if coverage >= 1.0 && (c[3] == 255 || px[3] == 0) {
        px.copy_from_slice(&c);
        return;
    }
    let a = coverage * f32::from(c[3]) / 255.0;
    let below_a = f32::from(px[3]) / 255.0;
    let out_a = a + below_a * (1.0 - a);
    if out_a <= 0.0 {
        return;
    }
    for k in 0..3 {
        let v = (f32::from(c[k]) * a + f32::from(px[k]) * below_a * (1.0 - a)) / out_a;
        px[k] = v.round() as u8;
    }
    px[3] = (out_a * 255.0).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_drawn_centred_in_blocks() {
        let mut img = RgbaImage::filled(200, 100, [0, 0, 0, 0]);
        let r = img.draw_text("I", 100, 50, 4, [255, 255, 255, 255]);
        // "I" is 5 x 7 font pixels: 20 x 28 image pixels centred.
        assert_eq!(r, PixelRect { x: 90, y: 36, width: 20, height: 28 });
        // Its stem (font column 2) is lit, its corner column 0 below the top bar is not.
        assert_eq!(img.get(100, 50), [255, 255, 255, 255]);
        assert_eq!(img.get(91, 50), [0, 0, 0, 0]);
        assert_eq!(RgbaImage::fit_scale("HELLO", 1024, 512), 1024 / 29);
        assert_eq!(RgbaImage::fit_scale("HELLO", 1024, 70), 10);
    }

    #[test]
    fn rings_fill_clockwise_from_the_top() {
        let mut img = RgbaImage::filled(100, 100, [0, 0, 0, 255]);
        img.draw_ring(50.0, 50.0, 30.0, 40.0, 0.25, [255, 255, 0, 255], [60, 60, 60, 255]);
        assert_eq!(img.get(84, 45), [255, 255, 0, 255], "just before 3 o'clock is filled at a quarter");
        assert_eq!(img.get(50, 85), [60, 60, 60, 255], "6 o'clock is not");
        assert_eq!(img.get(50, 50), [0, 0, 0, 255], "the middle is left");
        // Straight alpha over a transparent picture keeps the colour.
        let mut clear = RgbaImage::filled(20, 20, [0, 0, 0, 0]);
        clear.draw_ring(10.0, 10.0, 0.0, 9.0, 1.0, [200, 100, 50, 128], [200, 100, 50, 128]);
        assert_eq!(clear.get(10, 10), [200, 100, 50, 128]);
        // The pseudo-angle grows clockwise from the top.
        let angles = [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (1.0, -1.0), (0.0, -1.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0)];
        let p: Vec<f32> = angles.iter().map(|&(x, y)| pseudo_angle(x, y)).collect();
        assert!(p.windows(2).all(|w| w[0] < w[1]), "{p:?}");
    }

    #[test]
    fn rounded_rectangles_leave_their_corners() {
        let mut img = RgbaImage::filled(50, 50, [0; 4]);
        img.fill_rect(PixelRect { x: 5, y: 5, width: 40, height: 40 }, 10, [255; 4]);
        assert_eq!(img.get(5, 5), [0; 4]);
        assert_eq!(img.get(25, 25), [255; 4]);
        img.stroke_rect(PixelRect { x: 0, y: 0, width: 50, height: 50 }, 3, 0, [7, 7, 7, 255]);
        assert_eq!(img.get(1, 25), [7, 7, 7, 255]);
        assert_eq!(img.get(25, 25), [255; 4]);
    }
}
