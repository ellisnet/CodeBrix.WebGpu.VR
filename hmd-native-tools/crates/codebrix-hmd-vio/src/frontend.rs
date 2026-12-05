//! The visual front end: follows corners through each camera's images and
//! turns them into viewing rays.
//!
//! Input: the room-tracking frame set of one exposure (one 8-bit grey
//! image per head-tracking camera; on the Samsung HMD Odyssey two of 640 x
//! 480 pixels at 30 frame sets per second), handed over by the tracker in
//! `vio.rs` together with each camera's rotation since the previous frame
//! set. Output: [`TrackedPoint`]s, each a feature identifier with a unit
//! ray in its camera's frame and the ray's angular standard deviation, and
//! a [`CameraReport`] per camera. The image work itself (pyramids, corner
//! detection, Lucas-Kanade) is `codebrix-hmd-vision`'s; this module adds the
//! lens model, the geometry and the bookkeeping.
//!
//! Per new frame set and camera:
//!
//! 0. **Preparation.** The image's pixel noise is estimated
//!    ([`Image::noise_sigma`]), the image smoothed with a 3 x 3 binomial
//!    kernel ([`FrontEndConfig::smooth`]) and a pyramid built. The noise
//!    sets the trackers' acceptance and the detection threshold of that
//!    frame set (exposure and gain change from frame to frame under the
//!    automatic exposure).
//! 1. **Prediction.** Every tracked point's ray is turned by the camera's
//!    rotation since the previous frame (the gyroscope integrated between
//!    the two exposures, less the tracker's current bias estimate) and
//!    projected with the lens model: the start of its search. Head
//!    rotation, which moves points by far the most, is thus taken out
//!    before the image search.
//! 2. **Tracking.** Pyramidal Lucas-Kanade from the predicted position
//!    ([`codebrix_hmd_vision::track_guided`]), with each window normalised to the
//!    template's brightness and contrast (exposure and gain change from
//!    frame to frame), then tracked back to the previous image: points
//!    that do not return to within [`FrontEndConfig::forward_backward`]
//!    pixels are dropped.
//! 3. **Geometric check.** With the rotation known, two corresponding rays
//!    `a` (previous, rotated into the new frame) and `b` (new) satisfy
//!    `(a x b) . t = 0` for the camera's direction of travel `t`. Two
//!    points give `t` (the cross product of their `a x b`); a random-sample
//!    consensus over the camera's points keeps those that agree with the
//!    best `t` within [`FrontEndConfig::ransac_pixels`] (converted to an
//!    angle per point). With fewer than 8 points nothing is checked; if no
//!    `t` explains as many points as "barely moved" does, only those points
//!    are kept. The median residual motion after rotation is also measured
//!    here ([`CameraReport::residual_flow`]): the tracker's image-side
//!    stillness test.
//! 4. **Detection** of new corners in grid cells with too few points
//!    ([`codebrix_hmd_vision::detect_in_grid_remembering`]), only where the
//!    lens model is valid, every [`FrontEndConfig::detect_every`]-th frame
//!    per camera (sooner when a camera runs short of points).
//! 5. **Cross-camera matching.** A new corner (and, in turn, a few older
//!    points that have no partner yet, [`FrontEndConfig::stereo_retries`])
//!    whose ray, placed at a typical distance or at infinity, falls into the
//!    other camera's view is searched for along its epipolar curve there:
//!    normalised cross-correlation of the corner's neighbourhood, warped to
//!    look as the other camera sees it, at half resolution; then
//!    Lucas-Kanade on the warped neighbourhood to refine it, and back from
//!    the other camera to the first to check it. It is kept if its ray lies
//!    within [`FrontEndConfig::stereo_pixels`] of the epipolar plane and
//!    the two rays meet in front of both cameras. Both then carry the same
//!    feature identifier, so the filter sees the point from both cameras at
//!    every exposure (which fixes its depth, and thus the scale, without
//!    any motion).
//!
//! Observations carry their direction's standard deviation: the pixel
//! noise divided by the lens' pixels per radian at the point.
//!
//! Nothing here is specific to one headset model: the camera count, image
//! sizes and lens models come from the calibration ([`Rig`]).

