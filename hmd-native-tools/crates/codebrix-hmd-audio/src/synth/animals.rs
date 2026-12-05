//! The animal voices. Each species has its own sound family and rhythm, so
//! that they can be told apart by ear even at a distance:
//!
//! | species | sound | main energy | rhythm |
//! |---|---|---|---|
//! | raccoon | noisy voiced trill (churr), sometimes a squeak | 1.5-3 kHz | 30 pulses/s within 0.3-0.5 s trills |
//! | bunny | tiny bright sniffs, sometimes a high squeak | 5-6 kHz | 2-4 clicks ~9/s |
//! | fox | bright harmonic yips falling in pitch | 1-3.5 kHz | 2-3 yips ~4/s |
//! | deer | low voiced bleat with vibrato; snort; hoof thumps | 0.2-1.2 kHz | one long 0.5 s call |
//! | beaver | rasping gnaw scrapes; or tail slap and splash | 2.5-3.5 kHz | 6-12 scrapes ~8.5/s |
//!
//! The "held" (content) variants are softer, slower and smoother versions:
//! a soft purring churr, tooth-purring clicks, a gentle whine, a low hum, a
//! murmur.

use crate::api::{SR, Species, Variation};
use crate::dsp::{Rng, db_to_gain, semitones};
use crate::synth::{Kind, Performer, Score, Syllable};

/// Level of each species' calls, so that they are about equally loud.
fn species_gain(sp: Species) -> f32 {
    match sp {
        Species::Raccoon => 1.05,
        Species::Bunny => 1.05,
        Species::Fox => 0.58,
        Species::Deer => 0.78,
        Species::Beaver => 0.88,
    }
}

/// Mean pause between calls in seconds (calling, not held).
fn mean_pause(sp: Species) -> f32 {
    match sp {
        Species::Raccoon => 2.0,
        Species::Bunny => 1.6,
        Species::Fox => 2.3,
        Species::Deer => 2.6,
        Species::Beaver => 2.1,
    }
}

fn voiced(start: f32, dur: f32, f0: f32, f1: f32, formants: [f32; 3], gains: [f32; 3]) -> Syllable {
    Syllable {
        kind: Kind::Voiced,
        start,
        dur,
        f0,
        f1,
        q: 4.0,
        freqs: [formants[0], formants[1], formants[2], 0.0],
        gains: [gains[0], gains[1], gains[2], 0.0],
        ..Default::default()
    }
}

fn noise_band(start: f32, dur: f32, f0: f32, f1: f32, q: f32) -> Syllable {
    Syllable {
        kind: Kind::NoiseBand,
        start,
        dur,
        f0,
        f1,
        q,
        ..Default::default()
    }
}

