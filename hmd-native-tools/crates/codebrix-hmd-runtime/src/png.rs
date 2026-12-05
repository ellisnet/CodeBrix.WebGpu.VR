//! A small PNG writer for 8-bit RGB images: per-row filters and deflate compression with
//! the fixed Huffman codes (greedy LZ77 matching over a hash of three bytes). Rendered
//! scenes with large flat areas shrink to a fraction of their raw size.

/// CRC-32 (IEEE) of `bytes`, as PNG chunks need it.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in bytes.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

/// Bits written least significant first, as deflate packs them.
struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, bits: u32) {
        self.acc |= u64::from(value) << self.n;
        self.n += bits;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// A Huffman code, sent most significant bit first.
    fn code(&mut self, code: u32, bits: u32) {
        let reversed = code.reverse_bits() >> (32 - bits);
        self.put(reversed, bits);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

const LENGTH_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] =
    [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// The fixed literal/length code of `symbol` (0 to 287): (code, bits).
fn fixed_code(symbol: u32) -> (u32, u32) {
    match symbol {
        0..=143 => (0x30 + symbol, 8),
        144..=255 => (0x190 + symbol - 144, 9),
        256..=279 => (symbol - 256, 7),
        _ => (0xc0 + symbol - 280, 8),
    }
}

fn literal(w: &mut BitWriter, byte: u8) {
    let (c, b) = fixed_code(u32::from(byte));
    w.code(c, b);
}

fn length_distance(w: &mut BitWriter, length: usize, distance: usize) {
    let li = LENGTH_BASE.iter().rposition(|&b| usize::from(b) <= length).expect("length >= 3");
    let (c, b) = fixed_code(257 + li as u32);
    w.code(c, b);
    if LENGTH_EXTRA[li] > 0 {
        w.put((length - usize::from(LENGTH_BASE[li])) as u32, u32::from(LENGTH_EXTRA[li]));
    }
    let di = DIST_BASE.iter().rposition(|&b| usize::from(b) <= distance).expect("distance >= 1");
    w.code(di as u32, 5);
    if DIST_EXTRA[di] > 0 {
        w.put((distance - usize::from(DIST_BASE[di])) as u32, u32::from(DIST_EXTRA[di]));
    }
}

/// `data` as a zlib stream: one deflate block with the fixed Huffman codes.
pub fn zlib_compress(data: &[u8]) -> Vec<u8> {
    const WINDOW: usize = 32768;
    const HASH_BITS: u32 = 15;
    const CHAIN: usize = 16;
    let mut w = BitWriter { out: vec![0x78, 0x01], acc: 0, n: 0 };
    w.put(1, 1); // final block
    w.put(1, 2); // fixed Huffman codes
    let mut head = vec![usize::MAX; 1 << HASH_BITS];
    let mut prev = vec![usize::MAX; WINDOW];
    let hash = |i: usize| {
        let v = u32::from(data[i]) | u32::from(data[i + 1]) << 8 | u32::from(data[i + 2]) << 16;
        (v.wrapping_mul(0x9e37_79b1) >> (32 - HASH_BITS)) as usize
    };
    let insert = |i: usize, head: &mut [usize], prev: &mut [usize]| {
        if i + 2 < data.len() {
            let h = hash(i);
            prev[i % WINDOW] = head[h];
            head[h] = i;
        }
    };
    let mut i = 0;
    while i < data.len() {
        let mut best = (0usize, 0usize);
        if i + 2 < data.len() {
            let mut candidate = head[hash(i)];
            let mut steps = 0;
            while candidate != usize::MAX && i - candidate <= WINDOW && steps < CHAIN {
                let max = (data.len() - i).min(258);
                let mut l = 0;
                while l < max && data[candidate + l] == data[i + l] {
                    l += 1;
                }
                if l > best.0 {
                    best = (l, i - candidate);
                    if l == max {
                        break;
                    }
                }
                let next = prev[candidate % WINDOW];
                if next == usize::MAX || next >= candidate {
                    break;
                }
                candidate = next;
                steps += 1;
            }
        }
        if best.0 >= 3 {
            length_distance(&mut w, best.0, best.1);
            for k in i..i + best.0 {
                insert(k, &mut head, &mut prev);
            }
            i += best.0;
        } else {
            literal(&mut w, data[i]);
            insert(i, &mut head, &mut prev);
            i += 1;
        }
    }
    let (c, b) = fixed_code(256);
    w.code(c, b);
    let mut out = w.finish();
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn write_chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let crc = crc32(&png[start..]);
    png.extend_from_slice(&crc.to_be_bytes());
}

/// Encodes an 8-bit RGB image (`rgb`: rows top first, three bytes per pixel) as PNG.
///
/// # Panics
///
/// If `rgb` is not `3 * width * height` bytes long.
pub fn encode_rgb(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let row = 3 * width as usize;
    assert_eq!(rgb.len(), row * height as usize, "image size");
    // Each row with the filter (none, sub or up) whose output has the smallest sum.
    let mut raw = Vec::with_capacity((row + 1) * height as usize);
    let mut candidate = vec![0u8; row];
    let mut best = vec![0u8; row];
    for y in 0..height as usize {
        let line = &rgb[y * row..(y + 1) * row];
        let above = (y > 0).then(|| &rgb[(y - 1) * row..y * row]);
        let mut best_kind = 0u8;
        best.copy_from_slice(line);
        let score = |v: &[u8]| v.iter().map(|&b| u64::from((b as i8).unsigned_abs())).sum::<u64>();
        let mut best_score = score(line);
        for kind in [1u8, 2] {
            for x in 0..row {
                let reference = match kind {
                    1 if x >= 3 => line[x - 3],
                    2 => above.map_or(0, |a| a[x]),
                    _ => 0,
                };
                candidate[x] = line[x].wrapping_sub(reference);
            }
            let s = score(&candidate);
            if s < best_score {
                best_score = s;
                best_kind = kind;
                best.copy_from_slice(&candidate);
            }
        }
        raw.push(best_kind);
        raw.extend_from_slice(&best);
    }
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    write_chunk(&mut png, b"IHDR", &header);
    write_chunk(&mut png, b"IDAT", &zlib_compress(&raw));
    write_chunk(&mut png, b"IEND", &[]);
    png
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal inflater for the fixed-Huffman blocks written above (test only).
    fn inflate_fixed(z: &[u8]) -> Vec<u8> {
        assert_eq!(z[0], 0x78);
        let data = &z[2..z.len() - 4];
        let mut pos = 0usize;
        let mut bit = |n: u32| -> u32 {
            let mut v = 0;
            for k in 0..n {
                let b = (data[pos / 8] >> (pos % 8)) & 1;
                v |= u32::from(b) << k;
                pos += 1;
            }
            v
        };
        assert_eq!(bit(1), 1);
        assert_eq!(bit(2), 1);
        let mut out: Vec<u8> = Vec::new();
        loop {
            // Read a fixed literal/length code, most significant bit first.
            let mut code = 0u32;
            let mut len = 0;
            let symbol = loop {
                code = (code << 1) | bit(1);
                len += 1;
                match len {
                    7 if code <= 0x17 => break code + 256,
                    8 if (0x30..=0xbf).contains(&code) => break code - 0x30,
                    8 if (0xc0..=0xc7).contains(&code) => break code - 0xc0 + 280,
                    9 if (0x190..=0x1ff).contains(&code) => break code - 0x190 + 144,
                    9 => panic!("bad code"),
                    _ => {}
                }
            };
            match symbol {
                0..=255 => out.push(symbol as u8),
                256 => break,
                _ => {
                    let li = (symbol - 257) as usize;
                    let length = usize::from(LENGTH_BASE[li]) + bit(u32::from(LENGTH_EXTRA[li])) as usize;
                    let mut d = 0u32;
                    for _ in 0..5 {
                        d = (d << 1) | bit(1);
                    }
                    let di = d as usize;
                    let distance = usize::from(DIST_BASE[di]) + bit(u32::from(DIST_EXTRA[di])) as usize;
                    for _ in 0..length {
                        out.push(out[out.len() - distance]);
                    }
                }
            }
        }
        assert_eq!(adler32(&out).to_be_bytes(), z[z.len() - 4..]);
        out
    }

    #[test]
    fn compression_round_trips() {
        let mut data = Vec::new();
        let mut x = 12345u32;
        for i in 0..70000u32 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            data.push(if i % 1000 < 600 { (i / 1000) as u8 } else { (x >> 16) as u8 });
        }
        let z = zlib_compress(&data);
        assert!(z.len() < data.len() * 6 / 10, "{} of {}", z.len(), data.len());
        assert_eq!(inflate_fixed(&z), data);
        assert_eq!(inflate_fixed(&zlib_compress(&[])), Vec::<u8>::new());
        assert_eq!(inflate_fixed(&zlib_compress(b"ab")), b"ab");
        let runs = vec![7u8; 100_000];
        let z = zlib_compress(&runs);
        assert!(z.len() < 2000);
        assert_eq!(inflate_fixed(&z), runs);
    }

    #[test]
    fn png_has_the_expected_chunks() {
        let rgb: Vec<u8> = (0..4 * 3 * 3).map(|i| (i * 7) as u8).collect();
        let png = encode_rgb(4, 3, &rgb);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        // The image data inflates to filtered rows of the right length.
        let idat_len = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
        assert_eq!(&png[37..41], b"IDAT");
        let raw = inflate_fixed(&png[41..41 + idat_len]);
        assert_eq!(raw.len(), 3 * (1 + 12));
    }
}