use glam::{DMat3, DVec2, DVec3, Vec2};
use codebrix_hmd_core::CameraFrame;
use codebrix_hmd_vision::{GridDetectorConfig, GuidedTrackerConfig, Image, Pyramid, detect_in_grid_remembering, track_guided};

use crate::rig::Rig;

/// Settings of the front end.
///
/// Every default is CHOSEN (set by hand while the tracker was developed;
/// see [`crate::VioConfig`] for how the defaults were checked); none is
/// derived from a measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrontEndConfig {
    /// Corner detection.
    pub detector: GridDetectorConfig,
    /// Point tracking.
    pub tracker: GuidedTrackerConfig,
    /// Pyramid levels built per image.
    pub pyramid_levels: usize,
    /// Most points tracked per camera.
    pub max_points: usize,
    /// Largest forward-backward tracking error, pixels (0: no check).
    pub forward_backward: f32,
    /// Geometric check threshold, pixels.
    pub ransac_pixels: f64,
    /// Random samples drawn for the geometric check.
    pub ransac_iterations: usize,
    /// Match new corners between the cameras.
    pub stereo: bool,
    /// Distance at which a new corner is placed to predict where the other
    /// camera sees it, metres.
    pub stereo_depth_guess: f64,
    /// Largest disagreement of a cross-camera match with the cameras'
    /// relative pose, pixels.
    pub stereo_pixels: f64,
    /// Older points without a partner in the other camera searched for
    /// there per frame and camera pair (new corners are always searched).
    pub stereo_retries: usize,
    /// Frames before an older point that was searched for in the other
    /// camera without success is searched for again.
    pub stereo_retry_frames: u64,
    /// Standard deviation of a tracked point's position, pixels.
    pub pixel_sigma: f64,
    /// Points closer than this to the image edge are dropped, pixels.
    pub border: f64,
    /// Look for new corners in each camera only every this many frames
    /// (cameras in turn), unless it has fewer than half the wanted points.
    pub detect_every: u64,
    /// Smooth each image with a 3 x 3 binomial kernel before anything else
    /// (the head-tracking cameras are noisy at high gain).
    pub smooth: bool,
    /// New corners must be at least this many times as strong as the
    /// image's estimated noise variance (measured before smoothing, see
    /// [`CameraReport::noise`]; and at least
    /// [`GridDetectorConfig::min_strength`]): weaker corners in noisy
    /// images wander by a pixel or more from frame to frame.
    pub strength_per_noise_variance: f32,
}

impl Default for FrontEndConfig {
    fn default() -> Self {
        Self {
            detector: GridDetectorConfig {
                min_strength: 10.0,
                ..GridDetectorConfig::default()
            },
            tracker: GuidedTrackerConfig {
                levels: 4,
                ..GuidedTrackerConfig::default()
            },
            pyramid_levels: 4,
            max_points: 150,
            forward_backward: 1.0,
            ransac_pixels: 3.0,
            ransac_iterations: 40,
            stereo: true,
            stereo_depth_guess: 2.0,
            stereo_pixels: 3.0,
            stereo_retries: 6,
            stereo_retry_frames: 30,
            pixel_sigma: 0.6,
            border: 8.0,
            detect_every: 2,
            smooth: true,
            strength_per_noise_variance: 0.5,
        }
    }
}

/// A point currently tracked in one camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackedPoint {
    /// Feature identifier (shared by the two cameras for a cross-camera
    /// match).
    pub id: u64,
    /// Rig camera index.
    pub camera: usize,
    /// Pixel position.
    pub pixel: DVec2,
    /// Unit ray in the camera's frame.
    pub bearing: DVec3,
    /// Standard deviation of the ray's direction, radians.
    pub sigma: f64,
    /// Frames this point has been tracked for (0 when new).
    pub age: u32,
}

