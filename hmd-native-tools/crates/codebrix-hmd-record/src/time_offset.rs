//! Offline estimation of the time offset between the cameras' frame times
//! and the motion sensor's clock.
//!
//! # Method
//!
//! For each pair of consecutive room-tracking frames of one camera, corners
//! (Shi-Tomasi) are tracked from the first frame to the second with
//! pyramidal Lucas-Kanade, checked by tracking back, turned into viewing
//! directions with the calibrated lens model, and the rotation that best
//! maps the second frame's directions onto the first's is solved for
//! (Horn's method, outliers removed). Its rotation vector is how far the
//! camera turned between the two exposure midpoints; the calibration's
//! camera orientation turns it into the motion sensor's frame. (Distant
//! scenery makes translation negligible; nearby objects are mostly rejected
//! as outliers.)
//!
//! The gyroscope says the same thing: the integral of its angular velocity
//! between the two frame times. If the frame times are off by `d`, the
//! gyroscope must be integrated between `t1 + d` and `t2 + d` to match.
//! The estimator tries every `d` in a range (0.1 ms steps), with a constant
//! gyroscope bias fitted at each, keeps the `d` with the smallest sum of
//! squared differences, refines it with a parabola, removes pairs that fit
//! badly, and repeats once.
//!
//! The result per camera comes with: the coefficient of determination (how
//! much of the image rotation the gyroscope explains), a standard error
//! from the remaining differences and how strongly the gyroscope integral
//! changes with the offset (a Gauss-Newton estimate of the fit's curvature),
//! the offset found when only the rotation
//! *speeds* are compared (independent of the calibration's camera
//! orientation), and the camera-to-motion-sensor rotation fitted from the
//! data itself compared with the calibration's. Without enough rotation
//! (a headset lying still) there is nothing to align and the estimator says
//! so.
//!
//! A positive offset means the recorded frame times are *early*: the true
//! middle of the exposure is `offset` later than recorded. That is the sign
//! of [`crate::LiveConfig::camera_time_offset_ns`], where a result is
//! applied; `hmd-tool timeoffset` runs this estimator on a recording, and
//! [`crate::synthetic`] makes recordings with a known offset to test it.
//!
//! This concerns the headset's own cameras and motion sensor only. The
//! offset between the motion controllers' clocks and the camera frames is a
//! separate quantity, handled in `codebrix_hmd_tracking::controller_position`.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use glam::{DQuat, DVec3, Vec2};
use codebrix_hmd_core::{CameraFrame, CameraFrameKind, HeadsetCalibration, HmdError, HmdResult};

use crate::event::SensorEvent;
use crate::flow::{Image, Pyramid, TrackerConfig, detect_corners, track};
use crate::rotation::{best_rotation, robust_rotation};
use crate::source::{Poll, SensorSource};

/// Rotation from camera `camera`'s frame into the frame of the calibrated
/// motion samples ([`codebrix_hmd_core::ImuSample`]: the middle between the eyes, as
/// the Windows Mixed Reality calibration defines it).
pub fn imu_from_camera(calibration: &HeadsetCalibration, camera: usize) -> DQuat {
    let ht0_from_camera = calibration.cameras[camera].pose.orientation.as_dquat();
    let me_from_ht0 = match calibration.displays.as_slice() {
        [a, b, ..] => a
            .pose
            .orientation
            .inverse()
            .as_dquat()
            .slerp(b.pose.orientation.inverse().as_dquat(), 0.5),
        _ => DQuat::IDENTITY,
    };
    (me_from_ht0 * ht0_from_camera).normalize()
}

/// Settings of the estimator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeOffsetConfig {
    /// Offsets tried: from minus this to plus this, in nanoseconds.
    pub search_ns: i64,
    /// Step of the search, in nanoseconds.
    pub step_ns: i64,
    /// Most corners tracked per frame pair.
    pub max_features: usize,
    /// Fewest tracked corners for a usable pair.
    pub min_tracks: usize,
    /// Longest time between two frames of a pair, in nanoseconds.
    pub max_pair_gap_ns: u64,
    /// Pyramid levels for tracking.
    pub pyramid_levels: usize,
    /// Smallest root-mean-square rotation speed (rad/s) over the pairs for an
    /// estimate.
    pub min_rotation_rate: f64,
    /// Pairs whose tracked corners disagree with their rotation by more
    /// than this (radians, root mean square) are left out of the fit: blur,
    /// or nearby objects seen while the headset moved sideways.
    pub max_pair_residual_rad: f64,
}

