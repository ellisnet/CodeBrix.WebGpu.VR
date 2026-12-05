//! Bright-blob detection: small bright spots (LEDs) with sub-pixel centres.
//!
//! The first step from camera image to controller pose. The caller runs
//! [`detect_blobs`] on each head-tracking camera's image of a frame set
//! ([`GreyImage::of_frame`]: a `codebrix_hmd_core::CameraFrame` is one camera's image, a
//! view into the driver's buffer, which on the Odyssey holds both 640 x 480 images side
//! by side, see `codebrix_hmd_wmr::camera`): `codebrix-hmd-tracking`'s
//! `controller_position` (live) and `led_session`, and `hmd-tool`'s offline commands. The
//! blobs go to [`crate::tracker::ConstellationTracker::add_frame`], one list per rig
//! camera.
//!
//! A pixel starts a blob when it is a local maximum, at least
//! [`BlobConfig::min_peak`] bright and at least [`BlobConfig::min_contrast`]
//! brighter than the mean of the square around it (radius
//! [`BlobConfig::background_radius`]). The blob is the 8-connected region
//! around it that stays above `background + fraction * (peak -
//! background)`. A region that reaches beyond [`BlobConfig::max_radius`] from its
//! start (in either axis), touches the image's edge, runs into a region rejected
//! before or holds more than [`BlobConfig::max_pixels`] pixels is part of
//! something large (a lamp, a window, the edge of a white door) and is
//! rejected, as is one more elongated than [`BlobConfig::max_elongation`]
//! or smaller than [`BlobConfig::min_pixels`].
//! The centre is the centroid of the region weighted by brightness above
//! the background.
//!
//! In a normally exposed (room) frame an LED is a small dot that is only
//! somewhat brighter than its surroundings, and many other small highlights
//! pass these tests; the identification step ([`crate::search`]) has to reject them,
//! and on room frames it often could not (the crate documentation tells why the
//! controllers are tracked in the short frames instead). In a short, dark exposure (the
//! controller frames, with the LEDs pulsed in step: see
//! `codebrix_hmd_wmr::controller::led`) only light sources remain and the same tests are
//! nearly clean. The two settings are [`BlobConfig::room`] and
//! [`BlobConfig::short_exposure`].

use glam::DVec2;
use codebrix_hmd_core::CameraFrame;

/// A grey image borrowed from somewhere: `height` rows of `width` pixels,
/// rows `stride` bytes apart.
#[derive(Debug, Clone, Copy)]
pub struct GreyImage<'a> {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// Bytes from one row to the next.
    pub stride: usize,
    /// The pixels (first row first).
    pub data: &'a [u8],
}

impl<'a> GreyImage<'a> {
    /// A view of a camera frame.
    pub fn of_frame(frame: &'a CameraFrame) -> Self {
        let offset = frame.buffer_offset();
        Self {
            width: frame.width as usize,
            height: frame.height as usize,
            stride: frame.stride(),
            data: &frame.buffer()[offset..],
        }
    }

    /// The pixel at column `x`, row `y`.
    pub fn at(&self, x: usize, y: usize) -> u8 {
        self.data[y * self.stride + x]
    }
}

/// Settings of [`detect_blobs`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlobConfig {
    /// Least brightness of a blob's peak.
    pub min_peak: u8,
    /// Least difference between the peak and the local background mean.
    pub min_contrast: f32,
    /// Radius of the square whose mean is the local background, pixels.
    pub background_radius: usize,
    /// Fraction of the peak above the background that bounds the region.
    pub fraction: f32,
    /// Largest distance of a region pixel from the peak (per axis), pixels.
    pub max_radius: usize,
    /// Fewest pixels in a region (single bright pixels are noise or hot
    /// pixels).
    pub min_pixels: usize,
    /// Most pixels in a region.
    pub max_pixels: usize,
    /// Largest ratio of the region's long to short axis (motion blur makes
    /// LEDs into short streaks).
    pub max_elongation: f32,
}

impl BlobConfig {
    /// For normally exposed (room-tracking) frames: LEDs are dots of a few
    /// pixels on the dark ring. MEASURED on an early recording of LEDs in room frames
    /// (7.5 ms, gain 255; which recording is no longer known): they peak at 160 to 255
    /// (mostly saturated), 90 to 220 above the local mean, while the sensor noise at that
    /// gain makes dots up to about 50 above it everywhere. The thresholds below were
    /// CHOSEN between those figures.
    pub fn room() -> Self {
        Self {
            min_peak: 120,
            min_contrast: 80.0,
            background_radius: 6,
            fraction: 0.5,
            max_radius: 6,
            min_pixels: 2,
            max_pixels: 60,
            max_elongation: 4.0,
        }
    }

