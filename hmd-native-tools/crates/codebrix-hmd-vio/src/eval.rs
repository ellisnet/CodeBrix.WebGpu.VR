//! Scoring a tracked trajectory against what is known about a recording
//! (a "truth model": the headset lay still, turned in place, slid a known
//! distance, or came back to where it started), and drawing it.
//!
//! Used by `hmd-tool vio` (`tools/codebrix-hmd-tool/src/vio.rs`, option
//! `--truth`) on real recordings and by this crate's tests on simulated
//! ones. They judge position accuracy on a real headset without an
//! external tracking system; on the development headset no recording with
//! a known slide or loop has been scored.

use glam::{DQuat, DVec3};

use crate::vio::TrackingStatus;

/// What is known about the motion in a recording.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TruthModel {
    /// Nothing.
    None,
    /// The headset did not move: every position should equal the first.
    Still,
    /// The headset turned in place (by hand or on a head): the position
    /// should stay within a few centimetres of the first (the turning
    /// centre is never exactly the head frame's origin).
    Rotation,
    /// The headset ended where it started (a walk returning to a marked
    /// spot): the end position should equal the start.
    Loop,
    /// The headset was slid in a straight line by this many metres, still
    /// before and after.
    Slide(f64),
}

impl TruthModel {
    /// Parses `none`, `still`, `rotation`, `loop` or `slide:METRES`
    /// (`0 < METRES < 100`).
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "none" => Ok(TruthModel::None),
            "still" => Ok(TruthModel::Still),
            "rotation" => Ok(TruthModel::Rotation),
            "loop" => Ok(TruthModel::Loop),
            other => {
                let metres = other
                    .strip_prefix("slide:")
                    .ok_or_else(|| format!("unknown truth model {other} (none, still, rotation, loop or slide:METRES)"))?;
                let m: f64 = metres.parse().map_err(|_| format!("bad slide distance {metres}"))?;
                if !(m > 0.0 && m < 100.0) {
                    return Err(format!("slide distance {m} out of range"));
                }
                Ok(TruthModel::Slide(m))
            }
        }
    }
}

/// One output of the tracker, reduced to what scoring needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrajectoryPoint {
    /// Seconds since the start of the recording.
    pub t: f64,
    /// Status.
    pub status: TrackingStatus,
    /// Head position, when given.
    pub position: Option<DVec3>,
    /// Head orientation, when known.
    pub orientation: Option<DQuat>,
}

/// A stretch of time with one status.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatusSpan {
    /// The status.
    pub status: TrackingStatus,
    /// Start, seconds.
    pub start: f64,
    /// End, seconds.
    pub end: f64,
}

/// The status as a list of spans.
pub fn status_timeline(points: &[TrajectoryPoint]) -> Vec<StatusSpan> {
    let mut spans: Vec<StatusSpan> = Vec::new();
    for p in points {
        match spans.last_mut() {
            Some(s) if s.status == p.status => s.end = p.t,
            _ => spans.push(StatusSpan {
                status: p.status,
                start: p.t,
                end: p.t,
            }),
        }
    }
    spans
}

/// Scores of a trajectory under a truth model.
#[derive(Debug, Clone, PartialEq)]
pub struct TruthScore {
    /// Fraction of the samples (after the first given position) with a
    /// position given.
    pub claimed_fraction: f64,
    /// Start position: per-axis median of the first 0.3 s of given
    /// positions (of the first half, if they span less than 0.6 s).
    pub start: DVec3,
    /// End position: per-axis median of the last 0.3 s of given positions
    /// (of the last half, if they span less than 0.6 s).
    pub end: DVec3,
    /// Distance from the start to the end.
    pub end_distance: f64,
    /// Largest distance of a given position from the start.
    pub max_distance: f64,
    /// Length of the path (sum of steps between given positions at least
    /// 0.1 s apart), metres.
    pub path_length: f64,
    /// For a slide: measured travel minus the stated distance, metres.
    pub slide_error: Option<f64>,
    /// For a slide: largest distance from the straight line between start
    /// and end, metres.
    pub slide_off_line: Option<f64>,
}

fn median3(points: &[DVec3]) -> DVec3 {
    let med = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    DVec3::new(
        med(points.iter().map(|p| p.x).collect()),
        med(points.iter().map(|p| p.y).collect()),
        med(points.iter().map(|p| p.z).collect()),
    )
}