impl Default for TimeOffsetConfig {
    fn default() -> Self {
        Self {
            search_ns: 50_000_000,
            step_ns: 100_000,
            max_features: 150,
            min_tracks: 20,
            max_pair_gap_ns: 80_000_000,
            pyramid_levels: 4,
            min_rotation_rate: 0.15,
            max_pair_residual_rad: 3e-3,
        }
    }
}

/// How far a camera turned between two frames, measured from the images.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotationMeasurement {
    /// Index of the camera in the calibration.
    pub camera: usize,
    /// Recorded sensor-clock exposure midpoint of the first frame (ns).
    pub start_ns: u64,
    /// Same for the second frame.
    pub end_ns: u64,
    /// Rotation vector (axis times angle, radians) of the second frame's
    /// orientation relative to the first, in the camera's frame.
    pub rotation: DVec3,
    /// Corners that agreed with the rotation.
    pub tracks: usize,
    /// Their root-mean-square disagreement in radians.
    pub residual_rad: f64,
}

/// Everything collected from a source.
#[derive(Debug, Clone, Default)]
pub struct Measurements {
    /// Gyroscope samples: sensor time (ns) and angular velocity (rad/s,
    /// motion sensor frame).
    pub gyro: Vec<(u64, DVec3)>,
    /// Image rotations, all cameras.
    pub rotations: Vec<RotationMeasurement>,
    /// Room-tracking frame sets seen.
    pub frame_sets: u64,
    /// Frame sets without a sensor-clock time (unusable).
    pub frames_without_time: u64,
    /// Frame pairs that did not give a rotation (too few tracks).
    pub failed_pairs: u64,
}

struct Tracker {
    camera: usize,
    calibration: HeadsetCalibration,
    config: TimeOffsetConfig,
    previous: Option<(u64, Pyramid)>,
    out: Vec<RotationMeasurement>,
    failed: u64,
}

impl Tracker {
    fn add(&mut self, frame: &CameraFrame, time_ns: u64) {
        let pyramid = Pyramid::new(Image::from_frame(frame), self.config.pyramid_levels);
        if let Some((start, previous)) = &self.previous
            && time_ns > *start
            && time_ns - start <= self.config.max_pair_gap_ns
        {
            match self.rotation(previous, &pyramid) {
                Some((rotation, tracks, residual_rad)) => self.out.push(RotationMeasurement {
                    camera: self.camera,
                    start_ns: *start,
                    end_ns: time_ns,
                    rotation,
                    tracks,
                    residual_rad,
                }),
                None => self.failed += 1,
            }
        }
        self.previous = Some((time_ns, pyramid));
    }

    fn rotation(&self, a: &Pyramid, b: &Pyramid) -> Option<(DVec3, usize, f64)> {
        let base = &a.levels[0];
        let cell = (base.width / 16).max(8);
        let corners = detect_corners(base, cell, 10, 40.0, 0.02, self.config.max_features);
        let tracker = TrackerConfig {
            min_eigenvalue: 0.3,
            ..TrackerConfig::default()
        };
        let forward = track(a, b, &corners, &tracker);
        let found: Vec<(Vec2, Vec2)> = corners
            .iter()
            .zip(&forward)
            .filter_map(|(c, f)| f.map(|f| (*c, f)))
            .collect();
        let ends: Vec<Vec2> = found.iter().map(|p| p.1).collect();
        let back = track(b, a, &ends, &tracker);
        let camera = &self.calibration.cameras[self.camera];
        let half = Vec2::splat(0.5);
        let (mut from, mut to) = (Vec::new(), Vec::new());
        for ((start, end), back) in found.iter().zip(back) {
            let Some(back) = back else { continue };
            if (back - *start).length() > 0.5 {
                continue;
            }
            if let (Some(d1), Some(d2)) = (camera.unproject(*start + half), camera.unproject(*end + half)) {
                from.push(d2.as_dvec3());
                to.push(d1.as_dvec3());
            }
        }
        if from.len() < self.config.min_tracks {
            return None;
        }
        // q maps directions seen in the second frame to the first: it is
        // the second frame's orientation relative to the first.
        let (q, inliers, rms) = robust_rotation(&from, &to, 3.0, 2e-4)?;
        let tracks = inliers.iter().filter(|k| **k).count();
        (tracks >= self.config.min_tracks).then(|| (q.to_scaled_axis(), tracks, rms))
    }
}

