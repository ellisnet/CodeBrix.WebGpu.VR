//! Procedural sound generation. No recorded or downloaded audio is used
//! anywhere: every sound is computed from oscillators, noise, envelopes and
//! filters.
//!
//! The common building block is the [`Syllable`]: one short sound event
//! (a noise band, a voiced sound through formant filters, a thump, an FM
//! chirp, a bell, a pad note, a test tone). A [`Score`] is a list of
//! syllables with start times, and a [`Performer`] plays scores with a fixed
//! number of simultaneous syllables. Animal calls, the interface sounds and
//! the temple bells are all scores.

pub(crate) mod ambience;
pub(crate) mod animals;
pub(crate) mod avian;
pub(crate) mod oneshots;

use std::f32::consts::{PI, TAU};

use crate::api::SR;
use crate::dsp::{Biquad, BiquadKind, OnePoleLp, PinkFilter, Rng, Saw, env_ad, env_hump};

/// The kind of sound a syllable makes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) enum Kind {
    /// Band-pass filtered white noise; centre glides from `f0` to `f1`.
    #[default]
    NoiseBand,
    /// A band-limited sawtooth (glottal-like pulse source) at a pitch gliding
    /// from `f0` to `f1`, mixed with `noise`, through up to three parallel
    /// formant band-passes (`freqs`, `gains`, bandwidth from `q`).
    Voiced,
    /// A low sine whose pitch drops quickly from `f0` towards `f1`, with a
    /// short noise click at its start.
    Thump,
    /// FM: carrier gliding `f0` to `f1`, modulator at `freqs[0]` times the
    /// carrier, index `freqs[1]` decaying over the syllable.
    Chirp,
    /// A bell or pluck: up to four sine partials at `f0` times `freqs[k]`,
    /// amplitudes `gains[k]`, exponential decay times `decays[k]` seconds.
    Modal,
    /// A soft sustained note: two sines at `f0` and `f0 + f1` hertz (slow
    /// beating), with a hump envelope.
    Pad,
    /// A sine at `f0` with soft edges (test signal).
    Tone,
    /// Pink noise with soft edges (test signal).
    Pink,
}

/// One sound event of a score.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Syllable {
    /// What kind of sound it is (decides how the fields below are read).
    pub kind: Kind,
    /// Start time in seconds from the start of the score.
    pub start: f32,
    /// Length in seconds.
    pub dur: f32,
    /// Peak amplitude.
    pub amp: f32,
    /// Attack time in seconds.
    pub attack: f32,
    /// Decay time constant in seconds (large: sustained).
    pub decay: f32,
    /// Start frequency (pitch or filter centre), hertz.
    pub f0: f32,
    /// End frequency, hertz (meaning depends on the kind).
    pub f1: f32,
    /// Glide shape: 1 linear; larger values glide faster at first.
    pub glide: f32,
    /// Filter resonance.
    pub q: f32,
    /// Amplitude modulation rate, hertz (0: none).
    pub am_rate: f32,
    /// Amplitude modulation depth (0..1).
    pub am_depth: f32,
    /// Noise mix of voiced sounds (0..1).
    pub noise: f32,
    /// Random crackle (0..1): the amplitude jumps between random values
    /// every few milliseconds, as in rustling leaves or splashing water.
    pub crackle: f32,
    /// Vibrato depth, relative to the pitch (0.02 = 2 %).
    pub vib_depth: f32,
    /// Vibrato rate, hertz.
    pub vib_rate: f32,
    /// Formant frequencies or partial ratios.
    pub freqs: [f32; 4],
    /// Formant or partial gains.
    pub gains: [f32; 4],
    /// Partial decay times (Modal).
    pub decays: [f32; 4],
}

impl Default for Syllable {
    fn default() -> Self {
        Syllable {
            kind: Kind::NoiseBand,
            start: 0.0,
            dur: 0.1,
            amp: 0.5,
            attack: 0.005,
            decay: 10.0,
            f0: 1000.0,
            f1: 1000.0,
            glide: 1.0,
            q: 1.0,
            am_rate: 0.0,
            am_depth: 0.0,
            noise: 0.0,
            crackle: 0.0,
            vib_depth: 0.0,
            vib_rate: 0.0,
            freqs: [0.0; 4],
            gains: [0.0; 4],
            decays: [1.0; 4],
        }
    }
}

