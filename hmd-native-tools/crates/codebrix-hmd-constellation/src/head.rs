//! The head poses the controller tracking works with: the head tracker's
//! outputs made continuous, with an honest position uncertainty.
//!
//! The head tracker is `codebrix-hmd-vio` (visual-inertial, on the room frames and the
//! headset's motion sensor); `codebrix-hmd-tracking`'s `controller_position` turns each of
//! its outputs into a [`HeadSample`], keeps them in a [`HeadTrack`] and asks it for the
//! head pose at each frame set's exposure ([`HeadTrack::at`]), which goes to
//! [`crate::tracker::ConstellationTracker::add_frame`].
//!
//! LED poses are measured relative to the head and turned into world poses
//! with the head pose of the frame's moment; the controller's filter lives in
//! that world. The head tracker's world is not continuous, though:
//!
//! * while it has no position (initialising, lost) the last position is
//!   kept, but the head goes on moving;
//! * while it coasts on its motion sensor (degraded: no visual update for a
//!   while) its positions drift quadratically, by tens of centimetres within
//!   half a second at worst;
//! * when it gives a position again (after a re-initialisation, or for the
//!   first time after a stretch without one) that position need not be where
//!   the kept one was: it restarts from its last *good* position.
//!
//! Each such step moved the world of the controller filters under them: their
//! next LED measurements, put into the new world, were rejected as outliers
//! until the filters restarted, and the controllers jumped (OBSERVED on a room-frame
//! recording: several of the 5 cm jumps and filter restarts of both controllers came
//! at the same frame set, when the head tracker's position came back).
//! [`HeadTrack`] removes the steps: whenever the position
//! reappears (or the tracker's re-initialisation count changes) it re-anchors,
//! so that the position it hands out continues from the one it handed out
//! last. The anchor is a constant offset between the two worlds; controller
//! poses relative to the head are unaffected by it. Coasting positions are
//! not used: the last position from a visually tracked moment is kept instead
//! (as the head tracker itself restarts from it). A step of the tracker's
//! position between two outputs beyond what its velocity explains
//! ([`HeadTrackConfig::max_step`]: a correction of its own estimate, a few
//! centimetres at times right after it starts) is absorbed the same way: the
//! controller poses already measured against the uncorrected head would
//! otherwise all appear to jump by it relative to the head.
//!
//! The position uncertainty handed out is the tracker's own (its position
//! standard deviation) while it gives a position, and while it does not, a
//! value that grows with the time since it stopped
//! ([`HeadTrackConfig::unknown_sigma`], [`HeadTrackConfig::unknown_sigma_rate`]):
//! the kept position is wrong by however far the head has moved since. (The
//! [`ConstellationTracker`](crate::tracker::ConstellationTracker) caps what it adds to
//! an LED measurement for the head position at
//! [`TrackerConfig::max_head_position_sigma`](crate::tracker::TrackerConfig::max_head_position_sigma),
//! 2 mm, so this growing value reaches the controller filters as 2 mm; see there why.)

use std::collections::VecDeque;

use glam::{DQuat, DVec3};

use crate::geometry::Isometry;
use crate::tracker::HeadPose;

/// One output of the head tracker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadSample {
    /// Motion sensor time, nanoseconds.
    pub time_ns: i64,
    /// Head orientation (head to world), once known.
    pub orientation: Option<DQuat>,
    /// Head position in the tracker's world, while it gives one.
    pub position: Option<DVec3>,
    /// Head velocity in the tracker's world, m/s.
    pub velocity: DVec3,
    /// Standard deviation of the velocity (largest axis), m/s.
    pub velocity_sigma: f64,
    /// Standard deviation of the position (largest axis), metres.
    pub position_sigma: f64,
    /// The tracker's camera time offset, nanoseconds (true exposure midpoint =
    /// recorded midpoint + this).
    pub time_offset_ns: i64,
    /// The tracker's re-initialisation count.
    pub resets: u32,
    /// The tracker coasts on its motion sensor (degraded): the position is
    /// given but not visually confirmed.
    pub coasting: bool,
}

/// Settings of a [`HeadTrack`].
///
/// All defaults were chosen, not derived from a measurement (the reason is given where
/// one is known).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadTrackConfig {
    /// How much history is kept, nanoseconds (chosen, 2 s).
    pub keep_ns: i64,
    /// Smallest position standard deviation handed out, metres (chosen, 2 mm).
    pub min_sigma: f64,
    /// Position standard deviation when the tracker has just stopped giving a
    /// position, metres (chosen, 3 cm).
    pub unknown_sigma: f64,
    /// Growth of that standard deviation per second without a position, m/s
    /// (chosen, 0.25: a seated or standing head moves at a few tenths of a metre per
    /// second).
    pub unknown_sigma_rate: f64,
    /// The largest standard deviation handed out, metres (chosen, 0.3).
    pub max_sigma: f64,
    /// A step of the position between two outputs larger than this beyond what the
    /// velocity explains is a correction, absorbed into the anchor, metres (chosen,
    /// 5 mm).
    pub max_step: f64,
}

