//! Signal-processing building blocks: random numbers, filters, smoothing,
//! fractional delay. Everything here works on single samples or small
//! blocks, allocates nothing after construction and is free of locks, so it
//! can run on the audio thread.

use std::f32::consts::{PI, TAU};

use crate::api::SR;

/// Decibels to a linear gain factor.
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// A linear gain factor to decibels (-200 dB for silence).
pub fn gain_to_db(gain: f32) -> f32 {
    if gain <= 1e-10 {
        -200.0
    } else {
        20.0 * gain.log10()
    }
}

/// A tiny constant (-400 dB) added to the input of every recursive filter,
/// so that their states never decay into subnormal numbers, which the
/// processor handles a hundred times more slowly. It is far below anything
/// audible or measurable in 32-bit output.
pub const DENORMAL_GUARD: f32 = 1e-20;

/// The frequency ratio of a pitch change in semitones.
pub fn semitones(st: f32) -> f32 {
    2f32.powf(st / 12.0)
}

/// SplitMix64 pseudo-random numbers (constants as published by Sebastiano
/// Vigna). Small, fast and good enough for audio noise and timing.
#[derive(Debug, Clone, Copy)]
pub struct Rng {
    state: u64,
}

impl Rng {
    /// A generator from a seed.
    pub fn new(seed: u64) -> Rng {
        Rng {
            state: seed ^ 0x9E37_79B9_7F4A_7C15,
        }
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 * (1.0 / (1u64 << 24) as f32)
    }

    /// Uniform in [-1, 1).
    pub fn bipolar(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }

    /// Uniform in [lo, hi).
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    /// True with probability `p`.
    pub fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }

    /// An integer in lo..=hi.
    pub fn int(&mut self, lo: u32, hi: u32) -> u32 {
        lo + (self.next_u64() % u64::from(hi - lo + 1)) as u32
    }
}

/// White noise to "pink-ish" with three parallel one-pole low-pass sections
/// (corners about 41 Hz, 310 Hz and 3.3 kHz) plus a little of the white
/// input; the corner frequencies and weights were chosen for this project.
/// It is a gentle tilt, not a true -3 dB per octave: the response computed
/// from these coefficients falls only about 3 dB from 40 Hz to 1.3 kHz
/// (about 0.6 dB per octave) and then about 8 dB more to 10 kHz (about
/// 2.8 dB per octave), about 11.5 dB in all over that range.
#[derive(Debug, Clone, Copy, Default)]
pub struct PinkFilter {
    s: [f32; 3],
}

impl PinkFilter {
    const A: [f32; 3] = [0.9947, 0.9600, 0.6500];
    const W: [f32; 3] = [0.0580, 0.1500, 0.3900];

    /// Filters one white sample (uniform -1..1) to pink; the output's RMS is
    /// about 1.3 times the input's (+2.3 dB, computed from the coefficients
    /// for white input over the whole band).
    pub fn process(&mut self, white: f32) -> f32 {
        let mut y = 0.18 * white;
        for ((s, a), w) in self.s.iter_mut().zip(Self::A).zip(Self::W) {
            *s = a * *s + (1.0 - a) * white;
            y += w * *s * 6.0;
        }
        y
    }
}

/// One-pole low-pass filter.
#[derive(Debug, Clone, Copy, Default)]
pub struct OnePoleLp {
    /// Feedback coefficient (0 = no filtering).
    pub a: f32,
    z: f32,
}

impl OnePoleLp {
    /// A filter with the given cutoff.
    pub fn new(cutoff_hz: f32) -> OnePoleLp {
        let mut f = OnePoleLp::default();
        f.set_cutoff(cutoff_hz);
        f
    }

    /// The feedback coefficient for a cutoff frequency.
    pub fn coefficient(cutoff_hz: f32) -> f32 {
        (-TAU * cutoff_hz.clamp(1.0, SR * 0.49) / SR).exp()
    }

    /// Changes the cutoff.
    pub fn set_cutoff(&mut self, cutoff_hz: f32) {
        self.a = Self::coefficient(cutoff_hz);
    }

    /// Filters one sample.
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let x = x + DENORMAL_GUARD;
        self.z = x + self.a * (self.z - x);
        self.z
    }
}

