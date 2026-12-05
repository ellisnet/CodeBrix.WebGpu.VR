//! The CBDS container: the header, the section table, and record cursors that read fields with bounds checks.
//! Nothing here panics on any input: every read is checked and a malformed blob is an [`CbdsError`] that says what
//! is wrong and where (specification: hmd-native-tools/specs/cbds-format.md).

use std::fmt;

/// What is wrong with a CBDS blob (or what in it this reader cannot carry).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CbdsError(pub String);

impl CbdsError {
    /// An error with a message.
    pub fn new(message: impl Into<String>) -> CbdsError {
        CbdsError(message.into())
    }
}

impl fmt::Display for CbdsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CBDS: {}", self.0)
    }
}

impl std::error::Error for CbdsError {}

impl From<String> for CbdsError {
    fn from(message: String) -> CbdsError {
        CbdsError(message)
    }
}

/// The major version read; another is refused.
pub const MAJOR_VERSION: u16 = 1;
/// The minor version this reader knows; a higher one is read (trailing record fields skipped). A
/// LOWER one is refused: blobs are never stored, the writer and the reader ship together, and a
/// blob of an earlier minor version lacks sections this reader needs. Version 1.2 gave an SVG
/// resource (RSRC kind 2) its flag: bit 0, an SVG document SET (the document and the separate
/// documents its `<image>` elements name; specification section 7).
pub const MINOR_VERSION: u16 = 2;
/// An index meaning "none".
pub const NONE: u32 = u32::MAX;
/// The header's size, bytes.
pub const HEADER_SIZE: usize = 32;
/// A section table entry's size, bytes.
pub const TABLE_ENTRY_SIZE: usize = 24;
/// The largest number of sections a blob may declare.
pub const MAX_SECTIONS: usize = 1024;

/// The sections of version 1.2 (the same as 1.1's) and their record sizes (a blob must hold each, with at least this
/// record size), in the order a writer writes them.
pub const SECTIONS: &[(&str, usize)] = &[
    ("STRG", 1), ("U32S", 4), ("F32S", 4), ("BLOB", 1), ("SESN", 64), ("LAYR", 108), ("ELEM", 88), ("KLIN", 28), ("KARR", 32),
    ("KCIR", 32), ("KELL", 36), ("KREC", 40), ("KPLY", 32), ("KPTH", 56), ("KTXT", 60), ("KTBK", 64), ("TRUN", 36), ("TLOP", 52),
    ("KIMG", 52), ("KSPR", 36), ("SPSH", 12), ("KGRP", 8), ("KPAR", 12), ("PSYS", 16), ("PEMT", 112), ("PATH", 20), ("STRK", 36),
    ("FILL", 36), ("STOP", 8), ("EFCT", 36), ("MASK", 56), ("TRCK", 16), ("KEYF", 60), ("CURV", 8), ("BIND", 56), ("PTRV", 20),
    ("PTRN", 60), ("CAMR", 28), ("TRAN", 56), ("TIML", 24), ("CUES", 60), ("DBGO", 36), ("RSRC", 32), ("FONT", 28),
    // 1.1
    ("KNOI", 88), ("KBST", 44), ("KBSS", 84), ("BSAN", 36), ("PICK", 32), ("RULE", 40), ("BMOR", 40), ("FROP", 60), ("SFIN", 44),
    ("WSRC", 32), ("WREF", 72), ("WRFL", 36), ("RIPL", 128), ("RDRP", 24), ("SWEL", 20), ("SAFE", 36), ("SGDE", 68), ("SCRP", 16),
    ("SVGD", 24), ("KSVG", 108), ("SPRT", 56), ("LIMG", 12), ("LOTD", 12), ("KLOT", 92), ("KCAP", 40), ("CCUE", 84), ("CSTY", 116),
    ("FORM", 8), ("FMEM", 104), ("FSWY", 104), ("KOWN", 60),
];

