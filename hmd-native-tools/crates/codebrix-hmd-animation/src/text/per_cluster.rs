//! Per-cluster shaping ([`TextShapingMode::PerCluster`](crate::text::TextShapingMode::PerCluster)):
//! the text layout of CodeBrix.Imaging.Drawing's earlier versions, rule for rule. That layout runs
//! on CodeBrix.Imaging's font stack, and every rule below is that stack's:
//!
//! * THE LINE THE FONT STACK SEES. A run's text is ordered by the Unicode bidirectional algorithm
//!   (paragraph direction from its first strong character, no explicit embeddings); each level run
//!   is shaped in its own direction (harfrust, kerning as asked) and the runs are put in visual
//!   order. The glyphs then come left to right, each knowing the character it was made for (the
//!   first of a ligature's characters; the glyphs one character became all name it). Variation
//!   selectors make no glyph.
//! * GLYPH WIDTHS. A character's advance is its first glyph's (kerning included) - a tab's times
//!   four, a zero width joiner's or non-joiner's 0, a character shaped into several glyphs the sum
//!   of theirs - scaled by `size / (units per em x 72)` and then by 72 (the font stack's points at
//!   72 dots per inch, in its float order). Every glyph of the character reports that width, except
//!   that a glyph whose character advances by 0 (a combining mark) reports its ink's right edge
//!   instead: left side bearing plus width, which is NEGATIVE for a mark drawn left of its pen.
//! * CLUSTERS, by the glyphs' characters in drawing order: a glyph whose character is the next one
//!   not yet given to a cluster starts a cluster; one whose character comes later starts a cluster
//!   there (the characters between - a ligature's - join the cluster before; at the very start
//!   they join the first); a glyph whose character came before, or repeats the previous glyph's,
//!   adds its width to the cluster before. A default-ignorable character's glyph adds 0. Each
//!   cluster runs to the next one's start. So a combining mark typed on its own after a base the
//!   font has no single glyph for is a cluster of its own (and its width pulls what follows left),
//!   and a right-to-left stretch inside a run is scrambled (its glyphs come in visual order).
//! * DRAWING. Each cluster's characters are laid out again ALONE by the same rules (a line of their
//!   own) and drawn from the cluster's pen: each character's glyphs at the character's pen plus
//!   their own positioning offsets, the pen moving by the character's advance. That line's
//!   baseline sits below the cluster's top (the paragraph's baseline minus the font's ascent) by
//!   the LARGEST ascent of its characters, where a glyph that reaches above the font's ascender
//!   (top side bearing below 0: ascender minus the glyph's top, or the font's vertical metrics when
//!   it has them) raises its character's ascent by that much - so such a glyph is drawn LOWER than
//!   the baseline by its excess.
//!
//! A run of a single line of text that is neither tracked nor drawing missing characters in a mode
//! of its own is laid out as ONE such line (marks then sit on their bases through the font's
//! positioning, and the whole line drops when one glyph is taller than the ascender) and is as wide
//! as the sum of every glyph's width.

use harfrust::font::Source;
use harfrust::{Buffer, ClusterLevel, Direction, Script, ShapeOptions, ShaperFont};

use crate::text::font_face::FontFace;
use crate::text::text_layout_engine::{font_line_metrics, is_no_break_space};
use crate::text::text_shaping::{is_context_break, TAB_WIDTH};


/// The combining grapheme joiner: invisible, and a blocker of canonical composition and
/// reordering.
const BLOCKER: char = '\u{034F}';

/// One glyph of the line the font stack lays out, in drawing order: its id, the byte offset of
/// the character it was made for, and its advance and offsets in font units (kerning and
/// positioning applied).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LineGlyph {
    pub(crate) glyph_id: u32,
    pub(crate) character: usize,
    pub(crate) x_advance: i32,
    pub(crate) x_offset: i32,
    pub(crate) y_offset: i32,
}