/// One-pole high-pass filter (input minus its one-pole low-pass).
#[derive(Debug, Clone, Copy, Default)]
pub struct OnePoleHp {
    lp: OnePoleLp,
}

impl OnePoleHp {
    /// A filter with the given cutoff.
    pub fn new(cutoff_hz: f32) -> OnePoleHp {
        OnePoleHp {
            lp: OnePoleLp::new(cutoff_hz),
        }
    }

    /// Filters one sample.
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        x - self.lp.process(x)
    }
}

/// Second-order filter section ("biquad"), transposed direct form II. The
/// coefficient formulas are those of Robert Bristow-Johnson's "Cookbook
/// formulae for audio EQ biquad filter coefficients".
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Biquad {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }
}

/// The kind of a [`Biquad`] response.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BiquadKind {
    /// Low-pass with resonance `q`.
    LowPass,
    /// Band-pass with 0 dB peak gain.
    BandPass,
    /// Peaking equaliser with `gain_db` at the centre.
    Peak(f32),
    /// High shelf with `gain_db` above the corner (shelf slope 1).
    HighShelf(f32),
}

impl Biquad {
    /// A new filter.
    pub fn new(kind: BiquadKind, freq_hz: f32, q: f32) -> Biquad {
        let mut b = Biquad::default();
        b.set(kind, freq_hz, q);
        b
    }

    /// Changes the response, keeping the filter's state (so that it can be
    /// swept without clicks).
    pub fn set(&mut self, kind: BiquadKind, freq_hz: f32, q: f32) {
        let f = freq_hz.clamp(10.0, SR * 0.45);
        let w0 = TAU * f / SR;
        let (sn, cs) = w0.sin_cos();
        let q = q.max(0.05);
        let alpha = sn / (2.0 * q);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            BiquadKind::LowPass => {
                let b1 = 1.0 - cs;
                (b1 * 0.5, b1, b1 * 0.5, 1.0 + alpha, -2.0 * cs, 1.0 - alpha)
            }
            BiquadKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
            BiquadKind::Peak(g) => {
                let a = 10f32.powf(g / 40.0);
                (
                    1.0 + alpha * a,
                    -2.0 * cs,
                    1.0 - alpha * a,
                    1.0 + alpha / a,
                    -2.0 * cs,
                    1.0 - alpha / a,
                )
            }
            BiquadKind::HighShelf(g) => {
                let a = 10f32.powf(g / 40.0);
                // Shelf slope S = 1.
                let alpha = sn / 2.0 * std::f32::consts::SQRT_2;
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cs + sq),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cs),
                    a * ((a + 1.0) + (a - 1.0) * cs - sq),
                    (a + 1.0) - (a - 1.0) * cs + sq,
                    2.0 * ((a - 1.0) - (a + 1.0) * cs),
                    (a + 1.0) - (a - 1.0) * cs - sq,
                )
            }
        };
        let inv = 1.0 / a0;
        self.b0 = b0 * inv;
        self.b1 = b1 * inv;
        self.b2 = b2 * inv;
        self.a1 = a1 * inv;
        self.a2 = a2 * inv;
    }

    /// The coefficients (b0, b1, b2, a1, a2), normalised by a0.
    pub fn coefficients(&self) -> [f32; 5] {
        [self.b0, self.b1, self.b2, self.a1, self.a2]
    }

    /// Sets the coefficients (b0, b1, b2, a1, a2) directly, keeping the
    /// state; for per-sample interpolation between two nearby responses.
    #[inline]
    pub fn set_coefficients(&mut self, c: [f32; 5]) {
        [self.b0, self.b1, self.b2, self.a1, self.a2] = c;
    }

    /// Filters one sample.
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let x = x + DENORMAL_GUARD;
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    /// Clears the state.
    #[cfg(test)]
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// A first-order filter section y = b0 x + b1 x[-1] - a1 y[-1].
#[derive(Debug, Clone, Copy, Default)]
pub struct FirstOrder {
    /// Feed-forward coefficient of the current input.
    pub b0: f32,
    /// Feed-forward coefficient of the previous input.
    pub b1: f32,
    /// Feedback coefficient.
    pub a1: f32,
    x1: f32,
    y1: f32,
}

