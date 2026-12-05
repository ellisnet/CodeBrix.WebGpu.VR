//! Measurements on rendered audio, used by this crate's tests to check the
//! output without listening: levels, interaural time and level
//! differences, spectra and spectral shape, temporal patterns,
//! discontinuities.

use std::f32::consts::PI;

use crate::api::SR;

/// In-place radix-2 fast Fourier transform (iterative Cooley-Tukey). The
/// length must be a power of two.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f32;
        let (ws, wc) = ang.sin_cos();
        for start in (0..n).step_by(len) {
            let (mut wr, mut wi) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let a = start + k;
                let b = a + len / 2;
                let tr = re[b] * wr - im[b] * wi;
                let ti = re[b] * wi + im[b] * wr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nwr = wr * wc - wi * ws;
                wi = wr * ws + wi * wc;
                wr = nwr;
            }
        }
        len <<= 1;
    }
}

/// Splits interleaved stereo into left and right.
pub fn split_stereo(x: &[f32]) -> (Vec<f32>, Vec<f32>) {
    (
        x.iter().step_by(2).copied().collect(),
        x.iter().skip(1).step_by(2).copied().collect(),
    )
}

/// Root mean square.
pub fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

/// Root mean square in decibels relative to full scale.
pub fn rms_db(x: &[f32]) -> f32 {
    crate::dsp::gain_to_db(rms(x))
}

/// Largest absolute sample.
pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

/// Average power spectrum (Hann window, half-overlapping frames of `size`
/// samples), over the frames whose level is within 30 dB of the loudest
/// frame (so silence between calls does not dilute it). Bin k is at
/// k * 48000 / size Hz.
pub fn power_spectrum(x: &[f32], size: usize) -> Vec<f32> {
    let hop = size / 2;
    let window: Vec<f32> = (0..size)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / size as f32).cos())
        .collect();
    let frames: Vec<&[f32]> = x.windows(size).step_by(hop).collect();
    let energies: Vec<f32> = frames
        .iter()
        .map(|f| f.iter().map(|v| v * v).sum())
        .collect();
    let max_e = energies.iter().cloned().fold(0.0, f32::max);
    let mut acc = vec![0.0; size / 2];
    let mut count = 0;
    let mut re = vec![0.0; size];
    let mut im = vec![0.0; size];
    for (f, &e) in frames.iter().zip(&energies) {
        if e < max_e * 1e-3 || e == 0.0 {
            continue;
        }
        for i in 0..size {
            re[i] = f[i] * window[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        for k in 0..size / 2 {
            acc[k] += re[k] * re[k] + im[k] * im[k];
        }
        count += 1;
    }
    if count > 0 {
        acc.iter_mut().for_each(|v| *v /= count as f32);
    }
    acc
}

/// Level in decibels of `x` between `lo` and `hi` hertz (from the average
/// power spectrum with 4096-point frames).
pub fn band_level_db(x: &[f32], lo: f32, hi: f32) -> f32 {
    let size = 4096;
    let p = power_spectrum(x, size);
    let bin = SR / size as f32;
    let e: f32 = p
        .iter()
        .enumerate()
        .filter(|(k, _)| {
            let f = *k as f32 * bin;
            f >= lo && f < hi
        })
        .map(|(_, v)| v)
        .sum();
    10.0 * e.max(1e-30).log10()
}

/// Spectral and temporal features of a sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Features {
    /// Spectral centroid (power-weighted mean frequency), hertz.
    pub centroid_hz: f32,
    /// Spectral spread (power-weighted standard deviation), hertz.
    pub spread_hz: f32,
    /// Frequency below which 85 % of the power lies, hertz.
    pub rolloff_hz: f32,
    /// Spectral flatness (0 tonal .. 1 noise-like) between 100 Hz and 12 kHz.
    pub flatness: f32,
    /// Strongest amplitude-modulation rate between 2 and 60 Hz (the rhythm
    /// of pulses within and between calls), hertz.
    pub modulation_hz: f32,
    /// Fraction of 10 ms frames within 30 dB of the loudest one.
    pub active_fraction: f32,
    /// Sound onsets per second.
    pub onsets_per_s: f32,
}