/// A cluster of per-cluster shaping: where its characters are (byte offsets into the shaped text),
/// its advance (calibrated units) and how it breaks.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PerClusterSpan {
    pub(crate) start: usize,
    pub(crate) length: usize,
    pub(crate) advance: f32,
    pub(crate) is_white_space: bool,
    pub(crate) is_breaking_space: bool,
}

/// One glyph to draw from a per-cluster line: its id, its x from the line's pen start and its y
/// UP from the line's own baseline (calibrated units).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DrawGlyph {
    pub(crate) glyph_id: u32,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// A line laid out alone for drawing: its glyphs and how far its baseline lies below the top of
/// its line box, in the font stack's POINTS (calibrated units / 72) - the font's ascent, or more
/// when a glyph is taller.
#[derive(Clone, Debug)]
pub(crate) struct DrawnLine {
    pub(crate) glyphs: Vec<DrawGlyph>,
    ascent_points: f32,
}

impl DrawnLine {
    /// The baseline the line's glyphs are drawn on when its line box's top is `top` (calibrated
    /// units, y down), in the font stack's arithmetic: the top in points plus the line's ascent,
    /// back to units.
    pub(crate) fn baseline_below(&self, top: f32) -> f32 {
        (top / 72.0 + self.ascent_points) * 72.0
    }
}

/// The top of a per-cluster line's box: the paragraph's baseline minus the font's ascent
/// (`ascender x size / units per em`, in that order).
pub(crate) fn line_top(face: &FontFace, size: f32, baseline: f32) -> f32 {
    let (ascender, _, _) = font_line_metrics(face);
    baseline - (ascender as i16 as f32) * size / face.units_per_em
}

/// The font stack's scale from font units to its points (`size / (units per em x 72)`).
fn point_scale(face: &FontFace, size: f32) -> f32 {
    size / (face.units_per_em * 72.0)
}

/// The glyphs of `text` as the font stack lays them out in one line, in drawing order.
pub(crate) fn line_glyphs(face: &FontFace, text: &str, kerning: bool) -> Vec<LineGlyph> {
    let mut glyphs = Vec::new();
    for run in visual_runs(text) {
        // The font stack's positioning does not look past a soft hyphen, a zero width space, a word
        // joiner or a direction mark (no kerning across them), so the run is shaped in pieces
        // that end at each of them (in drawing order: right to left for a right-to-left run).
        let mut pieces: Vec<(usize, usize)> = Vec::new();
        let mut from = run.start;
        for (offset, c) in text[run.start..run.end].char_indices() {
            if is_context_break(c) {
                let at = run.start + offset;
                pieces.push((from, at));
                pieces.push((at, at + c.len_utf8()));
                from = at + c.len_utf8();
            }
        }
        pieces.push((from, run.end));
        if run.right_to_left {
            pieces.reverse();
        }
        for (start, end) in pieces {
            shape_run(face, text, start, end, run.right_to_left, kerning, &mut glyphs);
        }
    }
    glyphs.retain(|g| !text[g.character..].chars().next().is_some_and(is_variation_selector));
    glyphs
}

