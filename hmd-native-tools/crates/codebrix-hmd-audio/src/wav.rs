//! A minimal WAV (RIFF, 16-bit PCM) writer and reader.

use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::Path;

/// Writes interleaved samples (-1..1, clamped) as a 16-bit PCM WAV file with
/// triangular dither.
pub fn write_wav(path: &Path, samples: &[f32], channels: u16, sample_rate: u32) -> io::Result<()> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)?;
    }
    let mut w = BufWriter::new(File::create(path)?);
    let data_len = (samples.len() * 2) as u32;
    let block_align = channels * 2;
    w.write_all(b"RIFF")?;
    w.write_all(&(36 + data_len).to_le_bytes())?;
    w.write_all(b"WAVE")?;
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?; // PCM
    w.write_all(&channels.to_le_bytes())?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&(sample_rate * u32::from(block_align)).to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_len.to_le_bytes())?;
    let mut rng = crate::dsp::Rng::new(1);
    for &s in samples {
        let dither = (rng.unit() - rng.unit()) / 32768.0;
        let v = ((s + dither).clamp(-1.0, 1.0) * 32767.0).round() as i16;
        w.write_all(&v.to_le_bytes())?;
    }
    w.flush()
}

/// Reads a 16-bit PCM WAV file: (interleaved samples, channels, sample
/// rate).
pub fn read_wav(path: &Path) -> io::Result<(Vec<f32>, u16, u32)> {
    let mut bytes = Vec::new();
    File::open(path)?.read_to_end(&mut bytes)?;
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "not a 16-bit PCM WAV file");
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad());
    }
    let mut pos = 12;
    let mut fmt = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = pos + 8;
        let end = (body + len).min(bytes.len());
        if id == b"fmt " && len >= 16 {
            let ch = u16::from_le_bytes([bytes[body + 2], bytes[body + 3]]);
            let sr = u32::from_le_bytes(bytes[body + 4..body + 8].try_into().unwrap());
            let bits = u16::from_le_bytes([bytes[body + 14], bytes[body + 15]]);
            if bits != 16 {
                return Err(bad());
            }
            fmt = Some((ch, sr));
        } else if id == b"data" {
            let (ch, sr) = fmt.ok_or_else(bad)?;
            let samples = bytes[body..end]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0)
                .collect();
            return Ok((samples, ch, sr));
        }
        pos = body + len + (len & 1);
    }
    Err(bad())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_round_trip() {
        let dir = std::env::temp_dir().join(format!("hmd-audio-wav-{}", std::process::id()));
        let path = dir.join("t.wav");
        let s: Vec<f32> = (0..200).map(|i| ((i as f32) * 0.05).sin() * 0.5).collect();
        write_wav(&path, &s, 2, 48_000).unwrap();
        let (r, ch, sr) = read_wav(&path).unwrap();
        assert_eq!((ch, sr, r.len()), (2, 48_000, 200));
        for (a, b) in s.iter().zip(&r) {
            assert!((a - b).abs() < 2.0 / 32768.0);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
