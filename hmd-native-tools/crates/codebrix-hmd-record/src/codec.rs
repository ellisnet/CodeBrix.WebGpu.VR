//! A small lossless codec for 8-bit grey images ("rice1").
//!
//! It follows the structure of LOCO-I (the algorithm behind JPEG-LS, as
//! published by Weinberger, Seroussi and Sapiro, "The LOCO-I lossless image
//! compression algorithm", IEEE Transactions on Image Processing 9(8),
//! 2000), simplified:
//!
//! * Each pixel is predicted from its left (`a`), upper (`b`), upper-left
//!   (`c`) and upper-right (`d`) neighbours with the median edge detector:
//!   `min(a, b)` if `c >= max(a, b)`, `max(a, b)` if `c <= min(a, b)`,
//!   otherwise `a + b - c`.
//! * The prediction error, taken modulo 256 into -128..127, is folded to
//!   0..255 (0, -1, 1, -2, ... become 0, 1, 2, 3, ...) and written as a
//!   Golomb-Rice code: `q = m >> k` zero bits, a one bit, then the low `k`
//!   bits of `m`. If `q` would be 16 or more, 16 zero bits, a one bit and
//!   the 8 bits of `m` are written instead.
//! * `k` adapts per context: the context is the bit length (capped at 7) of
//!   the local activity `|d - b| + |b - c| + |c - a|`; each keeps the sum
//!   `A` of its folded errors and their count `N` (both halved when `N`
//!   reaches 64; they start at 4 and 1), and `k` is the smallest value with
//!   `N << k >= A`.
//! * Where all four neighbours are equal and the pixel is not the first of
//!   its row (flat areas, such as the dark frames exposed for controller
//!   LEDs; in the first coded row every pixel after the first, since there
//!   all four neighbours are the left one), a run of pixels equal to `a` is
//!   coded instead: its length (up to the end of the row) as a Golomb-Rice
//!   code with its own adaptive `k` (escape: 16 zero bits, a one bit, 16
//!   bits of the length). The pixel that ends a run before the end of the
//!   row is then coded normally.
//!
//! Rows above the coded area are not used: the first coded row predicts
//! from the left only. Bits are packed most significant first; the last byte
//! is padded with zero bits. A number of rows at the top (the camera
//! metadata row) can be stored verbatim in front of the coded data.

use std::fmt;

const ESCAPE_Q: u32 = 16;
const RESET: u32 = 64;
const CONTEXTS: usize = 8;

/// The coded data does not describe an image of the expected size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodecError(pub String);

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "image data: {}", self.0)
    }
}

impl std::error::Error for CodecError {}

/// Adaptive Golomb-Rice parameter.
#[derive(Clone, Copy)]
struct Adaptive {
    a: u32,
    n: u32,
    k: u32,
}

/// The smallest `k` (at most 15) with `n << k >= a`, without a loop.
#[inline]
fn rice_parameter(a: u32, n: u32) -> u32 {
    if a <= n {
        return 0;
    }
    let k = n.leading_zeros() - a.leading_zeros();
    (k + ((n << k) < a) as u32).min(15)
}

impl Adaptive {
    const START: Adaptive = Adaptive { a: 4, n: 1, k: 2 };

    #[inline]
    fn k(&self) -> u32 {
        self.k
    }

    #[inline]
    fn update(&mut self, value: u32) {
        self.a += value;
        self.n += 1;
        if self.n >= RESET {
            self.a >>= 1;
            self.n >>= 1;
        }
        self.k = rice_parameter(self.a, self.n);
    }
}

struct BitWriter<'a> {
    out: &'a mut Vec<u8>,
    acc: u64,
    bits: u32,
}