/// Shapes one level run in its direction and appends its glyphs (harfrust gives them in drawing
/// order for either direction), each naming its own character.
fn shape_run(face: &FontFace, text: &str, start: usize, end: usize, right_to_left: bool, kerning: bool, out: &mut Vec<LineGlyph>) {
    let piece = &text[start..end];
    if piece.is_empty() {
        return;
    }
    // The font stack never composes or reorders characters (a base and a combining mark typed
    // after it stay two characters even when the font has the composed letter), so each combining
    // mark is shaped behind a combining grapheme joiner, which blocks the shaper's normalization
    // and is dropped again below; `origin[i]` is the byte of `piece` the shaped text's byte i is.
    let mut shaped_text = String::with_capacity(piece.len() + 8);
    let mut origin: Vec<usize> = Vec::with_capacity(piece.len() + 8);
    for (offset, c) in piece.char_indices() {
        if harfrust::unicode::combining_class(c as u32) != 0 {
            shaped_text.push(BLOCKER);
            origin.extend(std::iter::repeat_n(usize::MAX, BLOCKER.len_utf8()));
        }
        shaped_text.push(c);
        origin.extend((0..c.len_utf8()).map(|i| offset + i));
    }
    let shaper = ShaperFont::new(&face.font);
    let mut buffer = Buffer::new();
    buffer.push_str(&shaped_text);
    buffer.set_direction(if right_to_left { Direction::RightToLeft } else { Direction::LeftToRight });
    buffer.set_cluster_level(ClusterLevel::Characters);
    buffer.guess_segment_properties();
    let script: Option<Script> = buffer.script();
    let plan = face.plan(buffer.direction(), script, kerning);
    let features: Vec<harfrust::Feature> = if kerning { Vec::new() } else { vec![harfrust::Feature::new(harfrust::Tag::new(b"kern"), 0, ..)] };
    if harfrust::shape(&shaper, &mut buffer, ShapeOptions::new().plan(Some(&plan)).features(&features)).is_err() {
        return;
    }
    let missing = face.missing_advance() as i32;
    for (info, position) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
        let at = origin.get(info.cluster as usize).copied().unwrap_or(usize::MAX);
        if at == usize::MAX {
            continue;
        }
        // The shaper zeroes a combining mark's advance; the font stack keeps the font's own (most
        // fonts give marks none; a monospaced font gives them a whole cell).
        let character = piece[at..].chars().next().unwrap_or('\0');
        // The shaper hides an invisible character; the font stack keeps the glyph the font maps it
        // to (its .notdef when it maps none) and advances by it - except a lone joiner or
        // non-joiner, which advances by nothing - but draws nothing for it.
        let invisible = is_ignorable(character);
        let glyph_id = if invisible { face.glyph_for_char(character).unwrap_or(0) } else { info.glyph_id };
        let x_advance = if invisible && matches!(character, '\u{200C}' | '\u{200D}') {
            0
        } else if invisible {
            if glyph_id == 0 { missing } else { face.advance_of(glyph_id) as i32 }
        } else if info.glyph_id == 0 {
            missing
        } else if position.x_advance == 0 && harfrust::unicode::combining_class(character as u32) != 0 {
            face.advance_of(info.glyph_id) as i32
        } else {
            position.x_advance
        };
        out.push(LineGlyph { glyph_id, character: start + at, x_advance, x_offset: position.x_offset, y_offset: position.y_offset });
    }
}

/// The glyphs of a line grouped by character, in drawing order: each group's glyph range.
fn character_groups(glyphs: &[LineGlyph]) -> Vec<(usize, usize)> {
    let mut groups = Vec::new();
    let mut i = 0;
    while i < glyphs.len() {
        let mut j = i + 1;
        while j < glyphs.len() && glyphs[j].character == glyphs[i].character {
            j += 1;
        }
        groups.push((i, j));
        i = j;
    }
    groups
}

/// A character's advance in font units by the font stack's rules (first glyph's; a tab's times
/// four; a lone joiner's 0; several glyphs' sum).
fn character_units(text: &str, glyphs: &[LineGlyph], group: (usize, usize)) -> f32 {
    let first = &glyphs[group.0];
    let character = text[first.character..].chars().next().unwrap_or('\0');
    let mut units = first.x_advance as f32;
    if character == '\t' {
        units *= TAB_WIDTH;
    } else if group.1 - group.0 == 1 && matches!(character, '\u{200C}' | '\u{200D}') {
        units = 0.0;
    } else if !is_line_break(character) {
        for g in &glyphs[group.0 + 1..group.1] {
            units += g.x_advance as f32;
        }
    }
    units
}

/// Each glyph's width as the font stack measures it (calibrated units), paired with its
/// character - the input of the cluster rule.
pub(crate) fn glyph_widths(face: &FontFace, text: &str, glyphs: &[LineGlyph], size: f32) -> Vec<(char, f32)> {
    let s = point_scale(face, size);
    let mut widths = Vec::with_capacity(glyphs.len());
    for group in character_groups(glyphs) {
        let scaled = character_units(text, glyphs, group) * s;
        for g in &glyphs[group.0..group.1] {
            let character = text[g.character..].chars().next().unwrap_or('\0');
            let advance = if scaled == 0.0 { ink_right(face, g.glyph_id) * s } else { scaled };
            widths.push((character, advance * 72.0));
        }
    }
    widths
}