impl Default for HeadTrackConfig {
    fn default() -> Self {
        Self { keep_ns: 2_000_000_000, min_sigma: 0.002, unknown_sigma: 0.03, unknown_sigma_rate: 0.25, max_sigma: 0.3, max_step: 0.005 }
    }
}

/// A head sample as handed out: position in the continuous world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContinuousHead {
    /// Motion sensor time, nanoseconds.
    pub time_ns: i64,
    /// Head orientation (head to world).
    pub orientation: DQuat,
    /// Head position in the continuous world, metres.
    pub position: DVec3,
    /// Head velocity, m/s (zero while the position is not known), weighted by how well
    /// it is known: `1 / (1 + (sigma / 0.1 m/s)^2)` (right after the head tracker starts,
    /// its velocity is far off).
    pub velocity: DVec3,
    /// Whether the tracker gave this position (rather than it being kept).
    pub known: bool,
    /// Standard deviation of the position, metres.
    pub sigma: f64,
    /// The tracker's camera time offset, nanoseconds.
    pub time_offset_ns: i64,
}

/// The head tracker's outputs, made continuous; see the [module documentation](self).
#[derive(Debug, Clone)]
pub struct HeadTrack {
    config: HeadTrackConfig,
    samples: VecDeque<ContinuousHead>,
    anchor: DVec3,
    last_position: Option<DVec3>,
    had_position: bool,
    resets: Option<u32>,
    lost_since_ns: Option<i64>,
    reanchors: u32,
    corrections: u32,
}

impl Default for HeadTrack {
    fn default() -> Self {
        Self::new(HeadTrackConfig::default())
    }
}

impl HeadTrack {
    /// An empty track.
    pub fn new(config: HeadTrackConfig) -> Self {
        Self {
            config,
            samples: VecDeque::new(),
            anchor: DVec3::ZERO,
            last_position: None,
            had_position: false,
            resets: None,
            lost_since_ns: None,
            reanchors: 0,
            corrections: 0,
        }
    }

    /// Adds one output (in time order; older ones are ignored).
    pub fn add(&mut self, sample: &HeadSample) {
        let Some(orientation) = sample.orientation else { return };
        if self.samples.back().is_some_and(|b| sample.time_ns <= b.time_ns) {
            return;
        }
        let continuous = match sample.position.filter(|_| !sample.coasting) {
            Some(p) => {
                let reset = self.resets.is_some_and(|r| r != sample.resets);
                // Also at the very first position, when samples without one came
                // before (and may have been used).
                if (!self.had_position || reset)
                    && let Some(last) = self.last_position
                {
                    self.anchor = last - p;
                    self.reanchors += 1;
                } else if let (true, Some(last), Some(previous)) = (self.had_position, self.last_position, self.samples.back()) {
                    // A correction step of the tracker's own estimate.
                    let dt = (sample.time_ns - previous.time_ns) as f64 * 1e-9;
                    let expected = last + sample.velocity * dt;
                    let step = p + self.anchor - expected;
                    if step.length() > self.config.max_step {
                        self.anchor -= step;
                        self.corrections += 1;
                    }
                }
                self.had_position = true;
                self.lost_since_ns = None;
                let position = p + self.anchor;
                ContinuousHead {
                    time_ns: sample.time_ns,
                    orientation,
                    position,
                    velocity: sample.velocity / (1.0 + (sample.velocity_sigma / 0.1).powi(2)),
                    known: true,
                    sigma: sample.position_sigma.clamp(self.config.min_sigma, self.config.max_sigma),
                    time_offset_ns: sample.time_offset_ns,
                }
            }
            None => {
                self.had_position = false;
                let since = *self.lost_since_ns.get_or_insert(sample.time_ns);
                let seconds = (sample.time_ns - since) as f64 * 1e-9;
                ContinuousHead {
                    time_ns: sample.time_ns,
                    orientation,
                    position: self.last_position.unwrap_or(DVec3::ZERO),
                    velocity: DVec3::ZERO,
                    known: false,
                    sigma: (self.config.unknown_sigma + self.config.unknown_sigma_rate * seconds).min(self.config.max_sigma),
                    time_offset_ns: sample.time_offset_ns,
                }
            }
        };
        self.resets = Some(sample.resets);
        self.last_position = Some(continuous.position);
        self.samples.push_back(continuous);
        while self.samples.front().is_some_and(|f| sample.time_ns - f.time_ns > self.config.keep_ns) {
            self.samples.pop_front();
        }
    }