/// One section as the table describes it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Section<'a> {
    pub(crate) tag: &'static str,
    pub(crate) record_size: usize,
    pub(crate) count: usize,
    pub(crate) bytes: &'a [u8],
}

/// A parsed container: the version and each known section's bytes.
pub(crate) struct Container<'a> {
    pub(crate) minor: u16,
    sections: Vec<Section<'a>>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

impl<'a> Container<'a> {
    /// Checks the header and the table and finds every section of this reader's version.
    pub(crate) fn parse(blob: &'a [u8]) -> Result<Container<'a>, CbdsError> {
        if blob.len() < HEADER_SIZE {
            return Err(CbdsError::new(format!("the blob is {} bytes, shorter than the {HEADER_SIZE}-byte header", blob.len())));
        }
        if &blob[0..4] != b"CBDS" {
            return Err(CbdsError::new("the blob does not start with \"CBDS\" (it is not a drawing description)"));
        }
        let major = u16_at(blob, 4).unwrap_or(0);
        let minor = u16_at(blob, 6).unwrap_or(0);
        if major != MAJOR_VERSION {
            return Err(CbdsError::new(format!("version {major}.{minor} is not readable: this reader reads major version {MAJOR_VERSION}")));
        }
        if minor < MINOR_VERSION {
            return Err(CbdsError::new(format!("version {major}.{minor} is older than this reader's {MAJOR_VERSION}.{MINOR_VERSION}: write the drawing again with the managed library that ships with this native library")));
        }
        let count = u32_at(blob, 8).unwrap_or(0) as usize;
        let total = u32_at(blob, 16).unwrap_or(0) as usize;
        if total != blob.len() {
            return Err(CbdsError::new(format!("the header says the blob is {total} bytes, but it is {}", blob.len())));
        }
        if count > MAX_SECTIONS {
            return Err(CbdsError::new(format!("the header declares {count} sections; at most {MAX_SECTIONS} are accepted")));
        }
        let table_end = HEADER_SIZE + count * TABLE_ENTRY_SIZE;
        if table_end > blob.len() {
            return Err(CbdsError::new(format!("the section table ({count} entries) runs past the end of the blob")));
        }
        let mut found: Vec<Option<Section<'a>>> = vec![None; SECTIONS.len()];
        for i in 0..count {
            let e = HEADER_SIZE + i * TABLE_ENTRY_SIZE;
            let tag_bytes = &blob[e..e + 4];
            let record_size = u32_at(blob, e + 4).unwrap_or(0) as usize;
            let records = u32_at(blob, e + 8).unwrap_or(0) as usize;
            let offset = u32_at(blob, e + 16).unwrap_or(0) as usize;
            let length = u32_at(blob, e + 20).unwrap_or(0) as usize;
            let Some(k) = SECTIONS.iter().position(|(t, _)| t.as_bytes() == tag_bytes) else {
                continue; // a section of a later minor version: skipped
            };
            let (tag, least) = SECTIONS[k];
            if found[k].is_some() {
                return Err(CbdsError::new(format!("section {tag} appears twice in the table")));
            }
            if record_size < least {
                return Err(CbdsError::new(format!("section {tag} has {record_size}-byte records; version {MAJOR_VERSION}.{MINOR_VERSION} needs at least {least}")));
            }
            if records.checked_mul(record_size) != Some(length) {
                return Err(CbdsError::new(format!("section {tag}: {records} records of {record_size} bytes do not make its length {length}")));
            }
            if offset < table_end || offset.checked_add(length).is_none_or(|end| end > blob.len()) {
                return Err(CbdsError::new(format!("section {tag} (offset {offset}, {length} bytes) lies outside the blob's sections")));
            }
            found[k] = Some(Section { tag, record_size, count: records, bytes: &blob[offset..offset + length] });
        }
        let mut sections = Vec::with_capacity(SECTIONS.len());
        for (k, s) in found.into_iter().enumerate() {
            match s {
                Some(s) => sections.push(s),
                None => return Err(CbdsError::new(format!("section {} is missing (version {MAJOR_VERSION}.{MINOR_VERSION} has every section, empty ones too)", SECTIONS[k].0))),
            }
        }
        Ok(Container { minor, sections })
    }

    /// A section by tag (every tag of the reader's version is present after `parse`).
    pub(crate) fn section(&self, tag: &str) -> Section<'a> {
        self.sections.iter().copied().find(|s| s.tag == tag).unwrap_or(Section { tag: "????", record_size: 1, count: 0, bytes: &[] })
    }

