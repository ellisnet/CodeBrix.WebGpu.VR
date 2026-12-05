//! Binaural spatialisation for headphones with a simple, parametric head
//! model (no measured head-related transfer functions).
//!
//! For each positional source, in head coordinates (+X right, +Y up, -Z
//! forward):
//!
//! * **Interaural time difference**: Woodworth's spherical-head formula
//!   `ITD = (a / c) (psi + sin psi)`, with `psi` the lateral angle (angle off
//!   the median plane), head radius `a` = 8.75 cm and speed of sound `c` =
//!   343 m/s: up to 0.66 ms (31.5 samples at 48 kHz) for a source at the
//!   side. Applied as a fractional delay (cubic interpolation) per ear.
//! * **Head shadow** (the frequency-dependent interaural level difference):
//!   the one-pole, one-zero filter of C. P. Brown and R. O. Duda ("A
//!   structural model for binaural sound synthesis", IEEE Transactions on
//!   Speech and Audio Processing 6(5), 1998) per ear, with their
//!   `alpha(theta)` (alpha_min 0.1, theta_min 150 degrees): up to +6 dB at high
//!   frequencies for the ear facing the source, down to -20 dB for the far
//!   ear, no difference at low frequencies (as with a real head).
//! * **Distance**: the inverse distance law (6 dB per doubling) from 0.5 m
//!   to 12 m, then 3 dB per doubling (so that animals stay faintly audible at
//!   30 to 40 m), fading to silence between 70 and 80 m. Computed per ear,
//!   which adds the near-field level difference for very close sources.
//! * **Air absorption**: a gentle low-pass whose corner falls from 20 kHz
//!   near the head to about 6 kHz at 40 m (never below 2.5 kHz).
//! * **Front/back and up/down colouring** (generic, not individual): sources
//!   in front get a small presence lift around 3.5 kHz, sources behind a lift
//!   around 1.1 kHz, sources above a lift around 7.5 kHz (after J. Blauert's
//!   "directional bands", "Spatial Hearing", MIT Press), and a pinna-like
//!   comb notch moves from about 6 kHz (below) to 10 kHz (above), after the
//!   structure of Brown and Duda's pinna model (the coefficients are this
//!   project's own).
//! * **Rear cue** ([`RearCue`]), as games commonly add it: sources behind
//!   the listener are made clearly duller (a high shelf from about 2 kHz,
//!   8 dB down by default directly behind) and a little quieter (2 dB by
//!   default). The amount follows [`rear_weight`]: nothing anywhere in the
//!   front half, rising smoothly from the sides (no step or kink at 90
//!   degrees) to the full amount straight behind. It is the same in both
//!   ears, so the left/right cues are untouched.
//! * **Reverberation send**: falls more slowly with distance than the direct
//!   sound, so the ratio of direct to reverberant sound is a distance cue.
//!
//! All parameters are recomputed every 32 samples, follow their targets with
//! an 8 ms exponential smoothing, and gains and delays are interpolated
//! linearly per sample: turning the head or moving a source never clicks.
//!
//! What this can and cannot convey: left/right direction is conveyed
//! robustly (time and level differences are the strongest cues and are
//! modelled physically). Distance is conveyed by loudness, air absorption
//! and the direct-to-reverberant ratio. Front/back and elevation depend in
//! real life mostly on the listener's own outer ears; the colouring here is
//! a generic hint that many listeners will not hear as "behind" or "above"
//! on its own. With head tracking, though, front/back confusion resolves
//! itself as soon as the player turns their head: a sound in front moves the
//! other way than one behind. Elevation will remain vague.

use std::f32::consts::PI;

use glam::Vec3;

use crate::api::SR;
use crate::dsp::{Biquad, BiquadKind, DelayLine, FirstOrder, OnePoleLp};

