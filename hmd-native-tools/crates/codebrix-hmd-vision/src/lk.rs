//! Pyramidal Lucas-Kanade point tracking.
//!
//! Both trackers solve, at each pyramid level from the coarsest down, the
//! 2 x 2 system `G d = b` with `G` the window's gradient structure tensor
//! (gradients of the first image, the template) and `b` the sum of the
//! image difference times the gradient, and iterate; the displacement found
//! at one level, doubled, starts the next. [`track`] starts every point at
//! zero displacement and compares raw grey levels (the offline time-offset
//! estimator in `codebrix-hmd-record` uses it on consecutive frames of one
//! camera). [`track_guided`] starts each point at a caller's prediction and
//! can normalise brightness; the head tracker in `codebrix-hmd-vio` uses it
//! between consecutive frames (prediction from the gyroscope), backwards for
//! its forward-backward check, and to refine matches between the two
//! cameras on warped patches.

use glam::Vec2;

use crate::image::Pyramid;

/// Settings of [`track`]. The defaults are chosen (set by hand; none is
/// derived from a measurement).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackerConfig {
    /// Half the window size (7: 15 x 15 pixels).
    pub half_window: i32,
    /// Most iterations per level.
    pub iterations: usize,
    /// Stop iterating when the update is shorter than this (pixels).
    pub epsilon: f32,
    /// Smallest allowed smaller eigenvalue of the window's structure
    /// tensor (per pixel), below which the window is too flat to track.
    pub min_eigenvalue: f32,
}

impl Default for TrackerConfig {
    fn default() -> Self {
        Self {
            half_window: 7,
            iterations: 20,
            epsilon: 0.01,
            min_eigenvalue: 1e-3,
        }
    }
}

/// Tracks `points` from `from` to `to`. Returns each point's new position,
/// or `None` where tracking failed (a flat window at any level, left the
/// image, did not converge at the finest level). A level at which the
/// point lies too near the edge for its window is skipped.
pub fn track(from: &Pyramid, to: &Pyramid, points: &[Vec2], config: &TrackerConfig) -> Vec<Option<Vec2>> {
    let levels = from.levels.len().min(to.levels.len());
    let r = config.half_window;
    let n = ((2 * r + 1) * (2 * r + 1)) as usize;
    let mut template = vec![0f32; n];
    let mut gx = vec![0f32; n];
    let mut gy = vec![0f32; n];
    points
        .iter()
        .map(|&point| {
            let mut guess = Vec2::ZERO;
            for level in (0..levels).rev() {
                let scale = (1u32 << level) as f32;
                let a = &from.levels[level];
                let b = &to.levels[level];
                let p = point / scale;
                let margin = r as f32 + 1.0;
                if p.x < margin
                    || p.y < margin
                    || p.x > a.width as f32 - 1.0 - margin
                    || p.y > a.height as f32 - 1.0 - margin
                {
                    if level == 0 {
                        return None;
                    }
                    guess *= 2.0;
                    continue;
                }
                let (mut gxx, mut gyy, mut gxy) = (0f32, 0f32, 0f32);
                let mut k = 0;
                for dy in -r..=r {
                    for dx in -r..=r {
                        let x = p.x + dx as f32;
                        let y = p.y + dy as f32;
                        template[k] = a.sample(x, y);
                        gx[k] = 0.5 * (a.sample(x + 1.0, y) - a.sample(x - 1.0, y));
                        gy[k] = 0.5 * (a.sample(x, y + 1.0) - a.sample(x, y - 1.0));
                        gxx += gx[k] * gx[k];
                        gyy += gy[k] * gy[k];
                        gxy += gx[k] * gy[k];
                        k += 1;
                    }
                }
                let det = gxx * gyy - gxy * gxy;
                let min_eig = 0.5 * (gxx + gyy) - ((0.5 * (gxx - gyy)).powi(2) + gxy * gxy).sqrt();
                if det <= 0.0 || min_eig / n as f32 <= config.min_eigenvalue {
                    return None;
                }
                let mut v = guess;
                let mut converged = false;
                for _ in 0..config.iterations {
                    let (mut bx, mut by) = (0f32, 0f32);
                    let mut k = 0;
                    let q = p + v;
                    for dy in -r..=r {
                        for dx in -r..=r {
                            let diff = template[k] - b.sample(q.x + dx as f32, q.y + dy as f32);
                            bx += diff * gx[k];
                            by += diff * gy[k];
                            k += 1;
                        }
                    }
                    let delta = Vec2::new(gyy * bx - gxy * by, gxx * by - gxy * bx) / det;
                    v += delta;
                    if !v.is_finite() {
                        return None;
                    }
                    if delta.length() < config.epsilon {
                        converged = true;
                        break;
                    }
                }
                if level == 0 && !converged {
                    return None;
                }
                if level > 0 {
                    guess = v * 2.0;
                } else {
                    guess = v;
                }
            }
            let end = point + guess;
            let a = &to.levels[0];
            (end.x >= 0.0 && end.y >= 0.0 && end.x <= (a.width - 1) as f32 && end.y <= (a.height - 1) as f32)
                .then_some(end)
        })
        .collect()
}

