//! Pose fusion for rendering: the fast orientation path's orientation with
//! the visual-inertial tracker's position, smooth at the display rate.
//!
//! [`PoseFusion`] runs on the render thread, once per frame. It never
//! touches the orientation (the renderer and the reprojection keep using
//! the fast path's predicted orientation unchanged); it produces the head
//! *position* in the render world (the fast path's world: +Y up, heading as
//! recentred) relative to the position origin, predicted for the frame's
//! photon time.
//!
//! Where it sits: [`HeadTracker::render_pose`](crate::HeadTracker::render_pose) builds
//! the [`TrackerSample`] from the visual-inertial tracker's newest output
//! (`codebrix-hmd-vio`, published by [`crate::worker`]) and the fast path's orientation
//! at that output's time, calls [`PoseFusion::update`], and hands the heading found here
//! on to controller position tracking
//! ([`RenderHeading`](crate::controller_position::RenderHeading)), whose controller
//! positions are measured in the head tracker's world and must be drawn in the render
//! world. OBSERVED with the Samsung HMD Odyssey (2017), worn in a lit room: head
//! rotation and position through this path were judged very good by eye; the position's
//! accuracy in centimetres has not been measured.
//!
//! # How
//!
//! * **Heading alignment.** The tracker's world and the render world are
//!   both gravity-aligned but differ in heading (each fixes its own zero,
//!   the fast path is recentred, and their yaw drifts differ). The rotation
//!   about +Y between them (`psi`) is measured from the two orientations at
//!   the tracker sample's time and followed with a slow low-pass
//!   ([`FusionConfig::heading_time_constant`]); tracker positions and
//!   velocities are turned by it into the render world. It is taken over at
//!   once (snapped) whenever the position is re-anchored or recentred.
//! * **Motion from velocity, corrections at a bounded rate.** The shown
//!   position moves each frame by the tracker's velocity times the frame
//!   time. The tracker's position (brought to "now" with its velocity) plus
//!   an anchor is the target; the difference between shown and target (the
//!   tracker's corrections, and the heading low-pass) is fed in with a time
//!   constant ([`FusionConfig::correction_time_constant`]) but never faster
//!   than [`FusionConfig::correction_speed`] plus
//!   [`FusionConfig::correction_speed_per_speed`] times the head speed, so a
//!   correction never shows as a step. A difference larger than
//!   [`FusionConfig::max_correction`] is not fed in at all but absorbed
//!   into the anchor (the world stays put; the tracker is not trusted for a
//!   jump that size).
//! * **Prediction.** The shown position is extrapolated to the photon time
//!   with the velocity (at most [`FusionConfig::max_prediction`] ahead).
//! * **States.** Initialising: the position is held (at the origin at the
//!   start). Tracking and degraded: followed (degraded only for as long as
//!   the tracker itself gives a position). Lost (also: the tracker's output
//!   older than [`FusionConfig::max_output_age`], or a tracker that has
//!   re-initialised and gives no position yet): the position freezes, the
//!   velocity fading out with [`FusionConfig::fade_time_constant`] so the
//!   stop is not abrupt either; when a position comes back the anchor is set
//!   so the shown position continues exactly from where it froze. A
//!   re-initialisation seen while the position is followed (a new reset
//!   count with a position) re-anchors at once in the same way, without
//!   passing through Lost.
//! * **Recentre** ([`PoseFusion::request_recentre`], together with the fast
//!   path's heading recentre): the shown position becomes the origin and
//!   the heading alignment is taken over anew.
//!
//! # Guarantees (tested)
//!
//! Between two updates `dt` apart the shown position moves by at most
//! `|v| dt + (correction_speed + correction_speed_per_speed |v|) dt` plus
//! the change of the prediction term, where `v` is the (clamped) tracker
//! velocity: tracker steps, dropouts, re-initialisations and stale output
//! never make it jump; only a recentre moves it at once.

