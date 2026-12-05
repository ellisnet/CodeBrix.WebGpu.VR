//! The Avian's voice: wing-beat whooshes locked to the wing phase the
//! application supplies, and a shimmering presence so that the player can
//! hear where She is.
//!
//! * Whoosh: noise through a band-pass whose centre rises and falls with the
//!   stroke (about 500 Hz to 1.6 kHz on the downstroke, lower and softer on
//!   the upstroke), with a low "push" of air at the middle of the downstroke
//!   and a fine feather flutter.
//! * Shimmer: five high sine partials (E6, B6, E7, A7, C8) that each twinkle
//!   at their own slowly wandering level, plus a breath of high air noise;
//!   with a higher intensity (She hovers in front of the player) it becomes
//!   fuller and brighter, and two warm lower partials (E5, B5) join in.
//!
//! The wing phase runs on by itself between updates from the application and is
//! pulled smoothly towards each new value (a simple phase-locked loop), so
//! the whooshes stay in step with the animation without jumps.

use std::f32::consts::{PI, TAU};

use crate::api::SR;
use crate::dsp::{Biquad, BiquadKind, OnePoleHp, OnePoleLp, Rng, Smoothed};

/// The shimmer partials in hertz: E6, B6, E7, A7, C8 (equal temperament,
/// A4 = 440 Hz).
const SHIMMER: [f32; 5] = [1318.5, 1975.5, 2637.0, 3520.0, 4186.0];
/// The warm partials that join at higher intensity: E5, B5.
const WARM: [f32; 2] = [659.25, 987.77];
/// Beat rate before the application says anything.
const DEFAULT_RATE: f32 = 2.2;
/// How strongly the phase is pulled towards the application's phase (per second).
const PULL: f32 = 6.0;

/// The Avian emitter's voice (see the module documentation).
#[derive(Debug, Clone)]
pub(crate) struct AvianVoice {
    rng: Rng,
    phase: f32,
    target_phase: f32,
    rate: f32,
    intensity: Smoothed,
    whoosh_bp: Biquad,
    push_lp: OnePoleLp,
    flutter_lp: OnePoleLp,
    air_hp: OnePoleHp,
    air_hp2: OnePoleHp,
    partial_phase: [f32; 7],
    twinkle: [f32; 7],
    twinkle_target: [f32; 7],
    twinkle_count: [u32; 7],
    counter: u32,
}

impl AvianVoice {
    /// A voice flapping at the default 2.2 beats per second, intensity 0.3.
    pub fn new(seed: u64) -> AvianVoice {
        let mut rng = Rng::new(seed ^ 0xA71A);
        let mut partial_phase = [0.0; 7];
        for p in &mut partial_phase {
            *p = rng.unit();
        }
        AvianVoice {
            rng,
            phase: 0.0,
            target_phase: 0.0,
            rate: DEFAULT_RATE,
            intensity: Smoothed::new(0.3, 0.4),
            whoosh_bp: Biquad::new(BiquadKind::BandPass, 600.0, 1.3),
            push_lp: OnePoleLp::new(160.0),
            flutter_lp: OnePoleLp::new(35.0),
            air_hp: OnePoleHp::new(6_000.0),
            air_hp2: OnePoleHp::new(6_000.0),
            partial_phase,
            twinkle: [0.3; 7],
            twinkle_target: [0.3; 7],
            twinkle_count: [0; 7],
            counter: 0,
        }
    }

    /// The application's wing phase (cycles) and beat rate.
    pub fn set_wing(&mut self, phase: f32, rate: f32) {
        self.target_phase = phase;
        self.rate = rate;
    }

    /// The presence intensity, 0..1 (smoothed over about 0.4 s).
    pub fn set_intensity(&mut self, v: f32) {
        self.intensity.target = v;
    }