/// Reads a source to its end, collecting gyroscope samples and measuring
/// the rotation between consecutive room-tracking frames of each camera
/// (one thread per camera). `progress` is called with the sensor-clock
/// seconds read so far, about once per second of data.
pub fn collect(
    source: &mut dyn SensorSource,
    config: &TimeOffsetConfig,
    mut progress: impl FnMut(f64),
) -> HmdResult<Measurements> {
    let calibration = source.calibration().clone();
    let cameras: Vec<usize> = source.info().cameras.iter().map(|c| c.index).collect();
    let mut measurements = Measurements::default();
    thread::scope(|scope| -> HmdResult<()> {
        let mut senders = Vec::new();
        let mut workers = Vec::new();
        for &camera in &cameras {
            let (sender, receiver) = mpsc::sync_channel::<(CameraFrame, u64)>(8);
            let mut tracker = Tracker {
                camera,
                calibration: calibration.clone(),
                config: *config,
                previous: None,
                out: Vec::new(),
                failed: 0,
            };
            senders.push((camera, sender));
            workers.push(scope.spawn(move || {
                for (frame, time) in receiver {
                    tracker.add(&frame, time);
                }
                (tracker.out, tracker.failed)
            }));
        }
        let mut first: Option<u64> = None;
        let mut reported = 0.0;
        loop {
            let event = match source.poll(Duration::from_millis(100))? {
                Poll::Event(e) => e,
                Poll::Idle => continue,
                Poll::End => break,
            };
            match event {
                SensorEvent::Imu(packet) => {
                    for s in &packet.samples {
                        measurements
                            .gyro
                            .push((s.sample.timestamp_ns, s.sample.gyro.as_dvec3()));
                    }
                    let t = packet.device_ns();
                    let elapsed = (t - *first.get_or_insert(t)) as f64 * 1e-9;
                    if elapsed >= reported + 1.0 {
                        reported = elapsed.floor();
                        progress(elapsed);
                    }
                }
                SensorEvent::Frames(set) if set.kind() == Some(CameraFrameKind::RoomTracking) => {
                    measurements.frame_sets += 1;
                    for frame in set.frames {
                        let Some(time) = frame.sensor_exposure_midpoint_ns else {
                            measurements.frames_without_time += 1;
                            continue;
                        };
                        if let Some((_, sender)) = senders.iter().find(|(c, _)| *c == frame.camera) {
                            sender
                                .send((frame, time))
                                .map_err(|_| HmdError::InvalidState("a tracking thread stopped".into()))?;
                        }
                    }
                }
                _ => {}
            }
        }
        drop(senders);
        for worker in workers {
            let (out, failed) = worker
                .join()
                .map_err(|_| HmdError::InvalidState("a tracking thread panicked".into()))?;
            measurements.rotations.extend(out);
            measurements.failed_pairs += failed;
        }
        Ok(())
    })?;
    measurements.gyro.sort_by_key(|g| g.0);
    Ok(measurements)
}

/// Integral of the gyroscope signal (piecewise linear between samples).
struct GyroIntegral<'a> {
    samples: &'a [(u64, DVec3)],
    prefix: Vec<DVec3>,
}

impl<'a> GyroIntegral<'a> {
    fn new(samples: &'a [(u64, DVec3)]) -> Self {
        let mut prefix = Vec::with_capacity(samples.len());
        let mut sum = DVec3::ZERO;
        for (i, s) in samples.iter().enumerate() {
            if i > 0 {
                let p = samples[i - 1];
                sum += 0.5 * (p.1 + s.1) * ((s.0 - p.0) as f64 * 1e-9);
            }
            prefix.push(sum);
        }
        Self { samples, prefix }
    }

