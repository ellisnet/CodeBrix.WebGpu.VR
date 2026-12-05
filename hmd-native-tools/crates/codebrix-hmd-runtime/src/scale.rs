//! The render scale: fixed, or dynamic (the eye resolution follows the GPU time, so that
//! a heavy view costs sharpness instead of missed refreshes).
//!
//! # How the dynamic scale works
//!
//! The eye textures are made once, at the largest scale of the range; each frame renders
//! into the top-left part of them whose size is the current scale times the panel half
//! (the lens correction samples just that part), so changing the scale never makes a
//! texture on the frame path.
//!
//! [`ScaleController`] is fed the measured GPU time of each frame's eye rendering together
//! with the scale that frame was rendered at (the measurements arrive a few frames late)
//! and whether a refresh was missed. Each measurement is converted to "what it would cost
//! at the current scale" with a cost model in which [`FIXED_SHARE`] of the time does not
//! depend on the resolution (geometry) and the rest grows with the pixel count. From the
//! 90th percentile of the recent converted times it works out the scale that would cost the
//! target time, and moves towards it:
//!
//! * **down** when the recent times are above the target: by at most
//!   [`DOWN_PER_FRAME`] per frame (a few frames to react), at once by [`MISSED_DROP`] on a
//!   missed refresh;
//! * **up** only when the recent times have stayed below [`UP_BAND`] of the target for
//!   [`UP_AFTER`] frames, and then slowly: at most [`UP_PER_FRAME`] per frame;
//! * otherwise it holds. The gap between the two thresholds (hysteresis) keeps the
//!   resolution from rising and falling in turn (pumping), and the slow rise keeps a
//!   change from being seen.
//!
//! On the headset (`crate::live`) the GPU times are the display's timestamps around the
//! application's eye passes, read back a few frames late; a frame counts as missed when
//! its present interval was more than 1.5 refresh periods (not in the first 90 frames,
//! while the pipelines warm up); and while the loading display asks for it
//! (`LoadingDisplay::hold_scale`) neither measurements nor steps are taken, because frames
//! that draw only the loading field say nothing about the application's picture.
//!
//! The controller's constants below are CHOSEN and checked against synthetic GPU loads
//! (the tests at the end of this file); [`FIXED_SHARE`] in particular is an assumption
//! about typical scenes, not a measurement.

use std::collections::VecDeque;

/// The default range and target of the dynamic scale: from 0.7 to 1.4 times the panel
/// half (matching the panel's own resolution in the lens centre would take about 1.7 on
/// the Odyssey; see `codebrix_hmd_display::DisplayOptions::render_scale`), aiming at 4.6 ms
/// of GPU time for the eye rendering.
///
/// The range and the target are CHOSEN, not derived from a measurement: the target leaves
/// room in the 11.1 ms frame at 90 Hz for the lens correction and a margin. The lens
/// correction itself was MEASURED: 2.5 to 2.6 ms of GPU time per frame (mean 2.54 to
/// 2.55 ms, 99th percentile 2.61 to 2.65 ms; this runtime's GPU timestamps, summary
/// line "GPU lens correction") in play sessions on the development laptop's Intel UHD 770
/// at 2880 x 1600 and 90 Hz (an earlier measurement with the demo gave about 2.4 ms). With
/// these defaults six logged play sessions of a forest game (70 s to 14 minutes each) ran
/// at mean render scales of 0.76 to 0.81 and missed 0 to 380 refreshes each (at most about
/// 0.6 % of the frames). A different GPU, or a headset with another panel and lenses, will
/// want another target and range.
pub const DEFAULT_DYNAMIC: DynamicScale = DynamicScale { min: 0.7, max: 1.4, start: 1.0, target_ms: 4.6 };
/// The share of a frame's GPU time assumed not to depend on the resolution.
pub const FIXED_SHARE: f64 = 0.3;
/// The largest relative step down per frame.
pub const DOWN_PER_FRAME: f64 = 0.02;
/// The relative drop on a missed refresh.
pub const MISSED_DROP: f64 = 0.06;
/// The largest relative step up per frame.
pub const UP_PER_FRAME: f64 = 0.003;
/// The scale rises only while the recent times are below this share of the target.
pub const UP_BAND: f64 = 0.88;
/// ... for at least this many frames in a row.
pub const UP_AFTER: u32 = 45;
/// How many recent measurements are looked at.
pub const WINDOW: usize = 20;