    /// A cursor over record `index` of a section.
    pub(crate) fn record(&self, tag: &str, index: u32) -> Result<Cursor<'a>, CbdsError> {
        let s = self.section(tag);
        let i = index as usize;
        if index == NONE || i >= s.count {
            return Err(CbdsError::new(format!("a record names {tag} {}, but the section holds {}", if index == NONE { "none".to_string() } else { index.to_string() }, s.count)));
        }
        Ok(Cursor { bytes: &s.bytes[i * s.record_size..(i + 1) * s.record_size], at: 0, what: s.tag })
    }

    /// `count` items of a number pool from `first` (4 bytes each).
    fn pool(&self, tag: &str, first: u32, count: u32) -> Result<&'a [u8], CbdsError> {
        let s = self.section(tag);
        let (first, count) = (first as usize, count as usize);
        match first.checked_add(count) {
            Some(end) if end <= s.count => Ok(&s.bytes[first * 4..end * 4]),
            _ => Err(CbdsError::new(format!("a range of {count} {tag} values from {first} runs past the pool's {} values", s.count))),
        }
    }

    /// A range of the f32 pool.
    pub(crate) fn floats(&self, first: u32, count: u32) -> Result<Vec<f32>, CbdsError> {
        Ok(self.pool("F32S", first, count)?.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
    }

    /// A range of the u32 pool.
    pub(crate) fn uints(&self, first: u32, count: u32) -> Result<Vec<u32>, CbdsError> {
        Ok(self.pool("U32S", first, count)?.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
    }

    /// A byte range of BLOB.
    pub(crate) fn blob(&self, first: u32, count: u32) -> Result<&'a [u8], CbdsError> {
        let s = self.section("BLOB");
        let (first, count) = (first as usize, count as usize);
        match first.checked_add(count) {
            Some(end) if end <= s.bytes.len() => Ok(&s.bytes[first..end]),
            _ => Err(CbdsError::new(format!("a range of {count} BLOB bytes from {first} runs past its {} bytes", s.bytes.len()))),
        }
    }

    /// A string of STRG (offset NONE: none).
    pub(crate) fn string(&self, (offset, length): (u32, u32)) -> Result<Option<String>, CbdsError> {
        if offset == NONE {
            return Ok(None);
        }
        let s = self.section("STRG");
        let (o, l) = (offset as usize, length as usize);
        let bytes = o.checked_add(l).and_then(|end| s.bytes.get(o..end)).ok_or_else(|| CbdsError::new(format!("a string of {l} bytes at {o} runs past STRG's {} bytes", s.bytes.len())))?;
        String::from_utf8(bytes.to_vec()).map(Some).map_err(|_| CbdsError::new(format!("the string at STRG {o} is not UTF-8")))
    }
}

/// A sequential reader of one record's fields.
pub(crate) struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
    what: &'static str,
}

