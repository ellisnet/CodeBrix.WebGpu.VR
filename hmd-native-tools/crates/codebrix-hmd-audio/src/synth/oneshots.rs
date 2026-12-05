//! Scores of the one-shot sounds: footsteps, the interface sounds, the win
//! sound and the test signals.

use crate::api::OneShot;
use crate::dsp::{Rng, semitones};
use crate::synth::animals::single_call;
use crate::synth::{Kind, Score, Syllable};

/// Partial ratios and decay times of the bell used for chimes (an
/// idealised free bar's inharmonic series, slightly softened).
const BELL: ([f32; 4], [f32; 4], [f32; 4]) = (
    [1.0, 2.76, 5.40, 8.93],
    [1.0, 0.45, 0.22, 0.10],
    [1.2, 0.55, 0.25, 0.12],
);

fn bell(start: f32, f: f32, amp: f32, length: f32) -> Syllable {
    Syllable {
        kind: Kind::Modal,
        start,
        dur: length,
        f0: f,
        attack: 0.002,
        amp,
        freqs: BELL.0,
        gains: BELL.1,
        decays: BELL.2,
        ..Default::default()
    }
}

fn pluck(start: f32, f: f32, amp: f32) -> Syllable {
    Syllable {
        kind: Kind::Modal,
        start,
        dur: 0.6,
        f0: f,
        attack: 0.001,
        amp,
        freqs: [1.0, 2.0, 3.0, 4.0],
        gains: [1.0, 0.5, 0.3, 0.15],
        decays: [0.35, 0.18, 0.1, 0.06],
        ..Default::default()
    }
}

fn pad(start: f32, f: f32, beat_hz: f32, amp: f32, attack: f32, length: f32) -> Syllable {
    Syllable {
        kind: Kind::Pad,
        start,
        dur: length,
        f0: f,
        f1: beat_hz,
        attack,
        amp,
        ..Default::default()
    }
}

/// One footstep on the forest floor.
pub(crate) fn footstep(rng: &mut Rng) -> Score {
    let mut sc = Score::new();
    sc.push(Syllable {
        kind: Kind::Thump,
        dur: 0.08,
        f0: rng.range(100.0, 120.0),
        f1: 55.0,
        attack: 0.002,
        decay: 0.03,
        amp: 0.35,
        ..Default::default()
    });
    let c = rng.range(1_300.0, 1_900.0);
    sc.push(Syllable {
        kind: Kind::NoiseBand,
        start: 0.005,
        dur: 0.13,
        f0: c,
        f1: c * 0.8,
        q: 0.8,
        attack: 0.004,
        decay: 0.05,
        crackle: 0.8,
        amp: 0.28,
        ..Default::default()
    });
    sc.push(Syllable {
        kind: Kind::NoiseBand,
        start: 0.02,
        dur: 0.09,
        f0: 4_500.0,
        f1: 4_000.0,
        q: 1.2,
        attack: 0.004,
        decay: 0.04,
        crackle: 0.9,
        amp: 0.1,
        ..Default::default()
    });
    sc.scale(0.22);
    sc
}

/// The score of a one-shot sound.
pub(crate) fn score(sound: OneShot, seed: u64) -> Score {
    let mut rng = Rng::new(seed);
    let mut sc = Score::new();
    match sound {
        OneShot::Footstep => return footstep(&mut rng),
        OneShot::Call(sp) => return single_call(sp, seed),
        OneShot::PickUp => {
            sc.push(pluck(0.0, 659.25, 0.2));
            sc.push(pluck(0.085, 987.77, 0.18));
            sc.push(bell(0.17, 1318.5, 0.1, 0.9));
            sc.push(Syllable {
                kind: Kind::Chirp,
                start: 0.17,
                dur: 0.12,
                f0: 4_000.0,
                f1: 5_200.0,
                attack: 0.004,
                decay: 0.06,
                freqs: [1.5, 0.8, 0.0, 0.0],
                amp: 0.05,
                ..Default::default()
            });
        }
        OneShot::HandOver => {
            for (f, b) in [(261.63, 0.6), (392.0, 0.45), (523.25, 0.7), (659.25, 0.5)] {
                sc.push(pad(0.0, f, b, 0.09, 0.25, 1.7));
            }
            sc.push(bell(0.15, 880.0, 0.22, 2.0));
            sc.push(bell(0.4, 1318.5, 0.1, 1.6));
        }
        OneShot::Points(points) => {
            let notes = (1 + points / 5).clamp(1, 8) as usize;
            const SCALE: [f32; 8] = [
                1046.5, 1174.7, 1318.5, 1568.0, 1760.0, 2093.0, 2349.3, 2637.0,
            ];
            let bright = (points as f32 / 40.0).min(1.0);
            // Quieter notes when there are many, so the run peaks alike.
            let amp = 0.2 * (2.0 / notes.max(2) as f32).powf(0.7);
            for (i, &f) in SCALE.iter().enumerate().take(notes) {
                let mut b = bell(i as f32 * 0.075, f, amp, 0.8);
                b.gains[2] *= 1.0 + bright;
                b.gains[3] *= 1.0 + 2.0 * bright;
                sc.push(b);
            }
        }
        OneShot::Win => {
            sc.push(Syllable {
                kind: Kind::NoiseBand,
                dur: 3.4,
                f0: 300.0,
                f1: 4_500.0,
                q: 1.5,
                attack: 2.4,
                decay: 0.45,
                amp: 0.35,
                ..Default::default()
            });
            const ARP: [f32; 11] = [
                440.0, 493.88, 554.37, 659.25, 739.99, 880.0, 987.77, 1108.7, 1318.5, 1480.0,
                1760.0,
            ];
            for (i, &f) in ARP.iter().enumerate() {
                sc.push(bell(0.25 + i as f32 * 0.27, f, 0.13, 1.2));
            }
            for (f, b) in [
                (220.0, 0.4),
                (329.63, 0.55),
                (440.0, 0.7),
                (554.37, 0.5),
                (659.25, 0.65),
                (987.77, 0.8),
            ] {
                sc.push(pad(3.1, f, b, 0.07, 0.6, 2.9));
            }
            sc.push(bell(3.1, 1760.0, 0.12, 2.5));
            sc.push(bell(3.1, 880.0, 0.16, 2.8));
        }
        OneShot::TestTone {
            frequency_hz,
            seconds,
        } => {
            sc.push(Syllable {
                kind: Kind::Tone,
                dur: seconds.max(0.02),
                f0: frequency_hz,
                attack: 0.01,
                amp: 0.25,
                ..Default::default()
            });
            return sc;
        }
        OneShot::TestNoiseBurst { seconds } => {
            sc.push(Syllable {
                kind: Kind::Pink,
                dur: seconds.max(0.02),
                attack: 0.005,
                amp: 0.25,
                ..Default::default()
            });
            return sc;
        }
    }
    // A touch of variation in pitch for the interface sounds.
    sc.transpose(semitones(rng.range(-0.15, 0.15)));
    sc
}