/// The range and target of a dynamic render scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DynamicScale {
    /// The smallest scale.
    pub min: f32,
    /// The largest scale (the eye textures are made this size).
    pub max: f32,
    /// The scale of the first frame.
    pub start: f32,
    /// The GPU time of the eye rendering to hold, milliseconds.
    pub target_ms: f32,
}

/// How the eye resolution is chosen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RenderScale {
    /// Always this scale (eye texture size relative to the panel half).
    Fixed(f32),
    /// Following the GPU time (see the [module documentation](self)).
    Dynamic(DynamicScale),
}

impl RenderScale {
    /// The largest scale it may use (the size the eye textures are made).
    pub fn max(&self) -> f32 {
        match self {
            RenderScale::Fixed(s) => *s,
            RenderScale::Dynamic(d) => d.max,
        }
    }

    /// The scale of the first frame.
    pub fn start(&self) -> f32 {
        match self {
            RenderScale::Fixed(s) => *s,
            RenderScale::Dynamic(d) => d.start.clamp(d.min, d.max),
        }
    }

    /// A description for the start-up lines.
    pub fn describe(&self) -> String {
        match self {
            RenderScale::Fixed(s) => format!("fixed render scale {s:.2}"),
            RenderScale::Dynamic(d) => format!("dynamic render scale {:.2} to {:.2} (starting at {:.2}), holding {:.1} ms of GPU time for the eyes", d.min, d.max, d.start, d.target_ms),
        }
    }

    /// Parses a `--scale` value: a number (fixed) or `auto` (dynamic with `dynamic`'s range
    /// and target).
    pub fn parse(text: &str, dynamic: DynamicScale) -> Result<RenderScale, String> {
        if text == "auto" {
            return Ok(RenderScale::Dynamic(dynamic));
        }
        let s: f32 = text.parse().map_err(|_| format!("'{text}' is neither a render scale nor 'auto'"))?;
        if !crate::settings::valid_render_scale(s) {
            return Err(format!("render scale {s} is outside 0.5 to 2"));
        }
        Ok(RenderScale::Fixed(s))
    }
}

/// Turns measured GPU times into the render scale; see the [module documentation](self).
#[derive(Debug, Clone)]
pub struct ScaleController {
    mode: RenderScale,
    scale: f64,
    /// Recent measurements: (milliseconds, scale rendered at).
    recent: VecDeque<(f64, f64)>,
    calm_frames: u32,
    changes: u64,
    lowest: f64,
}

impl ScaleController {
    /// A controller for `mode`, at its start scale.
    pub fn new(mode: RenderScale) -> Self {
        let scale = f64::from(mode.start());
        Self { mode, scale, recent: VecDeque::with_capacity(WINDOW + 1), calm_frames: 0, changes: 0, lowest: scale }
    }

    /// The scale to render the next frame at.
    pub fn scale(&self) -> f32 {
        self.scale as f32
    }

    /// The mode it was made with.
    pub fn mode(&self) -> RenderScale {
        self.mode
    }

    /// The smallest scale it has used.
    pub fn lowest(&self) -> f32 {
        self.lowest as f32
    }

    /// How many frames changed the scale.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// The cost at `scale` of a frame that cost `ms` at `rendered_at`, by the cost model.
    fn convert(ms: f64, rendered_at: f64, scale: f64) -> f64 {
        let ratio = (scale / rendered_at.max(1e-3)).powi(2);
        ms * (FIXED_SHARE + (1.0 - FIXED_SHARE) * ratio)
    }

    /// The scale at which a frame that costs `ms` at `scale` would cost `target` ms.
    fn scale_for(ms: f64, scale: f64, target: f64) -> f64 {
        let pixels = ((target / ms.max(1e-3)) - FIXED_SHARE) / (1.0 - FIXED_SHARE);
        scale * pixels.max(0.01).sqrt()
    }