/// Scores the given positions of a trajectory. `None` if no position was
/// ever given.
pub fn score(points: &[TrajectoryPoint], model: TruthModel) -> Option<TruthScore> {
    let given: Vec<(f64, DVec3)> = points.iter().filter_map(|p| p.position.map(|x| (p.t, x))).collect();
    let (t_first, _) = *given.first()?;
    let (t_last, _) = *given.last()?;
    let after_first = points.iter().filter(|p| p.t >= t_first).count().max(1);
    let window = 0.3f64.min(0.5 * (t_last - t_first)).max(0.0);
    let head: Vec<DVec3> = given.iter().filter(|g| g.0 <= t_first + window).map(|g| g.1).collect();
    let tail: Vec<DVec3> = given.iter().filter(|g| g.0 >= t_last - window).map(|g| g.1).collect();
    let start = median3(&head);
    let end = median3(&tail);
    let max_distance = given.iter().map(|g| (g.1 - start).length()).fold(0.0, f64::max);
    let mut path_length = 0.0;
    let mut previous: Option<(f64, DVec3)> = None;
    for g in &given {
        match previous {
            Some((t, p)) if g.0 - t >= 0.1 => {
                path_length += (g.1 - p).length();
                previous = Some(*g);
            }
            None => previous = Some(*g),
            _ => {}
        }
    }
    let (slide_error, slide_off_line) = match model {
        TruthModel::Slide(metres) => {
            let axis = end - start;
            let travel = axis.length();
            let dir = if travel > 1e-9 { axis / travel } else { DVec3::X };
            let off = given
                .iter()
                .map(|g| {
                    let d = g.1 - start;
                    (d - dir * d.dot(dir)).length()
                })
                .fold(0.0, f64::max);
            (Some(travel - metres), Some(off))
        }
        _ => (None, None),
    };
    Some(TruthScore {
        claimed_fraction: given.len() as f64 / after_first as f64,
        start,
        end,
        end_distance: (end - start).length(),
        max_distance,
        path_length,
        slide_error,
        slide_off_line,
    })
}

/// Agreement of two orientation tracks (for example the tracker's and a
/// gyroscope-only filter's), after removing their constant difference at
/// the first common moment: root-mean-square and largest angle of the
/// remaining difference, and the same for the tilt alone (angle between
/// the two "up" directions in the body frame), radians. The tilt is
/// compared without removing that difference: both tracks' worlds have +Y
/// up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrientationAgreement {
    /// Root-mean-square total angle.
    pub rms: f64,
    /// Largest total angle.
    pub max: f64,
    /// Root-mean-square tilt difference.
    pub tilt_rms: f64,
    /// Largest tilt difference.
    pub tilt_max: f64,
    /// Total angle at the end.
    pub last: f64,
}

/// Compares two orientation tracks sampled at the same times.
pub fn orientation_agreement(pairs: &[(DQuat, DQuat)]) -> Option<OrientationAgreement> {
    let (a0, b0) = *pairs.first()?;
    // Constant offset (world frames may differ in yaw).
    let offset = (a0 * b0.inverse()).normalize();
    let mut sum = 0.0;
    let mut tilt_sum = 0.0;
    let mut max = 0.0f64;
    let mut tilt_max = 0.0f64;
    let mut last = 0.0;
    for (a, b) in pairs {
        let d = (offset * *b).normalize();
        let angle = a.angle_between(d);
        let up_a = a.inverse() * DVec3::Y;
        let up_b = b.inverse() * DVec3::Y;
        let tilt = up_a.angle_between(up_b);
        sum += angle * angle;
        tilt_sum += tilt * tilt;
        max = max.max(angle);
        tilt_max = tilt_max.max(tilt);
        last = angle;
    }
    let n = pairs.len() as f64;
    Some(OrientationAgreement {
        rms: (sum / n).sqrt(),
        max,
        tilt_rms: (tilt_sum / n).sqrt(),
        tilt_max,
        last,
    })
}

/// An RGB image for drawing.
#[derive(Debug, Clone)]
pub struct Canvas {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// Pixels, three bytes each, row by row.
    pub data: Vec<u8>,
}

impl Canvas {
    /// A canvas filled with one colour.
    pub fn new(width: usize, height: usize, background: [u8; 3]) -> Self {
        let mut data = Vec::with_capacity(width * height * 3);
        for _ in 0..width * height {
            data.extend_from_slice(&background);
        }
        Self { width, height, data }
    }