/// What happened to one camera's points in one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CameraReport {
    /// Points carried over from the previous frame.
    pub tracked: usize,
    /// Lost by Lucas-Kanade (flat, out of view, dissimilar).
    pub lost_tracking: usize,
    /// Dropped by the forward-backward check.
    pub lost_backward: usize,
    /// Dropped by the geometric check.
    pub lost_geometry: usize,
    /// New corners.
    pub detected: usize,
    /// New corners also found in the other camera.
    pub stereo_matched: usize,
    /// Median distance (pixels) points moved beyond what rotation
    /// explains (`None` with fewer than 8 points).
    pub residual_flow: Option<f64>,
    /// Cross-camera searches started for this camera's new corners and
    /// retried older points, and how many failed: the search in the other
    /// camera (correlation along the epipolar curve or its Lucas-Kanade
    /// refinement), tracking back, the epipolar test, the in-front test.
    pub stereo_attempts: [usize; 5],
    /// Time spent on this camera's image preparation (smoothing,
    /// pyramid), tracking, detection and cross-camera searches, seconds.
    pub seconds: [f64; 4],
    /// Estimated pixel noise of the image (standard deviation, grey
    /// levels, before smoothing).
    pub noise: f32,
}

/// Per-camera state.
#[derive(Debug, Clone, Default)]
struct CameraState {
    previous: Option<Pyramid>,
    points: Vec<TrackedPoint>,
    barren: Vec<u8>,
}

/// The front end.
#[derive(Debug, Clone)]
pub struct FrontEnd {
    config: FrontEndConfig,
    cameras: Vec<CameraState>,
    next_id: u64,
    rng: u64,
    tracker_noise: f32,
    stereo_cursor: usize,
    frame: u64,
    tried: std::collections::HashMap<(usize, u64), u64>,
}

impl FrontEnd {
    /// A front end for `cameras` cameras.
    pub fn new(config: FrontEndConfig, cameras: usize) -> Self {
        Self {
            config,
            cameras: vec![CameraState::default(); cameras],
            next_id: 1,
            rng: 0x2545_f491_4f6c_dd1d,
            tracker_noise: 0.0,
            stereo_cursor: 0,
            frame: 0,
            tried: std::collections::HashMap::new(),
        }
    }

    /// The settings.
    pub fn config(&self) -> &FrontEndConfig {
        &self.config
    }

    /// The points currently tracked, all cameras.
    pub fn points(&self) -> impl Iterator<Item = &TrackedPoint> {
        self.cameras.iter().flat_map(|c| c.points.iter())
    }

    /// Forgets all points (keeps the identifier counter).
    pub fn reset(&mut self) {
        for c in &mut self.cameras {
            *c = CameraState::default();
        }
    }