impl FirstOrder {
    /// Filters one sample.
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let x = x + DENORMAL_GUARD;
        let y = self.b0 * x + self.b1 * self.x1 - self.a1 * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Exponential smoothing of a control value towards a target.
#[derive(Debug, Clone, Copy)]
pub struct Smoothed {
    /// Current value.
    pub value: f32,
    /// Target value.
    pub target: f32,
    coef: f32,
}

impl Smoothed {
    /// Starts at `value`; reaches 63 % of a step in `time_s` seconds when
    /// [`Smoothed::next`] is called once per sample.
    pub fn new(value: f32, time_s: f32) -> Smoothed {
        Smoothed {
            value,
            target: value,
            coef: 1.0 - (-1.0 / (time_s.max(1e-5) * SR)).exp(),
        }
    }

    /// Advances one sample.
    #[inline]
    pub fn next(&mut self) -> f32 {
        let d = self.target - self.value;
        self.value = if d.abs() < 1e-9 {
            self.target
        } else {
            self.value + d * self.coef
        };
        self.value
    }

    /// Advances `n` samples at once (exactly).
    pub fn advance(&mut self, n: usize) -> f32 {
        let k = (1.0 - self.coef).powi(n as i32);
        self.value = self.target + (self.value - self.target) * k;
        self.value
    }
}

/// A delay line read at fractional positions with cubic (Catmull-Rom)
/// interpolation. The capacity is a power of two.
#[derive(Debug, Clone)]
pub struct DelayLine {
    buf: Vec<f32>,
    mask: usize,
    pos: usize,
}

impl DelayLine {
    /// A delay line holding at least `capacity` samples.
    pub fn new(capacity: usize) -> DelayLine {
        let n = capacity.next_power_of_two().max(4);
        DelayLine {
            buf: vec![0.0; n],
            mask: n - 1,
            pos: 0,
        }
    }

    /// Writes the next sample.
    #[inline]
    pub fn push(&mut self, x: f32) {
        self.pos = (self.pos + 1) & self.mask;
        self.buf[self.pos] = x;
    }

    /// The sample written `delay` samples ago (integer).
    #[inline]
    pub fn tap(&self, delay: usize) -> f32 {
        self.buf[(self.pos.wrapping_sub(delay)) & self.mask]
    }

    /// The signal `delay` samples ago (fractional, at least 1), interpolated.
    #[inline]
    pub fn read(&self, delay: f32) -> f32 {
        let d = delay.max(1.0);
        let i = d.floor();
        let t = d - i;
        let i = i as usize;
        // Points at delays i-1, i, i+1, i+2: times later to earlier.
        let y0 = self.tap(i - 1);
        let y1 = self.tap(i);
        let y2 = self.tap(i + 1);
        let y3 = self.tap(i + 2);
        // Catmull-Rom between y1 (t=0) and y2 (t=1).
        let c0 = y1;
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + c0
    }

    /// Clears the content.
    pub fn clear(&mut self) {
        self.buf.iter_mut().for_each(|x| *x = 0.0);
    }
}

/// A sine oscillator by phase accumulation (used by the tests).
#[cfg(test)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Sine {
    /// Phase in cycles, 0..1.
    pub phase: f32,
}

#[cfg(test)]
impl Sine {
    /// The next sample at `freq_hz`.
    #[inline]
    pub fn next(&mut self, freq_hz: f32) -> f32 {
        let y = (TAU * self.phase).sin();
        self.phase += freq_hz / SR;
        self.phase -= self.phase.floor();
        y
    }
}

/// A band-limited sawtooth by the PolyBLEP correction (V. Välimäki and
/// A. Huovilainen, "Antialiasing oscillators in subtractive synthesis",
/// IEEE Signal Processing Magazine 24(2), 2007).
#[derive(Debug, Clone, Copy, Default)]
pub struct Saw {
    /// Phase in cycles, 0..1.
    pub phase: f32,
}