impl Cursor<'_> {
    /// The bytes of the record not read yet (fields a later writer appended to a record are read only when there).
    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], CbdsError> {
        let end = self.at + N;
        let v = self.bytes.get(self.at..end).and_then(|s| s.try_into().ok()).ok_or_else(|| CbdsError::new(format!("a {} record is shorter than its fields", self.what)))?;
        self.at = end;
        Ok(v)
    }

    pub(crate) fn u32(&mut self) -> Result<u32, CbdsError> {
        Ok(u32::from_le_bytes(self.take()?))
    }

    pub(crate) fn i32(&mut self) -> Result<i32, CbdsError> {
        Ok(i32::from_le_bytes(self.take()?))
    }

    pub(crate) fn i64(&mut self) -> Result<i64, CbdsError> {
        Ok(i64::from_le_bytes(self.take()?))
    }

    pub(crate) fn u64(&mut self) -> Result<u64, CbdsError> {
        Ok(u64::from_le_bytes(self.take()?))
    }

    pub(crate) fn f32(&mut self) -> Result<f32, CbdsError> {
        Ok(f32::from_le_bytes(self.take()?))
    }

    /// A finite f32 (`field` names it in the error).
    pub(crate) fn finite(&mut self, field: &str) -> Result<f32, CbdsError> {
        let v = self.f32()?;
        if v.is_finite() { Ok(v) } else { Err(CbdsError::new(format!("{}.{field} is {v}; it must be finite", self.what))) }
    }

    pub(crate) fn f64(&mut self) -> Result<f64, CbdsError> {
        Ok(f64::from_le_bytes(self.take()?))
    }

    pub(crate) fn bool(&mut self) -> Result<bool, CbdsError> {
        match self.u32()? {
            0 => Ok(false),
            1 => Ok(true),
            v => Err(CbdsError::new(format!("a {} record holds {v} where a flag (0 or 1) belongs", self.what))),
        }
    }

    pub(crate) fn color(&mut self) -> Result<crate::Color, CbdsError> {
        let [r, g, b, a] = self.take::<4>()?;
        Ok(crate::Color::from_rgba(r, g, b, a))
    }

    pub(crate) fn optional_color(&mut self) -> Result<Option<crate::Color>, CbdsError> {
        let present = self.bool()?;
        let c = self.color()?;
        Ok(present.then_some(c))
    }

    pub(crate) fn point(&mut self) -> Result<crate::PointF, CbdsError> {
        let x = self.finite("x")?;
        let y = self.finite("y")?;
        Ok(crate::PointF::new(x, y))
    }

    pub(crate) fn rect(&mut self) -> Result<crate::RectangleF, CbdsError> {
        let x = self.finite("x")?;
        let y = self.finite("y")?;
        let w = self.finite("width")?;
        let h = self.finite("height")?;
        Ok(crate::RectangleF::new(x, y, w, h))
    }

    /// A finite f64 (`field` names it in the error).
    pub(crate) fn finite64(&mut self, field: &str) -> Result<f64, CbdsError> {
        let v = self.f64()?;
        if v.is_finite() { Ok(v) } else { Err(CbdsError::new(format!("{}.{field} is {v}; it must be finite", self.what))) }
    }

    /// An optional f64: NaN = none; an infinity is refused (`field` names it in the error).
    pub(crate) fn optional64(&mut self, field: &str) -> Result<Option<f64>, CbdsError> {
        let v = self.f64()?;
        if v.is_nan() {
            Ok(None)
        } else if v.is_finite() {
            Ok(Some(v))
        } else {
            Err(CbdsError::new(format!("{}.{field} is infinite", self.what)))
        }
    }

    pub(crate) fn range(&mut self) -> Result<(u32, u32), CbdsError> {
        Ok((self.u32()?, self.u32()?))
    }

    /// A string reference (offset, length).
    pub(crate) fn str_ref(&mut self) -> Result<(u32, u32), CbdsError> {
        self.range()
    }

    /// A time window: start, end; NaN = open.
    pub(crate) fn window(&mut self) -> Result<(Option<f64>, Option<f64>), CbdsError> {
        let s = self.f64()?;
        let e = self.f64()?;
        let open = |v: f64| if v.is_nan() { Ok(None) } else if v.is_infinite() { Err(CbdsError::new(format!("a {} time window bound is infinite", self.what))) } else { Ok(Some(v)) };
        Ok((open(s)?, open(e)?))
    }
}