    fn random(&mut self) -> u64 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// Processes one frame per camera, given as (rig camera index, frame)
    /// pairs; `rotations[c]` turns rays of rig camera `c` from the previous
    /// frame into the new one (`new_from_previous`). A rig camera without a
    /// frame loses its points. Returns a report per rig camera.
    pub fn process(&mut self, rig: &Rig, frames: &[(usize, &CameraFrame)], rotations: &[DMat3]) -> Vec<CameraReport> {
        let mut reports = vec![CameraReport::default(); self.cameras.len()];
        let mut pyramids: Vec<Option<Pyramid>> = vec![None; self.cameras.len()];
        let mut noise = vec![0f32; self.cameras.len()];
        for &(c, frame) in frames {
            let clock = std::time::Instant::now();
            let image = Image::from_frame(frame);
            let raw_noise = image.noise_sigma();
            reports[c].noise = raw_noise;
            // The 3 x 3 binomial kernel scales independent pixel noise's
            // standard deviation by (sqrt(6) / 4)^2 = 0.375.
            let image = if self.config.smooth {
                noise[c] = 0.375 * raw_noise;
                image.smoothed()
            } else {
                noise[c] = raw_noise;
                image
            };
            pyramids[c] = Some(Pyramid::new(image, self.config.pyramid_levels));
            reports[c].seconds[0] = clock.elapsed().as_secs_f64();
        }
        // Thresholds for this frame set: the noisier camera decides the
        // tracker's (both images of a cross-camera match are compared).
        let worst = noise.iter().copied().fold(0.0, f32::max);
        self.tracker_noise = worst;
        // 1-3: track the existing points.
        for c in 0..self.cameras.len() {
            let Some(new) = pyramids[c].as_ref() else {
                // No image from this camera: its points cannot continue.
                self.cameras[c].points.clear();
                self.cameras[c].previous = None;
                continue;
            };
            let rotation = rotations.get(c).copied().unwrap_or(DMat3::IDENTITY);
            let clock = std::time::Instant::now();
            let report = self.track_camera(rig, c, new, rotation);
            let (prepared, noise) = (reports[c].seconds[0], reports[c].noise);
            reports[c] = report;
            reports[c].seconds[0] = prepared;
            reports[c].noise = noise;
            reports[c].seconds[1] = clock.elapsed().as_secs_f64();
        }
        // 4: detection.
        let mut new_points: Vec<Vec<usize>> = vec![Vec::new(); self.cameras.len()];
        for c in 0..self.cameras.len() {
            let Some(new) = pyramids[c].as_ref() else { continue };
            let clock = std::time::Instant::now();
            let existing: Vec<Vec2> = self.cameras[c].points.iter().map(|p| p.pixel.as_vec2()).collect();
            // Every `detect_every`-th frame per camera, cameras in turn
            // (sooner when a camera runs short of points).
            let turn = (self.frame + c as u64).is_multiple_of(self.config.detect_every.max(1));
            if existing.len() >= self.config.max_points || (!turn && existing.len() >= self.config.max_points / 2) {
                continue;
            }
            let raw_variance = reports[c].noise * reports[c].noise;
            let detector = GridDetectorConfig {
                min_strength: self.config.detector.min_strength.max(self.config.strength_per_noise_variance * raw_variance),
                ..self.config.detector
            };
            let mut found = detect_in_grid_remembering(
                &new.levels[0],
                &existing,
                Some(rig.cameras[c].valid_mask()),
                &detector,
                &mut self.cameras[c].barren,
            );
            found.sort_by(|a, b| b.1.total_cmp(&a.1));
            found.truncate(self.config.max_points - existing.len());
            for (pixel, _) in found {
                let pixel = pixel.as_dvec2();
                if !rig.cameras[c].in_view(pixel, self.config.border) {
                    continue;
                }
                let Some(point) = self.make_point(rig, c, pixel, self.next_id, 0) else {
                    continue;
                };
                self.next_id += 1;
                new_points[c].push(self.cameras[c].points.len());
                self.cameras[c].points.push(point);
                reports[c].detected += 1;
            }
            reports[c].seconds[2] = clock.elapsed().as_secs_f64();
        }
        // 5: cross-camera matching of the new corners.
        if self.config.stereo && self.cameras.len() >= 2 {
            for a in 0..self.cameras.len() {
                for b in 0..self.cameras.len() {
                    if a == b {
                        continue;
                    }
                    let (Some(pa), Some(pb)) = (pyramids[a].as_ref(), pyramids[b].as_ref()) else {
                        continue;
                    };
                    // The new corners, and some older points that have no
                    // partner yet (in turn).
                    let mut candidates = new_points[a].clone();
                    let partnered: std::collections::HashSet<u64> = self.cameras[b].points.iter().map(|p| p.id).collect();
                    let frame = self.frame;
                    let cooldown = self.config.stereo_retry_frames;
                    let tried = &self.tried;
                    let unpaired: Vec<usize> = (0..self.cameras[a].points.len())
                        .filter(|i| {
                            let id = self.cameras[a].points[*i].id;
                            !new_points[a].contains(i)
                                && !partnered.contains(&id)
                                && tried.get(&(a, id)).is_none_or(|t| frame >= t + cooldown)
                        })
                        .collect();
                    if !unpaired.is_empty() {
                        let take = self.config.stereo_retries.min(unpaired.len());
                        for k in 0..take {
                            let i = unpaired[(self.stereo_cursor + k) % unpaired.len()];
                            candidates.push(i);
                            self.tried.insert((a, self.cameras[a].points[i].id), frame);
                        }
                        self.stereo_cursor = (self.stereo_cursor + take) % unpaired.len().max(1);
                    }
                    let clock = std::time::Instant::now();
                    let (matched, attempts) = self.match_across(rig, a, b, pa, pb, &candidates);
                    reports[a].seconds[3] += clock.elapsed().as_secs_f64();
                    reports[a].stereo_matched += matched;
                    for (r, n) in reports[a].stereo_attempts.iter_mut().zip(attempts) {
                        *r += n;
                    }
                }
            }
        }
        for (c, p) in pyramids.into_iter().enumerate() {
            if p.is_some() {
                self.cameras[c].previous = p;
            }
        }
        self.frame += 1;
        if self.frame.is_multiple_of(300) {
            let frame = self.frame;
            let cooldown = self.config.stereo_retry_frames;
            self.tried.retain(|_, t| frame < *t + cooldown);
        }
        reports
    }