impl<'a> BitWriter<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Self { out, acc: 0, bits: 0 }
    }

    /// Writes the low `n` bits of `value`, `n` at most 32.
    #[inline]
    fn put(&mut self, value: u32, n: u32) {
        debug_assert!(n <= 32);
        self.acc = (self.acc << n) | (value as u64 & ((1u64 << n) - 1));
        self.bits += n;
        if self.bits >= 32 {
            self.bits -= 32;
            self.out
                .extend_from_slice(&((self.acc >> self.bits) as u32).to_be_bytes());
        }
    }

    /// Writes `value` as a Golomb-Rice code with parameter `k` and escape
    /// width `escape_bits`.
    #[inline]
    fn rice(&mut self, value: u32, k: u32, escape_bits: u32) {
        let q = value >> k;
        if q < ESCAPE_Q {
            self.put((1 << k) | (value & ((1 << k) - 1)), q + 1 + k);
        } else {
            self.put(1, ESCAPE_Q + 1);
            self.put(value, escape_bits);
        }
    }

    fn finish(mut self) {
        while self.bits >= 8 {
            self.bits -= 8;
            self.out.push((self.acc >> self.bits) as u8);
        }
        if self.bits > 0 {
            self.out.push((self.acc << (8 - self.bits)) as u8);
        }
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    /// Valid bits, left aligned.
    acc: u64,
    bits: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            acc: 0,
            bits: 0,
        }
    }

    /// Tops the accumulator up to at least 57 bits (fewer only at the end
    /// of the data).
    #[inline]
    fn refill(&mut self) {
        if self.bits > 56 {
            return;
        }
        if let Some(next) = self.data.get(self.pos..self.pos + 8) {
            // Eight bytes at once; the whole bytes that fit are consumed.
            // Bits of a partly fitting byte are ORed in again, unchanged,
            // by the next refill.
            let word = u64::from_be_bytes(next.try_into().expect("eight bytes"));
            self.acc |= word >> self.bits;
            let bytes = (63 - self.bits) / 8;
            self.pos += bytes as usize;
            self.bits += bytes * 8;
            return;
        }
        while self.bits <= 56 && self.pos < self.data.len() {
            self.acc |= (self.data[self.pos] as u64) << (56 - self.bits);
            self.bits += 8;
            self.pos += 1;
        }
    }

    #[inline]
    fn take(&mut self, n: u32) -> Result<u32, CodecError> {
        if n == 0 {
            return Ok(0);
        }
        if n > self.bits {
            return Err(CodecError("ends early".to_string()));
        }
        let value = (self.acc >> (64 - n)) as u32;
        self.acc <<= n;
        self.bits -= n;
        Ok(value)
    }

    #[inline]
    fn rice(&mut self, k: u32, escape_bits: u32) -> Result<u32, CodecError> {
        self.refill();
        let q = self.acc.leading_zeros();
        if q > ESCAPE_Q || q + 1 > self.bits {
            return Err(CodecError("bad or truncated code".to_string()));
        }
        self.acc <<= q + 1;
        self.bits -= q + 1;
        if q == ESCAPE_Q {
            self.take(escape_bits)
        } else {
            Ok((q << k) | self.take(k)?)
        }
    }
}

/// The median edge detector: `min(a, b)` if `c >= max(a, b)`, `max(a, b)`
/// if `c <= min(a, b)`, else `a + b - c`; that is `a + b - c` clamped to
/// `[min(a, b), max(a, b)]` (no branches: noisy images make them
/// unpredictable).
#[inline]
fn predict(a: u8, b: u8, c: u8) -> u8 {
    let (a, b, c) = (a as i32, b as i32, c as i32);
    (a + b - c).clamp(a.min(b), a.max(b)) as u8
}

#[inline]
fn context(a: u8, b: u8, c: u8, d: u8) -> usize {
    let activity = (d as i32 - b as i32).unsigned_abs()
        + (b as i32 - c as i32).unsigned_abs()
        + (c as i32 - a as i32).unsigned_abs();
    ((32 - activity.leading_zeros()) as usize).min(CONTEXTS - 1)
}

/// Folds a prediction error (mod 256, read as -128..127) to 0..255:
/// 0, -1, 1, -2, ... become 0, 1, 2, 3, ...
#[inline]
fn fold(error: u8) -> u32 {
    let e = error as i8 as i32;
    ((e << 1) ^ (e >> 31)) as u32
}