/// Head radius used by the model, in metres.
pub const HEAD_RADIUS_M: f32 = 0.0875;
/// Speed of sound used by the model, in metres per second.
pub const SPEED_OF_SOUND: f32 = 343.0;
/// Distance at which the distance gain is 1 (0 dB).
pub const REFERENCE_DISTANCE_M: f32 = 1.0;
/// Closest distance the distance law honours (closer sources are not louder).
pub const MIN_DISTANCE_M: f32 = 0.5;
/// Distance where the roll-off changes from 6 to 3 dB per doubling.
pub const KNEE_DISTANCE_M: f32 = 12.0;
/// Sources further away than this are silent.
pub const MAX_DISTANCE_M: f32 = 80.0;

/// Samples processed per parameter update.
pub(crate) const SUB_BLOCK: usize = 32;
/// Fixed part of each ear's delay, in samples, so that both ears can be
/// delayed or advanced relative to it (by up to half the largest interaural
/// difference, about 16 samples).
const BASE_DELAY: f32 = 20.0;
/// Smoothing time of all spatial parameters.
const SMOOTH_S: f32 = 0.008;

/// Woodworth's interaural time difference in seconds for a lateral angle
/// `psi` in radians (positive: source on the right, the left ear hears it
/// later).
pub fn woodworth_itd(psi: f32) -> f32 {
    HEAD_RADIUS_M / SPEED_OF_SOUND * (psi + psi.sin())
}

/// The distance gain (linear) at `distance` metres from an ear.
pub fn distance_gain(distance: f32) -> f32 {
    let d = distance.max(MIN_DISTANCE_M);
    let g = if d <= KNEE_DISTANCE_M {
        REFERENCE_DISTANCE_M / d
    } else {
        REFERENCE_DISTANCE_M / KNEE_DISTANCE_M * (KNEE_DISTANCE_M / d).sqrt()
    };
    let fade_start = MAX_DISTANCE_M - 10.0;
    if d > fade_start {
        g * (1.0 - (d - fade_start) / 10.0).clamp(0.0, 1.0)
    } else {
        g
    }
}

/// Brown and Duda's head-shadow parameter for an angle `theta` (radians)
/// between the source direction and the ear's axis: 2 facing the ear, 0.1
/// at 150 degrees.
pub fn shadow_alpha(theta: f32) -> f32 {
    const ALPHA_MIN: f32 = 0.1;
    const THETA_MIN: f32 = 150.0 / 180.0 * PI;
    (1.0 + ALPHA_MIN / 2.0) + (1.0 - ALPHA_MIN / 2.0) * (theta / THETA_MIN * PI).cos()
}

/// How strongly the rear cue applies for a source whose direction has
/// `forward` as its component along the facing direction (1 straight
/// ahead, 0 at the sides, -1 straight behind): 0 in the whole front half,
/// then `b^1.5` with `b = -forward`, which starts from the sides with zero
/// slope (no kink) and reaches 1 straight behind. At 120 degrees from the
/// front it is 0.35, at 150 degrees 0.81.
pub fn rear_weight(forward: f32) -> f32 {
    let b = (-forward).clamp(0.0, 1.0);
    b * b.sqrt()
}

/// The rear cue: how much duller and quieter a source straight behind the
/// listener is than the same source in front (see [`rear_weight`] for the
/// directions in between).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RearCue {
    /// Cut of the high frequencies directly behind, in decibels (a high
    /// shelf whose corner is at 2 kHz; the full cut is reached from about
    /// 5 kHz up). 0 disables it.
    pub high_cut_db: f32,
    /// Level drop of the whole sound directly behind, in decibels.
    pub level_db: f32,
}

impl RearCue {
    /// No rear cue (only the gentle generic colouring).
    pub const OFF: RearCue = RearCue {
        high_cut_db: 0.0,
        level_db: 0.0,
    };