    /// For short exposures in which only light sources are bright.
    ///
    /// MEASURED on a recording with synchronised LEDs (400 us, gain 24, controllers held
    /// still 40 to 60 cm away): with the LEDs out of phase the frames were empty (0 blobs
    /// per frame set; 0.3 at 400 us without timesync), so nothing in that room survived
    /// the exposure; in phase a controller gave about 11 blobs per camera, radius 0.6 to
    /// 2.2 pixels, 3 to 33 pixels each; at LED intensity 200 two thirds of them saturated
    /// (peak 255), at intensity 1 the median peak was 67 (a tenth below 26) with 5
    /// pixels. These thresholds (CHOSEN, apart from `min_peak`) keep the dimmest of those.
    pub fn short_exposure() -> Self {
        Self {
            // FROM THE REFERENCE as described, not as read: Jan Schmidt's Monado branch is
            // reported to keep a short-frame blob with a pixel of at least 16, and its
            // brightness loop aims at peaks of 30 to 70 (that rule is ported, see
            // THIRD-PARTY-NOTICES.txt 1.20; this project's own loop aims at 60 to 140:
            // `codebrix-hmd-tracking`'s led_sync).
            min_peak: 16,
            min_contrast: 10.0,
            background_radius: 7,
            fraction: 0.35,
            max_radius: 10,
            min_pixels: 2,
            max_pixels: 250,
            max_elongation: 5.0,
        }
    }
}

/// One bright spot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blob {
    /// Centre, pixels (integer coordinates are pixel centres).
    pub centre: DVec2,
    /// Brightest pixel value.
    pub peak: u8,
    /// Local background mean.
    pub background: f32,
    /// Number of pixels in the region.
    pub pixels: u32,
    /// Sum of brightness above the background over the region.
    pub energy: f32,
    /// Ratio of the region's long to short axis (1: round).
    pub elongation: f32,
    /// Root mean square distance of the region's pixels from the centre
    /// (weighted), pixels: the blob's size.
    pub radius: f32,
}

