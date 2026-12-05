//! Shi-Tomasi corner detection.
//!
//! Two detectors with one strength measure (the smaller eigenvalue of the
//! gradient structure tensor over a 5 x 5 window, gradients by central
//! differences): [`detect_corners`], a whole-image pass used by the offline
//! time-offset estimator in `codebrix-hmd-record`, and [`detect_in_grid`] /
//! [`detect_in_grid_remembering`], the incremental detector the
//! visual-inertial tracker's front end (`codebrix-hmd-vio`) calls on every
//! frame to top up the points it follows. Note the different units: the
//! first compares the tensor's eigenvalue summed over the 25 pixels, the
//! second the same averaged per pixel.

use glam::Vec2;

use crate::image::Image;

/// Finds up to one corner per `cell` x `cell` block: the pixel with the
/// largest smaller eigenvalue of the gradient structure tensor (summed over
/// a 5 x 5 window, not averaged), if that is at least `min_eigenvalue` and
/// at least `relative` times the largest of the blocks' winners. At most
/// `max` corners, the strongest first; none closer than `border` pixels
/// (at least 3) to the edge.
pub fn detect_corners(
    image: &Image,
    cell: usize,
    border: usize,
    min_eigenvalue: f32,
    relative: f32,
    max: usize,
) -> Vec<Vec2> {
    let (w, h) = (image.width, image.height);
    if w < 2 * border + 3 || h < 2 * border + 3 {
        return Vec::new();
    }
    // Structure tensor sums through integral images.
    let stride = w + 1;
    let mut ixx = vec![0f64; stride * (h + 1)];
    let mut iyy = vec![0f64; stride * (h + 1)];
    let mut ixy = vec![0f64; stride * (h + 1)];
    for y in 0..h {
        let (mut sxx, mut syy, mut sxy) = (0f64, 0f64, 0f64);
        for x in 0..w {
            let (gx, gy) = if x > 0 && x + 1 < w && y > 0 && y + 1 < h {
                (
                    0.5 * (image.at(x + 1, y) - image.at(x - 1, y)) as f64,
                    0.5 * (image.at(x, y + 1) - image.at(x, y - 1)) as f64,
                )
            } else {
                (0.0, 0.0)
            };
            sxx += gx * gx;
            syy += gy * gy;
            sxy += gx * gy;
            let i = (y + 1) * stride + x + 1;
            ixx[i] = ixx[i - stride] + sxx;
            iyy[i] = iyy[i - stride] + syy;
            ixy[i] = ixy[i - stride] + sxy;
        }
    }
    let window = |table: &[f64], x: usize, y: usize| -> f64 {
        let (x0, y0, x1, y1) = (x - 2, y - 2, x + 3, y + 3);
        table[y1 * stride + x1] - table[y0 * stride + x1] - table[y1 * stride + x0]
            + table[y0 * stride + x0]
    };
    let border = border.max(3);
    let mut best: Vec<(f32, Vec2)> = Vec::new();
    let mut strongest = 0f32;
    let mut y0 = border;
    while y0 < h - border {
        let mut x0 = border;
        while x0 < w - border {
            let mut cell_best = (0f32, Vec2::ZERO);
            for y in y0..(y0 + cell).min(h - border) {
                for x in x0..(x0 + cell).min(w - border) {
                    let a = window(&ixx, x, y);
                    let c = window(&iyy, x, y);
                    let b = window(&ixy, x, y);
                    let lambda = (0.5 * (a + c) - ((0.5 * (a - c)).powi(2) + b * b).sqrt()) as f32;
                    if lambda > cell_best.0 {
                        cell_best = (lambda, Vec2::new(x as f32, y as f32));
                    }
                }
            }
            if cell_best.0 >= min_eigenvalue {
                strongest = strongest.max(cell_best.0);
                best.push(cell_best);
            }
            x0 += cell;
        }
        y0 += cell;
    }
    best.retain(|c| c.0 >= relative * strongest);
    best.sort_by(|a, b| b.0.total_cmp(&a.0));
    best.truncate(max);
    best.into_iter().map(|c| c.1).collect()
}