/// Maximum syllables in one score.
pub(crate) const MAX_SYLLABLES: usize = 32;

/// A list of syllables with start times.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Score {
    syl: [Syllable; MAX_SYLLABLES],
    len: usize,
}

impl Score {
    /// An empty score.
    pub fn new() -> Score {
        Score {
            syl: [Syllable::default(); MAX_SYLLABLES],
            len: 0,
        }
    }

    /// Adds a syllable (ignored when the score is full).
    pub fn push(&mut self, s: Syllable) {
        if self.len < MAX_SYLLABLES {
            self.syl[self.len] = s;
            self.len += 1;
        }
    }

    /// End time of the last syllable, seconds.
    pub fn length(&self) -> f32 {
        self.syl[..self.len]
            .iter()
            .map(|s| s.start + s.dur)
            .fold(0.0, f32::max)
    }

    /// Multiplies all frequencies (pitch, filter centres) by `ratio`.
    pub fn transpose(&mut self, ratio: f32) {
        for s in &mut self.syl[..self.len] {
            s.f0 *= ratio;
            if s.kind != Kind::Pad {
                s.f1 *= ratio;
            }
            if matches!(s.kind, Kind::Voiced | Kind::NoiseBand) {
                for f in &mut s.freqs {
                    *f *= ratio.sqrt();
                }
            }
        }
    }

    /// Multiplies all amplitudes by `g`.
    pub fn scale(&mut self, g: f32) {
        for s in &mut self.syl[..self.len] {
            s.amp *= g;
        }
    }

    /// Stretches all times by `k`.
    pub fn stretch(&mut self, k: f32) {
        for s in &mut self.syl[..self.len] {
            s.start *= k;
        }
    }
}

/// The running state of one syllable.
#[derive(Debug, Clone, Copy)]
struct Voice {
    s: Syllable,
    /// Samples since the start.
    n: u32,
    len: u32,
    saw: Saw,
    phases: [f32; 4],
    mod_phase: f32,
    bp: [Biquad; 3],
    click_hp: OnePoleLp,
    pink: PinkFilter,
    soft: OnePoleLp,
    crackle_val: f32,
    crackle_smooth: f32,
    active: bool,
}

impl Voice {
    fn idle() -> Voice {
        Voice {
            s: Syllable::default(),
            n: 0,
            len: 0,
            saw: Saw::default(),
            phases: [0.0; 4],
            mod_phase: 0.0,
            bp: [Biquad::default(); 3],
            click_hp: OnePoleLp::new(2_000.0),
            pink: PinkFilter::default(),
            soft: OnePoleLp::new(8_000.0),
            crackle_val: 1.0,
            crackle_smooth: 1.0,
            active: false,
        }
    }

    fn start(&mut self, s: Syllable, rng: &mut Rng) {
        *self = Voice::idle();
        self.s = s;
        self.len = (s.dur * SR) as u32;
        self.active = true;
        self.saw.phase = rng.unit();
        for p in &mut self.phases {
            *p = rng.unit();
        }
        self.update_filters(0.0);
        match s.kind {
            Kind::Voiced => self.soft.set_cutoff(6_500.0),
            Kind::NoiseBand => self.soft.set_cutoff(16_000.0),
            _ => self.soft.set_cutoff(18_000.0),
        }
    }

    fn glide_freq(&self, x: f32) -> f32 {
        let s = &self.s;
        let g = if s.glide == 1.0 {
            x
        } else {
            1.0 - (1.0 - x).powf(s.glide)
        };
        s.f0 * (s.f1 / s.f0).powf(g)
    }