    fn tracker_config(&self) -> codebrix_hmd_vision::GuidedTrackerConfig {
        GuidedTrackerConfig {
            noise_sigma: self.tracker_noise,
            ..self.config.tracker
        }
    }

    fn make_point(&self, rig: &Rig, camera: usize, pixel: DVec2, id: u64, age: u32) -> Option<TrackedPoint> {
        let cam = &rig.cameras[camera];
        let bearing = cam.bearing(pixel)?;
        let ppr = cam.pixels_per_radian(pixel)?;
        Some(TrackedPoint {
            id,
            camera,
            pixel,
            bearing,
            sigma: self.config.pixel_sigma / ppr,
            age,
        })
    }

    fn track_camera(&mut self, rig: &Rig, c: usize, new: &Pyramid, rotation: DMat3) -> CameraReport {
        let mut report = CameraReport::default();
        let cam = &rig.cameras[c];
        let Some(previous) = self.cameras[c].previous.take() else {
            self.cameras[c].points.clear();
            return report;
        };
        let old = std::mem::take(&mut self.cameras[c].points);
        if old.is_empty() {
            self.cameras[c].previous = Some(previous);
            return report;
        }
        let starts: Vec<Vec2> = old.iter().map(|p| p.pixel.as_vec2()).collect();
        let guesses: Vec<Vec2> = old
            .iter()
            .map(|p| cam.project(rotation * p.bearing).map_or(p.pixel.as_vec2(), |g| g.as_vec2()))
            .collect();
        let forward = track_guided(&previous, new, &starts, &guesses, &self.tracker_config());
        let mut survivors: Vec<(usize, Vec2)> = Vec::with_capacity(old.len());
        for (i, f) in forward.iter().enumerate() {
            match f {
                Some(t) if cam.in_view(t.position.as_dvec2(), self.config.border) => survivors.push((i, t.position)),
                _ => report.lost_tracking += 1,
            }
        }
        if self.config.forward_backward > 0.0 && !survivors.is_empty() {
            let ends: Vec<Vec2> = survivors.iter().map(|s| s.1).collect();
            let back_guess: Vec<Vec2> = survivors.iter().map(|s| starts[s.0]).collect();
            let back = track_guided(new, &previous, &ends, &back_guess, &self.tracker_config());
            let limit = self.config.forward_backward;
            let before = survivors.len();
            let mut kept = Vec::with_capacity(before);
            for (s, b) in survivors.into_iter().zip(back) {
                if b.is_some_and(|b| (b.position - starts[s.0]).length() <= limit) {
                    kept.push(s);
                }
            }
            report.lost_backward = before - kept.len();
            survivors = kept;
        }
        let mut moved: Vec<TrackedPoint> = Vec::with_capacity(survivors.len());
        let mut previous_rays = Vec::with_capacity(survivors.len());
        for (i, pixel) in survivors {
            let p = &old[i];
            if let Some(point) = self.make_point(rig, c, pixel.as_dvec2(), p.id, p.age + 1) {
                previous_rays.push(rotation * p.bearing);
                moved.push(point);
            } else {
                report.lost_tracking += 1;
            }
        }
        // Residual flow (after rotation), in pixels.
        if moved.len() >= 8 {
            let mut flows: Vec<f64> = moved
                .iter()
                .zip(&previous_rays)
                .map(|(p, a)| a.angle_between(p.bearing) * self.config.pixel_sigma / p.sigma)
                .collect();
            flows.sort_by(f64::total_cmp);
            report.residual_flow = Some(flows[flows.len() / 2]);
        }
        // Geometric check.
        let inliers = self.geometric_check(&moved, &previous_rays);
        let before = moved.len();
        let mut kept = Vec::with_capacity(before);
        for (p, ok) in moved.into_iter().zip(inliers) {
            if ok {
                kept.push(p);
            }
        }
        report.lost_geometry = before - kept.len();
        report.tracked = kept.len();
        self.cameras[c].points = kept;
        report
    }