    /// The default: 8 dB high cut and 2 dB level drop straight behind,
    /// which makes a broadband source behind about 10 dB duller (5-12 kHz)
    /// and 4 dB quieter than in front. Chosen as the strongest setting that
    /// keeps every animal, straight behind at 35 m, at least 3 dB above the
    /// forest ambience in its own main band (12 dB would push the bunny and
    /// the beaver below it; see the crate's verification tests).
    pub const DEFAULT: RearCue = RearCue {
        high_cut_db: 8.0,
        level_db: 2.0,
    };
}

impl Default for RearCue {
    fn default() -> Self {
        RearCue::DEFAULT
    }
}

/// Corner frequency of the air-absorption low-pass at `distance` metres.
pub fn air_cutoff_hz(distance: f32) -> f32 {
    (20_000.0 * (-distance.max(0.0) / 35.0).exp()).max(2_500.0)
}

/// The (target) parameters of one source for one sub-block.
#[derive(Debug, Clone, Copy, Default)]
struct Params {
    gain_l: f32,
    gain_r: f32,
    delay_l: f32,
    delay_r: f32,
    alpha_l: f32,
    alpha_r: f32,
    air_hz: f32,
    front: f32,
    back: f32,
    rear_cut_db: f32,
    up: f32,
    notch_delay: f32,
    send: f32,
}

impl Params {
    fn from_relative(rel: Vec3, rear: RearCue) -> Params {
        let d = rel.length().max(0.05);
        let u = rel / d;
        let psi = u.x.clamp(-1.0, 1.0).asin();
        let itd = woodworth_itd(psi) * SR;
        let ear = Vec3::new(HEAD_RADIUS_M, 0.0, 0.0);
        let d_r = (rel - ear).length();
        let d_l = (rel + ear).length();
        let theta_r = u.x.clamp(-1.0, 1.0).acos();
        let theta_l = (-u.x).clamp(-1.0, 1.0).acos();
        let forward = -u.z;
        // First pinna notch from about 6 kHz (45 degrees below) to 10 kHz
        // (60 degrees above).
        let elev = u.y.clamp(-1.0, 1.0).asin();
        let notch_hz = 7_600.0 + 2_400.0 * (elev / (PI / 3.0)).clamp(-1.0, 1.0);
        let w = rear_weight(forward);
        let rear_gain = crate::dsp::db_to_gain(-rear.level_db * w);
        Params {
            gain_l: distance_gain(d_l) * rear_gain,
            gain_r: distance_gain(d_r) * rear_gain,
            delay_l: BASE_DELAY + itd * 0.5,
            delay_r: BASE_DELAY - itd * 0.5,
            alpha_l: shadow_alpha(theta_l),
            alpha_r: shadow_alpha(theta_r),
            air_hz: air_cutoff_hz(d),
            front: forward.max(0.0),
            back: (-forward).max(0.0),
            rear_cut_db: rear.high_cut_db * w,
            up: u.y.max(0.0),
            notch_delay: SR / (2.0 * notch_hz),
            send: distance_gain(d).sqrt(),
        }
    }

    fn approach(&mut self, t: &Params, k: f32) {
        macro_rules! step {
            ($($f:ident),*) => { $( self.$f += (t.$f - self.$f) * k; )* };
        }
        step!(
            gain_l,
            gain_r,
            delay_l,
            delay_r,
            alpha_l,
            alpha_r,
            air_hz,
            front,
            back,
            rear_cut_db,
            up,
            notch_delay,
            send
        );
    }
}

/// Feed-forward coefficients (b0, b1) of Brown and Duda's head-shadow
/// filter `H(s) = (alpha s + 2 w0) / (s + 2 w0)`, `w0 = c / a`, by the
/// bilinear transform. They are linear in `alpha`, so interpolating them
/// is interpolating `alpha`; the feedback coefficient does not depend on
/// `alpha` ([`shadow_feedback`]).
fn shadow_coefficients(alpha: f32) -> (f32, f32) {
    let w2 = 2.0 * SPEED_OF_SOUND / HEAD_RADIUS_M;
    let k = 2.0 * SR;
    let norm = 1.0 / (w2 + k);
    ((w2 + alpha * k) * norm, (w2 - alpha * k) * norm)
}