/// One call of `sp` (calling or held) at normal pitch, with random details
/// from `rng`.
pub(crate) fn call(sp: Species, held: bool, rng: &mut Rng) -> Score {
    let mut sc = Score::new();
    match (sp, held) {
        (Species::Raccoon, false) => {
            let trills = rng.int(1, 2);
            let mut t = 0.0;
            for _ in 0..trills {
                let dur = rng.range(0.28, 0.48);
                sc.push(Syllable {
                    attack: 0.01,
                    noise: 0.55,
                    am_rate: rng.range(27.0, 34.0),
                    am_depth: 0.95,
                    amp: 0.55,
                    ..voiced(
                        t,
                        dur,
                        700.0,
                        820.0,
                        [1500.0, 2800.0, 4200.0],
                        [1.0, 0.6, 0.3],
                    )
                });
                t += dur + rng.range(0.12, 0.25);
            }
            if rng.chance(0.4) {
                sc.push(Syllable {
                    attack: 0.008,
                    decay: 0.06,
                    noise: 0.2,
                    amp: 0.4,
                    ..voiced(
                        t - 0.08,
                        0.09,
                        1300.0,
                        1700.0,
                        [2000.0, 3400.0, 5000.0],
                        [1.0, 0.6, 0.3],
                    )
                });
            }
        }
        (Species::Raccoon, true) => {
            sc.push(Syllable {
                attack: 0.06,
                noise: 0.35,
                am_rate: rng.range(20.0, 24.0),
                am_depth: 0.7,
                amp: 0.3,
                ..voiced(
                    0.0,
                    rng.range(0.35, 0.45),
                    520.0,
                    560.0,
                    [1100.0, 2300.0, 3500.0],
                    [1.0, 0.5, 0.2],
                )
            });
        }
        (Species::Bunny, false) => {
            let sniffs = rng.int(2, 4);
            let mut t = 0.0;
            for _ in 0..sniffs {
                let f = rng.range(5_400.0, 6_200.0);
                sc.push(Syllable {
                    attack: 0.004,
                    decay: 0.012,
                    amp: 0.55,
                    ..noise_band(t, 0.035, f, f * 0.92, 1.8)
                });
                t += rng.range(0.095, 0.13);
            }
            if rng.chance(0.35) {
                sc.push(Syllable {
                    kind: Kind::Chirp,
                    start: t + 0.05,
                    dur: 0.07,
                    f0: 2_900.0,
                    f1: 3_500.0,
                    attack: 0.006,
                    decay: 0.05,
                    freqs: [2.0, 1.2, 0.0, 0.0],
                    amp: 0.22,
                    ..Default::default()
                });
            }
        }
        (Species::Bunny, true) => {
            let clicks = rng.int(6, 10);
            for i in 0..clicks {
                let f = rng.range(3_600.0, 4_000.0);
                sc.push(Syllable {
                    attack: 0.002,
                    decay: 0.006,
                    amp: 0.5,
                    ..noise_band(i as f32 * 0.075, 0.018, f, f, 3.0)
                });
            }
        }
        (Species::Fox, false) => {
            let yips = rng.int(2, 3);
            for i in 0..yips {
                let t = i as f32 * rng.range(0.21, 0.27);
                let top = rng.range(900.0, 1_000.0);
                sc.push(Syllable {
                    attack: 0.006,
                    decay: 0.08,
                    noise: 0.3,
                    glide: 2.5,
                    amp: 0.7,
                    ..voiced(
                        t,
                        rng.range(0.11, 0.15),
                        top,
                        top * 0.65,
                        [1200.0, 2500.0, 3700.0],
                        [1.0, 0.8, 0.4],
                    )
                });
            }
        }
        (Species::Fox, true) => {
            sc.push(Syllable {
                attack: 0.08,
                noise: 0.1,
                vib_depth: 0.02,
                vib_rate: 5.0,
                amp: 0.32,
                ..voiced(
                    0.0,
                    0.45,
                    680.0,
                    600.0,
                    [900.0, 2000.0, 3000.0],
                    [1.0, 0.6, 0.3],
                )
            });
        }
        (Species::Deer, false) => {
            let mut t = 0.0;
            if rng.chance(0.35) {
                sc.push(Syllable {
                    attack: 0.005,
                    decay: 0.06,
                    amp: 0.7,
                    ..noise_band(0.0, 0.16, 900.0, 600.0, 0.9)
                });
                t = 0.3;
            }
            let dur = rng.range(0.45, 0.65);
            sc.push(Syllable {
                attack: 0.03,
                decay: 0.5,
                noise: 0.15,
                vib_depth: 0.03,
                vib_rate: 7.5,
                amp: 0.75,
                ..voiced(
                    t,
                    dur,
                    230.0,
                    190.0,
                    [650.0, 1100.0, 2500.0],
                    [1.0, 0.7, 0.35],
                )
            });
            if rng.chance(0.3) {
                for k in 0..2 {
                    sc.push(Syllable {
                        kind: Kind::Thump,
                        start: t + dur + 0.2 + k as f32 * 0.25,
                        dur: 0.09,
                        f0: 140.0,
                        f1: 70.0,
                        attack: 0.002,
                        decay: 0.04,
                        amp: 0.5,
                        ..Default::default()
                    });
                }
            }
        }
        (Species::Deer, true) => {
            sc.push(Syllable {
                attack: 0.15,
                noise: 0.05,
                vib_depth: 0.01,
                vib_rate: 4.0,
                amp: 0.4,
                ..voiced(
                    0.0,
                    0.7,
                    160.0,
                    150.0,
                    [350.0, 900.0, 2300.0],
                    [1.0, 0.4, 0.15],
                )
            });
        }
        (Species::Beaver, false) => {
            if rng.chance(0.3) {
                // Tail slap and splash.
                sc.push(Syllable {
                    kind: Kind::Thump,
                    dur: 0.12,
                    f0: 180.0,
                    f1: 60.0,
                    attack: 0.001,
                    decay: 0.05,
                    amp: 0.3,
                    ..Default::default()
                });
                sc.push(Syllable {
                    attack: 0.004,
                    decay: 0.12,
                    crackle: 0.85,
                    amp: 0.5,
                    ..noise_band(0.01, 0.45, 2_400.0, 1_500.0, 0.7)
                });
            } else {
                let scrapes = rng.int(6, 12);
                let gap = 1.0 / rng.range(7.8, 9.2);
                for i in 0..scrapes {
                    let f = rng.range(2_500.0, 2_750.0);
                    sc.push(Syllable {
                        attack: 0.003,
                        decay: 0.025,
                        am_rate: 140.0,
                        am_depth: 0.6,
                        amp: 0.8,
                        ..noise_band(
                            i as f32 * gap * rng.range(0.92, 1.08),
                            0.05,
                            f,
                            f * 1.18,
                            2.5,
                        )
                    });
                }
            }
        }
        (Species::Beaver, true) => {
            let n = rng.int(2, 3);
            for i in 0..n {
                sc.push(Syllable {
                    attack: 0.015,
                    decay: 0.08,
                    noise: 0.25,
                    amp: 0.32,
                    ..voiced(
                        i as f32 * 0.16,
                        0.12,
                        480.0,
                        560.0,
                        [900.0, 1900.0, 3200.0],
                        [1.0, 0.6, 0.3],
                    )
                });
            }
        }
    }
    sc.scale(species_gain(sp));
    sc
}