/// Settings of [`detect_in_grid`]. The defaults are chosen (set by hand;
/// none is derived from a measurement); the head tracker
/// (`codebrix-hmd-vio`'s `FrontEndConfig`) lowers `min_strength` to 10 and
/// raises it per frame with the image's measured noise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridDetectorConfig {
    /// Side of a grid cell in pixels.
    pub cell: usize,
    /// Points wanted per cell (existing points count).
    pub per_cell: usize,
    /// No corner closer than this to the image edge, in pixels.
    pub border: usize,
    /// Smallest accepted corner strength: the smaller eigenvalue of the
    /// gradient structure tensor averaged over a 5 x 5 window (grey
    /// levels squared per pixel). Independent pixel noise of standard
    /// deviation `s` alone gives up to about `s^2 / 2` (the variance of a
    /// central-difference gradient): a few units for noise of a few grey
    /// levels.
    pub min_strength: f32,
    /// Smallest distance of a new corner to an existing point and to the
    /// other new corners, in pixels.
    pub min_distance: f32,
    /// With [`detect_in_grid_remembering`]: a cell that held no corner
    /// strong enough is skipped for this many of the calls in which it
    /// needs points (a cell already holding enough points does not count
    /// down).
    pub barren_skip: u8,
}

impl Default for GridDetectorConfig {
    fn default() -> Self {
        Self {
            cell: 64,
            per_cell: 2,
            border: 12,
            min_strength: 20.0,
            min_distance: 14.0,
            barren_skip: 6,
        }
    }
}

/// Detects new corners where they are needed: in every grid cell holding
/// fewer than [`GridDetectorConfig::per_cell`] of the `existing` points,
/// the strongest Shi-Tomasi corners (strength at least
/// [`GridDetectorConfig::min_strength`]) that keep
/// [`GridDetectorConfig::min_distance`] from all existing and new points
/// and where `mask` (one flag per pixel, row by row; `None`: everywhere) is
/// set. Returns the new corners with their strengths.
pub fn detect_in_grid(
    image: &Image,
    existing: &[Vec2],
    mask: Option<&[bool]>,
    config: &GridDetectorConfig,
) -> Vec<(Vec2, f32)> {
    detect_in_grid_remembering(image, existing, mask, config, &mut Vec::new())
}

/// [`detect_in_grid`] for a sequence of images: `memory` (one counter per
/// grid cell, kept by the caller between calls; any length at first)
/// remembers cells that held no corner strong enough, which are then
/// skipped for [`GridDetectorConfig::barren_skip`] calls (dark or
/// featureless parts of a view stay so for a while; scanning them every
/// frame costs most of the detection time).
pub fn detect_in_grid_remembering(
    image: &Image,
    existing: &[Vec2],
    mask: Option<&[bool]>,
    config: &GridDetectorConfig,
    memory: &mut Vec<u8>,
) -> Vec<(Vec2, f32)> {
    let (w, h) = (image.width, image.height);
    let border = config.border.max(4);
    let cell = config.cell.max(8);
    if w < 2 * border + 8 || h < 2 * border + 8 {
        return Vec::new();
    }
    if let Some(mask) = mask {
        assert_eq!(mask.len(), w * h, "mask size differs from the image");
    }
    let cols = (w - 2 * border).div_ceil(cell);
    let rows = (h - 2 * border).div_ceil(cell);
    let cell_of = |p: Vec2| -> Option<usize> {
        if p.x < border as f32 || p.y < border as f32 {
            return None;
        }
        let cx = (p.x as usize - border) / cell;
        let cy = (p.y as usize - border) / cell;
        (cx < cols && cy < rows).then_some(cy * cols + cx)
    };
    let mut counts = vec![0usize; cols * rows];
    if memory.len() != cols * rows {
        memory.clear();
        memory.resize(cols * rows, 0);
    }
    for p in existing {
        if let Some(c) = cell_of(*p) {
            counts[c] += 1;
        }
    }
    let min_d2 = config.min_distance * config.min_distance;
    let mut found: Vec<(Vec2, f32)> = Vec::new();
    let mut scratch = Scratch::default();
    for cy in 0..rows {
        for cx in 0..cols {
            let have = counts[cy * cols + cx];
            if have >= config.per_cell {
                continue;
            }
            let index = cy * cols + cx;
            if memory[index] > 0 {
                memory[index] -= 1;
                continue;
            }
            let x0 = border + cx * cell;
            let y0 = border + cy * cell;
            let x1 = (x0 + cell).min(w - border);
            let y1 = (y0 + cell).min(h - border);
            let mut candidates = scratch.strengths(image, x0, y0, x1, y1, config.min_strength);
            if candidates.is_empty() {
                memory[index] = config.barren_skip;
                continue;
            }
            candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
            let mut added = 0;
            for (p, s) in candidates {
                if have + added >= config.per_cell {
                    break;
                }
                if let Some(mask) = mask
                    && !mask[p.y as usize * w + p.x as usize]
                {
                    continue;
                }
                let near = |q: &Vec2| (*q - p).length_squared() < min_d2;
                if existing.iter().any(near) || found.iter().any(|f| near(&f.0)) {
                    continue;
                }
                found.push((p, s));
                added += 1;
            }
        }
    }
    found
}