    /// A canvas from a grey image.
    pub fn from_grey(width: usize, height: usize, grey: &[u8]) -> Self {
        let mut data = Vec::with_capacity(width * height * 3);
        for &g in grey.iter().take(width * height) {
            data.extend_from_slice(&[g, g, g]);
        }
        Self { width, height, data }
    }

    /// Sets a pixel (ignored outside the canvas).
    pub fn set(&mut self, x: i64, y: i64, colour: [u8; 3]) {
        if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height {
            let i = 3 * (y as usize * self.width + x as usize);
            self.data[i..i + 3].copy_from_slice(&colour);
        }
    }

    /// Draws a line.
    pub fn line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, colour: [u8; 3]) {
        let steps = ((x1 - x0).abs().max((y1 - y0).abs()).ceil() as usize).max(1);
        for i in 0..=steps {
            let f = i as f64 / steps as f64;
            self.set((x0 + (x1 - x0) * f).round() as i64, (y0 + (y1 - y0) * f).round() as i64, colour);
        }
    }

    /// Draws a filled square of side `2 r + 1`.
    pub fn dot(&mut self, x: f64, y: f64, r: i64, colour: [u8; 3]) {
        let (cx, cy) = (x.round() as i64, y.round() as i64);
        for dy in -r..=r {
            for dx in -r..=r {
                self.set(cx + dx, cy + dy, colour);
            }
        }
    }

    /// Draws a circle outline.
    pub fn circle(&mut self, x: f64, y: f64, r: f64, colour: [u8; 3]) {
        let n = (r * 8.0).max(12.0) as usize;
        for i in 0..n {
            let a = i as f64 / n as f64 * std::f64::consts::TAU;
            self.set((x + r * a.cos()).round() as i64, (y + r * a.sin()).round() as i64, colour);
        }
    }

    /// The rows, for an image encoder.
    pub fn rows(&self) -> impl Iterator<Item = &[u8]> {
        self.data.chunks(self.width * 3)
    }
}

/// Colour of a status in plots.
pub fn status_colour(status: TrackingStatus) -> [u8; 3] {
    match status {
        TrackingStatus::Tracking => [30, 90, 200],
        TrackingStatus::Degraded => [230, 130, 0],
        TrackingStatus::Lost => [200, 0, 0],
        TrackingStatus::Initialising => [150, 150, 150],
    }
}