    /// A measurement: the GPU time `gpu_ms` of a frame rendered at `rendered_at`.
    pub fn measured(&mut self, gpu_ms: f64, rendered_at: f32) {
        if gpu_ms.is_finite() && gpu_ms > 0.0 {
            self.recent.push_back((gpu_ms, f64::from(rendered_at)));
            while self.recent.len() > WINDOW {
                self.recent.pop_front();
            }
        }
    }

    /// The recent cost at the current scale (90th percentile of the converted
    /// measurements), milliseconds; `None` before any measurement.
    pub fn recent_cost(&self) -> Option<f64> {
        if self.recent.is_empty() {
            return None;
        }
        let mut v: Vec<f64> = self.recent.iter().map(|(ms, at)| Self::convert(*ms, *at, self.scale)).collect();
        v.sort_by(f64::total_cmp);
        Some(v[((v.len() - 1) as f64 * 0.9).round() as usize])
    }

    /// Ends a frame (`missed`: the display missed a refresh with it) and works out the scale
    /// of the next one. Returns the new scale.
    pub fn end_frame(&mut self, missed: bool) -> f32 {
        let RenderScale::Dynamic(d) = self.mode else {
            return self.scale as f32;
        };
        let (min, max, target) = (f64::from(d.min), f64::from(d.max), f64::from(d.target_ms));
        let before = self.scale;
        if missed {
            self.scale *= 1.0 - MISSED_DROP;
            self.calm_frames = 0;
        } else if let Some(cost) = self.recent_cost() {
            if cost > target {
                let want = Self::scale_for(cost, self.scale, target);
                self.scale = want.max(self.scale * (1.0 - DOWN_PER_FRAME));
                self.calm_frames = 0;
            } else if cost < target * UP_BAND {
                self.calm_frames += 1;
                if self.calm_frames >= UP_AFTER {
                    let want = Self::scale_for(cost, self.scale, target * UP_BAND);
                    self.scale = want.min(self.scale * (1.0 + UP_PER_FRAME)).max(self.scale);
                }
            } else {
                self.calm_frames = 0;
            }
        }
        self.scale = self.scale.clamp(min, max);
        if (self.scale - before).abs() > 1e-6 {
            self.changes += 1;
        }
        self.lowest = self.lowest.min(self.scale);
        self.scale as f32
    }
}

