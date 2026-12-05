//! The background soundscapes. They are diffuse (independent noise in each
//! ear, no direction) and kept low and mostly below the animals' main
//! frequencies, so that they never mask the animals.
//!
//! * Forest: wind (pink noise through a steep low-pass whose corner and
//!   level follow slow random gusts, about 240-500 Hz), rustling leaves (a quiet band of
//!   crackling noise around 3.5 kHz that swells with the gusts) and, if
//!   enabled, rare faint distant birds (short whistled phrases, panned at
//!   random and mostly heard through the reverberation).
//! * Temple: a calm drone on A (110, 165, 220, 330, 440, 660 Hz), each
//!   partial a pair of slowly beating sines that breathe at their own slow
//!   pace, different in each ear; a breath of soft air; and every 10 to 22
//!   seconds a soft bell.

use std::f32::consts::TAU;

use crate::api::{Ambience, SR};
use crate::dsp::{Biquad, BiquadKind, OnePoleLp, PinkFilter, Rng, Smoothed};
use crate::reverb::ReverbSettings;
use crate::synth::{Kind, Performer, Score, Syllable};

/// The temple drone's partials in hertz (A2 and its fifths and octaves).
const DRONE: [f32; 6] = [110.0, 165.0, 220.0, 330.0, 440.0, 660.0];
/// Their amplitudes.
const DRONE_AMP: [f32; 6] = [0.028, 0.02, 0.017, 0.011, 0.007, 0.0035];

/// Reverberation for each ambience.
pub(crate) fn reverb_settings(a: Ambience) -> ReverbSettings {
    match a {
        Ambience::Silent => ReverbSettings {
            rt60: 0.6,
            damping_hz: 4_000.0,
            wet: 0.0,
        },
        Ambience::Forest => ReverbSettings {
            rt60: 1.1,
            damping_hz: 3_500.0,
            wet: 0.6,
        },
        Ambience::Temple => ReverbSettings {
            rt60: 4.5,
            damping_hz: 6_000.0,
            wet: 0.9,
        },
    }
}

/// How much of each positional source goes to the reverberation.
pub(crate) fn send_level(a: Ambience) -> f32 {
    match a {
        Ambience::Silent => 0.0,
        Ambience::Forest => 0.15,
        Ambience::Temple => 0.35,
    }
}

#[derive(Debug, Clone)]
struct Forest {
    rng: Rng,
    pink: [PinkFilter; 2],
    wind_lp: [[Biquad; 2]; 2],
    leaves_bp: [Biquad; 2],
    gust: Smoothed,
    gust_count: u32,
    crackle: [f32; 2],
    crackle_target: [f32; 2],
    crackle_count: [u32; 2],
    birds: bool,
    bird: Performer,
    bird_count: u32,
    bird_pan: f32,
    counter: u32,
}

impl Forest {
    fn new(birds: bool) -> Forest {
        Forest {
            rng: Rng::new(0xF0_5E57),
            pink: [PinkFilter::default(); 2],
            wind_lp: [[Biquad::new(BiquadKind::LowPass, 400.0, 0.6); 2]; 2],
            leaves_bp: [Biquad::new(BiquadKind::BandPass, 3_500.0, 0.7); 2],
            gust: Smoothed::new(0.5, 1.5),
            gust_count: 0,
            crackle: [1.0; 2],
            crackle_target: [1.0; 2],
            crackle_count: [0; 2],
            birds,
            bird: Performer::new(0xB1_4D),
            bird_count: (4.0 * SR) as u32,
            bird_pan: 0.0,
            counter: 0,
        }
    }

    fn bird_phrase(&mut self) -> Score {
        let mut sc = Score::new();
        let rng = &mut self.rng;
        let notes = rng.int(3, 6);
        let base = rng.range(2_600.0, 4_000.0);
        let mut t = 0.0;
        for _ in 0..notes {
            let f = base * rng.range(0.85, 1.2);
            let dur = rng.range(0.06, 0.15);
            sc.push(Syllable {
                kind: Kind::Chirp,
                start: t,
                dur,
                f0: f,
                f1: f * rng.range(0.8, 1.25),
                attack: 0.01,
                decay: dur,
                freqs: [1.0, 0.3, 0.0, 0.0],
                amp: 0.002,
                ..Default::default()
            });
            t += dur + rng.range(0.04, 0.12);
        }
        sc
    }