    fn update_filters(&mut self, x: f32) {
        match self.s.kind {
            Kind::NoiseBand => {
                let f = self.glide_freq(x);
                self.bp[0].set(BiquadKind::BandPass, f, self.s.q);
            }
            Kind::Voiced => {
                for k in 0..3 {
                    let f = self.s.freqs[k];
                    if f > 0.0 {
                        self.bp[k].set(BiquadKind::BandPass, f, self.s.q);
                    }
                }
            }
            _ => {}
        }
    }

    /// The next sample; marks the voice inactive at its end.
    #[inline]
    fn next(&mut self, rng: &mut Rng) -> f32 {
        let s = self.s;
        let t = self.n as f32 / SR;
        let x = (self.n as f32 / self.len.max(1) as f32).min(1.0);
        if self.n.is_multiple_of(16) && matches!(s.kind, Kind::NoiseBand) {
            self.update_filters(x);
        }
        let y = match s.kind {
            Kind::NoiseBand => {
                self.bp[0].process(rng.bipolar()) * env_ad(t, s.attack, s.decay, s.dur)
            }
            Kind::Voiced => {
                let vib = 1.0 + s.vib_depth * (TAU * s.vib_rate * t).sin();
                let f = self.glide_freq(x) * vib;
                let src = self.saw.next(f) * (1.0 - s.noise) + rng.bipolar() * s.noise;
                let mut v = 0.0;
                for k in 0..3 {
                    if s.freqs[k] > 0.0 {
                        v += self.bp[k].process(src) * s.gains[k];
                    }
                }
                self.soft.process(v * 2.0) * env_ad(t, s.attack, s.decay, s.dur)
            }
            Kind::Thump => {
                let f = s.f1 + (s.f0 - s.f1) * (-t / 0.03).exp();
                self.phases[0] += f / SR;
                self.phases[0] -= self.phases[0].floor();
                let body = (TAU * self.phases[0]).sin();
                let w = rng.bipolar();
                let click = (w - self.click_hp.process(w)) * (-t / 0.004).exp() * 0.6;
                (body + click) * env_ad(t, s.attack, s.decay, s.dur)
            }
            Kind::Chirp => {
                let f = self.glide_freq(x);
                self.mod_phase += f * s.freqs[0] / SR;
                self.mod_phase -= self.mod_phase.floor();
                let index = s.freqs[1] * (1.0 - x);
                self.phases[0] += f / SR;
                self.phases[0] -= self.phases[0].floor();
                (TAU * self.phases[0] + index * (TAU * self.mod_phase).sin()).sin()
                    * env_ad(t, s.attack, s.decay, s.dur)
            }
            Kind::Modal => {
                let mut v = 0.0;
                for k in 0..4 {
                    if s.gains[k] != 0.0 {
                        self.phases[k] += s.f0 * s.freqs[k] / SR;
                        self.phases[k] -= self.phases[k].floor();
                        v += (TAU * self.phases[k]).sin() * s.gains[k] * (-t / s.decays[k]).exp();
                    }
                }
                let a = if t < s.attack {
                    0.5 - 0.5 * (PI * t / s.attack).cos()
                } else {
                    1.0
                };
                v * a * env_ad(t, 0.0001, 1e6, s.dur)
            }
            Kind::Pad => {
                let mut v = 0.0;
                for (k, f) in [s.f0, s.f0 + s.f1].into_iter().enumerate() {
                    self.phases[k] += f / SR;
                    self.phases[k] -= self.phases[k].floor();
                    v += (TAU * self.phases[k]).sin();
                }
                v * 0.5 * env_hump(t, s.attack, s.dur)
            }
            Kind::Tone => {
                self.phases[0] += s.f0 / SR;
                self.phases[0] -= self.phases[0].floor();
                (TAU * self.phases[0]).sin() * env_hump(t, s.attack, s.dur)
            }
            Kind::Pink => self.pink.process(rng.bipolar()) * env_hump(t, s.attack, s.dur),
        };
        let mut g = s.amp;
        if s.am_depth > 0.0 {
            let c = 0.5 + 0.5 * (TAU * s.am_rate * t).cos();
            g *= 1.0 - s.am_depth + s.am_depth * c * c;
        }
        if s.crackle > 0.0 {
            if self.n.is_multiple_of(144) {
                let r = rng.unit();
                self.crackle_val = r * r * 2.2;
            }
            self.crackle_smooth += (self.crackle_val - self.crackle_smooth) * 0.08;
            g *= 1.0 - s.crackle + s.crackle * self.crackle_smooth;
        }
        self.n += 1;
        if self.n >= self.len {
            self.active = false;
        }
        y * g
    }
}