impl Saw {
    #[inline]
    fn blep(t: f32, dt: f32) -> f32 {
        if t < dt {
            let t = t / dt;
            t + t - t * t - 1.0
        } else if t > 1.0 - dt {
            let t = (t - 1.0) / dt;
            t * t + t + t + 1.0
        } else {
            0.0
        }
    }

    /// The next sample at `freq_hz`, -1..1.
    #[inline]
    pub fn next(&mut self, freq_hz: f32) -> f32 {
        let dt = (freq_hz / SR).clamp(1e-6, 0.45);
        let y = 2.0 * self.phase - 1.0 - Self::blep(self.phase, dt);
        self.phase += dt;
        self.phase -= self.phase.floor();
        y
    }
}

/// An attack/decay envelope evaluated at time `t` seconds after its start:
/// a raised-cosine attack of `attack` seconds, then an exponential decay with
/// time constant `decay`, cut smoothly to zero at `length` seconds.
#[inline]
pub fn env_ad(t: f32, attack: f32, decay: f32, length: f32) -> f32 {
    if t < 0.0 || t >= length {
        return 0.0;
    }
    let a = if t < attack {
        0.5 - 0.5 * (PI * t / attack).cos()
    } else {
        (-(t - attack) / decay).exp()
    };
    // Soft end over the last 10 ms (or the last fifth if shorter).
    let tail = (length * 0.2).min(0.01);
    let end = if t > length - tail {
        0.5 + 0.5 * (PI * (t - (length - tail)) / tail).cos()
    } else {
        1.0
    };
    a * end
}

/// A smooth "hump" envelope: raised-cosine attack of `attack` seconds, then a
/// raised-cosine release to zero at `length` seconds, flat in between.
#[inline]
pub fn env_hump(t: f32, attack: f32, length: f32) -> f32 {
    if t <= 0.0 || t >= length {
        return 0.0;
    }
    let release = (length - attack).max(1e-4) * 0.6;
    let a = if t < attack {
        0.5 - 0.5 * (PI * t / attack).cos()
    } else {
        1.0
    };
    let r = if t > length - release {
        0.5 + 0.5 * (PI * (t - (length - release)) / release).cos()
    } else {
        1.0
    };
    a * r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(b: &mut Biquad, freq: f32) -> f32 {
        let mut osc = Sine::default();
        let mut peak = 0f32;
        for i in 0..48_000 {
            let y = b.process(osc.next(freq));
            if i > 24_000 {
                peak = peak.max(y.abs());
            }
        }
        peak
    }

    #[test]
    fn biquad_lowpass_passes_low_and_cuts_high() {
        let mut lp = Biquad::new(BiquadKind::LowPass, 1000.0, 0.707);
        assert!((response(&mut lp, 100.0) - 1.0).abs() < 0.02);
        lp.reset();
        assert!(response(&mut lp, 8000.0) < 0.03);
    }

    #[test]
    fn biquad_peak_has_its_gain_at_the_centre() {
        let mut pk = Biquad::new(BiquadKind::Peak(6.0), 2000.0, 1.0);
        let g = gain_to_db(response(&mut pk, 2000.0));
        assert!((g - 6.0).abs() < 0.2, "{g}");
    }

    #[test]
    fn high_shelf_reaches_its_gain() {
        let mut hs = Biquad::new(BiquadKind::HighShelf(-6.0), 2000.0, 0.7);
        let g = gain_to_db(response(&mut hs, 15_000.0));
        assert!((g + 6.0).abs() < 0.5, "{g}");
        hs.reset();
        let g = gain_to_db(response(&mut hs, 200.0));
        assert!(g.abs() < 0.3, "{g}");
    }

    #[test]
    fn delay_line_interpolates_a_ramp_exactly() {
        let mut d = DelayLine::new(64);
        for i in 0..40 {
            d.push(i as f32);
        }
        // The last sample written is 39 (delay 0); delay 10.25 -> 28.75.
        assert!((d.read(10.25) - 28.75).abs() < 1e-4);
    }

    #[test]
    fn rng_is_uniform_enough() {
        let mut r = Rng::new(7);
        let n = 100_000;
        let mean: f32 = (0..n).map(|_| r.unit()).sum::<f32>() / n as f32;
        assert!((mean - 0.5).abs() < 0.01);
    }
}