/// The eye render size for `scale` of a panel half of `panel_eye` pixels, at most `texture`.
pub fn render_size(panel_eye: (u32, u32), scale: f32, texture: (u32, u32)) -> (u32, u32) {
    let side = |v: u32, limit: u32| ((v as f32 * scale).round() as u32).clamp(16, limit);
    (side(panel_eye.0, texture.0), side(panel_eye.1, texture.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic GPU: `fixed` ms plus `per_pixel` ms at scale 1 times the pixel count,
    /// plus `noise` (deterministic, up to that many ms).
    fn cost(scale: f32, fixed: f64, per_pixel: f64, frame: usize, noise: f64) -> f64 {
        let jitter = ((frame as f64 * 12.9898).sin() * 43758.5453).fract().abs() * noise;
        fixed + per_pixel * f64::from(scale).powi(2) + jitter
    }

    /// Runs `frames` frames with the measurements arriving `lag` frames late; `load` gives
    /// (fixed, per-pixel) cost per frame. Returns the scale of every frame.
    fn run(controller: &mut ScaleController, frames: usize, lag: usize, load: &dyn Fn(usize) -> (f64, f64)) -> Vec<f32> {
        let mut used = Vec::new();
        for f in 0..frames {
            used.push(controller.scale());
            if f >= lag {
                let (fixed, per_pixel) = load(f - lag);
                let at = used[f - lag];
                controller.measured(cost(at, fixed, per_pixel, f - lag, 0.3), at);
            }
            controller.end_frame(false);
        }
        used
    }

    fn dynamic() -> ScaleController {
        ScaleController::new(RenderScale::Dynamic(DEFAULT_DYNAMIC))
    }

    #[test]
    fn a_fixed_scale_never_changes() {
        let mut c = ScaleController::new(RenderScale::Fixed(1.2));
        let used = run(&mut c, 300, 3, &|_| (10.0, 10.0));
        assert!(used.iter().all(|s| *s == 1.2));
        assert_eq!(c.end_frame(true), 1.2);
    }

    #[test]
    fn a_heavy_scene_brings_the_scale_down_quickly_and_holds_it() {
        // 6 ms at scale 1 (1.6 fixed): about 0.79 holds 4.6 ms.
        let mut c = dynamic();
        let used = run(&mut c, 600, 3, &|_| (1.6, 4.4));
        let settled = used[60];
        assert!(settled < 0.85, "after 60 frames: {settled}");
        let tail = &used[200..];
        let (lo, hi) = tail.iter().fold((f32::MAX, f32::MIN), |(lo, hi), s| (lo.min(*s), hi.max(*s)));
        assert!(hi - lo < 0.03, "no pumping once settled: {lo}..{hi}");
        let cost_now = 1.6 + 4.4 * f64::from(hi).powi(2) + 0.3;
        assert!(cost_now <= 4.6 * 1.03, "{cost_now}");
    }

    #[test]
    fn a_light_scene_rises_slowly_to_the_top() {
        let mut c = dynamic();
        let used = run(&mut c, 900, 3, &|_| (0.6, 1.4));
        // No change for the first UP_AFTER frames, then at most UP_PER_FRAME a frame.
        assert!(used[..UP_AFTER as usize].iter().all(|s| *s == 1.0));
        for w in used.windows(2) {
            assert!(w[1] <= w[0] * (1.0 + UP_PER_FRAME as f32) + 1e-5, "{} -> {}", w[0], w[1]);
        }
        assert!((used[899] - 1.4).abs() < 1e-4, "{}", used[899]);
    }

    #[test]
    fn a_step_in_load_is_followed_without_oscillation() {
        // Light, then heavy (a demanding view), then light again.
        let mut c = dynamic();
        let load = |f: usize| if (300..900).contains(&f) { (1.5, 5.0) } else { (1.0, 2.0) };
        let used = run(&mut c, 1500, 3, &load);
        // Heavy: down within half a second, never under the minimum.
        assert!(used[345] < 0.8, "{}", used[345]);
        assert!(used.iter().all(|s| *s >= 0.7));
        assert!(used[899] > 0.71, "the heavy load settles above the minimum: {}", used[899]);
        // Count direction changes in the heavy stretch once settled: no pumping.
        let mut turns = 0;
        let mut last_dir = 0i32;
        for w in used[400..900].windows(2) {
            let dir = (w[1] - w[0]).partial_cmp(&0.0).map_or(0, |o| o as i32);
            if dir != 0 && last_dir != 0 && dir != last_dir {
                turns += 1;
            }
            if dir != 0 {
                last_dir = dir;
            }
        }
        assert!(turns <= 2, "{turns} reversals while the load was steady");
        // Light again: back up eventually.
        assert!(used[1499] > 1.0, "{}", used[1499]);
    }

    #[test]
    fn a_missed_refresh_drops_at_once() {
        let mut c = dynamic();
        let s = c.end_frame(true);
        assert!((f64::from(s) - (1.0 - MISSED_DROP)).abs() < 1e-6);
        assert!(c.lowest() < 1.0 && c.changes() == 1);
    }

    #[test]
    fn render_sizes_follow_the_scale_within_the_texture() {
        assert_eq!(render_size((1440, 1600), 1.0, (2016, 2240)), (1440, 1600));
        assert_eq!(render_size((1440, 1600), 0.7, (2016, 2240)), (1008, 1120));
        assert_eq!(render_size((1440, 1600), 1.5, (2016, 2240)), (2016, 2240));
        assert!(RenderScale::parse("auto", DEFAULT_DYNAMIC).unwrap() == RenderScale::Dynamic(DEFAULT_DYNAMIC));
        assert_eq!(RenderScale::parse("1.2", DEFAULT_DYNAMIC).unwrap(), RenderScale::Fixed(1.2));
        assert!(RenderScale::parse("3", DEFAULT_DYNAMIC).is_err());
    }
}