    /// Inlier flags of the known-rotation epipolar consensus.
    fn geometric_check(&mut self, points: &[TrackedPoint], previous_rays: &[DVec3]) -> Vec<bool> {
        let n = points.len();
        if n < 8 {
            return vec![true; n];
        }
        let c: Vec<DVec3> = previous_rays.iter().zip(points).map(|(a, p)| a.cross(p.bearing)).collect();
        // Threshold per point in radians.
        let limits: Vec<f64> = points
            .iter()
            .map(|p| self.config.ransac_pixels * p.sigma / self.config.pixel_sigma)
            .collect();
        // Points that barely move after rotation agree with any
        // translation.
        let still = c.iter().zip(&limits).filter(|(ci, l)| ci.length() <= **l).count();
        let mut best: Option<(usize, DVec3)> = None;
        for _ in 0..self.config.ransac_iterations {
            let i = (self.random() % n as u64) as usize;
            let j = (self.random() % n as u64) as usize;
            if i == j {
                continue;
            }
            let t = c[i].cross(c[j]);
            let len = t.length();
            if len < 1e-9 {
                continue;
            }
            let t = t / len;
            let count = c.iter().zip(&limits).filter(|(ci, l)| ci.dot(t).abs() <= **l).count();
            if best.is_none_or(|b| count > b.0) {
                best = Some((count, t));
            }
        }
        match best {
            Some((count, t)) if count >= still => c.iter().zip(&limits).map(|(ci, l)| ci.dot(t).abs() <= *l).collect(),
            _ => c.iter().zip(&limits).map(|(ci, l)| ci.length() <= *l).collect(),
        }
    }