/// Computes [`Features`] of a mono signal.
pub fn features(x: &[f32]) -> Features {
    let size = 2048;
    let p = power_spectrum(x, size);
    let bin = SR / size as f32;
    let total: f32 = p.iter().sum::<f32>().max(1e-30);
    let centroid = p
        .iter()
        .enumerate()
        .map(|(k, v)| k as f32 * bin * v)
        .sum::<f32>()
        / total;
    let spread = (p
        .iter()
        .enumerate()
        .map(|(k, v)| (k as f32 * bin - centroid).powi(2) * v)
        .sum::<f32>()
        / total)
        .sqrt();
    let mut acc = 0.0;
    let mut rolloff = 0.0;
    for (k, v) in p.iter().enumerate() {
        acc += v;
        if acc >= 0.85 * total {
            rolloff = k as f32 * bin;
            break;
        }
    }
    let lo = (100.0 / bin) as usize;
    let hi = (12_000.0 / bin) as usize;
    let band = &p[lo..hi];
    let geo = (band.iter().map(|v| (v + 1e-20).ln()).sum::<f32>() / band.len() as f32).exp();
    let arith = band.iter().sum::<f32>() / band.len() as f32;
    let flatness = geo / arith.max(1e-30);

    // Envelope at 1 kHz: mean absolute value per millisecond.
    let env: Vec<f32> = x
        .chunks(48)
        .map(|c| c.iter().map(|v| v.abs()).sum::<f32>() / c.len() as f32)
        .collect();
    let mean = env.iter().sum::<f32>() / env.len().max(1) as f32;
    let n = env.len().next_power_of_two().max(1024);
    let mut re = vec![0.0; n];
    let mut im = vec![0.0; n];
    for (i, v) in env.iter().enumerate() {
        re[i] = v - mean;
    }
    fft(&mut re, &mut im);
    let ebin = 1000.0 / n as f32;
    let mut best = (0.0, 0.0);
    for k in 1..n / 2 {
        let f = k as f32 * ebin;
        if !(2.0..=60.0).contains(&f) {
            continue;
        }
        let m = re[k] * re[k] + im[k] * im[k];
        if m > best.1 {
            best = (f, m);
        }
    }

    // Activity and onsets from 10 ms frame levels.
    let frames: Vec<f32> = x.chunks(480).map(rms).collect();
    let max_f = frames.iter().cloned().fold(0.0, f32::max).max(1e-12);
    let thr = max_f * 10f32.powf(-30.0 / 20.0);
    let active = frames.iter().filter(|&&v| v > thr).count();
    let onset_thr = max_f * 10f32.powf(-20.0 / 20.0);
    let mut onsets = 0;
    let mut above = false;
    for &v in &frames {
        if !above && v > onset_thr {
            onsets += 1;
            above = true;
        } else if above && v < onset_thr * 0.5 {
            above = false;
        }
    }
    Features {
        centroid_hz: centroid,
        spread_hz: spread,
        rolloff_hz: rolloff,
        flatness,
        modulation_hz: best.0,
        active_fraction: active as f32 / frames.len().max(1) as f32,
        onsets_per_s: onsets as f32 / (x.len() as f32 / SR),
    }
}

/// The lag in samples by which `left` trails `right`, from the maximum of
/// their cross-correlation within +-`max_lag` samples (refined by a parabola
/// through the peak). Positive: the sound reaches the right ear first.
pub fn interaural_lag(left: &[f32], right: &[f32], max_lag: usize) -> f32 {
    let n = left.len().min(right.len());
    let corr = |lag: isize| -> f32 {
        (max_lag..n - max_lag)
            .map(|i| left[i] * right[(i as isize - lag) as usize])
            .sum::<f32>()
    };
    let lags: Vec<(isize, f32)> = (-(max_lag as isize)..=max_lag as isize)
        .map(|l| (l, corr(l)))
        .collect();
    let (bi, _) = lags
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.1.total_cmp(&b.1.1))
        .map(|(i, v)| (i, v.1))
        .unwrap_or((0, 0.0));
    if bi == 0 || bi + 1 >= lags.len() {
        return lags[bi].0 as f32;
    }
    let (y0, y1, y2) = (lags[bi - 1].1, lags[bi].1, lags[bi + 1].1);
    let d = y0 - 2.0 * y1 + y2;
    let off = if d.abs() > 1e-12 {
        0.5 * (y0 - y2) / d
    } else {
        0.0
    };
    lags[bi].0 as f32 + off
}