/// Buffers reused between cells.
#[derive(Default)]
struct Scratch {
    gxx: Vec<f32>,
    gyy: Vec<f32>,
    gxy: Vec<f32>,
    row_sums: [Vec<f32>; 3],
}

impl Scratch {
    /// Corner strengths (smaller eigenvalue of the 5 x 5 structure tensor,
    /// per pixel) of the pixels of `[x0, x1) x [y0, y1)` that are local
    /// maxima in their 3 x 3 neighbourhood and at least `min`. The region
    /// must keep 4 pixels from the image edge (3 for the grown region, 1
    /// for its central-difference gradients; the caller's border is at
    /// least 4).
    fn strengths(&mut self, image: &Image, x0: usize, y0: usize, x1: usize, y1: usize, min: f32) -> Vec<(Vec2, f32)> {
        // Gradient products on the region grown by 3 pixels (2 for the box
        // sum, 1 for the maximum test).
        let (ex0, ey0, ex1, ey1) = (x0 - 3, y0 - 3, x1 + 3, y1 + 3);
        let ew = ex1 - ex0;
        let eh = ey1 - ey0;
        for v in [&mut self.gxx, &mut self.gyy, &mut self.gxy] {
            v.clear();
            v.resize(ew * eh, 0.0);
        }
        let iw = image.width;
        for y in ey0..ey1 {
            let above = &image.data[(y - 1) * iw..y * iw];
            let here = &image.data[y * iw..(y + 1) * iw];
            let below = &image.data[(y + 1) * iw..(y + 2) * iw];
            let base = (y - ey0) * ew;
            for x in ex0..ex1 {
                let gx = 0.5 * (here[x + 1] - here[x - 1]);
                let gy = 0.5 * (below[x] - above[x]);
                let i = base + x - ex0;
                self.gxx[i] = gx * gx;
                self.gyy[i] = gy * gy;
                self.gxy[i] = gx * gy;
            }
        }
        // Horizontal 5-sums, then vertical 5-sums: strength on the region
        // grown by 1 pixel.
        let sw = ew - 4;
        for (k, source) in [&self.gxx, &self.gyy, &self.gxy].into_iter().enumerate() {
            let out = &mut self.row_sums[k];
            out.clear();
            out.resize(sw * eh, 0.0);
            for y in 0..eh {
                let row = &source[y * ew..(y + 1) * ew];
                let mut s: f32 = row[..5].iter().sum();
                out[y * sw] = s;
                for x in 1..sw {
                    s += row[x + 4] - row[x - 1];
                    out[y * sw + x] = s;
                }
            }
        }
        let sh = eh - 4;
        let mut strength = vec![0f32; sw * sh];
        for x in 0..sw {
            let mut a = 0.0;
            let mut b = 0.0;
            let mut c = 0.0;
            for y in 0..5 {
                a += self.row_sums[0][y * sw + x];
                c += self.row_sums[1][y * sw + x];
                b += self.row_sums[2][y * sw + x];
            }
            for y in 0..sh {
                if y > 0 {
                    a += self.row_sums[0][(y + 4) * sw + x] - self.row_sums[0][(y - 1) * sw + x];
                    c += self.row_sums[1][(y + 4) * sw + x] - self.row_sums[1][(y - 1) * sw + x];
                    b += self.row_sums[2][(y + 4) * sw + x] - self.row_sums[2][(y - 1) * sw + x];
                }
                let half_trace = 0.5 * (a + c);
                let half_diff = 0.5 * (a - c);
                let lambda = half_trace - (half_diff * half_diff + b * b).sqrt();
                strength[y * sw + x] = lambda / 25.0;
            }
        }
        // strength[(y, x)] belongs to pixel (ex0 + 2 + x, ey0 + 2 + y); the
        // region proper starts at offset 1 inside it.
        let mut out = Vec::new();
        for y in 1..sh - 1 {
            for x in 1..sw - 1 {
                let s = strength[y * sw + x];
                if s < min {
                    continue;
                }
                let mut is_max = true;
                'n: for dy in 0..3 {
                    for dx in 0..3 {
                        if (dy, dx) != (1, 1) && strength[(y + dy - 1) * sw + x + dx - 1] > s {
                            is_max = false;
                            break 'n;
                        }
                    }
                }
                if is_max {
                    out.push((Vec2::new((ex0 + 2 + x) as f32, (ey0 + 2 + y) as f32), s));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bright squares on a dark background: corners at the squares'
    /// corners.
    fn squares(width: usize, height: usize) -> Image {
        let mut data = vec![20f32; width * height];
        for (y, row) in data.chunks_mut(width).enumerate() {
            for (x, v) in row.iter_mut().enumerate() {
                if (x / 20 + y / 20) % 2 == 0 && x % 20 > 4 && y % 20 > 4 {
                    *v = 200.0;
                }
            }
        }
        Image { width, height, data }
    }

    #[test]
    fn grid_detector_fills_empty_cells_only() {
        let image = squares(320, 240);
        let config = GridDetectorConfig::default();
        let all = detect_in_grid(&image, &[], None, &config);
        assert!(all.len() >= 30, "{} corners", all.len());
        // Every corner is near a square's corner (x % 20 in {4, 5, 19, 0}).
        for (p, s) in &all {
            let on_edge = |v: f32| {
                let m = (v.round() as i32).rem_euclid(20);
                m <= 1 || (3..=6).contains(&m) || m >= 18
            };
            assert!(on_edge(p.x) && on_edge(p.y), "{p} ({s})");
            assert!(*s >= config.min_strength);
        }
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!((a.0 - b.0).length() >= config.min_distance);
            }
        }
        // Points already everywhere: nothing new.
        let existing: Vec<Vec2> = all.iter().map(|c| c.0).collect();
        assert!(detect_in_grid(&image, &existing, None, &config).is_empty());
        // A mask that excludes the left half.
        let mask: Vec<bool> = (0..320 * 240).map(|i| i % 320 >= 160).collect();
        let right = detect_in_grid(&image, &[], Some(&mask), &config);
        assert!(!right.is_empty() && right.iter().all(|c| c.0.x >= 160.0));
    }

    #[test]
    fn flat_images_give_nothing() {
        let flat = Image {
            width: 64,
            height: 64,
            data: vec![10.0; 64 * 64],
        };
        assert!(detect_corners(&flat, 16, 8, 1.0, 0.01, 10).is_empty());
        assert!(detect_in_grid(&flat, &[], None, &GridDetectorConfig::default()).is_empty());
    }
}