/// The feedback coefficient of the head-shadow filter.
fn shadow_feedback() -> f32 {
    let w2 = 2.0 * SPEED_OF_SOUND / HEAD_RADIUS_M;
    let k = 2.0 * SR;
    (w2 - k) / (w2 + k)
}

/// Coefficients of the four colouring filters for (front weight, back
/// weight, rear high cut in dB, up weight).
fn eq_coefficients(w: [f32; 4]) -> [[f32; 5]; 4] {
    [
        Biquad::new(BiquadKind::Peak(2.5 * w[0]), 3_500.0, 1.2).coefficients(),
        Biquad::new(BiquadKind::Peak(2.0 * w[1]), 1_100.0, 1.0).coefficients(),
        Biquad::new(BiquadKind::HighShelf(-w[2]), 2_000.0, 0.7).coefficients(),
        Biquad::new(BiquadKind::Peak(4.0 * w[3]), 7_500.0, 1.5).coefficients(),
    ]
}

/// The per-source spatial processor.
#[derive(Debug, Clone)]
pub(crate) struct Spatializer {
    cur: Params,
    started: bool,
    air: OnePoleLp,
    /// The four colouring filters: front lift, back lift, rear high cut,
    /// up lift.
    eq: [Biquad; 4],
    /// Their coefficients at the start and end of the current sub-block.
    eq_from: [[f32; 5]; 4],
    eq_to: [[f32; 5]; 4],
    eq_state: [f32; 4],
    pinna: DelayLine,
    delay: DelayLine,
    shadow_l: FirstOrder,
    shadow_r: FirstOrder,
}

impl Spatializer {
    /// A processor with its delay lines allocated (64 samples for the
    /// interaural delay, 16 for the pinna notch), ready for a source.
    pub fn new() -> Spatializer {
        let mut s = Spatializer {
            cur: Params::default(),
            started: false,
            air: OnePoleLp::default(),
            eq: [Biquad::default(); 4],
            eq_from: [[0.0; 5]; 4],
            eq_to: [[0.0; 5]; 4],
            eq_state: [f32::NAN; 4],
            pinna: DelayLine::new(16),
            delay: DelayLine::new(64),
            shadow_l: FirstOrder::default(),
            shadow_r: FirstOrder::default(),
        };
        s.reset();
        s
    }

    /// Prepares the processor for a new source (no allocation).
    pub fn reset(&mut self) {
        self.cur = Params::default();
        self.started = false;
        self.air = OnePoleLp::new(20_000.0);
        self.eq = [Biquad::default(); 4];
        self.eq_from = eq_coefficients([0.0; 4]);
        self.eq_to = self.eq_from;
        self.eq_state = [f32::NAN; 4];
        self.pinna.clear();
        self.delay.clear();
        let mut shadow = FirstOrder::default();
        shadow.a1 = shadow_feedback();
        self.shadow_l = shadow;
        self.shadow_r = shadow;
    }