#[inline]
fn unfold(m: u32) -> u8 {
    ((m >> 1) as i32 ^ -((m & 1) as i32)) as u8
}

/// Neighbours of pixel `x` of a row, given the row above (`None` for the
/// first coded row) and the pixels of this row decoded so far.
#[inline]
fn neighbours(row: &[u8], above: Option<&[u8]>, x: usize) -> (u8, u8, u8, u8) {
    match above {
        Some(up) => {
            let b = up[x];
            let (a, c) = if x == 0 { (b, b) } else { (row[x - 1], up[x - 1]) };
            let d = if x + 1 < up.len() { up[x + 1] } else { b };
            (a, b, c, d)
        }
        None => {
            let a = if x == 0 { 0 } else { row[x - 1] };
            (a, a, a, a)
        }
    }
}

/// Encodes an image of `width` x `height` pixels (`image` holds exactly
/// that many bytes, row by row), the first `raw_rows` rows verbatim.
/// Appends to `out`.
///
/// # Panics
///
/// If `image` does not hold `width * height` bytes or `raw_rows > height`.
pub fn encode(image: &[u8], width: usize, height: usize, raw_rows: usize, out: &mut Vec<u8>) {
    assert_eq!(image.len(), width * height, "image size");
    assert!(raw_rows <= height);
    out.extend_from_slice(&image[..raw_rows * width]);
    let mut contexts = [Adaptive::START; CONTEXTS];
    let mut runs = Adaptive::START;
    let mut bits = BitWriter::new(out);
    for y in raw_rows..height {
        let row = &image[y * width..(y + 1) * width];
        let above = (y > raw_rows).then(|| &image[(y - 1) * width..y * width]);
        let mut x = 0;
        while x < width {
            let (mut a, mut b, mut c, mut d) = neighbours(row, above, x);
            if a == b && b == c && c == d && x > 0 {
                // Run of pixels equal to `a`.
                let length = row[x..].iter().take_while(|&&p| p == a).count();
                bits.rice(length as u32, runs.k(), 16);
                runs.update(length as u32);
                if length > 0 {
                    x += length;
                    if x == width {
                        break;
                    }
                    (a, b, c, d) = neighbours(row, above, x);
                }
                // The pixel that ends the run, coded normally below.
            }
            let ctx = context(a, b, c, d);
            let m = fold(row[x].wrapping_sub(predict(a, b, c)));
            let model = &mut contexts[ctx];
            bits.rice(m, model.k(), 8);
            model.update(m);
            x += 1;
        }
    }
    bits.finish();
}

