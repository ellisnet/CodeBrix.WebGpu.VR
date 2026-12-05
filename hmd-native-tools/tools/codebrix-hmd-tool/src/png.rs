//! A minimal PNG writer for 8-bit grey and RGB images (camera frames and
//! debug drawings).
//!
//! The image data is stored without compression (deflate "stored" blocks),
//! which keeps the writer small and dependency-free; a 640 x 480 image takes
//! about 300 KiB.

/// Encodes an 8-bit grey image, given row by row, as a PNG file.
///
/// # Panics
///
/// If a row is not `width` bytes long or there are not `height` rows.
pub fn encode_grey<'a>(width: u32, height: u32, rows: impl Iterator<Item = &'a [u8]>) -> Vec<u8> {
    // Raw image data: each row is preceded by its filter type (0: none).
    let mut raw = Vec::with_capacity((width as usize + 1) * height as usize);
    let mut row_count = 0;
    for row in rows {
        assert_eq!(row.len(), width as usize, "row length differs from the width");
        raw.push(0);
        raw.extend_from_slice(row);
        row_count += 1;
    }
    assert_eq!(row_count, height, "row count differs from the height");

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    // Bit depth 8, colour type 0 (grey), compression 0, filter 0, no interlace.
    header.extend_from_slice(&[8, 0, 0, 0, 0]);
    write_chunk(&mut png, b"IHDR", &header);
    write_chunk(&mut png, b"IDAT", &zlib_stored(&raw));
    write_chunk(&mut png, b"IEND", &[]);
    png
}

/// Encodes an 8-bit RGB image, given row by row (three bytes per pixel),
/// as a PNG file.
///
/// # Panics
///
/// If a row is not `3 * width` bytes long or there are not `height` rows.
pub fn encode_rgb<'a>(width: u32, height: u32, rows: impl Iterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut raw = Vec::with_capacity((3 * width as usize + 1) * height as usize);
    let mut row_count = 0;
    for row in rows {
        assert_eq!(row.len(), 3 * width as usize, "row length differs from three times the width");
        raw.push(0);
        raw.extend_from_slice(row);
        row_count += 1;
    }
    assert_eq!(row_count, height, "row count differs from the height");
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    // Bit depth 8, colour type 2 (RGB), compression 0, filter 0, no interlace.
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    write_chunk(&mut png, b"IHDR", &header);
    write_chunk(&mut png, b"IDAT", &zlib_stored(&raw));
    write_chunk(&mut png, b"IEND", &[]);
    png
}

fn write_chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let crc = crc32(&png[start..]);
    png.extend_from_slice(&crc.to_be_bytes());
}

/// Wraps data in a zlib stream made of uncompressed deflate blocks.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    const MAX_BLOCK: usize = 65_535;
    let mut out = Vec::with_capacity(data.len() + data.len() / MAX_BLOCK * 5 + 16);
    // CMF: deflate, 32 KiB window; FLG: no dictionary, check bits so that
    // CMF * 256 + FLG is a multiple of 31.
    out.extend_from_slice(&[0x78, 0x01]);
    let mut blocks = data.chunks(MAX_BLOCK).peekable();
    if blocks.peek().is_none() {
        // An empty final stored block.
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(block) = blocks.next() {
        let last = blocks.peek().is_none();
        out.push(last as u8); // BFINAL, BTYPE 00 (stored)
        let length = block.len() as u16;
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&(!length).to_le_bytes());
        out.extend_from_slice(block);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// CRC-32 as PNG uses it (polynomial 0xEDB88320, reflected).
fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut n = 0;
        while n < 256 {
            let mut c = n as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
                k += 1;
            }
            table[n] = c;
            n += 1;
        }
        table
    };
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc = TABLE[((crc ^ byte as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xffff_ffff
}

/// Adler-32 checksum of zlib.
fn adler32(data: &[u8]) -> u32 {
    const MODULUS: u32 = 65_521;
    let (mut a, mut b) = (1u32, 0u32);
    // 5552 bytes is the most that can be summed before b may overflow.
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= MODULUS;
        b %= MODULUS;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_match_known_values() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        assert_eq!(adler32(&[]), 1);
        // Long input exercises the deferred modulo.
        let long = vec![0xffu8; 100_000];
        let (mut a, mut b) = (1u64, 0u64);
        for &x in &long {
            a = (a + x as u64) % 65_521;
            b = (b + a) % 65_521;
        }
        assert_eq!(adler32(&long), ((b << 16) | a) as u32);
    }

    /// Reads the stored blocks back out of a zlib stream.
    fn inflate_stored(stream: &[u8]) -> Vec<u8> {
        assert_eq!(&stream[..2], &[0x78, 0x01]);
        // zlib requires the two header bytes, read big-endian, to be a
        // multiple of 31.
        assert_eq!(u16::from_be_bytes([stream[0], stream[1]]) % 31, 0);
        let mut out = Vec::new();
        let mut i = 2;
        loop {
            let last = stream[i] & 1 == 1;
            assert_eq!(stream[i] >> 1, 0, "stored block");
            let length = u16::from_le_bytes([stream[i + 1], stream[i + 2]]);
            let check = u16::from_le_bytes([stream[i + 3], stream[i + 4]]);
            assert_eq!(length, !check);
            out.extend_from_slice(&stream[i + 5..i + 5 + length as usize]);
            i += 5 + length as usize;
            if last {
                break;
            }
        }
        let adler = u32::from_be_bytes(stream[i..i + 4].try_into().unwrap());
        assert_eq!(adler, adler32(&out));
        assert_eq!(i + 4, stream.len());
        out
    }

    #[test]
    fn rgb_image_has_colour_type_two() {
        let pixels = [7u8; 3 * 4 * 2];
        let png = encode_rgb(4, 2, pixels.chunks(12));
        // IHDR data starts at byte 16: width, height, depth, colour type.
        assert_eq!(&png[16..26], &[0, 0, 0, 4, 0, 0, 0, 2, 8, 2]);
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    #[test]
    fn image_is_encoded_as_valid_png() {
        // 300 x 300 needs more than one stored block.
        let (width, height) = (300u32, 300u32);
        let pixels: Vec<u8> = (0..width * height).map(|i| (i % 251) as u8).collect();
        let png = encode_grey(width, height, pixels.chunks(width as usize));
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");

        let mut chunks = Vec::new();
        let mut i = 8;
        while i < png.len() {
            let length = u32::from_be_bytes(png[i..i + 4].try_into().unwrap()) as usize;
            let kind = png[i + 4..i + 8].to_vec();
            let data = png[i + 8..i + 8 + length].to_vec();
            let crc = u32::from_be_bytes(png[i + 8 + length..i + 12 + length].try_into().unwrap());
            assert_eq!(crc, crc32(&png[i + 4..i + 8 + length]));
            chunks.push((kind, data));
            i += 12 + length;
        }
        let kinds: Vec<&[u8]> = chunks.iter().map(|c| c.0.as_slice()).collect();
        assert_eq!(kinds, vec![&b"IHDR"[..], b"IDAT", b"IEND"]);
        assert_eq!(&chunks[0].1[..8], &[0, 0, 1, 44, 0, 0, 1, 44]);
        assert_eq!(&chunks[0].1[8..], &[8, 0, 0, 0, 0]);

        let raw = inflate_stored(&chunks[1].1);
        assert_eq!(raw.len(), (width as usize + 1) * height as usize);
        for (y, row) in raw.chunks(width as usize + 1).enumerate() {
            assert_eq!(row[0], 0);
            assert_eq!(&row[1..], &pixels[y * width as usize..(y + 1) * width as usize]);
        }
    }
}