/// Like [`interaural_lag`], but from the frequencies between `lo` and `hi`
/// hertz only (the cross-power spectrum is limited to that band before it
/// is transformed back). Low and high frequencies can have different
/// interaural delays, as with a real head.
pub fn interaural_lag_band(left: &[f32], right: &[f32], lo: f32, hi: f32, max_lag: usize) -> f32 {
    let len = left.len().min(right.len());
    let n = (2 * len).next_power_of_two();
    let mut lr = vec![0.0; n];
    let mut li = vec![0.0; n];
    let mut rr = vec![0.0; n];
    let mut ri = vec![0.0; n];
    lr[..len].copy_from_slice(&left[..len]);
    rr[..len].copy_from_slice(&right[..len]);
    fft(&mut lr, &mut li);
    fft(&mut rr, &mut ri);
    // C = L conj(R) inside the band (and its mirror), zero elsewhere; then
    // the inverse transform as conj(fft(conj(C))).
    let mut cr = vec![0.0; n];
    let mut ci = vec![0.0; n];
    for k in 0..n {
        let f = if k <= n / 2 { k } else { n - k } as f32 * SR / n as f32;
        if f >= lo && f <= hi {
            cr[k] = lr[k] * rr[k] + li[k] * ri[k];
            ci[k] = -(li[k] * rr[k] - lr[k] * ri[k]);
        }
    }
    fft(&mut cr, &mut ci);
    let at = |m: isize| cr[((m + n as isize) as usize) % n];
    let mut best = -(max_lag as isize);
    for m in -(max_lag as isize)..=max_lag as isize {
        if at(m) > at(best) {
            best = m;
        }
    }
    let (y0, y1, y2) = (at(best - 1), at(best), at(best + 1));
    let d = y0 - 2.0 * y1 + y2;
    best as f32
        + if d.abs() > 1e-20 {
            0.5 * (y0 - y2) / d
        } else {
            0.0
        }
}

/// The largest second difference `|x[n] - 2 x[n-1] + x[n-2]|`: a step or a
/// kink (a click) shows up as a large value; a smooth signal of amplitude A
/// and frequency f stays below A (2 pi f / 48000)^2.
pub fn max_second_difference(x: &[f32]) -> f32 {
    x.windows(3)
        .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_a_sine() {
        let n = 1024;
        let mut re: Vec<f32> = (0..n)
            .map(|i| (2.0 * PI * 64.0 * i as f32 / n as f32).sin())
            .collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let mags: Vec<f32> = (0..n / 2).map(|k| re[k].hypot(im[k])).collect();
        let k = mags
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert_eq!(k, 64);
        assert!((mags[64] - n as f32 / 2.0).abs() < 1.0);
    }

    #[test]
    fn lag_of_a_shifted_noise() {
        let mut rng = crate::dsp::Rng::new(3);
        let x: Vec<f32> = (0..20_000).map(|_| rng.bipolar()).collect();
        let left: Vec<f32> = (0..19_000).map(|i| x[i + 100 - 12]).collect();
        let right: Vec<f32> = (0..19_000).map(|i| x[i + 100]).collect();
        // The left signal is the right one delayed by 12 samples.
        let lag = interaural_lag(&left, &right, 40);
        assert!((lag - 12.0).abs() < 0.1, "{lag}");
        let lag = interaural_lag_band(&left, &right, 200.0, 8000.0, 40);
        assert!((lag - 12.0).abs() < 0.1, "{lag}");
    }
}