    fn render(&mut self, gain: f32, l: &mut [f32], r: &mut [f32], send: &mut [f32]) {
        for i in 0..l.len() {
            if self.gust_count == 0 {
                self.gust.target = self.rng.range(0.25, 1.0);
                self.gust_count = (self.rng.range(0.6, 2.5) * SR) as u32;
            }
            self.gust_count -= 1;
            let g = self.gust.next();
            if self.counter.is_multiple_of(64) {
                for f in self.wind_lp.iter_mut().flatten() {
                    f.set(BiquadKind::LowPass, 150.0 + 350.0 * g, 0.6);
                }
            }
            self.counter = self.counter.wrapping_add(1);
            let mut out = [0f32; 2];
            for c in 0..2 {
                let w = self.pink[c].process(self.rng.bipolar());
                let [lp1, lp2] = &mut self.wind_lp[c];
                let wind = lp2.process(lp1.process(w)) * 0.032 * (0.35 + g);
                if self.crackle_count[c] == 0 {
                    let x = self.rng.unit();
                    self.crackle_target[c] = x * x * 2.0;
                    self.crackle_count[c] = self.rng.int(96, 300);
                }
                self.crackle_count[c] -= 1;
                self.crackle[c] += (self.crackle_target[c] - self.crackle[c]) * 0.05;
                let leaves =
                    self.leaves_bp[c].process(self.rng.bipolar()) * self.crackle[c] * g * g * 0.001;
                out[c] = wind + leaves;
            }
            l[i] += out[0] * gain;
            r[i] += out[1] * gain;
        }
        if self.birds {
            let n = l.len();
            let mut mono = [0f32; crate::spatial::SUB_BLOCK];
            let mono = &mut mono[..n];
            if self.bird_count as usize <= n {
                let phrase = self.bird_phrase();
                self.bird.play(phrase);
                self.bird_pan = self.rng.range(-0.8, 0.8);
                self.bird_count = (self.rng.range(5.0, 14.0) * SR) as u32;
            } else {
                self.bird_count -= n as u32;
            }
            if self.bird.busy() {
                self.bird.render_add(mono);
                let a = (self.bird_pan + 1.0) * std::f32::consts::FRAC_PI_4;
                let (gr, gl) = a.sin_cos();
                for i in 0..n {
                    let x = mono[i] * gain;
                    l[i] += x * gl * 0.5;
                    r[i] += x * gr * 0.5;
                    send[i] += x * 1.5;
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
struct Temple {
    rng: Rng,
    phase: [[f32; 12]; 2],
    detune: [[f32; 6]; 2],
    breath_phase: [f32; 6],
    breath_rate: [f32; 6],
    pink: PinkFilter,
    air: [OnePoleLp; 2],
    bells: Performer,
    bell_count: u32,
    bell_pan: f32,
}

impl Temple {
    fn new() -> Temple {
        let mut rng = Rng::new(0x7E_3B1E);
        let mut detune = [[0.0; 6]; 2];
        let mut phase = [[0.0; 12]; 2];
        for c in 0..2 {
            for d in &mut detune[c] {
                *d = rng.range(0.08, 0.3);
            }
            for p in &mut phase[c] {
                *p = rng.unit();
            }
        }
        let mut breath_phase = [0.0; 6];
        let mut breath_rate = [0.0; 6];
        for k in 0..6 {
            breath_phase[k] = rng.unit();
            breath_rate[k] = rng.range(0.04, 0.09);
        }
        Temple {
            rng,
            phase,
            detune,
            breath_phase,
            breath_rate,
            pink: PinkFilter::default(),
            air: [OnePoleLp::new(1_200.0); 2],
            bells: Performer::new(0xBE11),
            bell_count: (6.0 * SR) as u32,
            bell_pan: 0.0,
        }
    }

    fn render(&mut self, gain: f32, l: &mut [f32], r: &mut [f32], send: &mut [f32]) {
        let n = l.len();
        for i in 0..n {
            let mut out = [0f32; 2];
            for k in 0..6 {
                self.breath_phase[k] = (self.breath_phase[k] + self.breath_rate[k] / SR).fract();
                let breath = 0.65 + 0.35 * (TAU * self.breath_phase[k]).sin();
                for c in 0..2 {
                    let fa = DRONE[k];
                    let fb = DRONE[k] + self.detune[c][k];
                    let pa = &mut self.phase[c][2 * k];
                    *pa = (*pa + fa / SR).fract();
                    let a = (TAU * *pa).sin();
                    let pb = &mut self.phase[c][2 * k + 1];
                    *pb = (*pb + fb / SR).fract();
                    let b = (TAU * *pb).sin();
                    out[c] += (a + b) * 0.5 * DRONE_AMP[k] * breath;
                }
            }
            let air = self.pink.process(self.rng.bipolar());
            for c in 0..2 {
                out[c] += self.air[c].process(air * if c == 0 { 1.0 } else { -1.0 }) * 0.012;
            }
            l[i] += out[0] * gain;
            r[i] += out[1] * gain;
            send[i] += (out[0] + out[1]) * gain * 0.3;
        }
        if self.bell_count as usize <= n {
            let notes = [440.0, 659.25, 880.0, 554.37];
            let f = notes[self.rng.int(0, 3) as usize];
            let mut sc = Score::new();
            sc.push(Syllable {
                kind: Kind::Modal,
                dur: 4.0,
                f0: f,
                attack: 0.004,
                amp: 0.05,
                freqs: [1.0, 2.76, 5.40, 8.93],
                gains: [1.0, 0.35, 0.12, 0.05],
                decays: [3.0, 1.4, 0.6, 0.3],
                ..Default::default()
            });
            self.bells.play(sc);
            self.bell_pan = self.rng.range(-0.6, 0.6);
            self.bell_count = (self.rng.range(10.0, 22.0) * SR) as u32;
        } else {
            self.bell_count -= n as u32;
        }
        if self.bells.busy() {
            let mut mono = [0f32; crate::spatial::SUB_BLOCK];
            let mono = &mut mono[..n];
            self.bells.render_add(mono);
            let a = (self.bell_pan + 1.0) * std::f32::consts::FRAC_PI_4;
            let (gr, gl) = a.sin_cos();
            for i in 0..n {
                let x = mono[i] * gain;
                l[i] += x * gl;
                r[i] += x * gr;
                send[i] += x * 2.0;
            }
        }
    }
}

/// Both soundscapes with their cross-fade.
#[derive(Debug, Clone)]
pub(crate) struct Soundscape {
    forest: Forest,
    temple: Temple,
    forest_gain: Smoothed,
    temple_gain: Smoothed,
}

impl Soundscape {
    /// Both soundscapes, silent; `birds` adds the distant birds to the
    /// forest.
    pub fn new(birds: bool) -> Soundscape {
        Soundscape {
            forest: Forest::new(birds),
            temple: Temple::new(),
            forest_gain: Smoothed::new(0.0, 0.7),
            temple_gain: Smoothed::new(0.0, 0.7),
        }
    }

    /// Cross-fades to `a` (time constant 0.7 s, so about two seconds to
    /// settle).
    pub fn set(&mut self, a: Ambience) {
        self.forest_gain.target = if a == Ambience::Forest { 1.0 } else { 0.0 };
        self.temple_gain.target = if a == Ambience::Temple { 1.0 } else { 0.0 };
    }

    /// Number of layers currently sounding.
    pub fn layers(&self) -> u32 {
        u32::from(self.forest_gain.value > 1e-4) + u32::from(self.temple_gain.value > 1e-4)
    }

    /// Adds the soundscape (scaled by `gain`) to `l`, `r` and the reverb
    /// send. At most [`crate::spatial::SUB_BLOCK`] samples.
    pub fn render(&mut self, gain: f32, l: &mut [f32], r: &mut [f32], send: &mut [f32]) {
        let n = l.len();
        let fg = self.forest_gain.advance(n);
        let tg = self.temple_gain.advance(n);
        if fg > 1e-4 || self.forest_gain.target > 0.0 {
            self.forest.render(fg * gain, l, r, send);
        }
        if tg > 1e-4 || self.temple_gain.target > 0.0 {
            self.temple.render(tg * gain, l, r, send);
        }
    }
}