/// A glyph's left side bearing plus its width (font units), as the font stack adds them: the
/// bearing from the font's horizontal metrics table and the width of the box around the
/// outline's points (0 for a glyph without ink). A font with variations has its bearing varied
/// with its outline, so there the box's right edge is taken.
fn ink_right(face: &FontFace, glyph_id: u32) -> f32 {
    let bounds = face.outline(glyph_id).bounds;
    let width = bounds.map_or(0.0, |b| (b.x1 - b.x0) as f32);
    match hmtx_left_side_bearing(face, glyph_id) {
        Some(lsb) => lsb as f32 + width,
        None => bounds.map_or(0.0, |b| b.x1 as f32),
    }
}

/// A glyph's left side bearing in the font's `hmtx` table (None for a font with glyph
/// variations, or when the table cannot be read).
fn hmtx_left_side_bearing(face: &FontFace, glyph_id: u32) -> Option<i16> {
    let Source::Blob(blob) = face.font.source() else { return None };
    let data: &[u8] = blob.as_ref();
    if table(data, b"gvar").is_some() {
        return None;
    }
    let hhea = table(data, b"hhea")?;
    let hmtx = table(data, b"hmtx")?;
    let long_metrics = u16::from_be_bytes([*hhea.get(34)?, *hhea.get(35)?]) as usize;
    if long_metrics == 0 {
        return None;
    }
    let g = glyph_id as usize;
    let at = if g < long_metrics { g * 4 + 2 } else { long_metrics * 4 + (g - long_metrics) * 2 };
    Some(i16::from_be_bytes([*hmtx.get(at)?, *hmtx.get(at + 1)?]))
}

/// The clusters of a run of text by the font stack's mapping of glyphs to characters (see the
/// module's rules), in the order they were made, with byte offsets into `text`.
pub(crate) fn clusters(face: &FontFace, text: &str, size: f32, kerning: bool) -> Vec<PerClusterSpan> {
    if text.is_empty() {
        return Vec::new();
    }
    let glyphs = line_glyphs(face, text, kerning);
    let widths = glyph_widths(face, text, &glyphs, size);
    let characters: Vec<(usize, char)> = text.char_indices().collect();
    let find_from = |from: usize, c: char| (from..characters.len()).find(|&i| characters[i].1 == c);
    let mut spans: Vec<PerClusterSpan> = Vec::new();
    let mut next = 0usize;
    let mut previous: Option<char> = None;
    for &(character, width) in &widths {
        let advance = if is_ignorable(character) { 0.0 } else { width };
        if next < characters.len() && characters[next].1 == character {
            spans.push(span(characters[next].0, advance));
            next += 1;
        } else {
            let found = if previous == Some(character) { None } else { find_from(next, character) };
            match found {
                Some(m) if !spans.is_empty() => {
                    spans.push(span(characters[m].0, advance));
                    next = m + 1;
                }
                Some(m) => {
                    spans.push(span(0, advance));
                    next = m + 1;
                }
                None if !spans.is_empty() => {
                    let last = spans.len() - 1;
                    spans[last].advance += advance;
                }
                None => {
                    spans.push(span(0, advance));
                    next = next.max(1);
                }
            }
        }
        previous = Some(character);
    }
    if spans.is_empty() {
        spans.push(span(0, 0.0));
    }
    for i in 0..spans.len() {
        let end = if i + 1 < spans.len() { spans[i + 1].start } else { text.len() };
        let start = spans[i].start.min(text.len());
        spans[i].length = end.saturating_sub(start);
        let piece = &text[start..start + spans[i].length];
        let white = !piece.is_empty() && piece.chars().all(char::is_whitespace);
        spans[i].is_white_space = white;
        spans[i].is_breaking_space = white && !piece.chars().any(is_no_break_space);
    }
    spans
}

