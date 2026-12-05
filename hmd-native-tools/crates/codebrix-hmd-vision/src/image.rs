//! Grey images with `f32` pixels, and image pyramids.
//!
//! An [`Image`] is a copy of one camera frame's 8-bit grey levels (0 to
//! 255) as `f32`, optionally rescaled ([`Image::from_frame_scaled`]); the
//! corner detector and the trackers of this crate read it through
//! [`Image::at`], [`Image::sample`] and [`Image::sample_square`]. Pixel
//! `(x, y)` is column `x`, row `y`, integer coordinates at pixel centres.

use codebrix_hmd_core::CameraFrame;

/// A grey image with `f32` pixels.
#[derive(Debug, Clone)]
pub struct Image {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// Pixels row by row.
    pub data: Vec<f32>,
}

impl Image {
    /// Copies a camera frame.
    pub fn from_frame(frame: &CameraFrame) -> Self {
        let mut data = Vec::with_capacity(frame.width as usize * frame.height as usize);
        for row in frame.rows() {
            data.extend(row.iter().map(|&p| p as f32));
        }
        Self {
            width: frame.width as usize,
            height: frame.height as usize,
            data,
        }
    }

    /// Copies a camera frame, mapping each grey level `v` to
    /// `(v - black) * scale` (to put frames taken with different exposure
    /// and gain on one brightness scale).
    pub fn from_frame_scaled(frame: &CameraFrame, black: f32, scale: f32) -> Self {
        let mut lut = [0f32; 256];
        for (v, out) in lut.iter_mut().enumerate() {
            *out = (v as f32 - black) * scale;
        }
        let mut data = Vec::with_capacity(frame.width as usize * frame.height as usize);
        for row in frame.rows() {
            data.extend(row.iter().map(|&p| lut[p as usize]));
        }
        Self {
            width: frame.width as usize,
            height: frame.height as usize,
            data,
        }
    }