    /// Index `j` with `t_j <= t < t_{j+1}`, if inside and not in a gap.
    fn segment(&self, t: f64) -> Option<usize> {
        let s = self.samples;
        if s.len() < 2 || t < s[0].0 as f64 || t >= s[s.len() - 1].0 as f64 {
            return None;
        }
        let j = s.partition_point(|x| (x.0 as f64) <= t) - 1;
        ((s[j + 1].0 - s[j].0) <= 5_000_000).then_some(j)
    }

    /// The integral from the first sample to `t` (ns).
    fn at(&self, t: f64) -> Option<DVec3> {
        let j = self.segment(t)?;
        let (t0, w0) = self.samples[j];
        let (t1, w1) = self.samples[j + 1];
        let span = (t1 - t0) as f64 * 1e-9;
        let dt = (t - t0 as f64) * 1e-9;
        Some(self.prefix[j] + w0 * dt + 0.5 * (w1 - w0) / span * dt * dt)
    }

    /// Angular velocity at `t` (ns).
    fn rate(&self, t: f64) -> Option<DVec3> {
        let j = self.segment(t)?;
        let (t0, w0) = self.samples[j];
        let (t1, w1) = self.samples[j + 1];
        Some(w0 + (w1 - w0) * ((t - t0 as f64) / (t1 - t0) as f64))
    }

    /// Rotation over `[a, b]` (ns).
    fn between(&self, a: f64, b: f64) -> Option<DVec3> {
        Some(self.at(b)? - self.at(a)?)
    }
}

/// How much to trust an estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    /// No estimate: not enough rotation or data.
    None,
    /// An estimate that should not be relied on.
    Low,
    /// Probably right to within a millisecond.
    Medium,
    /// Consistent by every check.
    High,
}

/// The result for one camera.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraOffset {
    /// Index of the camera in the calibration.
    pub camera: usize,
    /// Its location name.
    pub location: String,
    /// Frame pairs with a measured rotation.
    pub pairs: usize,
    /// Pairs left out because their corners were tracked poorly.
    pub pairs_poorly_tracked: usize,
    /// Pairs used in the final fit (outliers removed).
    pub pairs_used: usize,
    /// Root-mean-square rotation speed over the pairs (rad/s): how much
    /// motion there was to align.
    pub rotation_rate_rms: f64,
    /// The offset (ns): true exposure midpoint minus recorded; `None` when
    /// there was nothing to align.
    pub offset_ns: Option<f64>,
    /// Standard error of the offset (ns).
    pub std_error_ns: f64,
    /// Fraction of the image rotation explained by the gyroscope at the
    /// offset (1: all).
    pub r_squared: f64,
    /// Root-mean-square remaining difference per pair (radians).
    pub residual_rms_rad: f64,
    /// The gyroscope bias fitted along (rad/s).
    pub gyro_bias: DVec3,
    /// The offset found by comparing rotation speeds only.
    pub speed_only_offset_ns: Option<f64>,
    /// Angle between the camera-to-motion-sensor rotation fitted from the
    /// data and the calibration's (degrees).
    pub rotation_disagreement_deg: Option<f64>,
    /// Ratio of the second-best local minimum of the fit to the best
    /// (larger: a clearer answer).
    pub uniqueness: f64,
    /// Verdict.
    pub confidence: Confidence,
    /// Why the verdict is what it is.
    pub reason: String,
    /// The fit's cost over the searched offsets (ms, cost), coarsely.
    pub curve: Vec<(f64, f64)>,
}