fn span(start: usize, advance: f32) -> PerClusterSpan {
    PerClusterSpan { start, length: 0, advance, is_white_space: false, is_breaking_space: false }
}

/// The width of a line as the font stack measures it (the sum of every glyph's width).
pub(crate) fn measured_width(face: &FontFace, text: &str, size: f32, kerning: bool) -> f32 {
    let glyphs = line_glyphs(face, text, kerning);
    glyph_widths(face, text, &glyphs, size).iter().fold(0.0f32, |sum, w| sum + w.1)
}

/// `text` laid out alone as one line for drawing (see the module's DRAWING rule): its glyphs from
/// the pen start, y up from its own baseline, and that baseline's depth below the line box's top.
pub(crate) fn draw_line(face: &FontFace, text: &str, size: f32, kerning: bool) -> DrawnLine {
    let glyphs = line_glyphs(face, text, kerning);
    let s = point_scale(face, size);
    let unit = size / face.units_per_em;
    let (ascender, _, _) = font_line_metrics(face);
    let ascender_units = ascender as i16 as f32;
    let mut line_ascent = f32::NEG_INFINITY;
    let mut pen = 0.0f32;
    let mut drawn = Vec::with_capacity(glyphs.len());
    for group in character_groups(&glyphs) {
        let mut bearing = 0.0f32;
        let invisible = text[glyphs[group.0].character..].chars().next().is_some_and(is_ignorable);
        for g in &glyphs[group.0..group.1] {
            bearing = bearing.min(top_side_bearing(face, g.glyph_id, ascender_units));
            if !invisible {
                drawn.push(DrawGlyph { glyph_id: g.glyph_id, x: (pen + g.x_offset as f32 * s) * 72.0, y: g.y_offset as f32 * unit });
            }
        }
        let mut ascent = ascender_units * s;
        if bearing < 0.0 {
            ascent -= bearing * s;
        }
        line_ascent = line_ascent.max(ascent);
        pen += character_units(text, &glyphs, group) * s;
    }
    if !line_ascent.is_finite() {
        line_ascent = ascender_units * s;
    }
    DrawnLine { glyphs: drawn, ascent_points: line_ascent }
}

/// A glyph's top side bearing (font units) as the font stack takes it: from the font's vertical
/// metrics table when it has one, else the ascender minus the glyph's top (an ink-less glyph's
/// top is 0), cut to a whole number toward zero.
fn top_side_bearing(face: &FontFace, glyph_id: u32, ascender: f32) -> f32 {
    if let Some(tsb) = vmtx_top_side_bearing(face, glyph_id) {
        return tsb as f32;
    }
    let top = face.outline(glyph_id).bounds.map_or(0.0, |b| b.y1 as f32);
    ((ascender - top) as i16) as f32
}

/// The top side bearing a font's `vmtx` table gives a glyph (None: the font has no vertical
/// metrics, or they cannot be read).
fn vmtx_top_side_bearing(face: &FontFace, glyph_id: u32) -> Option<i16> {
    let Source::Blob(blob) = face.font.source() else { return None };
    let data: &[u8] = blob.as_ref();
    let vhea = table(data, b"vhea")?;
    let vmtx = table(data, b"vmtx")?;
    let long_metrics = u16::from_be_bytes([*vhea.get(34)?, *vhea.get(35)?]) as usize;
    if long_metrics == 0 {
        return None;
    }
    let g = glyph_id as usize;
    let at = if g < long_metrics { g * 4 + 2 } else { long_metrics * 4 + (g - long_metrics) * 2 };
    Some(i16::from_be_bytes([*vmtx.get(at)?, *vmtx.get(at + 1)?]))
}