use glam::{DQuat, DVec3};
use codebrix_hmd_vio::TrackingStatus;

/// Tuning of [`PoseFusion`].
///
/// Every default was chosen; none was derived from a measurement. What is
/// tested is the guarantee they give (see the module documentation), not
/// that these particular values are the best ones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FusionConfig {
    /// Time constant with which a correction is fed in, seconds (0.3).
    pub correction_time_constant: f64,
    /// Fastest a correction is fed in with the head still, m/s (0.03: a
    /// third of a millimetre per frame at 90 Hz).
    pub correction_speed: f64,
    /// Added to [`correction_speed`](Self::correction_speed) per m/s of head
    /// speed (corrections hide in motion; 0.25).
    pub correction_speed_per_speed: f64,
    /// A difference between shown and tracked position larger than this is
    /// absorbed into the anchor instead of being fed in, metres (0.25).
    pub max_correction: f64,
    /// Time constant of the heading alignment low-pass, seconds (2).
    pub heading_time_constant: f64,
    /// Longest extrapolation to the photon time, seconds (0.05).
    pub max_prediction: f64,
    /// Tracker output older than this counts as lost, seconds (0.1).
    pub max_output_age: f64,
    /// Time constant of the velocity fading out when the position is lost,
    /// seconds (0.08).
    pub fade_time_constant: f64,
    /// Velocities are clamped to this speed, m/s (3).
    pub max_speed: f64,
}

impl Default for FusionConfig {
    fn default() -> Self {
        Self {
            correction_time_constant: 0.3,
            correction_speed: 0.03,
            correction_speed_per_speed: 0.25,
            max_correction: 0.25,
            heading_time_constant: 2.0,
            max_prediction: 0.05,
            max_output_age: 0.1,
            fade_time_constant: 0.08,
            max_speed: 3.0,
        }
    }
}

/// What the shown position is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PositionMode {
    /// Position tracking is off: rotation only, the head at the origin.
    Off,
    /// No position yet: rotation only, the position held.
    Initialising,
    /// Following the tracker.
    Tracking,
    /// Following the tracker while it coasts on the motion sensor.
    Degraded,
    /// The tracker gave the position up (or stopped answering): the
    /// position is frozen (rotation only) until it can be re-anchored.
    Lost,
}

impl PositionMode {
    /// Every mode, in order (the index of [`FusionStats::seconds`]).
    pub const ALL: [PositionMode; 5] = [
        PositionMode::Off,
        PositionMode::Initialising,
        PositionMode::Tracking,
        PositionMode::Degraded,
        PositionMode::Lost,
    ];

    /// Position in [`ALL`](Self::ALL).
    pub fn index(self) -> usize {
        self as usize
    }

    /// Short name.
    pub fn name(self) -> &'static str {
        match self {
            PositionMode::Off => "off",
            PositionMode::Initialising => "initialising",
            PositionMode::Tracking => "tracking",
            PositionMode::Degraded => "degraded",
            PositionMode::Lost => "lost",
        }
    }
}

/// The tracker's newest output as the fusion needs it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackerSample {
    /// The tracker's health.
    pub status: TrackingStatus,
    /// Head position in the tracker's world, metres (when given).
    pub position: Option<DVec3>,
    /// Head velocity in the tracker's world, m/s.
    pub velocity: DVec3,
    /// Head orientation in the tracker's world (head to world).
    pub orientation: Option<DQuat>,
    /// The fast path's orientation (head to render world) at the same
    /// moment, for the heading alignment.
    pub reference_orientation: Option<DQuat>,
    /// When the output was valid, seconds on the fusion's clock.
    pub time: f64,
    /// The tracker's re-initialisation count.
    pub resets: u32,
}

/// One update's input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FusionInput {
    /// Now, seconds on the fusion's clock.
    pub now: f64,
    /// The photon time to predict for, seconds on the same clock.
    pub photon: f64,
    /// The tracker's newest output (`None`: nothing yet).
    pub tracker: Option<TrackerSample>,
}