/// Fits the offset for one camera's measurements.
fn fit_camera(
    calibration: &HeadsetCalibration,
    camera: usize,
    rotations: &[RotationMeasurement],
    integral: &GyroIntegral<'_>,
    config: &TimeOffsetConfig,
) -> CameraOffset {
    let imu_from_cam = imu_from_camera(calibration, camera);
    let mut result = CameraOffset {
        camera,
        location: calibration.cameras[camera].location.clone(),
        pairs: rotations.len(),
        pairs_poorly_tracked: 0,
        pairs_used: 0,
        rotation_rate_rms: 0.0,
        offset_ns: None,
        std_error_ns: f64::INFINITY,
        r_squared: 0.0,
        residual_rms_rad: 0.0,
        gyro_bias: DVec3::ZERO,
        speed_only_offset_ns: None,
        rotation_disagreement_deg: None,
        uniqueness: 0.0,
        confidence: Confidence::None,
        reason: String::new(),
        curve: Vec::new(),
    };
    let all = rotations.len();
    let rotations: Vec<RotationMeasurement> = rotations
        .iter()
        .filter(|r| r.residual_rad <= config.max_pair_residual_rad)
        .copied()
        .collect();
    result.pairs_poorly_tracked = all - rotations.len();
    if rotations.len() < 20 {
        result.reason = format!("only {} frame pairs with a measured rotation", rotations.len());
        return result;
    }
    let rate_sq: f64 = rotations
        .iter()
        .map(|r| (r.rotation.length() / ((r.end_ns - r.start_ns) as f64 * 1e-9)).powi(2))
        .sum::<f64>()
        / rotations.len() as f64;
    result.rotation_rate_rms = rate_sq.sqrt();
    if result.rotation_rate_rms < config.min_rotation_rate {
        result.reason = format!(
            "too little rotation (RMS {:.3} rad/s, need {:.2}): turn the headset during the recording",
            result.rotation_rate_rms, config.min_rotation_rate
        );
        return result;
    }
    // Image rotations in the motion sensor's frame.
    let measured: Vec<(f64, f64, DVec3, DVec3)> = rotations
        .iter()
        .map(|r| (r.start_ns as f64, r.end_ns as f64, imu_from_cam * r.rotation, r.rotation))
        .collect();
    let steps = (config.search_ns / config.step_ns.max(1)).max(1);
    let offsets: Vec<f64> = (-steps..=steps).map(|i| (i * config.step_ns) as f64).collect();
    let mut used = vec![true; measured.len()];

    // Cost of an offset over the pairs in use: sum of squared differences
    // with the best constant correction `b` (image rotation = gyroscope
    // integral + b x duration; the gyroscope's bias is -b), and `b`.
    let cost = |offset: f64, used: &[bool]| -> Option<(f64, DVec3, usize)> {
        let mut terms = Vec::with_capacity(measured.len());
        for ((start, end, a, _), keep) in measured.iter().zip(used) {
            if !keep {
                continue;
            }
            let g = integral.between(start + offset, end + offset)?;
            terms.push((*a - g, (end - start) * 1e-9));
        }
        let n = terms.len();
        if n < 10 {
            return None;
        }
        let dd: f64 = terms.iter().map(|t| t.1 * t.1).sum();
        let bias = terms.iter().map(|t| t.0 * t.1).sum::<DVec3>() / dd;
        let c = terms.iter().map(|t| (t.0 - bias * t.1).length_squared()).sum();
        Some((c, bias, n))
    };
    let speed_cost = |offset: f64| -> Option<f64> {
        let mut c = 0.0;
        for (start, end, a, _) in &measured {
            let g = integral.between(start + offset, end + offset)?;
            c += (a.length() - g.length()).powi(2);
        }
        Some(c)
    };

    let mut best_index = None;
    let mut costs = Vec::new();
    for round in 0..2 {
        costs = offsets.iter().map(|&o| cost(o, &used).map(|c| c.0)).collect::<Vec<_>>();
        best_index = costs
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.map(|c| (i, c)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        let Some(i) = best_index else { break };
        if round == 1 {
            break;
        }
        // Remove pairs that fit badly at the first estimate.
        let (_, bias, _) = cost(offsets[i], &used).expect("evaluated");
        let residuals: Vec<f64> = measured
            .iter()
            .map(|(start, end, a, _)| {
                integral
                    .between(start + offsets[i], end + offsets[i])
                    .map_or(f64::INFINITY, |g| (*a - g - bias * ((end - start) * 1e-9)).length())
            })
            .collect();
        let mut sorted = residuals.clone();
        sorted.sort_by(f64::total_cmp);
        let median = sorted[sorted.len() / 2];
        for (keep, r) in used.iter_mut().zip(&residuals) {
            *keep = *r <= (5.0 * median).max(1e-4);
        }
    }
    let Some(best) = best_index else {
        result.reason = "the frames are not covered by motion sensor data".to_string();
        return result;
    };
    // Refine with a parabola through the neighbours.
    let mut offset = offsets[best];
    if best > 0
        && best + 1 < offsets.len()
        && let (Some(l), Some(m), Some(r)) = (costs[best - 1], costs[best], costs[best + 1])
    {
        let curvature = l - 2.0 * m + r;
        if curvature > 0.0 {
            offset += 0.5 * (l - r) / curvature * config.step_ns as f64;
        }
    }
    let (final_cost, bias, n) = cost(offset, &used).expect("near a valid offset");
    result.pairs_used = n;
    result.gyro_bias = -bias;
    // Fit quality.
    let total: f64 = measured
        .iter()
        .zip(&used)
        .filter(|(_, k)| **k)
        .map(|((_, _, a, _), _)| a.length_squared())
        .sum();
    result.r_squared = 1.0 - final_cost / total.max(1e-30);
    result.residual_rms_rad = (final_cost / n as f64).sqrt();
    // Standard error from the Jacobian of the gyroscope integral.
    let jacobian: f64 = measured
        .iter()
        .zip(&used)
        .filter(|(_, k)| **k)
        .filter_map(|((start, end, _, _), _)| {
            Some((integral.rate(end + offset)? - integral.rate(start + offset)?).length_squared())
        })
        .sum::<f64>()
        * 1e-18;
    let sigma2 = final_cost / (3 * n).saturating_sub(4).max(1) as f64;
    result.std_error_ns = (sigma2 / jacobian.max(1e-300)).sqrt();
    // Uniqueness: the lowest other local minimum at least 5 ms away.
    let best_cost = costs[best].unwrap_or(final_cost);
    let far = (5_000_000 / config.step_ns.max(1)) as usize;
    let second = (1..costs.len().saturating_sub(1))
        .filter(|&i| i.abs_diff(best) >= far)
        .filter_map(|i| match (costs[i - 1], costs[i], costs[i + 1]) {
            (Some(l), Some(m), Some(r)) if m <= l && m <= r => Some(m),
            _ => None,
        })
        .fold(f64::INFINITY, f64::min);
    result.uniqueness = second / best_cost.max(1e-30);
    // Offset from speeds only.
    result.speed_only_offset_ns = offsets
        .iter()
        .filter_map(|&o| speed_cost(o).map(|c| (o, c)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(o, _)| o);
    // Camera-to-motion-sensor rotation from the data.
    let (cam, gyro): (Vec<DVec3>, Vec<DVec3>) = measured
        .iter()
        .zip(&used)
        .filter(|(_, k)| **k)
        .filter_map(|((start, end, _, raw), _)| {
            let g = integral.between(start + offset, end + offset)? + bias * ((end - start) * 1e-9);
            Some((*raw, g))
        })
        .unzip();
    result.rotation_disagreement_deg =
        best_rotation(&cam, &gyro, None).map(|q| q.angle_between(imu_from_cam).to_degrees());
    result.curve = offsets
        .iter()
        .zip(&costs)
        .step_by((1_000_000 / config.step_ns.max(1)).max(1) as usize)
        .filter_map(|(o, c)| c.map(|c| (o / 1e6, c)))
        .collect();
    result.offset_ns = Some(offset);

    let speed_gap = result
        .speed_only_offset_ns
        .map_or(f64::INFINITY, |s| (s - offset).abs());
    let frames_agree = result.rotation_disagreement_deg.unwrap_or(180.0);
    let at_edge = best == 0 || best + 1 == offsets.len();
    let (confidence, reason) = if at_edge {
        (Confidence::Low, "the best offset lies at the edge of the search range".to_string())
    } else if result.r_squared > 0.9
        && result.std_error_ns < 300_000.0
        && speed_gap < 1_000_000.0
        && frames_agree < 3.0
        && result.uniqueness > 1.5
        && n >= 50
    {
        (Confidence::High, "the gyroscope explains the image rotation well at a clear, single offset".to_string())
    } else if result.r_squared > 0.8
        && result.std_error_ns < 1_000_000.0
        && speed_gap < 3_000_000.0
        && frames_agree < 6.0
        && n >= 30
    {
        (
            Confidence::Medium,
            format!("usable fit (R^2 {:.2}, {n} pairs), but not every check is tight", result.r_squared),
        )
    } else {
        (
            Confidence::Low,
            format!(
                "poor or inconsistent fit (R^2 {:.2}, standard error {:.2} ms, speed-only fit {:.1} ms away, camera frame off by {:.1} deg, {n} pairs)",
                result.r_squared,
                result.std_error_ns / 1e6,
                speed_gap / 1e6,
                frames_agree
            ),
        )
    };
    result.confidence = confidence;
    result.reason = reason;
    result
}

/// Fits the offset for every camera.
pub fn estimate(
    calibration: &HeadsetCalibration,
    measurements: &Measurements,
    config: &TimeOffsetConfig,
) -> Vec<CameraOffset> {
    let integral = GyroIntegral::new(&measurements.gyro);
    let mut cameras: Vec<usize> = measurements.rotations.iter().map(|r| r.camera).collect();
    cameras.sort_unstable();
    cameras.dedup();
    cameras
        .into_iter()
        .map(|camera| {
            let rotations: Vec<RotationMeasurement> = measurements
                .rotations
                .iter()
                .filter(|r| r.camera == camera)
                .copied()
                .collect();
            fit_camera(calibration, camera, &rotations, &integral, config)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::{MemorySource, SyntheticConfig, generate};

    #[test]
    fn the_gyroscope_integral_is_exact_for_linear_rates() {
        let samples: Vec<(u64, DVec3)> = (0..100)
            .map(|i| (i * 1_000_000, DVec3::new(i as f64, 2.0, -1.0)))
            .collect();
        let g = GyroIntegral::new(&samples);
        // Integral of t (in ms units of the rate) from 10.5 ms to 20.25 ms.
        let r = g.between(10.5e6, 20.25e6).unwrap();
        let expected = (20.25f64.powi(2) - 10.5f64.powi(2)) / 2.0 * 1e-3;
        assert!((r.x - expected).abs() < 1e-12, "{} vs {expected}", r.x);
        assert!((r.y - 2.0 * 9.75e-3).abs() < 1e-12);
        assert!((g.rate(15.5e6).unwrap().x - 15.5).abs() < 1e-12);
        assert!(g.between(-1.0, 5e6).is_none());
    }

    #[test]
    fn finds_a_known_offset_in_synthetic_data() {
        let truth = 4_300_000i64;
        let synthetic = generate(&SyntheticConfig {
            seconds: 5.0,
            image_size: [320, 240],
            time_offset_ns: truth,
            ..SyntheticConfig::default()
        });
        let calibration = synthetic.calibration.clone();
        let mut source = MemorySource::from(synthetic);
        let config = TimeOffsetConfig::default();
        let measurements = collect(&mut source, &config, |_| {}).unwrap();
        assert!(measurements.rotations.len() > 200, "{} rotations", measurements.rotations.len());
        let results = estimate(&calibration, &measurements, &config);
        assert_eq!(results.len(), 2);
        for r in &results {
            let found = r.offset_ns.unwrap();
            assert!(
                (found - truth as f64).abs() < 300_000.0,
                "{}: found {:.3} ms, truth {:.3} ms ({r:?})",
                r.location,
                found / 1e6,
                truth as f64 / 1e6
            );
            assert!(r.r_squared > 0.9, "{r:?}");
            // The bias the synthetic gyroscope was given.
            assert!((r.gyro_bias - DVec3::new(0.002, -0.003, 0.001)).length() < 5e-4, "{r:?}");
            assert!(r.rotation_disagreement_deg.unwrap() < 1.0, "{r:?}");
            assert!(r.confidence >= Confidence::Medium, "{r:?}");
        }
    }

    #[test]
    fn a_still_headset_gives_no_estimate() {
        let synthetic = generate(&SyntheticConfig {
            seconds: 2.0,
            image_size: [160, 120],
            angular_amplitude: 0.0,
            ..SyntheticConfig::default()
        });
        let calibration = synthetic.calibration.clone();
        let mut source = MemorySource::from(synthetic);
        let config = TimeOffsetConfig::default();
        let measurements = collect(&mut source, &config, |_| {}).unwrap();
        for r in estimate(&calibration, &measurements, &config) {
            assert_eq!(r.confidence, Confidence::None, "{r:?}");
            assert!(r.offset_ns.is_none());
        }
    }
}