/// Settings of [`track_guided`]. The defaults are chosen (set by hand;
/// none is derived from a measurement); the head tracker overrides
/// `levels` (4 between frames, 2 for the cross-camera refinement) and sets
/// `noise_sigma` from each frame's images.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuidedTrackerConfig {
    /// Half the window size (5: 11 x 11 pixels).
    pub half_window: usize,
    /// Pyramid levels used (at most those both pyramids have). The search
    /// reaches about `half_window * 2^(levels - 1)` pixels from the guess.
    pub levels: usize,
    /// Most iterations per level.
    pub iterations: usize,
    /// Stop iterating when the update is shorter than this (pixels of the
    /// level).
    pub epsilon: f32,
    /// Smallest allowed smaller eigenvalue of the window's structure
    /// tensor, per pixel (grey levels squared), below which the window is
    /// too flat to track.
    pub min_eigenvalue: f32,
    /// Normalise each window to the template's mean and contrast before
    /// comparing (robust to exposure and gain changes).
    pub normalise: bool,
    /// Largest accepted final dissimilarity (root-mean-square difference
    /// of the normalised windows divided by the template's standard
    /// deviation: 0 is a perfect match, about 1.4 unrelated texture).
    pub max_dissimilarity: f32,
    /// Standard deviation of the images' pixel noise (grey levels). Two
    /// noisy copies of one window differ by about `sqrt(2)` times it, so
    /// windows whose root-mean-square difference is within
    /// [`noise_factor`](Self::noise_factor) times it are accepted whatever
    /// their dissimilarity.
    pub noise_sigma: f32,
    /// See [`noise_sigma`](Self::noise_sigma).
    pub noise_factor: f32,
    /// At the finest level, a point whose last update was shorter than
    /// this (pixels) counts as converged even if the iterations ran out
    /// (noise makes the last steps jitter).
    pub converged_step: f32,
}

impl Default for GuidedTrackerConfig {
    fn default() -> Self {
        Self {
            half_window: 5,
            levels: 3,
            iterations: 20,
            epsilon: 0.03,
            min_eigenvalue: 1.0,
            normalise: true,
            max_dissimilarity: 0.6,
            noise_sigma: 0.0,
            noise_factor: 2.5,
            converged_step: 0.15,
        }
    }
}

/// A point found by [`track_guided`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuidedTrack {
    /// Position in the second image (pixels of level 0).
    pub position: Vec2,
    /// Final dissimilarity of the windows (see
    /// [`GuidedTrackerConfig::max_dissimilarity`]), measured at the start of
    /// the last iteration, that is before its final (short) step.
    pub dissimilarity: f32,
}

/// Tracks `points` from `from` to `to`, starting each point's search at
/// `guesses[i]` (its predicted position in `to`). Returns the new
/// positions, or `None` where tracking failed (flat window, left the image,
/// did not converge, windows too dissimilar). Unlike [`track`], a coarse
/// level whose template window is flat or reaches past the edge is only
/// skipped; at the finest level either is a failure.
///
/// # Panics
///
/// If `points` and `guesses` differ in length.
pub fn track_guided(
    from: &Pyramid,
    to: &Pyramid,
    points: &[Vec2],
    guesses: &[Vec2],
    config: &GuidedTrackerConfig,
) -> Vec<Option<GuidedTrack>> {
    assert_eq!(points.len(), guesses.len(), "one guess per point");
    let levels = from.levels.len().min(to.levels.len()).min(config.levels).max(1);
    let r = config.half_window.max(1);
    let side = 2 * r + 1;
    let n = side * side;
    let big = (side + 2) * (side + 2);
    let mut work = Work {
        grid: vec![0f32; big],
        template: vec![0f32; n],
        gx: vec![0f32; n],
        gy: vec![0f32; n],
        target: vec![0f32; n],
    };
    points
        .iter()
        .zip(guesses)
        .map(|(&point, &guess)| track_one(from, to, point, guess, levels, r, config, &mut work))
        .collect()
}

struct Work {
    grid: Vec<f32>,
    template: Vec<f32>,
    gx: Vec<f32>,
    gy: Vec<f32>,
    target: Vec<f32>,
}

