//! A small feedback delay network reverberator: eight delay lines mixed by
//! a Hadamard matrix, each with a frequency-dependent loss so that high
//! frequencies die away faster (after J. Stautner and M. Puckette,
//! "Designing multi-channel reverberators", Computer Music Journal 6(1),
//! 1982, and J.-M. Jot and A. Chaigne, "Digital delay networks for
//! designing artificial reverberators", AES Convention 90, 1991).
//!
//! The decay time and damping glide smoothly, so that the forest's short
//! outdoor reverberation can turn into the temple's long one while sound
//! is playing.

use crate::api::SR;
use crate::dsp::{DelayLine, OnePoleLp, Smoothed};

const LINES: usize = 8;
/// Delay lengths in samples (mutually prime, 21 to 62 ms).
const LENGTHS: [usize; LINES] = [1031, 1327, 1523, 1801, 2053, 2311, 2633, 2953];

/// Reverberation settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ReverbSettings {
    /// Decay time to -60 dB at low frequencies, seconds.
    pub rt60: f32,
    /// Corner of the damping low-pass in each line, hertz.
    pub damping_hz: f32,
    /// Output level.
    pub wet: f32,
}

/// The reverberator: a 12.5 ms pre-delay and a 9 kHz input low-pass before
/// the network; even-numbered lines feed the left output, odd ones the right.
#[derive(Debug)]
pub(crate) struct Reverb {
    lines: Vec<DelayLine>,
    damp: [OnePoleLp; LINES],
    rt60: Smoothed,
    damping: Smoothed,
    wet: Smoothed,
    predelay: DelayLine,
    input_lp: OnePoleLp,
    gains: [f32; LINES],
    counter: usize,
}

impl Reverb {
    /// A reverberator starting at `s` (all delay memory allocated here).
    pub fn new(s: ReverbSettings) -> Reverb {
        let mut r = Reverb {
            lines: LENGTHS.iter().map(|&n| DelayLine::new(n + 2)).collect(),
            damp: [OnePoleLp::new(s.damping_hz); LINES],
            rt60: Smoothed::new(s.rt60, 1.0),
            damping: Smoothed::new(s.damping_hz, 1.0),
            wet: Smoothed::new(s.wet, 1.0),
            predelay: DelayLine::new(2048),
            input_lp: OnePoleLp::new(9_000.0),
            gains: [0.0; LINES],
            counter: 0,
        };
        r.update_gains();
        r
    }

    /// Glides to new settings (over about a second; the per-line gains are
    /// recomputed every 64 samples).
    pub fn set(&mut self, s: ReverbSettings) {
        self.rt60.target = s.rt60;
        self.damping.target = s.damping_hz;
        self.wet.target = s.wet;
    }

    fn update_gains(&mut self) {
        let rt = self.rt60.value.max(0.05);
        for (g, &n) in self.gains.iter_mut().zip(LENGTHS.iter()) {
            *g = 10f32.powf(-3.0 * n as f32 / (rt * SR));
        }
        let d = self.damping.value;
        for f in &mut self.damp {
            f.set_cutoff(d);
        }
    }

    /// Processes a block: mono `input`, added to `out_l` and `out_r`.
    pub fn process(&mut self, input: &[f32], out_l: &mut [f32], out_r: &mut [f32]) {
        for i in 0..input.len() {
            if self.counter == 0 {
                self.rt60.advance(64);
                self.damping.advance(64);
                self.update_gains();
            }
            self.counter = (self.counter + 1) % 64;
            let wet = self.wet.next();
            self.predelay.push(self.input_lp.process(input[i]));
            let x = self.predelay.tap(600); // 12.5 ms
            let mut v = [0f32; LINES];
            for (k, line) in self.lines.iter().enumerate() {
                v[k] = self.damp[k].process(line.tap(LENGTHS[k]) * self.gains[k]);
            }
            // Fast Hadamard transform (orthogonal after scaling by
            // 1/sqrt(8)).
            let mut h = 1;
            while h < LINES {
                for j in (0..LINES).step_by(h * 2) {
                    for k in j..j + h {
                        let (a, b) = (v[k], v[k + h]);
                        v[k] = a + b;
                        v[k + h] = a - b;
                    }
                }
                h *= 2;
            }
            let scale = 1.0 / (LINES as f32).sqrt();
            let mut l = 0.0;
            let mut r = 0.0;
            for (k, line) in self.lines.iter_mut().enumerate() {
                let y = v[k] * scale;
                line.push(y + x);
                if k % 2 == 0 {
                    l += y;
                } else {
                    r += y;
                }
            }
            out_l[i] += l * wet * 0.5;
            out_r[i] += r * wet * 0.5;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decay_time(rt60: f32) -> f32 {
        let mut rv = Reverb::new(ReverbSettings {
            rt60,
            damping_hz: 20_000.0,
            wet: 1.0,
        });
        let n = (SR * rt60 * 1.5) as usize;
        let mut input = vec![0.0; n];
        input[0] = 1.0;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        rv.process(&input, &mut l, &mut r);
        // Energy in 50 ms windows; fit the time between -5 and -35 dB.
        let w = (SR * 0.05) as usize;
        let e: Vec<f32> = l
            .chunks(w)
            .zip(r.chunks(w))
            .map(|(a, b)| a.iter().chain(b).map(|x| x * x).sum::<f32>())
            .collect();
        let e0 = e.iter().cloned().fold(0.0, f32::max);
        let db: Vec<f32> = e.iter().map(|x| 10.0 * (x / e0).log10()).collect();
        let t5 = db.iter().position(|&x| x < -5.0).unwrap() as f32 * 0.05;
        let t35 = db.iter().position(|&x| x < -35.0).unwrap() as f32 * 0.05;
        (t35 - t5) * 2.0
    }

    #[test]
    fn decay_time_follows_the_setting() {
        for rt in [0.8f32, 3.0] {
            let m = decay_time(rt);
            assert!((m - rt).abs() < rt * 0.2, "rt60 {rt}: measured {m}");
        }
    }
}