    /// Searches rig camera `b`'s image for the given points of camera `a`
    /// (indices `new` into `a`'s points: its new corners and the older
    /// points retried this frame); adds the matches to `b`'s points.
    /// Returns the number of matches and the attempt counters (see
    /// [`CameraReport::stereo_attempts`]).
    fn match_across(&mut self, rig: &Rig, a: usize, b: usize, pa: &Pyramid, pb: &Pyramid, new: &[usize]) -> (usize, [usize; 5]) {
        let mut counts = [0usize; 5];
        if new.is_empty() {
            return (0, counts);
        }
        let (r_ab, c_b) = rig.relative(a, b);
        let cam_b = &rig.cameras[b];
        let mut starts = Vec::new();
        let mut guesses = Vec::new();
        let mut which = Vec::new();
        let min_d2 = (self.config.detector.min_distance as f64).powi(2);
        for &i in new {
            let p = self.cameras[a].points[i];
            // Somewhere on the epipolar curve must be in view: try the
            // typical distance, then infinity.
            let at = |depth: Option<f64>| {
                let x_b = match depth {
                    Some(d) => r_ab.transpose() * (p.bearing * d - c_b),
                    None => r_ab.transpose() * p.bearing,
                };
                cam_b.project(x_b).filter(|g| cam_b.in_view(*g, self.config.border + 4.0))
            };
            let Some(guess) = at(Some(self.config.stereo_depth_guess)).or_else(|| at(None)) else {
                continue;
            };
            starts.push(p.pixel.as_vec2());
            guesses.push(guess.as_vec2());
            which.push(i);
        }
        counts[0] = starts.len();
        if starts.is_empty() {
            return (0, counts);
        }
        // Each corner's neighbourhood warped to look as the other camera
        // sees it (the local linear map between the two images, from the
        // lens models and the cameras' relative rotation), searched for
        // there, and the found point's neighbourhood warped back and
        // searched for in the first image.
        let config = self.tracker_config();
        let cam_a = &rig.cameras[a];
        let size = PATCH;
        let centre = Vec2::splat((size / 2) as f32);
        let mut found = Vec::new();
        for (k, (start, guess)) in starts.iter().zip(&guesses).enumerate() {
            let Some(map_ba) = local_map(cam_b, cam_a, &r_ab, guess.as_dvec2()) else {
                counts[1] += 1;
                continue;
            };
            let bearing = self.cameras[a].points[which[k]].bearing;
            let Some(coarse) = epipolar_search(pa, pb, cam_b, *start, bearing, &r_ab, c_b, map_ba, self.config.border) else {
                counts[1] += 1;
                continue;
            };
            let patch = Pyramid::new(pa.levels[0].warped_patch(*start, map_ba, size), 2);
            let refine = GuidedTrackerConfig { levels: 2, ..config };
            let Some(f) = track_guided(&patch, pb, &[centre], &[coarse], &refine)[0] else {
                counts[1] += 1;
                continue;
            };
            if (f.position - coarse).length() > 3.0 {
                counts[1] += 1;
                continue;
            }
            if !cam_b.in_view(f.position.as_dvec2(), self.config.border) {
                counts[1] += 1;
                continue;
            }
            let Some(map_ab) = local_map(cam_a, cam_b, &r_ab.transpose(), start.as_dvec2()) else {
                counts[2] += 1;
                continue;
            };
            let back_patch = Pyramid::new(pb.levels[0].warped_patch(f.position, map_ab, size), 2);
            let back = track_guided(&back_patch, pa, &[centre], &[*start], &refine)[0];
            if !back.is_some_and(|b| (b.position - *start).length() <= self.config.forward_backward.max(1.0)) {
                counts[2] += 1;
                continue;
            }
            found.push((k, f.position));
        }
        let mut matched = 0;
        for (k, end) in found {
            let pa_point = self.cameras[a].points[which[k]];
            let Some(point_b) = self.make_point(rig, b, end.as_dvec2(), pa_point.id, 0) else {
                continue;
            };
            // Epipolar agreement: the ray in a must lie in the plane of the
            // baseline and b's ray.
            let ray_b = r_ab * point_b.bearing;
            let normal = c_b.cross(ray_b);
            let nlen = normal.length();
            if nlen < 1e-9 {
                continue;
            }
            let off_plane = (pa_point.bearing.dot(normal) / nlen).abs();
            let limit = self.config.stereo_pixels * (pa_point.sigma + point_b.sigma) / self.config.pixel_sigma;
            if off_plane > limit {
                counts[3] += 1;
                continue;
            }
            // In front of both cameras (or so far that the rays are
            // parallel).
            if !in_front(pa_point.bearing, c_b, ray_b) {
                counts[4] += 1;
                continue;
            }
            // The other camera may already follow this point under an
            // identifier of its own: it then takes on the shared one (its
            // old track ends there).
            if let Some(q) = self.cameras[b]
                .points
                .iter_mut()
                .find(|q| (q.pixel - point_b.pixel).length_squared() < 4.0)
            {
                q.id = point_b.id;
                matched += 1;
                continue;
            }
            if self.cameras[b].points.iter().any(|q| (q.pixel - point_b.pixel).length_squared() < min_d2) {
                continue;
            }
            self.cameras[b].points.push(point_b);
            matched += 1;
        }
        (matched, counts)
    }
}

/// Side of the warped patches used for cross-camera matching, pixels.
const PATCH: usize = 48;

/// The local linear map (2 x 2, row major) from pixel offsets in camera
/// `from`'s image around `pixel` to pixel offsets in camera `to`'s image,
/// for distant points (`to_from_from` turns rays of `from` into `to`'s
/// frame).
fn local_map(from: &crate::rig::RigCamera, to: &crate::rig::RigCamera, to_from_from: &DMat3, pixel: DVec2) -> Option<[[f32; 2]; 2]> {
    let step = 4.0;
    let image = |p: DVec2| -> Option<DVec2> { to.project(*to_from_from * from.bearing(p)?) };
    let centre = image(pixel)?;
    let dx = (image(pixel + DVec2::new(step, 0.0))? - centre) / step;
    let dy = (image(pixel + DVec2::new(0.0, step))? - centre) / step;
    let det = dx.x * dy.y - dy.x * dx.y;
    (det.abs() > 0.05 && det.abs() < 20.0).then_some([[dx.x as f32, dy.x as f32], [dx.y as f32, dy.y as f32]])
}

/// Zero-mean normalised cross-correlation of two equally long windows.
fn ncc(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len() as f32;
    let ma = a.iter().sum::<f32>() / n;
    let mb = b.iter().sum::<f32>() / n;
    let (mut ab, mut aa, mut bb) = (0f32, 0f32, 0f32);
    for (x, y) in a.iter().zip(b) {
        let (u, v) = (x - ma, y - mb);
        ab += u * v;
        aa += u * u;
        bb += v * v;
    }
    ab / (aa * bb).sqrt().max(1e-6)
}