/// Number of syllables a performer can play at once.
pub(crate) const POLYPHONY: usize = 12;

/// Plays scores: syllables start at their times and run concurrently.
#[derive(Debug, Clone)]
pub(crate) struct Performer {
    pending: Score,
    /// Sample (relative to the performer's clock) at which `pending` starts.
    pending_origin: u64,
    next_pending: usize,
    voices: [Voice; POLYPHONY],
    clock: u64,
    /// Random numbers for the syllables' noise, crackle and random details.
    pub rng: Rng,
}

impl Performer {
    /// An idle performer whose noise is seeded with `seed`.
    pub fn new(seed: u64) -> Performer {
        Performer {
            pending: Score::new(),
            pending_origin: 0,
            next_pending: 0,
            voices: [Voice::idle(); POLYPHONY],
            clock: 0,
            rng: Rng::new(seed),
        }
    }

    /// Starts playing `score` now (a score still pending is replaced; its
    /// sounding syllables continue).
    pub fn play(&mut self, mut score: Score) {
        // Sort by start time (insertion sort, at most 32 entries).
        let n = score.len;
        for i in 1..n {
            let mut j = i;
            while j > 0 && score.syl[j - 1].start > score.syl[j].start {
                score.syl.swap(j - 1, j);
                j -= 1;
            }
        }
        self.pending = score;
        self.pending_origin = self.clock;
        self.next_pending = 0;
    }

    /// Whether anything is sounding or still to come.
    pub fn busy(&self) -> bool {
        self.next_pending < self.pending.len || self.voices.iter().any(|v| v.active)
    }

    /// Renders and adds to `out` (mono).
    pub fn render_add(&mut self, out: &mut [f32]) {
        for o in out.iter_mut() {
            while self.next_pending < self.pending.len {
                let s = self.pending.syl[self.next_pending];
                let at = self.pending_origin + (s.start * SR) as u64;
                if at > self.clock {
                    break;
                }
                // A free voice, or else the oldest one.
                let slot = match self.voices.iter().position(|v| !v.active) {
                    Some(i) => i,
                    None => {
                        let mut oldest = 0;
                        for i in 1..POLYPHONY {
                            if self.voices[i].n > self.voices[oldest].n {
                                oldest = i;
                            }
                        }
                        oldest
                    }
                };
                self.voices[slot].start(s, &mut self.rng);
                self.next_pending += 1;
            }
            let mut acc = 0.0;
            for v in self.voices.iter_mut() {
                if v.active {
                    acc += v.next(&mut self.rng);
                }
            }
            *o += acc;
            self.clock += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn performer_plays_a_score_and_falls_silent() {
        let mut p = Performer::new(1);
        let mut sc = Score::new();
        sc.push(Syllable {
            kind: Kind::Tone,
            f0: 1000.0,
            dur: 0.05,
            attack: 0.01,
            amp: 0.5,
            ..Default::default()
        });
        sc.push(Syllable {
            kind: Kind::NoiseBand,
            start: 0.1,
            f0: 2000.0,
            f1: 2000.0,
            q: 2.0,
            dur: 0.05,
            ..Default::default()
        });
        p.play(sc);
        let mut out = vec![0.0; 9_600];
        p.render_add(&mut out);
        let e1: f32 = out[..2400].iter().map(|x| x * x).sum();
        let gap: f32 = out[2500..4700].iter().map(|x| x * x).sum();
        let e2: f32 = out[4800..7200].iter().map(|x| x * x).sum();
        assert!(e1 > 10.0 && e2 > 0.1 && gap < 1e-6, "{e1} {gap} {e2}");
        assert!(!p.busy());
    }
}