    /// Half the size, each pixel the mean of a 2x2 block.
    pub fn half(&self) -> Self {
        let width = self.width / 2;
        let height = self.height / 2;
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            let r0 = &self.data[2 * y * self.width..(2 * y + 1) * self.width];
            let r1 = &self.data[(2 * y + 1) * self.width..(2 * y + 2) * self.width];
            for x in 0..width {
                data.push(0.25 * (r0[2 * x] + r0[2 * x + 1] + r1[2 * x] + r1[2 * x + 1]));
            }
        }
        Self {
            width,
            height,
            data,
        }
    }

    /// The image smoothed with the 3 x 3 binomial kernel
    /// `[1 2 1]^T [1 2 1] / 16` (edges replicated): reduces independent
    /// pixel noise to 0.375 of its standard deviation while keeping
    /// corners sharp.
    pub fn smoothed(&self) -> Self {
        let (w, h) = (self.width, self.height);
        if w < 3 || h < 3 {
            return self.clone();
        }
        let mut rows = vec![0f32; w * h];
        for y in 0..h {
            let r = &self.data[y * w..(y + 1) * w];
            let o = &mut rows[y * w..(y + 1) * w];
            o[0] = 0.25 * (3.0 * r[0] + r[1]);
            for x in 1..w - 1 {
                o[x] = 0.25 * (r[x - 1] + 2.0 * r[x] + r[x + 1]);
            }
            o[w - 1] = 0.25 * (r[w - 2] + 3.0 * r[w - 1]);
        }
        let mut data = vec![0f32; w * h];
        for y in 0..h {
            let above = y.saturating_sub(1);
            let below = (y + 1).min(h - 1);
            for x in 0..w {
                data[y * w + x] = 0.25 * (rows[above * w + x] + 2.0 * rows[y * w + x] + rows[below * w + x]);
            }
        }
        Self { width: w, height: h, data }
    }

    /// A robust estimate of the standard deviation of independent pixel
    /// noise: the median absolute difference of horizontally adjacent
    /// pixels (disjoint pairs, every second row), which flat areas
    /// dominate, scaled to a
    /// standard deviation (divided by 0.6745 and by the square root of
    /// two). Texture makes it an overestimate; it is meant for setting
    /// thresholds.
    pub fn noise_sigma(&self) -> f32 {
        let mut histogram = [0u32; 512];
        let mut count = 0u32;
        for y in (0..self.height).step_by(2) {
            let r = &self.data[y * self.width..(y + 1) * self.width];
            for x in (0..self.width.saturating_sub(1)).step_by(2) {
                let d = (r[x + 1] - r[x]).abs().min(511.0) as usize;
                histogram[d] += 1;
                count += 1;
            }
        }
        let half = count / 2;
        let mut seen = 0;
        for (d, &n) in histogram.iter().enumerate() {
            seen += n;
            if seen > half {
                // The middle of the integer bin.
                return (d as f32 + 0.5) / (0.6745 * std::f32::consts::SQRT_2);
            }
        }
        0.0
    }

    /// A `size` x `size` image whose pixel `(x, y)` is this image sampled
    /// (bilinearly, clamped at the edges) at `centre + A (x - c, y - c)`
    /// with `c = size / 2` and `A = [[a00, a01], [a10, a11]]` (row major):
    /// this image's neighbourhood of `centre` as it looks after the local
    /// linear map `A^-1`. Pixel `(c, c)` is `centre`.
    pub fn warped_patch(&self, centre: glam::Vec2, a: [[f32; 2]; 2], size: usize) -> Image {
        let c = (size / 2) as f32;
        let mut data = Vec::with_capacity(size * size);
        for y in 0..size {
            let v = y as f32 - c;
            for x in 0..size {
                let u = x as f32 - c;
                let sx = centre.x + a[0][0] * u + a[0][1] * v;
                let sy = centre.y + a[1][0] * u + a[1][1] * v;
                data.push(self.sample(sx, sy));
            }
        }
        Image { width: size, height: size, data }
    }

    /// The pixel at column `x`, row `y`.
    #[inline]
    pub fn at(&self, x: usize, y: usize) -> f32 {
        self.data[y * self.width + x]
    }

    /// Bilinear interpolation; coordinates are clamped to the image.
    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let x = x.clamp(0.0, (self.width - 1) as f32);
        let y = y.clamp(0.0, (self.height - 1) as f32);
        let x0 = (x as usize).min(self.width.saturating_sub(2));
        let y0 = (y as usize).min(self.height.saturating_sub(2));
        let fx = x - x0 as f32;
        let fy = y - y0 as f32;
        let i = y0 * self.width + x0;
        let d = &self.data;
        let top = d[i] + fx * (d[i + 1] - d[i]);
        let bottom = d[i + self.width] + fx * (d[i + self.width + 1] - d[i + self.width]);
        top + fy * (bottom - top)
    }

    /// Samples a square of `(2 r + 1)^2` pixels centred on `(x, y)` with
    /// bilinear interpolation into `out` (row by row). All samples share
    /// one sub-pixel offset, so the weights are computed once. Returns
    /// `false` (and leaves `out` unspecified) if the square does not lie
    /// entirely inside the image.
    #[inline]
    pub fn sample_square(&self, x: f32, y: f32, r: usize, out: &mut [f32]) -> bool {
        let side = 2 * r + 1;
        debug_assert!(out.len() >= side * side);
        let left = x - r as f32;
        let top = y - r as f32;
        if !(left >= 0.0 && top >= 0.0) {
            return false;
        }
        let x0 = left as usize;
        let y0 = top as usize;
        if x0 + side >= self.width || y0 + side >= self.height {
            return false;
        }
        let fx = left - x0 as f32;
        let fy = top - y0 as f32;
        let w00 = (1.0 - fx) * (1.0 - fy);
        let w01 = fx * (1.0 - fy);
        let w10 = (1.0 - fx) * fy;
        let w11 = fx * fy;
        let w = self.width;
        for row in 0..side {
            let a = &self.data[(y0 + row) * w + x0..(y0 + row) * w + x0 + side + 1];
            let b = &self.data[(y0 + row + 1) * w + x0..(y0 + row + 1) * w + x0 + side + 1];
            let o = &mut out[row * side..row * side + side];
            for c in 0..side {
                o[c] = w00 * a[c] + w01 * a[c + 1] + w10 * b[c] + w11 * b[c + 1];
            }
        }
        true
    }
}