/// An animal emitter's voice: calls at irregular intervals.
#[derive(Debug, Clone)]
pub(crate) struct AnimalVoice {
    /// The species whose calls it makes.
    pub species: Species,
    /// Whether the animal is being carried (the calmer "held" calls).
    pub held: bool,
    variation: Variation,
    performer: Performer,
    rng: Rng,
    /// Samples until the next call starts.
    countdown: u32,
    /// 0..1 (default 0.3): higher makes calls a little louder and more
    /// frequent.
    pub intensity: f32,
    pitch: f32,
    level: f32,
}

impl AnimalVoice {
    /// A voice for one individual; its first call comes after a random 0.2
    /// to 1.6 s, so that animals created together do not call in unison.
    pub fn new(species: Species, held: bool, variation: Variation) -> AnimalVoice {
        let mut rng = Rng::new(variation.seed.wrapping_mul(31).wrapping_add(species as u64));
        let first = rng.range(0.2, 1.6);
        AnimalVoice {
            species,
            held,
            variation,
            performer: Performer::new(variation.seed ^ 0xA11A),
            countdown: (first * SR) as u32,
            rng,
            intensity: 0.3,
            pitch: semitones(variation.pitch_semitones),
            level: db_to_gain(variation.level_db),
        }
    }

    /// Switches between calling and held; keeps the individual.
    pub fn set_held(&mut self, held: bool) {
        if held != self.held {
            self.held = held;
            // React soon to the change, but not abruptly.
            self.countdown = self.countdown.min((self.rng.range(0.3, 0.8) * SR) as u32);
        }
    }

    fn next_call(&mut self) {
        let mut sc = call(self.species, self.held, &mut self.rng);
        // Per-call wobble of half a semitone around the individual's pitch.
        sc.transpose(self.pitch * semitones(self.rng.range(-0.5, 0.5)));
        sc.stretch(1.0 / self.variation.tempo.clamp(0.5, 2.0));
        let loud = if self.held {
            0.75
        } else {
            0.85 + 0.3 * self.intensity
        };
        sc.scale(self.level * loud);
        let length = sc.length();
        self.performer.play(sc);
        let mut pause = mean_pause(self.species) * self.rng.range(0.55, 1.5);
        if self.held {
            pause *= 1.9;
        }
        pause /= self.variation.tempo.clamp(0.5, 2.0) * (0.8 + 0.6 * self.intensity);
        self.countdown = ((length + pause) * SR) as u32;
    }

    /// Renders mono into `out` (overwriting).
    pub fn render(&mut self, out: &mut [f32]) {
        out.iter_mut().for_each(|x| *x = 0.0);
        let mut done = 0;
        while done < out.len() {
            if self.countdown == 0 {
                self.next_call();
            }
            let n = (out.len() - done).min(self.countdown as usize);
            self.performer.render_add(&mut out[done..done + n]);
            self.countdown -= n as u32;
            done += n;
        }
    }
}

/// A single call as a one-shot score (for [`crate::OneShot::Call`]).
pub(crate) fn single_call(sp: Species, seed: u64) -> Score {
    let mut rng = Rng::new(seed);
    let mut sc = call(sp, false, &mut rng);
    sc.transpose(semitones(rng.range(-1.0, 1.0)));
    sc
}