    /// Spatialises `input` (at most [`SUB_BLOCK`] samples) for a source at
    /// `rel` (head coordinates) with the rear cue `rear`, and adds it to
    /// `out_l`, `out_r`; adds the reverberation send to `send`.
    pub fn process(
        &mut self,
        input: &[f32],
        rel: Vec3,
        rear: RearCue,
        out_l: &mut [f32],
        out_r: &mut [f32],
        send: &mut [f32],
    ) {
        let n = input.len();
        debug_assert!(n <= SUB_BLOCK);
        let target = Params::from_relative(rel, rear);
        let prev = self.cur;
        if self.started {
            let k = 1.0 - (-(n as f32) / (SMOOTH_S * SR)).exp();
            self.cur.approach(&target, k);
        } else {
            self.cur = target;
            self.started = true;
        }
        let p0 = if prev.air_hz == 0.0 { self.cur } else { prev };
        let p1 = self.cur;

        // Filter coefficients at the end of this sub-block; all of them
        // (equaliser, air absorption, head shadow) are interpolated per
        // sample from their values at the start.
        let eq = [p1.front, p1.back, p1.rear_cut_db / 8.0, p1.up];
        self.eq_from = self.eq_to;
        if eq
            .iter()
            .zip(self.eq_state.iter())
            .any(|(a, b)| (a - b).abs() >= 1e-4 || b.is_nan())
        {
            self.eq_to = eq_coefficients([eq[0], eq[1], p1.rear_cut_db, eq[3]]);
            self.eq_state = eq;
        }
        let eq_moving = self.eq_from != self.eq_to;
        let (air0, air1) = (
            OnePoleLp::coefficient(p0.air_hz),
            OnePoleLp::coefficient(p1.air_hz),
        );
        let (sl0, sl1) = (
            shadow_coefficients(p0.alpha_l),
            shadow_coefficients(p1.alpha_l),
        );
        let (sr0, sr1) = (
            shadow_coefficients(p0.alpha_r),
            shadow_coefficients(p1.alpha_r),
        );

        const NOTCH_DEPTH: f32 = 0.35;
        let inv_n = 1.0 / n as f32;
        for i in 0..n {
            let t = (i + 1) as f32 * inv_n;
            let lerp = |a: f32, b: f32| a + (b - a) * t;
            self.air.a = lerp(air0, air1);
            let mut x = self.air.process(input[i]);
            for (k, f) in self.eq.iter_mut().enumerate() {
                if eq_moving || i == 0 {
                    let (a, b) = (&self.eq_from[k], &self.eq_to[k]);
                    f.set_coefficients(std::array::from_fn(|j| lerp(a[j], b[j])));
                }
                x = f.process(x);
            }
            self.pinna.push(x);
            let notched = (x + NOTCH_DEPTH * self.pinna.read(lerp(p0.notch_delay, p1.notch_delay)))
                * (1.0 / (1.0 + NOTCH_DEPTH));
            self.delay.push(notched);
            let l = self.delay.read(lerp(p0.delay_l, p1.delay_l));
            let r = self.delay.read(lerp(p0.delay_r, p1.delay_r));
            self.shadow_l.b0 = lerp(sl0.0, sl1.0);
            self.shadow_l.b1 = lerp(sl0.1, sl1.1);
            self.shadow_r.b0 = lerp(sr0.0, sr1.0);
            self.shadow_r.b1 = lerp(sr0.1, sr1.1);
            out_l[i] += self.shadow_l.process(l) * lerp(p0.gain_l, p1.gain_l);
            out_r[i] += self.shadow_r.process(r) * lerp(p0.gain_r, p1.gain_r);
            send[i] += x * lerp(p0.send, p1.send);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn itd_at_the_side_is_about_0_66_ms() {
        let itd = woodworth_itd(PI / 2.0);
        assert!((itd * 1000.0 - 0.656).abs() < 0.005, "{itd}");
    }

    #[test]
    fn distance_gain_is_monotonic_and_has_the_designed_levels() {
        let mut last = f32::INFINITY;
        for i in 1..800 {
            let d = i as f32 * 0.1;
            let g = distance_gain(d);
            assert!(g <= last + 1e-6);
            last = g;
        }
        let db = |d: f32| 20.0 * distance_gain(d).log10();
        assert!((db(1.0)).abs() < 0.01);
        assert!((db(12.0) + 21.58).abs() < 0.05);
        assert!((db(40.0) + 26.81).abs() < 0.1, "{}", db(40.0));
        assert_eq!(distance_gain(85.0), 0.0);
    }

    #[test]
    fn shadow_alpha_matches_brown_and_duda() {
        assert!((shadow_alpha(0.0) - 2.0).abs() < 1e-5);
        assert!((shadow_alpha(150f32.to_radians()) - 0.1).abs() < 1e-5);
    }
}