/// One update's result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FusedPosition {
    /// Head position in the render world relative to the origin, predicted
    /// for the photon time, metres.
    pub position: DVec3,
    /// The same at "now" (without prediction).
    pub current: DVec3,
    /// Velocity in the render world used for the motion and the
    /// prediction, m/s.
    pub velocity: DVec3,
    /// The mode.
    pub mode: PositionMode,
    /// Length of the correction applied in this update, metres.
    pub correction_step: f64,
    /// Difference between shown and tracked position still to be fed in,
    /// metres.
    pub pending_correction: f64,
    /// Heading of the tracker's world in the render world, radians.
    pub heading: Option<f64>,
}

/// Counters of a [`PoseFusion`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FusionStats {
    /// Seconds spent in each mode (indexed by [`PositionMode::index`]).
    pub seconds: [f64; 5],
    /// Times the position was lost after being followed.
    pub losses: u32,
    /// Times the anchor was set because a position (re)appeared.
    pub anchors: u32,
    /// Corrections too large to feed in, absorbed into the anchor.
    pub absorbed: u32,
    /// The largest of those, metres.
    pub largest_absorbed: f64,
    /// The largest correction applied in one update, metres.
    pub max_correction_step: f64,
    /// The largest change of the predicted position between two updates
    /// (recentres excluded), metres.
    pub max_position_step: f64,
    /// Recentres.
    pub recentres: u32,
    /// Updates.
    pub updates: u64,
}

/// Turns the tracker's output into a smooth head position for rendering.
#[derive(Debug, Clone)]
pub struct PoseFusion {
    config: FusionConfig,
    enabled: bool,
    last_now: Option<f64>,
    shown: DVec3,
    velocity: DVec3,
    anchor: DVec3,
    anchored: bool,
    ever_anchored: bool,
    heading: Option<f64>,
    resets: Option<u32>,
    recentre: bool,
    mode: PositionMode,
    last_output: Option<DVec3>,
    stats: FusionStats,
}

/// Rotation angle about +Y of the world-frame rotation `q` (its twist).
fn heading_of(q: DQuat) -> Option<f64> {
    let norm = (q.y * q.y + q.w * q.w).sqrt();
    (norm > 1e-6).then(|| wrap(2.0 * q.y.atan2(q.w)))
}

/// An angle wrapped into (-pi, pi].
fn wrap(a: f64) -> f64 {
    let t = std::f64::consts::TAU;
    let w = a.rem_euclid(t);
    if w > std::f64::consts::PI { w - t } else { w }
}

fn clamp_length(v: DVec3, max: f64) -> DVec3 {
    let l = v.length();
    if l > max && l > 0.0 { v * (max / l) } else { v }
}

impl PoseFusion {
    /// A fusion; `enabled: false` gives [`PositionMode::Off`] and the
    /// origin forever.
    pub fn new(config: FusionConfig, enabled: bool) -> Self {
        Self {
            config,
            enabled,
            last_now: None,
            shown: DVec3::ZERO,
            velocity: DVec3::ZERO,
            anchor: DVec3::ZERO,
            anchored: false,
            ever_anchored: false,
            heading: None,
            resets: None,
            recentre: false,
            mode: if enabled { PositionMode::Initialising } else { PositionMode::Off },
            last_output: None,
            stats: FusionStats::default(),
        }
    }

    /// The settings.
    pub fn config(&self) -> &FusionConfig {
        &self.config
    }

    /// Whether position tracking is on.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// The current mode.
    pub fn mode(&self) -> PositionMode {
        self.mode
    }

    /// The counters.
    pub fn stats(&self) -> FusionStats {
        self.stats
    }

    /// Makes the shown position the origin at the next update and takes
    /// the heading alignment over anew (call together with the fast path's
    /// heading recentre).
    pub fn request_recentre(&mut self) {
        self.recentre = true;
    }