/// Draws the given positions seen from above (left panel: x to the right,
/// -z up the page, so "forward at the start" points up) and from the side
/// (right panel: -z to the right, y up), on one scale with grid lines
/// every `grid` metres (returned with the canvas). The start is a green
/// circle, the end a red one.
pub fn plot_trajectory(points: &[TrajectoryPoint], panel: usize) -> (Canvas, f64) {
    let given: Vec<(DVec3, TrackingStatus)> = points.iter().filter_map(|p| p.position.map(|x| (x, p.status))).collect();
    let mut canvas = Canvas::new(2 * panel + 30, panel + 20, [255, 255, 255]);
    if given.is_empty() {
        return (canvas, 0.0);
    }
    let lo = given.iter().fold(DVec3::splat(f64::INFINITY), |a, g| a.min(g.0));
    let hi = given.iter().fold(DVec3::splat(f64::NEG_INFINITY), |a, g| a.max(g.0));
    let centre = 0.5 * (lo + hi);
    let extent = (hi - lo).max_element().max(0.05) * 1.15;
    let scale = (panel as f64 - 20.0) / extent;
    // Grid spacing: 1, 2 or 5 times a power of ten, about 8 lines.
    let raw = extent / 8.0;
    let power = 10f64.powf(raw.log10().floor());
    let grid = [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * power).find(|g| *g >= raw).unwrap_or(10.0 * power);
    let panels = [10usize, panel + 20];
    for (index, &x_off) in panels.iter().enumerate() {
        let to_px = |p: DVec3| -> (f64, f64) {
            let (u, v) = if index == 0 {
                (p.x - centre.x, -(p.z - centre.z))
            } else {
                (-(p.z - centre.z), p.y - centre.y)
            };
            (x_off as f64 + panel as f64 / 2.0 + u * scale, 10.0 + panel as f64 / 2.0 - v * scale)
        };
        // Frame and grid.
        let left = x_off as f64;
        let right = left + panel as f64;
        let (top, bottom) = (10.0, 10.0 + panel as f64);
        let half_lines = (extent / grid / 2.0).ceil() as i64 + 1;
        for k in -half_lines..=half_lines {
            let off = k as f64 * grid * scale;
            let colour = if k == 0 { [200, 200, 200] } else { [232, 232, 232] };
            let x = left + panel as f64 / 2.0 + off;
            let y = top + panel as f64 / 2.0 + off;
            if x >= left && x <= right {
                canvas.line(x, top, x, bottom, colour);
            }
            if y >= top && y <= bottom {
                canvas.line(left, y, right, y, colour);
            }
        }
        canvas.line(left, top, right, top, [0, 0, 0]);
        canvas.line(left, bottom, right, bottom, [0, 0, 0]);
        canvas.line(left, top, left, bottom, [0, 0, 0]);
        canvas.line(right, top, right, bottom, [0, 0, 0]);
        let mut previous: Option<(f64, f64)> = None;
        for (p, status) in &given {
            let (x, y) = to_px(*p);
            if let Some((px, py)) = previous {
                canvas.line(px, py, x, y, status_colour(*status));
            }
            previous = Some((x, y));
        }
        let (sx, sy) = to_px(given[0].0);
        let (ex, ey) = to_px(given[given.len() - 1].0);
        canvas.circle(sx, sy, 6.0, [0, 160, 0]);
        canvas.circle(ex, ey, 6.0, [220, 0, 0]);
    }
    (canvas, grid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trajectory(f: impl Fn(f64) -> DVec3, seconds: f64) -> Vec<TrajectoryPoint> {
        (0..(seconds * 100.0) as usize)
            .map(|i| {
                let t = i as f64 * 0.01;
                TrajectoryPoint {
                    t,
                    status: TrackingStatus::Tracking,
                    position: Some(f(t)),
                    orientation: Some(DQuat::IDENTITY),
                }
            })
            .collect()
    }

    #[test]
    fn truth_models_parse() {
        assert_eq!(TruthModel::parse("still"), Ok(TruthModel::Still));
        assert_eq!(TruthModel::parse("slide:1.25"), Ok(TruthModel::Slide(1.25)));
        assert!(TruthModel::parse("slide:x").is_err());
        assert!(TruthModel::parse("walk").is_err());
    }

    #[test]
    fn a_slide_is_measured() {
        let points = trajectory(
            |t| {
                let f = ((t - 2.0) / 4.0).clamp(0.0, 1.0);
                DVec3::new(0.9 * f, 0.0, 0.01 * (f * 3.0).sin())
            },
            8.0,
        );
        let s = score(&points, TruthModel::Slide(1.0)).unwrap();
        assert!((s.slide_error.unwrap() + 0.1).abs() < 1e-3);
        assert!(s.slide_off_line.unwrap() < 0.011);
        assert!((s.path_length - 0.9).abs() < 0.01);
        assert_eq!(s.claimed_fraction, 1.0);
    }

    #[test]
    fn a_loop_and_still_drift() {
        let points = trajectory(|t| DVec3::new((t * 0.5).sin(), 0.0, 1.0 - (t * 0.5).cos()), 4.0 * std::f64::consts::PI);
        let s = score(&points, TruthModel::Loop).unwrap();
        assert!(s.end_distance < 0.3, "{}", s.end_distance);
        assert!(s.max_distance > 1.9);
        let drift = trajectory(|t| DVec3::new(0.001 * t, 0.0, 0.0), 10.0);
        let s = score(&drift, TruthModel::Still).unwrap();
        assert!((s.max_distance - 0.0099).abs() < 1e-3);
        let spans = status_timeline(&drift);
        assert_eq!(spans.len(), 1);
    }

    #[test]
    fn orientation_agreement_ignores_a_constant_offset() {
        let pairs: Vec<(DQuat, DQuat)> = (0..100)
            .map(|i| {
                let q = DQuat::from_rotation_x(0.01 * i as f64);
                (DQuat::from_rotation_y(0.5) * q, q)
            })
            .collect();
        let a = orientation_agreement(&pairs).unwrap();
        assert!(a.max < 1e-6 && a.tilt_max < 1e-6);
    }

    #[test]
    fn plots_have_the_requested_size() {
        let points = trajectory(|t| DVec3::new(t, 0.0, -t), 2.0);
        let (canvas, grid) = plot_trajectory(&points, 200);
        assert_eq!((canvas.width, canvas.height), (430, 220));
        assert!(grid > 0.0);
        assert!(canvas.data.chunks(3).any(|p| p == [0, 160, 0]));
    }
}