/// A table's bytes in the first font of a font file or collection.
fn table<'a>(data: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let be32 = |at: usize| data.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let mut base = 0usize;
    if data.get(0..4)? == b"ttcf" {
        base = be32(12)?;
    }
    let count = u16::from_be_bytes([*data.get(base + 4)?, *data.get(base + 5)?]) as usize;
    for i in 0..count {
        let record = base + 12 + i * 16;
        if data.get(record..record + 4)? == tag {
            let (offset, length) = (be32(record + 8)?, be32(record + 12)?);
            return data.get(offset..offset.checked_add(length)?);
        }
    }
    None
}

/// Unicode default-ignorable characters as the font stack's text code counts them (they advance by
/// nothing).
pub(crate) fn is_ignorable(c: char) -> bool {
    let v = c as u32;
    v >= 0x00AD
        && (v == 0x00AD
            || v == 0x034F
            || v == 0x061C
            || (0x17B4..=0x17B5).contains(&v)
            || (0x180B..=0x180F).contains(&v)
            || (0x200B..=0x200F).contains(&v)
            || (0x202A..=0x202E).contains(&v)
            || (0x2060..=0x206F).contains(&v)
            || (0xFE00..=0xFE0F).contains(&v)
            || v == 0xFEFF
            || (0xFFF0..=0xFFF8).contains(&v)
            || (0x1D173..=0x1D17A).contains(&v)
            || (0xE0000..=0xE0FFF).contains(&v))
}

fn is_variation_selector(c: char) -> bool {
    matches!(c as u32, 0x180B..=0x180D | 0x180F | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF)
}

fn is_line_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}')
}

// ---- The bidirectional order -------------------------------------------------------------

/// The bidirectional classes the ordering needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bidi {
    L,
    R,
    AL,
    EN,
    ES,
    ET,
    AN,
    CS,
    NSM,
    BN,
    B,
    S,
    WS,
    ON,
}

/// A character's bidirectional class: the strong right-to-left scripts by their blocks, numbers,
/// separators and terminators by the Unicode lists, combining marks by their combining class,
/// letters and digits of every other script left to right, everything else neutral.
fn bidi_class(c: char) -> Bidi {
    let v = c as u32;
    match c {
        '\t' | '\u{000B}' | '\u{001F}' => return Bidi::S,
        '\n' | '\r' | '\u{001C}'..='\u{001E}' | '\u{0085}' | '\u{2029}' => return Bidi::B,
        '\u{200E}' => return Bidi::L,
        '\u{200F}' => return Bidi::R,
        '\u{061C}' => return Bidi::AL,
        '0'..='9' | '\u{00B2}' | '\u{00B3}' | '\u{00B9}' | '\u{06F0}'..='\u{06F9}' | '\u{2070}' | '\u{2074}'..='\u{2079}' | '\u{2080}'..='\u{2089}' | '\u{FF10}'..='\u{FF19}' => return Bidi::EN,
        '\u{0660}'..='\u{0669}' | '\u{066B}' | '\u{066C}' => return Bidi::AN,
        '+' | '-' | '\u{207A}' | '\u{207B}' | '\u{208A}' | '\u{208B}' | '\u{2212}' | '\u{FB29}' | '\u{FE62}' | '\u{FE63}' | '\u{FF0B}' | '\u{FF0D}' => return Bidi::ES,
        '#' | '$' | '%' | '\u{00A2}'..='\u{00A5}' | '\u{00B0}' | '\u{00B1}' | '\u{0609}' | '\u{060A}' | '\u{066A}' | '\u{2030}'..='\u{2034}' | '\u{20A0}'..='\u{20CF}' | '\u{212E}' | '\u{2213}' | '\u{FE5F}' | '\u{FE69}' | '\u{FE6A}' | '\u{FF03}'..='\u{FF05}' | '\u{FFE0}' | '\u{FFE1}' | '\u{FFE5}' | '\u{FFE6}' => return Bidi::ET,
        ',' | '.' | '/' | ':' | '\u{00A0}' | '\u{060C}' | '\u{202F}' | '\u{2044}' | '\u{FE50}' | '\u{FE52}' | '\u{FE55}' | '\u{FF0C}' | '\u{FF0E}' | '\u{FF0F}' | '\u{FF1A}' => return Bidi::CS,
        _ => {}
    }
    if (0x202A..=0x202E).contains(&v) || (0x2066..=0x2069).contains(&v) || is_ignorable(c) {
        return Bidi::BN;
    }
    if c.is_whitespace() {
        return Bidi::WS;
    }
    if harfrust::unicode::combining_class(v) != 0 {
        return Bidi::NSM;
    }
    if (0x0600..=0x07BF).contains(&v) || (0x0860..=0x08FF).contains(&v) || (0xFB50..=0xFDFF).contains(&v) || (0xFE70..=0xFEFF).contains(&v) || (0x1EC70..=0x1EEFF).contains(&v) {
        return Bidi::AL;
    }
    if (0x0590..=0x05FF).contains(&v) || (0x07C0..=0x085F).contains(&v) || (0xFB1D..=0xFB4F).contains(&v) || (0x10800..=0x10FFF).contains(&v) || (0x1E800..=0x1EC6F).contains(&v) || (0x1EF00..=0x1EFFF).contains(&v) {
        return Bidi::R;
    }
    if c.is_alphanumeric() {
        return Bidi::L;
    }
    Bidi::ON
}