/// Detects bright blobs in an image; returns them by energy, largest first.
pub fn detect_blobs(image: &GreyImage<'_>, config: &BlobConfig) -> Vec<Blob> {
    let (w, h) = (image.width, image.height);
    let r = config.background_radius.max(1);
    if w <= 2 * r + 2 || h <= 2 * r + 2 {
        return Vec::new();
    }
    // The local background is summed directly for the few pixels that get that far (a
    // bright local maximum): cheaper than an integral image of the whole frame.
    let box_mean = |x: usize, y: usize| -> f32 {
        let mut sum = 0u32;
        for yy in y - r..=y + r {
            let row = &image.data[yy * image.stride + x - r..=yy * image.stride + x + r];
            sum += row.iter().map(|&v| u32::from(v)).sum::<u32>();
        }
        sum as f32 / ((2 * r + 1) * (2 * r + 1)) as f32
    };
    // 0: not visited, 1: in an accepted blob or being grown, 2: in a
    // rejected (large) region.
    let mut visited = vec![0u8; w * h];
    let mut blobs = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut region: Vec<(usize, usize)> = Vec::new();
    for y in r..h - r {
        for x in r..w - r {
            let v = image.at(x, y);
            if v < config.min_peak || visited[y * w + x] != 0 {
                continue;
            }
            // Local maximum (strict towards the pixels scanned before, so a
            // flat top starts one blob only).
            let left = image.at(x - 1, y);
            let up = image.at(x, y - 1);
            if v <= left || v <= up || v <= image.at(x - 1, y - 1) || v <= image.at(x + 1, y - 1) {
                continue;
            }
            if v < image.at(x + 1, y) || v < image.at(x - 1, y + 1) || v < image.at(x, y + 1) || v < image.at(x + 1, y + 1) {
                continue;
            }
            let background = box_mean(x, y);
            let contrast = v as f32 - background;
            if contrast < config.min_contrast {
                continue;
            }
            let threshold = background + config.fraction * contrast;
            // Grow the region.
            region.clear();
            stack.clear();
            stack.push((x, y));
            visited[y * w + x] = 1;
            let mut too_big = false;
            while let Some((px, py)) = stack.pop() {
                region.push((px, py));
                if region.len() > config.max_pixels {
                    too_big = true;
                }
                for (dx, dy) in [(-1i32, -1i32), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                    let nx = px as i32 + dx;
                    let ny = py as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                        too_big = true;
                        continue;
                    }
                    let (nx, ny) = (nx as usize, ny as usize);
                    if image.at(nx, ny) as f32 <= threshold {
                        continue;
                    }
                    if nx.abs_diff(x) > config.max_radius || ny.abs_diff(y) > config.max_radius {
                        too_big = true;
                        continue;
                    }
                    match visited[ny * w + nx] {
                        0 => {
                            visited[ny * w + nx] = 1;
                            stack.push((nx, ny));
                        }
                        2 => too_big = true,
                        _ => {}
                    }
                }
                if region.len() > 4 * config.max_pixels {
                    break;
                }
            }
            if too_big || region.len() < config.min_pixels {
                for &(px, py) in region.iter().chain(&stack) {
                    visited[py * w + px] = 2;
                }
                continue;
            }
            // Weighted centroid and second moments.
            let (mut sw, mut sx, mut sy) = (0.0f64, 0.0f64, 0.0f64);
            for &(px, py) in &region {
                let weight = (image.at(px, py) as f64 - background as f64).max(0.0);
                sw += weight;
                sx += weight * px as f64;
                sy += weight * py as f64;
            }
            if sw <= 0.0 {
                continue;
            }
            let (cx, cy) = (sx / sw, sy / sw);
            let (mut sxx, mut syy, mut sxy) = (0.0f64, 0.0f64, 0.0f64);
            for &(px, py) in &region {
                let weight = (image.at(px, py) as f64 - background as f64).max(0.0);
                let (dx, dy) = (px as f64 - cx, py as f64 - cy);
                sxx += weight * dx * dx;
                syy += weight * dy * dy;
                sxy += weight * dx * dy;
            }
            let (sxx, syy, sxy) = (sxx / sw, syy / sw, sxy / sw);
            let trace = sxx + syy;
            let det = sxx * syy - sxy * sxy;
            let disc = (trace * trace / 4.0 - det).max(0.0).sqrt();
            let (l1, l2) = (trace / 2.0 + disc, (trace / 2.0 - disc).max(1.0 / 12.0));
            let elongation = (l1 / l2).sqrt() as f32;
            if elongation > config.max_elongation {
                continue;
            }
            blobs.push(Blob {
                centre: DVec2::new(cx, cy),
                peak: v,
                background,
                pixels: region.len() as u32,
                energy: sw as f32,
                elongation,
                radius: trace.max(0.0).sqrt() as f32,
            });
        }
    }
    blobs.sort_by(|a, b| b.energy.total_cmp(&a.energy));
    blobs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An image with a few Gaussian spots, a large bright rectangle and noise.
    fn scene(spots: &[(f64, f64, f64)]) -> Vec<u8> {
        let (w, h) = (160usize, 120usize);
        let mut img = vec![0u8; w * h];
        let mut seed = 12345u64;
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let noise = ((seed >> 33) % 7) as f64 - 3.0;
                let mut v = 30.0 + noise;
                if (100..150).contains(&x) && (10..60).contains(&y) {
                    v = 220.0 + noise;
                }
                for &(sx, sy, amp) in spots {
                    let d2 = (x as f64 - sx).powi(2) + (y as f64 - sy).powi(2);
                    v += amp * (-d2 / (2.0 * 1.1f64.powi(2))).exp();
                }
                img[y * w + x] = v.clamp(0.0, 255.0) as u8;
            }
        }
        img
    }

    #[test]
    fn spots_are_found_with_sub_pixel_centres_and_large_areas_rejected() {
        let spots = [(20.3, 30.7, 180.0), (60.5, 80.2, 140.0), (40.0, 100.4, 200.0)];
        let data = scene(&spots);
        let image = GreyImage { width: 160, height: 120, stride: 160, data: &data };
        let blobs = detect_blobs(&image, &BlobConfig::room());
        assert_eq!(blobs.len(), 3, "{blobs:?}");
        for &(sx, sy, _) in &spots {
            let best = blobs
                .iter()
                .map(|b| (b.centre - DVec2::new(sx, sy)).length())
                .fold(f64::INFINITY, f64::min);
            assert!(best < 0.25, "spot at ({sx}, {sy}) found {best} px away");
        }
        assert!(blobs.iter().all(|b| b.elongation < 1.5 && b.pixels < 30));
    }
}