    /// Whether `sample` can be followed at `now`.
    fn usable(&self, sample: &TrackerSample, now: f64) -> bool {
        matches!(sample.status, TrackingStatus::Tracking | TrackingStatus::Degraded)
            && sample.position.is_some()
            && sample.orientation.is_some()
            && sample.reference_orientation.is_some()
            && now - sample.time <= self.config.max_output_age
            && sample.time - now <= self.config.max_output_age
    }

    /// One update (once per rendered frame).
    pub fn update(&mut self, input: &FusionInput) -> FusedPosition {
        let now = input.now;
        let dt = self.last_now.map_or(0.0, |t| (now - t).clamp(0.0, 0.1));
        self.last_now = Some(now);
        self.stats.updates += 1;
        let horizon = (input.photon - now).clamp(0.0, self.config.max_prediction);
        if !self.enabled {
            self.stats.seconds[PositionMode::Off.index()] += dt;
            return FusedPosition {
                position: DVec3::ZERO,
                current: DVec3::ZERO,
                velocity: DVec3::ZERO,
                mode: PositionMode::Off,
                correction_step: 0.0,
                pending_correction: 0.0,
                heading: None,
            };
        }
        let recentre = std::mem::take(&mut self.recentre);
        if recentre {
            self.shown = DVec3::ZERO;
            self.heading = None;
            self.last_output = None;
            self.stats.recentres += 1;
        }
        let mut correction_step = 0.0;
        let mut pending = 0.0;
        let usable = input.tracker.filter(|s| self.usable(s, now));
        let mode;
        if let Some(sample) = usable {
            let (Some(position), Some(orientation), Some(reference)) =
                (sample.position, sample.orientation, sample.reference_orientation)
            else {
                unreachable!("checked by usable()")
            };
            // Heading alignment: the rotation about +Y taking the tracker's
            // world into the render world.
            let measured = heading_of((reference * orientation.inverse()).normalize());
            let reanchor = !self.anchored || recentre || self.resets != Some(sample.resets);
            self.heading = match (self.heading, measured) {
                (Some(h), Some(m)) if !reanchor => {
                    let gain = 1.0 - (-dt / self.config.heading_time_constant).exp();
                    Some(wrap(h + wrap(m - h) * gain))
                }
                (h, m) => m.or(h),
            };
            let turn = DQuat::from_rotation_y(self.heading.unwrap_or(0.0));
            let velocity = clamp_length(turn * sample.velocity, self.config.max_speed);
            let age = (now - sample.time).max(0.0);
            let tracked = turn * (position + clamp_length(sample.velocity, self.config.max_speed) * age);
            if reanchor {
                if self.anchored && self.resets != Some(sample.resets) && !recentre {
                    // The tracker started over while followed: continue from
                    // where the shown position is.
                    self.stats.losses += 1;
                }
                self.anchor = self.shown - tracked;
                self.anchored = true;
                self.ever_anchored = true;
                self.stats.anchors += 1;
            } else {
                let predicted = self.shown + velocity * dt;
                let error = predicted - (tracked + self.anchor);
                let size = error.length();
                if size > self.config.max_correction {
                    self.anchor += error;
                    self.stats.absorbed += 1;
                    self.stats.largest_absorbed = self.stats.largest_absorbed.max(size);
                    self.shown = predicted;
                } else {
                    let gain = 1.0 - (-dt / self.config.correction_time_constant).exp();
                    let limit = (self.config.correction_speed + self.config.correction_speed_per_speed * velocity.length()) * dt;
                    let step = clamp_length(-error * gain, limit);
                    correction_step = step.length();
                    self.shown = predicted + step;
                    pending = (error + step).length();
                }
            }
            self.resets = Some(sample.resets);
            self.velocity = velocity;
            mode = if sample.status == TrackingStatus::Degraded { PositionMode::Degraded } else { PositionMode::Tracking };
        } else {
            if self.anchored {
                self.anchored = false;
                self.stats.losses += 1;
            }
            // Frozen: the velocity fades out.
            self.velocity *= (-dt / self.config.fade_time_constant).exp();
            if self.velocity.length() < 1e-4 {
                self.velocity = DVec3::ZERO;
            }
            self.shown += self.velocity * dt;
            let tracker_lost = input.tracker.is_some_and(|s| {
                s.status == TrackingStatus::Lost || s.resets > 0 || now - s.time > self.config.max_output_age
            });
            mode = if self.ever_anchored || tracker_lost { PositionMode::Lost } else { PositionMode::Initialising };
            if let Some(s) = input.tracker {
                self.resets = self.resets.or(Some(s.resets));
            }
        }
        self.mode = mode;
        self.stats.seconds[mode.index()] += dt;
        self.stats.max_correction_step = self.stats.max_correction_step.max(correction_step);
        let output = self.shown + self.velocity * horizon;
        if let Some(last) = self.last_output {
            self.stats.max_position_step = self.stats.max_position_step.max((output - last).length());
        }
        self.last_output = Some(output);
        FusedPosition {
            position: output,
            current: self.shown,
            velocity: self.velocity,
            mode,
            correction_step,
            pending_correction: pending,
            heading: self.heading,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 90.0;
    const HORIZON: f64 = 0.025;

    fn sample(status: TrackingStatus, position: Option<DVec3>, velocity: DVec3, t: f64) -> TrackerSample {
        TrackerSample {
            status,
            position,
            velocity,
            orientation: Some(DQuat::IDENTITY),
            reference_orientation: Some(DQuat::IDENTITY),
            time: t,
            resets: 0,
        }
    }

    /// Runs frames from `t0` for `seconds`, the tracker given by `script`
    /// at each frame's time; returns the outputs and checks the per-frame
    /// bound on the way.
    fn run(fusion: &mut PoseFusion, t0: f64, seconds: f64, script: &dyn Fn(f64) -> Option<TrackerSample>) -> Vec<FusedPosition> {
        let c = *fusion.config();
        let mut out: Vec<FusedPosition> = Vec::new();
        let frames = (seconds / DT).round() as usize;
        for k in 0..frames {
            let now = t0 + k as f64 * DT;
            let r = fusion.update(&FusionInput { now, photon: now + HORIZON, tracker: script(now) });
            if let Some(prev) = out.last() {
                let v = r.velocity.length().max(prev.velocity.length());
                let bound = v * DT + (c.correction_speed + c.correction_speed_per_speed * v) * DT
                    + (r.velocity - prev.velocity).length() * HORIZON
                    + 1e-9;
                let step = (r.position - prev.position).length();
                assert!(step <= bound, "t {now:.3}: step {step} > bound {bound} ({:?})", r.mode);
            }
            out.push(r);
        }
        out
    }

    #[test]
    fn a_still_tracker_keeps_the_origin() {
        let mut f = PoseFusion::new(FusionConfig::default(), true);
        let out = run(&mut f, 0.0, 2.0, &|t| Some(sample(TrackingStatus::Tracking, Some(DVec3::new(0.3, -0.1, 0.2)), DVec3::ZERO, t)));
        // The first tracked position becomes the origin.
        assert!(out.iter().all(|o| o.position.length() < 1e-12));
        assert_eq!(out.last().unwrap().mode, PositionMode::Tracking);
        assert_eq!(f.stats().anchors, 1);
    }

    #[test]
    fn initialising_holds_the_origin_and_then_follows_motion() {
        let mut f = PoseFusion::new(FusionConfig::default(), true);
        let script = |t: f64| {
            if t < 1.0 {
                Some(sample(TrackingStatus::Initialising, None, DVec3::ZERO, t))
            } else {
                // Walking along -Z at 0.5 m/s from (0.02, 0, 0).
                let p = DVec3::new(0.02, 0.0, -0.5 * (t - 1.0));
                Some(sample(TrackingStatus::Tracking, Some(p), DVec3::new(0.0, 0.0, -0.5), t))
            }
        };
        let out = run(&mut f, 0.0, 3.0, &script);
        assert!(out.iter().take(89).all(|o| o.mode == PositionMode::Initialising && o.position == DVec3::ZERO));
        let last = out.last().unwrap();
        let t_last = (out.len() - 1) as f64 * DT;
        // Moved from the origin by the tracked motion, predicted ahead.
        let expected = DVec3::new(0.0, 0.0, -0.5 * (t_last - 1.0 + HORIZON));
        assert!((last.position - expected).length() < 0.01, "{} vs {expected}", last.position);
    }

    #[test]
    fn a_correction_step_is_fed_in_at_a_bounded_rate() {
        let c = FusionConfig::default();
        let mut f = PoseFusion::new(c, true);
        // Still; at 1 s the tracker corrects itself by 5 cm.
        let script = |t: f64| {
            let p = if t < 1.0 { DVec3::ZERO } else { DVec3::new(0.05, 0.0, 0.0) };
            Some(sample(TrackingStatus::Tracking, Some(p), DVec3::ZERO, t))
        };
        let out = run(&mut f, 0.0, 6.0, &script);
        let max_step = out.windows(2).map(|w| (w[1].position - w[0].position).length()).fold(0.0, f64::max);
        assert!(max_step <= c.correction_speed * DT + 1e-9, "{max_step}");
        // ... and arrives.
        assert!((out.last().unwrap().position - DVec3::new(0.05, 0.0, 0.0)).length() < 1e-3);
        assert!(f.stats().max_correction_step <= c.correction_speed * DT + 1e-9);
    }

    #[test]
    fn a_huge_correction_is_absorbed_not_shown() {
        let mut f = PoseFusion::new(FusionConfig::default(), true);
        let script = |t: f64| {
            let p = if t < 1.0 { DVec3::ZERO } else { DVec3::new(0.0, 0.0, 0.8) };
            Some(sample(TrackingStatus::Tracking, Some(p), DVec3::ZERO, t))
        };
        let out = run(&mut f, 0.0, 3.0, &script);
        assert!(out.iter().all(|o| o.position.length() < 1e-9));
        assert_eq!(f.stats().absorbed, 1);
        assert!((f.stats().largest_absorbed - 0.8).abs() < 1e-9);
    }

    #[test]
    fn a_dropout_freezes_without_a_jump_and_continues_from_the_frozen_place() {
        let c = FusionConfig::default();
        let mut f = PoseFusion::new(c, true);
        // Walking +X at 1 m/s; lost from 1 s to 2 s; the tracker comes back
        // somewhere else (re-initialised at its last good position).
        let script = |t: f64| {
            if (1.0..2.0).contains(&t) {
                let mut s = sample(TrackingStatus::Lost, None, DVec3::new(1.0, 0.0, 0.0), t);
                s.resets = 1;
                Some(s)
            } else {
                let mut s = sample(TrackingStatus::Tracking, Some(DVec3::new(t, 0.0, 0.0)), DVec3::new(1.0, 0.0, 0.0), t);
                if t >= 2.0 {
                    s.resets = 1;
                    s.position = Some(DVec3::new(1.0 + (t - 2.0), 0.0, 0.0));
                }
                Some(s)
            }
        };
        let out = run(&mut f, 0.0, 3.0, &script);
        let at = |t: f64| &out[(t / DT).round() as usize];
        assert_eq!(at(1.5).mode, PositionMode::Lost);
        // Frozen: after the fade, it stays.
        let frozen = at(1.5).position;
        assert!((at(1.95).position - frozen).length() < 1e-3);
        // The fade added at most v * tau beyond the last tracked place.
        assert!(frozen.x - at(0.99).current.x <= 1.0 * c.fade_time_constant + 0.02, "{frozen}");
        // Then it continues from the frozen place with the walk.
        let resumed = at(2.5).current;
        assert!((resumed.x - (frozen.x + 0.5)).abs() < 0.02, "{resumed} from {frozen}");
        assert_eq!(f.stats().losses, 1);
        assert_eq!(f.stats().anchors, 2);
    }

    #[test]
    fn a_reinitialisation_while_followed_does_not_jump() {
        let mut f = PoseFusion::new(FusionConfig::default(), true);
        // The tracker restarts at 1 s with its origin 0.4 m away (no lost
        // state seen in between, e.g. a missed frame).
        let script = |t: f64| {
            let mut s = sample(TrackingStatus::Tracking, Some(DVec3::ZERO), DVec3::ZERO, t);
            if t >= 1.0 {
                s.resets = 1;
                s.position = Some(DVec3::new(-0.4, 0.1, 0.0));
            }
            Some(s)
        };
        let out = run(&mut f, 0.0, 2.0, &script);
        assert!(out.iter().all(|o| o.position.length() < 1e-9));
        assert_eq!(f.stats().anchors, 2);
    }

    #[test]
    fn stale_output_counts_as_lost() {
        let mut f = PoseFusion::new(FusionConfig::default(), true);
        // The tracker's output stops advancing at 1 s (its thread stalled).
        let script = |t: f64| {
            let tt = t.min(1.0);
            Some(sample(TrackingStatus::Tracking, Some(DVec3::new(0.0, 0.0, -0.3 * tt)), DVec3::new(0.0, 0.0, -0.3), tt))
        };
        let out = run(&mut f, 0.0, 2.0, &script);
        assert_eq!(out.last().unwrap().mode, PositionMode::Lost);
        assert_eq!(out[80].mode, PositionMode::Tracking);
        assert_eq!(out[100].mode, PositionMode::Lost);
    }

    #[test]
    fn degraded_keeps_following_while_a_position_is_given() {
        let mut f = PoseFusion::new(FusionConfig::default(), true);
        let script = |t: f64| {
            let status = if t < 1.0 { TrackingStatus::Tracking } else if t < 1.8 { TrackingStatus::Degraded } else { TrackingStatus::Lost };
            let position = (t < 1.8).then(|| DVec3::new(0.2 * t, 0.0, 0.0));
            let mut s = sample(status, position, DVec3::new(0.2, 0.0, 0.0), t);
            s.resets = u32::from(t >= 1.8);
            Some(s)
        };
        let out = run(&mut f, 0.0, 2.5, &script);
        let at = |t: f64| &out[(t / DT).round() as usize];
        assert_eq!(at(1.5).mode, PositionMode::Degraded);
        assert!((at(1.5).current.x - 0.3).abs() < 0.01);
        assert_eq!(at(2.2).mode, PositionMode::Lost);
    }

    #[test]
    fn tracker_motion_is_turned_into_the_render_world() {
        let mut f = PoseFusion::new(FusionConfig::default(), true);
        // The tracker's world is turned 90 degrees about +Y against the
        // render world (the head faces the same way in both): a walk along
        // the tracker's -X is a walk along the render world's +Z.
        let turn = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        let script = |t: f64| {
            let mut s = sample(TrackingStatus::Tracking, Some(DVec3::new(-0.5 * t, 0.0, 0.0)), DVec3::new(-0.5, 0.0, 0.0), t);
            // Render orientation identity; tracker orientation turned by the
            // inverse, so render = turn * tracker.
            s.orientation = Some(turn.inverse());
            s.reference_orientation = Some(DQuat::IDENTITY);
            Some(s)
        };
        let out = run(&mut f, 0.0, 2.0, &script);
        let last = out.last().unwrap();
        // (-1, 0, 0) turned by +90 degrees about Y is (0, 0, 1).
        let expected = turn * DVec3::new(-1.0, 0.0, 0.0);
        assert!((last.current.normalize() - expected).length() < 1e-6, "{}", last.current);
        assert!((last.heading.unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    }

    #[test]
    fn heading_drift_is_followed_slowly_without_steps() {
        let c = FusionConfig::default();
        let mut f = PoseFusion::new(c, true);
        // Standing 1 m from the tracker's origin; the tracker's heading
        // drifts by 5 degrees over two seconds.
        let script = |t: f64| {
            let drift = (5.0f64).to_radians() * (t / 2.0).min(1.0);
            let mut s = sample(TrackingStatus::Tracking, Some(DVec3::new(1.0, 0.0, 0.0)), DVec3::ZERO, t);
            s.orientation = Some(DQuat::from_rotation_y(-drift));
            Some(s)
        };
        let _ = run(&mut f, 0.0, 4.0, &script);
        assert!(f.stats().max_correction_step <= c.correction_speed * DT + 1e-9);
    }

    #[test]
    fn recentre_moves_the_origin_here() {
        let mut f = PoseFusion::new(FusionConfig::default(), true);
        let script = |t: f64| Some(sample(TrackingStatus::Tracking, Some(DVec3::new(0.3 * t, 0.0, 0.0)), DVec3::new(0.3, 0.0, 0.0), t));
        let mut out = run(&mut f, 0.0, 1.0, &script);
        assert!(out.last().unwrap().current.x > 0.25);
        f.request_recentre();
        out = run(&mut f, 1.0, 1.0, &script);
        assert!(out[0].current.length() < 1e-9);
        assert!((out.last().unwrap().current.x - 0.3 * (1.0 - DT)).abs() < 0.01);
        assert_eq!(f.stats().recentres, 1);
    }

    #[test]
    fn off_stays_at_the_origin() {
        let mut f = PoseFusion::new(FusionConfig::default(), false);
        let out = run(&mut f, 0.0, 1.0, &|t| Some(sample(TrackingStatus::Tracking, Some(DVec3::ONE), DVec3::ONE, t)));
        assert!(out.iter().all(|o| o.mode == PositionMode::Off && o.position == DVec3::ZERO));
    }

    #[test]
    fn random_tracker_noise_and_dropouts_never_exceed_the_bound() {
        // Jittery positions, velocity jumps, statuses flipping, resets.
        let mut state = 12345u64;
        let mut rnd = move || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((state >> 11) as f64 / (1u64 << 53) as f64) - 0.5
        };
        let mut script: Vec<TrackerSample> = Vec::new();
        let mut resets = 0;
        for k in 0..1800 {
            let t = k as f64 * DT;
            let status = match (k / 120) % 5 {
                0..=2 => TrackingStatus::Tracking,
                3 => TrackingStatus::Degraded,
                _ => TrackingStatus::Lost,
            };
            if k % 600 == 599 {
                resets += 1;
            }
            let p = DVec3::new((t * 0.7).sin(), 0.1 * (t * 1.3).cos(), (t * 0.4).cos()) + DVec3::new(rnd(), rnd(), rnd()) * 0.04;
            let v = DVec3::new(0.7 * (t * 0.7).cos(), 0.0, -0.4 * (t * 0.4).sin()) + DVec3::new(rnd(), rnd(), rnd()) * 0.2;
            let mut s = sample(status, (status != TrackingStatus::Lost).then_some(p), v, t - 0.004);
            s.resets = resets;
            s.orientation = Some(DQuat::from_rotation_y(0.01 * rnd()));
            script.push(s);
        }
        let mut f = PoseFusion::new(FusionConfig::default(), true);
        let out = run(&mut f, 0.0, 1800.0 * DT, &|t| script.get((t / DT).round() as usize).copied());
        assert_eq!(out.len(), 1800);
        assert!(f.stats().losses >= 3);
    }
}