/// A level run of the bidirectional order: a byte range of the text and its direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VisualRun {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) right_to_left: bool,
}

/// The text's level runs in VISUAL order (left to right), by the Unicode bidirectional algorithm
/// without explicit embeddings: the paragraph's direction from its first strong character (left
/// to right without one), the weak and neutral rules W1-W7, N1-N2, the implicit levels I1-I2, the
/// trailing white space reset of L1 and the reversal of L2.
pub(crate) fn visual_runs(text: &str) -> Vec<VisualRun> {
    let characters: Vec<(usize, char)> = text.char_indices().collect();
    let n = characters.len();
    if n == 0 {
        return Vec::new();
    }
    let original: Vec<Bidi> = characters.iter().map(|&(_, c)| bidi_class(c)).collect();
    let paragraph: u8 = original.iter().find_map(|t| match t {
        Bidi::L => Some(0),
        Bidi::R | Bidi::AL => Some(1),
        _ => None,
    }).unwrap_or(0);
    if paragraph == 0 && !original.iter().any(|t| matches!(t, Bidi::R | Bidi::AL | Bidi::AN)) {
        return vec![VisualRun { start: 0, end: text.len(), right_to_left: false }];
    }
    let edge = if paragraph == 1 { Bidi::R } else { Bidi::L };

    // The rules work on the characters that are not boundary neutrals (X9); those take the level
    // of the character before them afterwards.
    let kept: Vec<usize> = (0..n).filter(|&i| original[i] != Bidi::BN).collect();
    let mut t: Vec<Bidi> = kept.iter().map(|&i| original[i]).collect();
    let m = t.len();
    // W1: a mark takes the class of the character before it (the paragraph's edge at the start).
    for i in 0..m {
        if t[i] == Bidi::NSM {
            t[i] = if i == 0 { edge } else { t[i - 1] };
        }
    }
    // W2: a European number after Arabic letters is an Arabic number. W3: Arabic letters are R.
    let mut last_strong = edge;
    for item in t.iter_mut() {
        match *item {
            Bidi::L | Bidi::R | Bidi::AL => last_strong = *item,
            Bidi::EN if last_strong == Bidi::AL => *item = Bidi::AN,
            _ => {}
        }
    }
    for item in t.iter_mut() {
        if *item == Bidi::AL {
            *item = Bidi::R;
        }
    }
    // W4: one separator between two numbers of a kind joins them.
    for i in 1..m.saturating_sub(1) {
        if t[i] == Bidi::ES && t[i - 1] == Bidi::EN && t[i + 1] == Bidi::EN {
            t[i] = Bidi::EN;
        } else if t[i] == Bidi::CS && t[i - 1] == t[i + 1] && matches!(t[i - 1], Bidi::EN | Bidi::AN) {
            t[i] = t[i - 1];
        }
    }
    // W5: terminators next to a European number become part of it.
    let mut i = 0;
    while i < m {
        if t[i] == Bidi::ET {
            let mut j = i;
            while j < m && t[j] == Bidi::ET {
                j += 1;
            }
            if (i > 0 && t[i - 1] == Bidi::EN) || (j < m && t[j] == Bidi::EN) {
                for item in &mut t[i..j] {
                    *item = Bidi::EN;
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    // W6: the other separators and terminators are neutral.
    for item in t.iter_mut() {
        if matches!(*item, Bidi::ES | Bidi::ET | Bidi::CS) {
            *item = Bidi::ON;
        }
    }
    // W7: a European number after left-to-right text is left to right.
    let mut last_strong = edge;
    for item in t.iter_mut() {
        match *item {
            Bidi::L | Bidi::R => last_strong = *item,
            Bidi::EN if last_strong == Bidi::L => *item = Bidi::L,
            _ => {}
        }
    }
    // N1/N2: a run of neutrals between two of one direction takes it (numbers count as R), else
    // the paragraph's.
    let strong = |b: Bidi| match b {
        Bidi::L => Some(Bidi::L),
        Bidi::R | Bidi::EN | Bidi::AN => Some(Bidi::R),
        _ => None,
    };
    let mut i = 0;
    while i < m {
        if strong(t[i]).is_none() {
            let mut j = i;
            while j < m && strong(t[j]).is_none() {
                j += 1;
            }
            let before = if i == 0 { edge } else { strong(t[i - 1]).unwrap_or(edge) };
            let after = if j == m { edge } else { strong(t[j]).unwrap_or(edge) };
            let resolved = if before == after { before } else { edge };
            for item in &mut t[i..j] {
                *item = resolved;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    // I1/I2: the levels.
    let mut levels = vec![paragraph; n];
    for (k, &index) in kept.iter().enumerate() {
        levels[index] = match (paragraph, t[k]) {
            (0, Bidi::R) => 1,
            (0, Bidi::AN) | (0, Bidi::EN) => 2,
            (1, Bidi::L) | (1, Bidi::EN) | (1, Bidi::AN) => 2,
            _ => paragraph,
        };
    }
    for i in 0..n {
        if original[i] == Bidi::BN {
            levels[i] = if i == 0 { paragraph } else { levels[i - 1] };
        }
    }
    // L1: separators, and white space before them or at the end, go back to the paragraph level.
    let mut trailing = true;
    for i in (0..n).rev() {
        match original[i] {
            Bidi::S | Bidi::B => {
                levels[i] = paragraph;
                trailing = true;
            }
            Bidi::WS | Bidi::BN if trailing => levels[i] = paragraph,
            _ => trailing = false,
        }
    }

    // Level runs in text order, then L2 on whole runs (a run's own order is its direction's).
    let mut runs: Vec<(usize, usize, u8)> = Vec::new();
    let mut s = 0;
    for i in 1..=n {
        if i == n || levels[i] != levels[s] {
            let start = characters[s].0;
            let end = if i == n { text.len() } else { characters[i].0 };
            runs.push((start, end, levels[s]));
            s = i;
        }
    }
    let highest = runs.iter().map(|r| r.2).max().unwrap_or(0);
    let lowest_odd = runs.iter().map(|r| r.2).filter(|l| l % 2 == 1).min().unwrap_or(highest + 1);
    let mut order: Vec<usize> = (0..runs.len()).collect();
    let mut level = highest;
    while level >= lowest_odd && level > 0 {
        let mut i = 0;
        while i < order.len() {
            if runs[order[i]].2 >= level {
                let mut j = i;
                while j < order.len() && runs[order[j]].2 >= level {
                    j += 1;
                }
                order[i..j].reverse();
                i = j;
            } else {
                i += 1;
            }
        }
        level -= 1;
    }
    order.into_iter().map(|r| VisualRun { start: runs[r].0, end: runs[r].1, right_to_left: runs[r].2 % 2 == 1 }).collect()
}