    /// The newest sample.
    pub fn latest(&self) -> Option<ContinuousHead> {
        self.samples.back().copied()
    }

    /// Times the world was re-anchored (the position reappeared or the tracker restarted).
    pub fn reanchors(&self) -> u32 {
        self.reanchors
    }

    /// Correction steps of the tracker's position absorbed.
    pub fn corrections(&self) -> u32 {
        self.corrections
    }

    /// The head pose at a frame's recorded exposure time `time_ns` (the
    /// tracker's camera time offset is added first, as the tracker does):
    /// interpolated between the samples around it; `None` outside the kept
    /// history.
    pub fn at(&self, time_ns: i64) -> Option<HeadPose> {
        let find = |t: i64| {
            let i = self.samples.partition_point(|h| h.time_ns <= t);
            (i > 0 && i < self.samples.len()).then_some(i)
        };
        let i = find(time_ns)?;
        let time_ns = time_ns + self.samples[i - 1].time_offset_ns;
        let i = find(time_ns)?;
        let (a, b) = (&self.samples[i - 1], &self.samples[i]);
        let f = ((time_ns - a.time_ns) as f64 / (b.time_ns - a.time_ns).max(1) as f64).clamp(0.0, 1.0);
        Some(HeadPose {
            world_from_head: Isometry::new(a.orientation.slerp(b.orientation, f).normalize(), a.position.lerp(b.position, f)),
            position_known: a.known && b.known,
            position_sigma: a.sigma.max(b.sigma),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t: f64, position: Option<DVec3>, resets: u32) -> HeadSample {
        HeadSample {
            time_ns: (t * 1e9) as i64,
            orientation: Some(DQuat::IDENTITY),
            position,
            velocity: DVec3::ZERO,
            velocity_sigma: 0.01,
            position_sigma: 0.004,
            time_offset_ns: 0,
            resets,
            coasting: false,
        }
    }

    #[test]
    fn positions_continue_across_a_loss_and_a_reinitialisation() {
        let mut h = HeadTrack::default();
        // Tracking, walking +X at 0.1 m/s; coasting drifts to 0.5 m; lost from 1 s
        // to 1.5 s; re-initialised at its last good position 0.08 m (reset count 1).
        for k in 0..400 {
            let t = k as f64 * 0.005;
            let (position, resets) = if t < 0.8 {
                (Some(DVec3::new(0.1 * t, 0.0, 0.0)), 0)
            } else if t < 1.0 {
                (Some(DVec3::new(0.08 + 2.1 * (t - 0.8), 0.0, 0.0)), 0)
            } else if t < 1.5 {
                (None, 0)
            } else {
                (Some(DVec3::new(0.08 + 0.1 * (t - 1.5), 0.0, 0.0)), 1)
            };
            h.add(&sample(t, position, resets));
        }
        // No step anywhere in the handed-out positions.
        let steps: Vec<f64> = h.samples.iter().zip(h.samples.iter().skip(1)).map(|(a, b)| (b.position - a.position).length()).collect();
        assert!(steps.iter().all(|s| *s < 0.011), "{:?}", steps.iter().copied().fold(0.0, f64::max));
        assert_eq!(h.reanchors(), 1);
        // While lost: the kept position, an uncertainty growing from 3 cm.
        let lost = h.at(1_250_000_000).unwrap();
        assert!(!lost.position_known);
        assert!((lost.position_sigma - (0.03 + 0.25 * 0.25)).abs() < 0.01, "{}", lost.position_sigma);
        let back = h.at(1_900_000_000).unwrap();
        assert!(back.position_known && back.position_sigma < 0.01);
    }

    #[test]
    fn a_correction_step_of_the_tracker_is_absorbed() {
        let mut h = HeadTrack::default();
        // Moving +X at 0.5 m/s; at 1 s the tracker corrects itself by 4 cm.
        for k in 0..400 {
            let t = k as f64 * 0.005;
            let x = 0.5 * t + if t >= 1.0 { 0.04 } else { 0.0 };
            let mut s = sample(t, Some(DVec3::new(x, 0.0, 0.0)), 0);
            s.velocity = DVec3::new(0.5, 0.0, 0.0);
            h.add(&s);
        }
        let steps: Vec<f64> = h.samples.iter().zip(h.samples.iter().skip(1)).map(|(a, b)| (b.position - a.position).length()).collect();
        assert!(steps.iter().all(|s| (*s - 0.0025).abs() < 1e-6), "{:?}", steps.iter().copied().fold(0.0, f64::max));
        assert_eq!(h.corrections(), 1);
    }
}