#[allow(clippy::too_many_arguments)]
fn track_one(
    from: &Pyramid,
    to: &Pyramid,
    point: Vec2,
    guess: Vec2,
    levels: usize,
    r: usize,
    config: &GuidedTrackerConfig,
    work: &mut Work,
) -> Option<GuidedTrack> {
    let side = 2 * r + 1;
    let n = side * side;
    let nf = n as f32;
    // Displacement in pixels of the current level.
    let top = levels - 1;
    let mut d = (guess - point) / (1u32 << top) as f32;
    let mut dissimilarity = f32::INFINITY;
    for level in (0..levels).rev() {
        let scale = (1u32 << level) as f32;
        let a = &from.levels[level];
        let b = &to.levels[level];
        let p = point / scale;
        // Template and its gradients from a grid one pixel larger.
        if !a.sample_square(p.x, p.y, r + 1, &mut work.grid) {
            if level == 0 {
                return None;
            }
            d *= 2.0;
            continue;
        }
        let gs = side + 2;
        let (mut gxx, mut gyy, mut gxy) = (0f32, 0f32, 0f32);
        let mut mean_t = 0f32;
        for y in 0..side {
            for x in 0..side {
                let c = (y + 1) * gs + x + 1;
                let k = y * side + x;
                let gx = 0.5 * (work.grid[c + 1] - work.grid[c - 1]);
                let gy = 0.5 * (work.grid[c + gs] - work.grid[c - gs]);
                work.template[k] = work.grid[c];
                work.gx[k] = gx;
                work.gy[k] = gy;
                gxx += gx * gx;
                gyy += gy * gy;
                gxy += gx * gy;
                mean_t += work.grid[c];
            }
        }
        mean_t /= nf;
        let det = gxx * gyy - gxy * gxy;
        let min_eig = 0.5 * (gxx + gyy) - ((0.5 * (gxx - gyy)).powi(2) + gxy * gxy).sqrt();
        // The flatness limit is per pixel of level 0; coarser levels average
        // the noise away and the gradients shrink less than linearly, so
        // the same limit is used throughout.
        if det <= 0.0 || min_eig / nf <= config.min_eigenvalue {
            if level == 0 {
                return None;
            }
            d *= 2.0;
            continue;
        }
        let mut var_t = 0f32;
        for t in &work.template[..n] {
            var_t += (t - mean_t) * (t - mean_t);
        }
        let std_t = (var_t / nf).sqrt().max(1e-3);
        let mut converged = false;
        let mut rms = f32::INFINITY;
        let mut last_step = f32::INFINITY;
        for _ in 0..config.iterations {
            let q = p + d;
            if !b.sample_square(q.x, q.y, r, &mut work.target) {
                return None;
            }
            let (gain, offset) = if config.normalise {
                let mean_i = work.target[..n].iter().sum::<f32>() / nf;
                let var_i = work.target[..n].iter().map(|v| (v - mean_i) * (v - mean_i)).sum::<f32>() / nf;
                let gain = std_t / var_i.sqrt().max(1e-3);
                (gain, mean_t - gain * mean_i)
            } else {
                (1.0, 0.0)
            };
            let (mut bx, mut by, mut ss) = (0f32, 0f32, 0f32);
            for k in 0..n {
                let diff = work.template[k] - (gain * work.target[k] + offset);
                bx += diff * work.gx[k];
                by += diff * work.gy[k];
                ss += diff * diff;
            }
            rms = (ss / nf).sqrt();
            dissimilarity = rms / std_t;
            let delta = Vec2::new(gyy * bx - gxy * by, gxx * by - gxy * bx) / det;
            d += delta;
            if !d.is_finite() {
                return None;
            }
            last_step = delta.length();
            if last_step < config.epsilon {
                converged = true;
                break;
            }
        }
        if level == 0 {
            let settled = converged || last_step < config.converged_step;
            let similar = dissimilarity <= config.max_dissimilarity || rms <= config.noise_factor * config.noise_sigma;
            if !settled || !similar {
                return None;
            }
        } else {
            d *= 2.0;
        }
    }
    let end = point + d;
    let a = &to.levels[0];
    (end.x >= 0.0 && end.y >= 0.0 && end.x <= (a.width - 1) as f32 && end.y <= (a.height - 1) as f32).then_some(
        GuidedTrack {
            position: end,
            dissimilarity,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corners::detect_corners;
    use crate::image::Image;

    /// A smooth textured image, shifted by `shift`, with brightness
    /// `gain * v + offset`.
    fn textured(width: usize, height: usize, shift: Vec2, gain: f32, offset: f32) -> Image {
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let u = x as f32 - shift.x;
                let v = y as f32 - shift.y;
                let value = 120.0
                    + 50.0 * (u * 0.11).sin() * (v * 0.07).cos()
                    + 40.0 * ((u + 2.0 * v) * 0.05).sin()
                    + 20.0 * ((u * 0.23 - v * 0.17).sin() * (v * 0.13).cos());
                data.push(gain * value + offset);
            }
        }
        Image {
            width,
            height,
            data,
        }
    }

    #[test]
    fn corners_are_found_and_tracked_through_a_shift() {
        let shift = Vec2::new(9.3, -4.6);
        let a = Pyramid::new(textured(320, 240, Vec2::ZERO, 1.0, 0.0), 4);
        let b = Pyramid::new(textured(320, 240, shift, 1.0, 0.0), 4);
        assert_eq!(a.levels.len(), 4);
        let corners = detect_corners(&a.levels[0], 24, 16, 1.0, 0.01, 100);
        assert!(corners.len() >= 40, "{} corners", corners.len());
        let tracked = track(&a, &b, &corners, &TrackerConfig::default());
        let good: Vec<Vec2> = corners
            .iter()
            .zip(&tracked)
            .filter_map(|(c, t)| t.map(|t| t - *c))
            .collect();
        assert!(good.len() * 10 >= corners.len() * 9, "{} of {}", good.len(), corners.len());
        // Bilinear interpolation pulls estimates slightly towards whole
        // pixels; the error stays small.
        let mut errors: Vec<f32> = good.iter().map(|m| (*m - shift).length()).collect();
        errors.sort_by(f32::total_cmp);
        assert!(errors[errors.len() / 2] < 0.05, "median {}", errors[errors.len() / 2]);
        assert!(*errors.last().unwrap() < 0.15, "worst {}", errors.last().unwrap());
    }

    #[test]
    fn guided_tracking_follows_a_shift_with_a_brightness_change() {
        let shift = Vec2::new(23.4, -11.7);
        let a = Pyramid::new(textured(320, 240, Vec2::ZERO, 1.0, 0.0), 3);
        // Darker and less contrasty, as after an exposure change.
        let b = Pyramid::new(textured(320, 240, shift, 0.6, 12.0), 3);
        // Corners that stay well inside the image after the shift.
        let corners: Vec<Vec2> = detect_corners(&a.levels[0], 24, 20, 1.0, 0.01, 100)
            .into_iter()
            .filter(|c| {
                let e = *c + shift;
                e.x > 16.0 && e.y > 16.0 && e.x < 304.0 && e.y < 224.0
            })
            .collect();
        assert!(corners.len() >= 40);
        // Guesses 3 pixels off the truth (a rotation prediction with some
        // translation not accounted for).
        let guesses: Vec<Vec2> = corners.iter().map(|c| *c + shift + Vec2::new(3.0, -2.0)).collect();
        let config = GuidedTrackerConfig {
            min_eigenvalue: 1.0,
            ..GuidedTrackerConfig::default()
        };
        let tracked = track_guided(&a, &b, &corners, &guesses, &config);
        let mut errors: Vec<f32> = corners
            .iter()
            .zip(&tracked)
            .filter_map(|(c, t)| t.map(|t| (t.position - *c - shift).length()))
            .collect();
        assert!(errors.len() * 10 >= corners.len() * 9, "{} of {}", errors.len(), corners.len());
        errors.sort_by(f32::total_cmp);
        assert!(errors[errors.len() / 2] < 0.05, "median {}", errors[errors.len() / 2]);
        // A smaller window than `track` uses: a few weakly textured windows
        // land a few tenths of a pixel off.
        assert!(errors[errors.len() * 9 / 10] < 0.15, "90th percentile {}", errors[errors.len() * 9 / 10]);
        assert!(*errors.last().unwrap() < 0.4, "worst {}", errors.last().unwrap());
        // Without normalisation the brightness change throws it off.
        let plain = GuidedTrackerConfig {
            normalise: false,
            ..config
        };
        let unnormalised = track_guided(&a, &b, &corners, &guesses, &plain);
        let good = corners
            .iter()
            .zip(&unnormalised)
            .filter(|(c, t)| t.is_some_and(|t| (t.position - **c - shift).length() < 0.1))
            .count();
        assert!(good < errors.len(), "{good} vs {}", errors.len());
    }

    #[test]
    fn flat_images_give_nothing() {
        let flat = Image {
            width: 64,
            height: 64,
            data: vec![10.0; 64 * 64],
        };
        let p = Pyramid::new(flat, 3);
        assert_eq!(track(&p, &p, &[Vec2::new(32.0, 32.0)], &TrackerConfig::default()), vec![None]);
        assert!((p.levels[0].sample(3.5, 7.25) - 10.0).abs() < 1e-6);
        let point = [Vec2::new(32.0, 32.0)];
        assert_eq!(track_guided(&p, &p, &point, &point, &GuidedTrackerConfig::default()), vec![None]);
    }
}