/// An image and its successively halved copies.
#[derive(Debug, Clone)]
pub struct Pyramid {
    /// Level 0 is the full image.
    pub levels: Vec<Image>,
}

impl Pyramid {
    /// Builds `levels` levels (at least one) from an image; fewer when a
    /// level narrower or lower than 16 pixels is reached (it is the last
    /// one).
    pub fn new(image: Image, levels: usize) -> Self {
        let mut all = vec![image];
        while all.len() < levels.max(1) {
            let last = all.last().expect("not empty");
            if last.width < 16 || last.height < 16 {
                break;
            }
            all.push(last.half());
        }
        Self { levels: all }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(width: usize, height: usize) -> Image {
        let data = (0..width * height)
            .map(|i| ((i % width) as f32) * 2.0 + ((i / width) as f32) * 3.0)
            .collect();
        Image { width, height, data }
    }

    #[test]
    fn square_sampling_matches_point_sampling() {
        let image = ramp(40, 30);
        let mut out = vec![0f32; 25];
        assert!(image.sample_square(10.3, 12.7, 2, &mut out));
        for row in 0..5 {
            for col in 0..5 {
                let expected = image.sample(10.3 + col as f32 - 2.0, 12.7 + row as f32 - 2.0);
                assert!((out[row * 5 + col] - expected).abs() < 1e-4);
            }
        }
        assert!(!image.sample_square(1.5, 10.0, 2, &mut out));
        assert!(!image.sample_square(10.0, 27.5, 2, &mut out));
    }

    #[test]
    fn smoothing_reduces_noise_and_keeps_the_mean() {
        // Deterministic pseudo-random noise of standard deviation ~10.
        let mut state = 12345u64;
        let data: Vec<f32> = (0..200 * 200)
            .map(|_| {
                let mut sum = 0.0;
                for _ in 0..12 {
                    state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    sum += (state >> 40) as f32 / (1u64 << 24) as f32;
                }
                100.0 + 10.0 * (sum - 6.0)
            })
            .collect();
        let noisy = Image { width: 200, height: 200, data };
        let sigma = noisy.noise_sigma();
        assert!((sigma - 10.0).abs() < 1.5, "{sigma}");
        let smooth = noisy.smoothed();
        let mean = |i: &Image| i.data.iter().sum::<f32>() / i.data.len() as f32;
        assert!((mean(&smooth) - mean(&noisy)).abs() < 0.1);
        let s2 = smooth.noise_sigma();
        // Neighbouring smoothed pixels are correlated, so the estimate falls
        // further than the standard deviation itself (0.375).
        assert!(s2 < 0.5 * sigma, "{s2} vs {sigma}");
    }

    #[test]
    fn warped_patch_follows_the_linear_map() {
        let image = ramp(80, 60);
        // Twice as large and transposed axes.
        let patch = image.warped_patch(glam::Vec2::new(40.0, 30.0), [[0.0, 0.5], [0.5, 0.0]], 16);
        assert_eq!((patch.width, patch.height), (16, 16));
        assert!((patch.at(8, 8) - image.sample(40.0, 30.0)).abs() < 1e-4);
        assert!((patch.at(12, 8) - image.sample(40.0, 32.0)).abs() < 1e-4);
        assert!((patch.at(8, 12) - image.sample(42.0, 30.0)).abs() < 1e-4);
    }

    #[test]
    fn scaled_copy_and_pyramid() {
        let data: Vec<u8> = (0..64u32 * 32).map(|i| (i % 200) as u8).collect();
        let frame = CameraFrame::new(data.into(), 0, 64, 64, 32);
        let plain = Image::from_frame(&frame);
        let scaled = Image::from_frame_scaled(&frame, 4.0, 0.5);
        for (a, b) in plain.data.iter().zip(&scaled.data) {
            assert!(((a - 4.0) * 0.5 - b).abs() < 1e-6);
        }
        let pyramid = Pyramid::new(plain, 5);
        assert_eq!(pyramid.levels.len(), 3, "stops below 16 pixels");
        assert_eq!((pyramid.levels[2].width, pyramid.levels[2].height), (16, 8));
    }
}