/// Searches camera `b`'s image along the epipolar curve of a point of
/// camera `a` (pixel `start`, ray `bearing`) for distances from 0.2 m to
/// infinity, at half resolution: the template (11 x 11 there, covering 21
/// x 21 pixels of the full image, warped by `map_ba`) is compared by
/// normalised cross-correlation every pixel or so along the curve. Returns
/// the best position (full-resolution pixels) if it correlates well (at
/// least 0.85) and clearly better (by more than 0.08) than any position
/// more than 3 pixels (6 at full resolution) away from it. The thresholds
/// are chosen.
#[allow(clippy::too_many_arguments)]
fn epipolar_search(
    pa: &Pyramid,
    pb: &Pyramid,
    cam_b: &crate::rig::RigCamera,
    start: Vec2,
    bearing: DVec3,
    r_ab: &DMat3,
    c_b: DVec3,
    map_ba: [[f32; 2]; 2],
    border: f64,
) -> Option<Vec2> {
    const R: usize = 5;
    let level = 1.min(pa.levels.len() - 1).min(pb.levels.len() - 1);
    let scale = (1u32 << level) as f64;
    let template = pa.levels[level].warped_patch(start / scale as f32, map_ba, 2 * R + 1);
    let b_from_a = r_ab.transpose();
    // Curve points by inverse distance, densified to about one pixel.
    let mut curve: Vec<DVec2> = Vec::new();
    let steps = 120;
    for i in 0..=steps {
        let rho = 5.0 * i as f64 / steps as f64; // 0 (infinity) .. 5 (0.2 m)
        let x_b = b_from_a * (bearing - rho * c_b);
        if let Some(px) = cam_b.project(x_b)
            && cam_b.in_view(px, border + scale * (R as f64 + 1.0))
        {
            let px = px / scale;
            if let Some(last) = curve.last().copied() {
                let gap = (px - last).length();
                let extra = (gap / 1.0).floor() as usize;
                for j in 1..=extra.min(50) {
                    curve.push(last + (px - last) * (j as f64 / (extra + 1) as f64));
                }
            }
            curve.push(px);
        }
    }
    if curve.is_empty() {
        return None;
    }
    let mut window = vec![0f32; (2 * R + 1) * (2 * R + 1)];
    let mut scores: Vec<(f32, DVec2)> = Vec::with_capacity(curve.len());
    for q in &curve {
        if pb.levels[level].sample_square(q.x as f32, q.y as f32, R, &mut window) {
            scores.push((ncc(&template.data, &window), *q));
        }
    }
    let best = scores.iter().copied().max_by(|a, b| a.0.total_cmp(&b.0))?;
    let second = scores
        .iter()
        .filter(|s| (s.1 - best.1).length() > 3.0)
        .map(|s| s.0)
        .fold(-1.0f32, f32::max);
    (best.0 >= 0.85 && second < best.0 - 0.08).then(|| (best.1 * scale).as_vec2())
}

/// Whether the rays `s * a` (from the origin) and `c + u * b` meet at
/// positive `s` and `u`, or are nearly parallel.
fn in_front(a: DVec3, c: DVec3, b: DVec3) -> bool {
    // Minimise |s a - c - u b|^2.
    let ab = a.dot(b);
    let denom = 1.0 - ab * ab;
    if denom < 1e-6 {
        return ab > 0.0;
    }
    let ac = a.dot(c);
    let bc = b.dot(c);
    let s = (ac - ab * bc) / denom;
    let u = (ab * ac - bc) / denom;
    (s > 0.05 && u > 0.05) || denom < 4e-4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rays_meeting_in_front_are_recognised() {
        let c = DVec3::new(0.1, 0.0, 0.0);
        let point = DVec3::new(0.3, 0.1, -2.0);
        let a = point.normalize();
        let b = (point - c).normalize();
        assert!(in_front(a, c, b));
        // The point would have to lie behind the second camera.
        assert!(!in_front(a, c, -b));
    }
}