    /// Renders mono into `out` (overwriting).
    pub fn render(&mut self, out: &mut [f32]) {
        for o in out.iter_mut() {
            // Phase-locked loop: both the application's phase (extrapolated)
            // and ours run at its rate; ours is pulled towards it.
            self.target_phase = (self.target_phase + self.rate / SR).fract();
            let mut err = self.target_phase - self.phase;
            if err > 0.5 {
                err -= 1.0;
            } else if err < -0.5 {
                err += 1.0;
            }
            self.phase = (self.phase + (self.rate + PULL * err) / SR).rem_euclid(1.0);
            let intensity = self.intensity.next();

            // Whoosh.
            let p = self.phase;
            let (env, centre) = if p < 0.5 {
                let s = (PI * p / 0.5).sin();
                (s * s, 500.0 + 1_100.0 * s)
            } else {
                let s = (PI * (p - 0.5) / 0.5).sin();
                (0.3 * s * s, 380.0 + 450.0 * s)
            };
            if self.counter.is_multiple_of(16) {
                self.whoosh_bp.set(BiquadKind::BandPass, centre, 1.3);
            }
            let n = self.rng.bipolar();
            let flutter = 0.75 + 0.5 * self.flutter_lp.process(self.rng.bipolar()) * 4.0;
            let whoosh = self.whoosh_bp.process(n) * env * flutter;
            let push = self.push_lp.process(n) * env * env * 2.2;

            // Shimmer.
            let mut shimmer = 0.0;
            for k in 0..7 {
                if self.twinkle_count[k] == 0 {
                    let r = self.rng.unit();
                    self.twinkle_target[k] = r * r;
                    self.twinkle_count[k] = (self.rng.range(0.15, 0.7) * SR) as u32;
                }
                self.twinkle_count[k] -= 1;
                self.twinkle[k] += (self.twinkle_target[k] - self.twinkle[k]) * (6.0 / SR);
                let f = if k < 5 { SHIMMER[k] } else { WARM[k - 5] };
                self.partial_phase[k] = (self.partial_phase[k] + f / SR).fract();
                let level = if k < 5 {
                    (0.5 + 0.8 * intensity) / (1.0 + k as f32 * 0.35)
                } else {
                    (intensity - 0.4).max(0.0) * 1.4
                };
                shimmer += (TAU * self.partial_phase[k]).sin() * self.twinkle[k] * level;
            }
            let air = self
                .air_hp2
                .process(self.air_hp.process(self.rng.bipolar()));
            let shimmer = shimmer * 0.07 + air * (0.04 + 0.08 * intensity);

            *o = (whoosh * 0.55 + push * 0.6) * (0.8 + 0.3 * intensity) + shimmer;
            self.counter = self.counter.wrapping_add(1);
        }
    }

    /// The current (internal) wing phase, for tests.
    #[cfg(test)]
    pub fn phase(&self) -> f32 {
        self.phase
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_locks_to_the_games_phase() {
        let mut a = AvianVoice::new(1);
        a.set_wing(0.4, 3.0);
        let mut buf = vec![0.0; 48_000];
        a.render(&mut buf);
        // After one second at 3 beats/s the application's phase is back at 0.4.
        let e = (a.phase() - 0.4).abs();
        assert!(e.min(1.0 - e) < 0.01, "{}", a.phase());
    }

    #[test]
    fn whooshes_follow_the_downstroke() {
        let mut a = AvianVoice::new(2);
        a.set_wing(0.0, 2.0);
        a.set_intensity(0.0);
        let mut buf = vec![0.0; 48_000 * 3];
        a.render(&mut buf);
        // Energy in the middle of the downstroke (phase 0.2-0.3) against the
        // start of the upstroke (phase 0.5-0.6), over the last two beats.
        let beat = 24_000;
        let mut down = 0.0;
        let mut up = 0.0;
        for b in 4..6 {
            let s = b * beat;
            down += buf[s + beat / 5..s + 3 * beat / 10]
                .iter()
                .map(|x| x * x)
                .sum::<f32>();
            up += buf[s + beat / 2..s + 6 * beat / 10]
                .iter()
                .map(|x| x * x)
                .sum::<f32>();
        }
        assert!(down > 5.0 * up, "down {down} up {up}");
    }
}