/// Decodes what [`encode`] produced into `image` (`width * height` bytes).
pub fn decode(
    data: &[u8],
    width: usize,
    height: usize,
    raw_rows: usize,
    image: &mut [u8],
) -> Result<(), CodecError> {
    if image.len() != width * height || raw_rows > height {
        return Err(CodecError("wrong image size".to_string()));
    }
    let raw = raw_rows * width;
    if data.len() < raw {
        return Err(CodecError("shorter than its verbatim rows".to_string()));
    }
    image[..raw].copy_from_slice(&data[..raw]);
    let mut contexts = [Adaptive::START; CONTEXTS];
    let mut runs = Adaptive::START;
    let mut bits = BitReader::new(&data[raw..]);
    for y in raw_rows..height {
        let (done, rest) = image.split_at_mut(y * width);
        let row = &mut rest[..width];
        let above = (y > raw_rows).then(|| &done[(y - 1) * width..]);
        let mut x = 0;
        while x < width {
            let (mut a, mut b, mut c, mut d) = neighbours(row, above, x);
            if a == b && b == c && c == d && x > 0 {
                let length = bits.rice(runs.k(), 16)? as usize;
                runs.update(length as u32);
                if x + length > width {
                    return Err(CodecError("run beyond the end of a row".to_string()));
                }
                if length > 0 {
                    row[x..x + length].fill(a);
                    x += length;
                    if x == width {
                        break;
                    }
                    (a, b, c, d) = neighbours(row, above, x);
                }
            }
            let ctx = context(a, b, c, d);
            let model = &mut contexts[ctx];
            let m = bits.rice(model.k(), 8)?;
            if m > 255 {
                return Err(CodecError("value out of range".to_string()));
            }
            model.update(m);
            row[x] = predict(a, b, c).wrapping_add(unfold(m));
            x += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(image: &[u8], width: usize, height: usize, raw_rows: usize) -> usize {
        let mut coded = Vec::new();
        encode(image, width, height, raw_rows, &mut coded);
        let mut back = vec![0u8; image.len()];
        decode(&coded, width, height, raw_rows, &mut back).unwrap();
        assert_eq!(back, image);
        coded.len()
    }

    /// Pseudo-random bytes.
    fn noise(n: usize, seed: u64) -> Vec<u8> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (s >> 56) as u8
            })
            .collect()
    }

    #[test]
    fn folding_is_a_bijection() {
        for e in 0..=255u8 {
            let m = fold(e);
            assert!(m < 256);
            assert_eq!(unfold(m), e);
        }
        assert_eq!(fold(0), 0);
        assert_eq!(fold(255), 1); // -1
        assert_eq!(fold(1), 2);
    }

    #[test]
    fn rice_parameter_is_the_smallest_sufficient() {
        for n in 1..70u32 {
            for a in 0..5000u32 {
                let mut k = 0;
                while (n << k) < a && k < 15 {
                    k += 1;
                }
                assert_eq!(rice_parameter(a, n), k, "a {a} n {n}");
            }
        }
        let mut model = Adaptive::START;
        assert_eq!(model.k(), rice_parameter(4, 1));
        model.update(100);
        assert_eq!(model.k(), rice_parameter(104, 2));
    }

    #[test]
    fn images_of_every_kind_round_trip() {
        let (w, h) = (97, 31);
        // Random: incompressible, every escape path.
        let random = noise(w * h, 1);
        let size = round_trip(&random, w, h, 1);
        assert!(size < w * h * 3 / 2);
        // Flat: runs only.
        let flat = vec![7u8; w * h];
        // The verbatim row plus a few bits per row.
        assert!(round_trip(&flat, w, h, 1) < w + 60);
        // All zero, all 255, a gradient, stripes, sparse bright dots on
        // black (controller frames), dim noise.
        round_trip(&vec![0u8; w * h], w, h, 0);
        round_trip(&vec![255u8; w * h], w, h, 0);
        let gradient: Vec<u8> = (0..w * h).map(|i| ((i % w) * 2 + i / w) as u8).collect();
        assert!(round_trip(&gradient, w, h, 1) < w * h / 2);
        let stripes: Vec<u8> = (0..w * h).map(|i| if (i / 3) % 2 == 0 { 250 } else { 3 }).collect();
        round_trip(&stripes, w, h, 2);
        let mut dots = vec![4u8; w * h];
        for (i, r) in noise(40, 9).iter().enumerate() {
            dots[(*r as usize * 37 + i * 101) % (w * h)] = 255;
        }
        round_trip(&dots, w, h, 1);
        let dim: Vec<u8> = noise(w * h, 3).iter().map(|v| 4 + v % 5).collect();
        let size = round_trip(&dim, w, h, 1);
        assert!(size < w * h / 2, "dim noise took {size} bytes");
        // Degenerate sizes.
        round_trip(&[], 0, 0, 0);
        round_trip(&[5], 1, 1, 0);
        round_trip(&[5, 6, 7], 1, 3, 1);
        round_trip(&noise(5, 4), 5, 1, 1);
    }

    #[test]
    fn damaged_data_is_refused_or_differs() {
        let (w, h) = (64, 16);
        let image: Vec<u8> = noise(w * h, 5).iter().map(|v| v / 16).collect();
        let mut coded = Vec::new();
        encode(&image, w, h, 1, &mut coded);
        let mut back = vec![0u8; w * h];
        assert!(decode(&coded[..coded.len() / 2], w, h, 1, &mut back).is_err());
        assert!(decode(&coded, w, h + 1, 1, &mut back).is_err());
    }
}
