//! The C functions of fonts and text (#33-39), textures (#40, #41, #43), models (#44, #46),
//! instances (#47-53, #55-57 and #48a), levels of detail (#58, #59), animation (#61-63),
//! meshes and materials (#64-66), the scene's look (#67, #72-77, #79, #80) and text panels
//! (#100), numbered as in the header's function list (ABI 1.1). The rules of the crate
//! documentation apply to every one; the structs are in [`crate::types_scene`].
//!
//! TEXT INDICES are UTF-8 byte offsets into the text given (the managed side maps them to its
//! own string indices).

use std::sync::Arc;
use std::time::Duration;

use codebrix_hmd_session::codebrix_hmd_gpu::text as t;
use codebrix_hmd_session::codebrix_hmd_graphics as g;
use codebrix_hmd_session::codebrix_hmd_graphics::glam::{Mat4 as GMat4, Quat, Vec2 as GVec2, Vec3 as GVec3, Vec4 as GVec4};
use codebrix_hmd_session::fonts::{self, FontRef, TextStyle};
use codebrix_hmd_session::scene::{AnimOp, GroundMaterialSpec, GroundSpec, InstanceAnchor, MaterialSpec, PlaySpec, PreparedHandle, SceneCommand};
use codebrix_hmd_session::{Command, Handle, HandleKind, Session};

use crate::types::{PixelRect, Vec2, Vec3, Vec4};
use crate::types_scene::*;
use crate::{CbhmdSession, Fail, Outcome, bytes_in, guard, handle, read_in, session, status, text_in, write_out};

/// The largest texture side accepted (pixels).
pub(crate) const MAX_TEXTURE_SIDE: u32 = 16384;

pub(crate) fn mat4_in(m: &Mat4) -> Result<GMat4, Fail> {
    if m.m.iter().any(|v| !v.is_finite()) {
        return Err(Fail::arg("a matrix holds a value that is not a finite number"));
    }
    Ok(GMat4::from_cols_array(&m.m))
}

pub(crate) fn mat4_out(m: &GMat4) -> Mat4 {
    Mat4 { m: m.to_cols_array() }
}

pub(crate) fn v3(v: Vec3) -> GVec3 {
    GVec3::new(v.x, v.y, v.z)
}

pub(crate) fn finite(values: &[f32], what: &str) -> Result<(), Fail> {
    if values.iter().all(|v| v.is_finite()) { Ok(()) } else { Err(Fail::arg(format!("{what} holds a value that is not a finite number"))) }
}

/// An sRGB straight-alpha colour of 0..1 floats as bytes.
fn color_bytes(c: Vec4) -> [u8; 4] {
    [c.x, c.y, c.z, c.w].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn font_in(h: u64) -> Result<t::Font, Fail> {
    fonts::outline_font(handle(h)).map_err(|e| Fail::new(status::INVALID_HANDLE, e))
}

fn align_in(a: u32) -> Result<t::TextAlign, Fail> {
    match a {
        0 => Ok(t::TextAlign::Left),
        1 => Ok(t::TextAlign::Right),
        2 => Ok(t::TextAlign::Center),
        _ => Err(Fail::arg(format!("align {a} must be 0 (left), 1 (right) or 2 (centre)"))),
    }
}

fn paragraph_options_in(p: &ParagraphOptions) -> Result<t::ParagraphOptions, Fail> {
    if p.width.is_nan() || p.width <= 0.0 {
        return Err(Fail::arg(format!("the paragraph width {} must be above 0 (infinity for no wrapping)", p.width)));
    }
    finite(&[p.letter_spacing], "the paragraph options")?;
    Ok(t::ParagraphOptions {
        width: p.width,
        align: align_in(p.align)?,
        break_anywhere: p.break_anywhere != 0,
        max_lines: (p.max_lines >= 0).then_some(p.max_lines as usize),
        max_height: (!p.max_height.is_nan()).then_some(p.max_height),
        shaping: t::ShapingOptions { kerning: p.kerning != 0, letter_spacing: p.letter_spacing },
    })
}

fn line_end_out(e: t::LineEnd) -> u32 {
    match e {
        t::LineEnd::TextEnd => 0,
        t::LineEnd::LineBreak => 1,
        t::LineEnd::Wrapped => 2,
        t::LineEnd::WordBroken => 3,
        _ => 0,
    }
}

fn size_in(size: f32) -> Result<f32, Fail> {
    if size.is_finite() && size > 0.0 && size <= 10_000.0 { Ok(size) } else { Err(Fail::arg(format!("the text size {size} must be above 0 and at most 10000"))) }
}

// ---------------------------------------------------------------------------------------
// Fonts and text (#33-39; session-free)
// ---------------------------------------------------------------------------------------

/// #33. A font from the bytes of a TrueType/OpenType file (face `collection_index` of a
/// collection; the bytes are copied); `family_override` renames it. A variable font is made at the
/// location `variations` names (one value per axis, in the axis's user units; the tag's four
/// characters in memory order, first character in the lowest byte; the other axes at their
/// defaults); none: its default instance. Shaping, advances, outlines (the rasterised glyphs) and
/// metrics all follow that location. Refused with `INVALID_ARGUMENT` and a message saying what to
/// pass: an axis the font lacks (its axes listed), a value outside the axis's range, an axis twice, a
/// variation for a font that is not variable. Handle 1 is always the built-in dot font.
///
/// # Safety
///
/// `bytes` has `len` readable bytes; `family_override` has `family_len`; `variations` has
/// `variation_count` entries (or is null with 0); `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_font_create(bytes: *const u8, len: u32, collection_index: u32, family_override: *const u8, family_len: u32, variations: *const FontVariation, variation_count: u32, out: *mut u64) -> i32 {
    guard(|| {
        if out.is_null() {
            return Err(Fail::arg("out is null"));
        }
        let values: Vec<codebrix_hmd_session::codebrix_hmd_gpu::text::FontVariation> = if variation_count == 0 {
            Vec::new()
        } else {
            if variations.is_null() {
                return Err(Fail::arg(format!("variations is null but its count is {variation_count}")));
            }
            // SAFETY: the caller's contract.
            unsafe { std::slice::from_raw_parts(variations, variation_count as usize) }.iter().map(|v| codebrix_hmd_session::codebrix_hmd_gpu::text::FontVariation::new(v.tag.to_le_bytes(), v.value)).collect()
        };
        // SAFETY: the caller's contract.
        let data = unsafe { bytes_in(bytes, u64::from(len), "bytes") }?.to_vec();
        // SAFETY: as above.
        let family = unsafe { text_in(family_override, family_len, "family_override") }?;
        let family = (!family.is_empty()).then(|| family.to_string());
        let h = fonts::create(data, collection_index, family, &values).map_err(Fail::arg)?;
        // SAFETY: as above.
        unsafe { out.write(h.0) };
        Ok(status::OK)
    })
}

/// #34. A font's facts and family name.
///
/// # Safety
///
/// `out` with its `size` set; `family` has `cap` writable bytes (or null with 0); `len`
/// writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_font_info(font: u64, out: *mut FontInfo, family: *mut u8, cap: u32, len: *mut u32) -> i32 {
    guard(|| {
        let f = fonts::get(handle(font)).ok_or_else(|| Fail::new(status::INVALID_HANDLE, format!("font handle {font:#x} is not a live font")))?;
        let info = match &f {
            FontRef::Dot => FontInfo { size: 20, units_per_em: 7.0, glyph_count: 0, axis_count: 0, named_instance_count: 0 },
            FontRef::Font(f, _) => FontInfo { size: 20, units_per_em: f.units_per_em(), glyph_count: f.glyph_count(), axis_count: f.axes().len() as u32, named_instance_count: f.named_instance_count() },
        };
        if !out.is_null() {
            // SAFETY: the caller's contract.
            unsafe { write_out(out, &info, "out") }?;
        }
        // SAFETY: as above.
        unsafe { crate::text_out(&f.family_name(), family, cap, len) }
    })
}

/// #35. A font's metrics at `size` (pixels per em).
///
/// # Safety
///
/// `out` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_font_metrics(font: u64, size: f32, out: *mut FontMetrics) -> i32 {
    guard(|| {
        let f = font_in(font)?;
        let m = f.metrics(size_in(size)?);
        let metrics = FontMetrics { size: 32, em_size: m.size, ascent: m.ascent, descent: m.descent, line_gap: m.line_gap, line_height: m.line_height, cap_height: m.cap_height, x_height: m.x_height };
        // SAFETY: the caller's contract.
        unsafe { write_out(out, &metrics, "out") }?;
        Ok(status::OK)
    })
}

/// #36. Per character of `text`: its byte index, code point, glyph (-1 when the font has none)
/// and advance at `size`. `cap` too small: `BUFFER_TOO_SMALL` with the count needed in `count`.
///
/// # Safety
///
/// `text` has `len` bytes; `out` has `cap` entries (or null with 0); `count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_font_glyphs(font: u64, text: *const u8, len: u32, size: f32, out: *mut GlyphInfo, cap: u32, count: *mut u32) -> i32 {
    guard(|| {
        let f = font_in(font)?;
        let size = size_in(size)?;
        // SAFETY: the caller's contract.
        let text = unsafe { text_in(text, len, "text") }?;
        if count.is_null() || (out.is_null() && cap > 0) {
            return Err(Fail::arg("out or count is null"));
        }
        let infos: Vec<GlyphInfo> = text
            .char_indices()
            .map(|(i, c)| {
                let glyph = f.glyph_for_char(c);
                GlyphInfo { text_index: i as u32, codepoint: c as u32, glyph: glyph.map_or(-1, |g| g as i32), advance: glyph.map_or(0.0, |g| f.glyph_advance(g, size)) }
            })
            .collect();
        // SAFETY: as above.
        unsafe { count.write(infos.len() as u32) };
        if infos.len() > cap as usize {
            return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("{} characters; the buffer holds {cap}", infos.len())));
        }
        for (i, info) in infos.iter().enumerate() {
            // SAFETY: `i < cap`.
            unsafe { out.add(i).write(*info) };
        }
        Ok(status::OK)
    })
}

/// #37. Shapes `text` at `size` (harfrust) and measures it: the glyphs in visual order and
/// the metrics (lines split at '\n'; their widths into `line_widths`). `cap` or `line_cap` too
/// small: `BUFFER_TOO_SMALL`, with `count` and `metrics` (glyph and line counts) filled in.
///
/// # Safety
///
/// `text` has `len` bytes; `opt` null or with its `size`; `out` has `cap` entries;
/// `line_widths` has `line_cap`; `count` writable; `metrics` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_text_shape(font: u64, text: *const u8, len: u32, size: f32, opt: *const Shaping, out: *mut ShapedGlyph, cap: u32, count: *mut u32, metrics: *mut TextMetrics, line_widths: *mut f32, line_cap: u32) -> i32 {
    guard(|| {
        let f = font_in(font)?;
        let size = size_in(size)?;
        // SAFETY: the caller's contract.
        let text = unsafe { text_in(text, len, "text") }?;
        let options = if opt.is_null() {
            t::ShapingOptions::default()
        } else {
            // SAFETY: as above.
            let o = unsafe { read_in(opt, "opt") }?;
            finite(&[o.letter_spacing], "the shaping options")?;
            t::ShapingOptions { kerning: o.kerning != 0, letter_spacing: o.letter_spacing }
        };
        if count.is_null() || (out.is_null() && cap > 0) || (line_widths.is_null() && line_cap > 0) {
            return Err(Fail::arg("out, count or line_widths is null"));
        }
        let shaped = t::shape_text(&f, text, size, &options);
        let m = t::measure_text(&f, text, size, &options);
        let tm = TextMetrics {
            size: 44,
            em_size: m.size,
            width: m.width,
            height: m.height,
            ascent: m.ascent,
            descent: m.descent,
            line_gap: m.line_gap,
            line_height: m.line_height,
            line_count: m.line_count as u32,
            glyph_count: shaped.glyphs.len() as u32,
            right_to_left: u8::from(shaped.right_to_left),
            pad: [0; 3],
        };
        if !metrics.is_null() {
            // SAFETY: as above.
            unsafe { write_out(metrics, &tm, "metrics") }?;
        }
        // SAFETY: as above.
        unsafe { count.write(shaped.glyphs.len() as u32) };
        if shaped.glyphs.len() > cap as usize || m.line_widths.len() > line_cap as usize {
            return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("{} glyphs and {} lines; the buffers hold {cap} and {line_cap}", shaped.glyphs.len(), m.line_widths.len())));
        }
        for (i, g) in shaped.glyphs.iter().enumerate() {
            let out_glyph = ShapedGlyph { glyph: g.glyph_id, x: g.x, y: g.y, advance: g.advance, text_index: g.text_index as u32, missing: u8::from(g.is_missing), pad: [0; 3] };
            // SAFETY: `i < cap`.
            unsafe { out.add(i).write(out_glyph) };
        }
        for (i, w) in m.line_widths.iter().enumerate() {
            // SAFETY: `i < line_cap`.
            unsafe { line_widths.add(i).write(*w) };
        }
        Ok(status::OK)
    })
}

/// #38. Lays out a paragraph (wrapping, alignment, limits). `glyph_cap` or `line_cap` too
/// small: `BUFFER_TOO_SMALL`, with `info` (the counts needed) filled in.
///
/// # Safety
///
/// `text` has `len` bytes; `opt` with its `size`; `glyphs` has `glyph_cap` entries; `lines`
/// has `line_cap`; `info` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_text_paragraph(font: u64, text: *const u8, len: u32, size: f32, opt: *const ParagraphOptions, glyphs: *mut ParagraphGlyph, glyph_cap: u32, lines: *mut ParagraphLine, line_cap: u32, info: *mut ParagraphInfo) -> i32 {
    guard(|| {
        let f = font_in(font)?;
        let size = size_in(size)?;
        // SAFETY: the caller's contract.
        let text = unsafe { text_in(text, len, "text") }?;
        // SAFETY: as above.
        let options = paragraph_options_in(&unsafe { read_in(opt, "opt") }?)?;
        if info.is_null() || (glyphs.is_null() && glyph_cap > 0) || (lines.is_null() && line_cap > 0) {
            return Err(Fail::arg("info, glyphs or lines is null"));
        }
        let p = t::layout_paragraph(&f, text, size, &options);
        // SAFETY: as above.
        unsafe { write_paragraph(&p, glyphs, glyph_cap, lines, line_cap, info) }
    })
}

/// Writes a laid-out paragraph into the caller's buffers.
///
/// # Safety
///
/// As [`cbhmd_text_paragraph`].
unsafe fn write_paragraph(p: &t::Paragraph, glyphs: *mut ParagraphGlyph, glyph_cap: u32, lines: *mut ParagraphLine, line_cap: u32, info: *mut ParagraphInfo) -> Outcome {
    let pi = ParagraphInfo {
        size: 48,
        em_size: p.size,
        box_width: p.box_width,
        glyph_count: p.glyphs.len() as u32,
        line_count: p.lines.len() as u32,
        content_width: p.content_width,
        height: p.height,
        ascent: p.ascent,
        descent: p.descent,
        line_height: p.line_height,
        truncated: u8::from(p.truncated),
        pad: [0; 3],
        text_end: p.text_end as u32,
    };
    // SAFETY: the caller's contract.
    unsafe { write_out(info, &pi, "info") }?;
    if p.glyphs.len() > glyph_cap as usize || p.lines.len() > line_cap as usize {
        return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("{} glyphs and {} lines; the buffers hold {glyph_cap} and {line_cap}", p.glyphs.len(), p.lines.len())));
    }
    for (i, g) in p.glyphs.iter().enumerate() {
        let out = ParagraphGlyph { glyph: g.glyph_id, x: g.x, y: g.y, advance: g.advance, text_index: g.text_index as u32, line: g.line as u32, missing: u8::from(g.is_missing), pad: [0; 3] };
        // SAFETY: `i < glyph_cap`.
        unsafe { glyphs.add(i).write(out) };
    }
    for (i, l) in p.lines.iter().enumerate() {
        let out = ParagraphLine {
            text_start: l.text_start as u32,
            text_end: l.text_end as u32,
            next_start: l.next_start as u32,
            width: l.width,
            x: l.x,
            baseline: l.baseline,
            first_glyph: l.first_glyph as u32,
            glyph_count: l.glyph_count as u32,
            end_kind: line_end_out(l.end),
            right_to_left: u8::from(l.right_to_left),
            pad: [0; 3],
        };
        // SAFETY: `i < line_cap`.
        unsafe { lines.add(i).write(out) };
    }
    Ok(status::OK)
}

/// #39. A glyph's outline in font units (y up): kind 0 move, 1 line, 2 quadratic, 3 cubic, 4
/// close. `cap` too small: `BUFFER_TOO_SMALL` with the count needed.
///
/// # Safety
///
/// `out` has `cap` entries (or null with 0); `count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_font_glyph_outline(font: u64, glyph: i32, out: *mut OutlineCommand, cap: u32, count: *mut u32) -> i32 {
    guard(|| {
        let f = font_in(font)?;
        if glyph < 0 || glyph as u32 >= f.glyph_count() {
            return Err(Fail::arg(format!("glyph {glyph} is not a glyph of the font (it has {})", f.glyph_count())));
        }
        if count.is_null() || (out.is_null() && cap > 0) {
            return Err(Fail::arg("out or count is null"));
        }
        let outline = t::glyph_outline(&f, glyph as u32);
        // SAFETY: the caller's contract.
        unsafe { count.write(outline.commands.len() as u32) };
        if outline.commands.len() > cap as usize {
            return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("{} commands; the buffer holds {cap}", outline.commands.len())));
        }
        for (i, c) in outline.commands.iter().enumerate() {
            let z = Vec2::default();
            let out_c = match *c {
                t::OutlineCommand::MoveTo { x, y } => OutlineCommand { kind: 0, point: Vec2 { x, y }, control1: z, control2: z },
                t::OutlineCommand::LineTo { x, y } => OutlineCommand { kind: 1, point: Vec2 { x, y }, control1: z, control2: z },
                t::OutlineCommand::QuadTo { cx, cy, x, y } => OutlineCommand { kind: 2, point: Vec2 { x, y }, control1: Vec2 { x: cx, y: cy }, control2: z },
                t::OutlineCommand::CurveTo { c0x, c0y, c1x, c1y, x, y } => OutlineCommand { kind: 3, point: Vec2 { x, y }, control1: Vec2 { x: c0x, y: c0y }, control2: Vec2 { x: c1x, y: c1y } },
                t::OutlineCommand::Close => OutlineCommand { kind: 4, point: z, control1: z, control2: z },
            };
            // SAFETY: `i < cap`.
            unsafe { out.add(i).write(out_c) };
        }
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Textures (#40, #41, #43)
// ---------------------------------------------------------------------------------------

/// A texture made on the calling thread when the session's GPU is up (the pixels are then not
/// kept), else the pixels for the frame loop to make it from.
#[allow(clippy::type_complexity)]
pub(crate) fn prepare_texture(session: &Session, width: u32, height: u32, rgba: Vec<u8>, srgb: bool, mipmaps: bool, label: Option<String>) -> Result<(Option<PreparedHandle>, Arc<[u8]>), Fail> {
    let options = g::TextureOptions { srgb, mipmaps, alpha_cutoff: None, label };
    match session.prepare_texture(width, height, &rgba, &options) {
        Some(Ok(p)) => Ok((Some(PreparedHandle(Arc::new(p))), Arc::from(Vec::new()))),
        Some(Err(e)) => Err(Fail::arg(format!("the texture could not be made: {e}"))),
        None => Ok((None, Arc::from(rgba))),
    }
}

/// Tightly packed RGBA8 rows from `stride`-separated ones.
fn pack_rows(bytes: &[u8], width: u32, height: u32, stride: usize) -> Vec<u8> {
    let row = width as usize * 4;
    let mut packed = Vec::with_capacity(row * height as usize);
    for y in 0..height as usize {
        packed.extend_from_slice(&bytes[y * stride..y * stride + row]);
    }
    packed
}

/// Checks and reads `width` x `height` RGBA8 pixels with `stride` (0 packed).
///
/// # Safety
///
/// `pixels` has `len` readable bytes.
pub(crate) unsafe fn rgba_in(pixels: *const u8, len: u64, width: u32, height: u32, stride: u32) -> Result<Vec<u8>, Fail> {
    let row = width as usize * 4;
    let stride = if stride == 0 { row } else { stride as usize };
    if stride < row {
        return Err(Fail::arg(format!("stride {stride} is less than a row ({row} bytes)")));
    }
    let needed = stride * (height as usize - 1) + row;
    if (len as usize) < needed {
        return Err(Fail::arg(format!("{len} bytes of pixels; {needed} are needed for {width} x {height} with a stride of {stride}")));
    }
    // SAFETY: the caller's contract.
    let bytes = unsafe { bytes_in(pixels, needed as u64, "pixels") }?;
    Ok(pack_rows(bytes, width, height, stride))
}

/// #40. A texture from RGBA8 pixels (format 0; sRGB colour or linear data per `color_space`;
/// straight alpha; rows top first). Once the session's GPU is up, the mip chain is made and the
/// upload queued ON THE CALLING THREAD (the frame loop only adds the texture, so a large
/// texture never costs a frame); before that (or without a GPU) the pixels are copied and the
/// frame loop makes it. `ResourceReady` follows.
///
/// # Safety
///
/// `s` live; `d` with its `size`; `pixels` has `len` bytes; `label` has `label_len`; `out`
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_texture_create(s: *mut CbhmdSession, d: *const ImageDesc, pixels: *const u8, len: u64, label: *const u8, label_len: u32, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let d = unsafe { read_in(d, "d") }?;
        if out.is_null() {
            return Err(Fail::arg("out is null"));
        }
        if d.format != 0 {
            return Err(Fail::new(status::UNSUPPORTED, format!("texture format {} is not supported by this build (0: RGBA8)", d.format)));
        }
        if d.premultiply != 0 {
            return Err(Fail::new(status::UNSUPPORTED, "premultiplied textures are not supported: the scene's materials take straight alpha"));
        }
        if d.color_space > 1 {
            return Err(Fail::arg(format!("color_space {} must be 0 (sRGB) or 1 (linear)", d.color_space)));
        }
        if !(1..=MAX_TEXTURE_SIDE).contains(&d.width) || !(1..=MAX_TEXTURE_SIDE).contains(&d.height) {
            return Err(Fail::arg(format!("a texture of {} x {}: each side must be 1..={MAX_TEXTURE_SIDE}", d.width, d.height)));
        }
        // SAFETY: as above.
        let rgba = unsafe { rgba_in(pixels, len, d.width, d.height, d.stride) }?;
        // SAFETY: as above.
        let label = unsafe { text_in(label, label_len, "label") }?;
        let label = (!label.is_empty()).then(|| label.to_string());
        let (width, height, srgb, mipmaps) = (d.width, d.height, d.color_space == 0, d.mipmaps != 0);
        let (prepared, pixels) = prepare_texture(session, width, height, rgba, srgb, mipmaps, label.clone())?;
        let h = session.create(HandleKind::Texture, |handle| Command::Scene(Box::new(SceneCommand::TextureCreate { handle, width, height, pixels, srgb, mipmaps, label, prepared })))?;
        // SAFETY: as above.
        unsafe { out.write(h.0) };
        Ok(status::OK)
    })
}

/// #41. Rewrites a region of a texture (`rect`, required: a null `rect` is `INVALID_ARGUMENT`;
/// for the whole texture pass 0, 0, width, height); `pixels` hold the region's rows, `stride`
/// bytes apart (0: packed). The mip chain is made again.
///
/// # Safety
///
/// `s` live; `rect` null or readable; `pixels` has `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_texture_update(s: *mut CbhmdSession, tex: u64, rect: *const PixelRect, pixels: *const u8, len: u64, stride: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(tex), HandleKind::Texture)?;
        let rect = if rect.is_null() {
            None
        } else {
            // SAFETY: as above.
            let r = unsafe { rect.read_unaligned() };
            if r.width == 0 || r.height == 0 || r.width > MAX_TEXTURE_SIDE || r.height > MAX_TEXTURE_SIDE {
                return Err(Fail::arg("the rectangle must have a positive size"));
            }
            Some(g::PixelRect { x: r.x, y: r.y, width: r.width, height: r.height })
        };
        let Some(r) = rect else {
            return Err(Fail::new(status::INVALID_ARGUMENT, "give the rectangle to rewrite (the whole texture: 0, 0, width, height)"));
        };
        // SAFETY: as above.
        let pixels = unsafe { rgba_in(pixels, len, r.width, r.height, stride) }?;
        session.scene_command(SceneCommand::TextureUpdate { handle: handle(tex), rect, pixels })?;
        Ok(status::OK)
    })
}

/// #43. Text rendered into a texture (`ResourceReady` when made): `text` laid out in `font` at
/// `size` with the paragraph options `p` (null: one unwrapped line per '\n'), drawn in the
/// colour of `o` with `o.padding` empty pixels on each side. `info` gets the size and where the
/// paragraph's origin (the first line's pen start on its baseline) is in the picture.
///
/// # Safety
///
/// `s` live; `text` has `len` bytes; `p` null or with its `size`; `o` with its `size`; `out`
/// writable; `info` null or with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_text_texture_create(s: *mut CbhmdSession, font: u64, text: *const u8, len: u32, size: f32, p: *const ParagraphOptions, o: *const TextTextureOptions, out: *mut u64, info: *mut TextTextureInfo) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let f = font_in(font)?;
        let size = size_in(size)?;
        // SAFETY: as above.
        let text = unsafe { text_in(text, len, "text") }?;
        let options = if p.is_null() {
            t::ParagraphOptions::default()
        } else {
            // SAFETY: as above.
            paragraph_options_in(&unsafe { read_in(p, "p") }?)?
        };
        // SAFETY: as above.
        let o = unsafe { read_in(o, "o") }?;
        if out.is_null() {
            return Err(Fail::arg("out is null"));
        }
        if o.premultiplied != 0 {
            return Err(Fail::new(status::UNSUPPORTED, "premultiplied text textures are not supported: the scene's materials and panels take straight alpha"));
        }
        let paragraph = t::layout_paragraph(&f, text, size, &options);
        let box_width = (options.width.is_finite()).then(|| (options.width.ceil() as u32).saturating_add(2 * o.padding));
        let image = t::render_paragraph(&f, &paragraph, &t::TextImageOptions { color: color_bytes(o.color), background: [0, 0, 0, 0], padding: o.padding, width: box_width, height: None });
        if image.width > MAX_TEXTURE_SIDE || image.height > MAX_TEXTURE_SIDE {
            return Err(Fail::arg(format!("the text makes a picture of {} x {}, larger than {MAX_TEXTURE_SIDE} on a side", image.width, image.height)));
        }
        let (width, height, origin) = (image.width, image.height, image.origin);
        let (srgb, mipmaps) = (o.srgb != 0, o.mipmaps != 0);
        let label = Some("text".to_string());
        let (prepared, pixels) = prepare_texture(session, width, height, image.pixels, srgb, mipmaps, label.clone())?;
        let h = session.create(HandleKind::Texture, |handle| Command::Scene(Box::new(SceneCommand::TextureCreate { handle, width, height, pixels, srgb, mipmaps, label, prepared })))?;
        // SAFETY: as above.
        unsafe { out.write(h.0) };
        if !info.is_null() {
            let i = TextTextureInfo { size: 20, width, height, origin: Vec2 { x: origin.0, y: origin.1 } };
            // SAFETY: as above.
            unsafe { write_out(info, &i, "info") }?;
        }
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Text panels (#100)
// ---------------------------------------------------------------------------------------

/// #100. A panel's content becomes native text: `text` (lines separated by '\n') in `t.font`
/// (1: the built-in dot font), capital letters `letter_height_px` tall, on a plate. The picture
/// is drawn on the calling thread (the same engine that measures) and its size follows the
/// text unless fixed.
///
/// # Safety
///
/// `s` live; `t` with its `size`; `text` has `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_panel_text_set(s: *mut CbhmdSession, panel: u64, tp: *const TextPanel, text: *const u8, len: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(panel), HandleKind::Panel)?;
        // SAFETY: as above.
        let tp = unsafe { read_in(tp, "t") }?;
        // SAFETY: as above.
        let text = unsafe { text_in(text, len, "text") }?;
        finite(&[tp.letter_height_px, tp.corner_radius_px, tp.padding_px, tp.line_spacing, tp.flash_rate_hz], "the text panel")?;
        if !(1.0..=1024.0).contains(&tp.letter_height_px) {
            return Err(Fail::arg(format!("letter_height_px {} must be 1 to 1024", tp.letter_height_px)));
        }
        if tp.fixed_width_px > crate::MAX_PANEL_SIDE || tp.fixed_height_px > crate::MAX_PANEL_SIDE {
            return Err(Fail::arg(format!("a fixed size must be at most {} pixels", crate::MAX_PANEL_SIDE)));
        }
        let font = fonts::get(handle(if tp.font == 0 { 1 } else { tp.font })).ok_or_else(|| Fail::new(status::INVALID_HANDLE, format!("font handle {:#x} is not a live font", tp.font)))?;
        let style = TextStyle {
            letter_height: tp.letter_height_px,
            color: color_bytes(tp.color),
            plate: color_bytes(tp.plate_color),
            corner_radius: tp.corner_radius_px.max(0.0).round() as u32,
            padding: tp.padding_px.max(0.0).round() as u32,
            align: align_in(tp.align)?,
            line_spacing: if tp.line_spacing > 0.0 { tp.line_spacing } else { 1.0 },
            fixed_width: tp.fixed_width_px,
            fixed_height: tp.fixed_height_px,
        };
        let image = fonts::render_text(&font, text, &style);
        if image.width > crate::MAX_PANEL_SIDE || image.height > crate::MAX_PANEL_SIDE {
            return Err(Fail::arg(format!("the text makes a picture of {} x {}, larger than {} on a side", image.width, image.height, crate::MAX_PANEL_SIDE)));
        }
        session.command(Command::PanelText { handle: handle(panel), image, flash_rate: tp.flash_rate_hz.max(0.0) })?;
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Models (#44, #46)
// ---------------------------------------------------------------------------------------

/// #44. A model from a CBMD 1.0 blob holding one model and its textures (written by the managed
/// side's model-data writer). The blob is checked and copied on the calling thread; the scene's
/// loading thread reads it, builds the mip chains and uploads at the pace of `o` (null or 0
/// bytes per step: at once); `ResourceReady` (or `ResourceFailed`) follows.
///
/// # Safety
///
/// `s` live; `cbmd` has `len` bytes; `o` null or with its `size`; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_model_create(s: *mut CbhmdSession, cbmd: *const u8, len: u64, o: *const ModelOptions, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if out.is_null() {
            return Err(Fail::arg("out is null"));
        }
        // SAFETY: as above.
        let bytes = unsafe { bytes_in(cbmd, len, "cbmd") }?;
        let set = g::cbmd::ModelDataSet::read(bytes).map_err(|e| Fail::arg(format!("the model blob is not a CBMD 1.0 model-data blob this library reads: {e}")))?;
        if set.models.len() != 1 {
            return Err(Fail::arg(format!("the model blob holds {} models; one is expected (cbhmd_model_set_create takes several)", set.models.len())));
        }
        // SAFETY: as above.
        let pace = unsafe { pace_in(o) }?;
        let blob: Arc<[u8]> = Arc::from(bytes);
        let h = session.create(HandleKind::Model, |handle| Command::Scene(Box::new(SceneCommand::ModelCreate { handles: vec![handle], blob, pace })))?;
        // SAFETY: as above.
        unsafe { out.write(h.0) };
        Ok(status::OK)
    })
}

/// The upload pace of model options (null or 0 bytes per step: at once).
///
/// # Safety
///
/// `o` null or with its `size`.
unsafe fn pace_in(o: *const ModelOptions) -> Result<Option<g::UploadPace>, Fail> {
    if o.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller's contract.
    let o = unsafe { read_in(o, "o") }?;
    Ok((o.upload_bytes_per_step > 0).then(|| g::UploadPace { bytes_per_step: o.upload_bytes_per_step, pause: Duration::from_millis(u64::from(o.upload_pause_ms)) }))
}

/// #44a (added in ABI 1.1). The models of a CBMD blob holding SEVERAL models and their
/// textures (textures shared by the models are stored, uploaded and kept once): one handle per
/// model, in the blob's order, written to `out` (`cap` too small: `BUFFER_TOO_SMALL` with the
/// count in `count`). Otherwise as #44.
///
/// # Safety
///
/// `s` live; `cbmd` has `len` bytes; `o` null or with its `size`; `out` has `cap` entries;
/// `count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_model_set_create(s: *mut CbhmdSession, cbmd: *const u8, len: u64, o: *const ModelOptions, out: *mut u64, cap: u32, count: *mut u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if out.is_null() || count.is_null() {
            return Err(Fail::arg("out or count is null"));
        }
        // SAFETY: as above.
        let bytes = unsafe { bytes_in(cbmd, len, "cbmd") }?;
        let set = g::cbmd::ModelDataSet::read(bytes).map_err(|e| Fail::arg(format!("the model blob is not a CBMD 1.0 model-data blob this library reads: {e}")))?;
        let n = set.models.len();
        // SAFETY: as above.
        unsafe { count.write(n as u32) };
        if n == 0 {
            return Err(Fail::arg("the model blob holds no model"));
        }
        if n > cap as usize {
            return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("the blob holds {n} models; out holds {cap}")));
        }
        // SAFETY: as above.
        let pace = unsafe { pace_in(o) }?;
        let blob: Arc<[u8]> = Arc::from(bytes);
        let handles = session.create_many(HandleKind::Model, n, |handles| Command::Scene(Box::new(SceneCommand::ModelCreate { handles, blob, pace })))?;
        for (i, h) in handles.iter().enumerate() {
            // SAFETY: `i < cap`.
            unsafe { out.add(i).write(h.0) };
        }
        Ok(status::OK)
    })
}

fn texture_kind_in(kind: u32) -> Result<g::ModelTextureKind, Fail> {
    Ok(match kind {
        0 => g::ModelTextureKind::BaseColor,
        1 => g::ModelTextureKind::MetallicRoughness,
        2 => g::ModelTextureKind::Normal,
        3 => g::ModelTextureKind::Occlusion,
        4 => g::ModelTextureKind::Emissive,
        _ => return Err(Fail::arg(format!("texture kind {kind} must be 0 to 4"))),
    })
}

/// #46. The texture-coordinate transform of one texture slot of one material of a model (the
/// default material is the last index), for every instance.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_model_material_texture_transform_set(s: *mut CbhmdSession, model: u64, material: i32, kind: u32, transform: Mat3x2) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(model), HandleKind::Model)?;
        if material < 0 {
            return Err(Fail::arg("the material index must be 0 or more"));
        }
        finite(&transform.m, "the transform")?;
        session.scene_command(SceneCommand::ModelTextureTransform { model: handle(model), material: material as usize, kind: texture_kind_in(kind)?, transform: transform.m })?;
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Instances (#47-53, #55-57; #48a)
// ---------------------------------------------------------------------------------------

/// The flags a caller may set.
const INSTANCE_FLAGS: u32 = 63;

fn check_instance(session: &Session, h: u64) -> Result<Handle, Fail> {
    let h = handle(h);
    if session.check(h, HandleKind::ModelInstance).is_ok() || session.check(h, HandleKind::MeshInstance).is_ok() {
        Ok(h)
    } else {
        Err(Fail::new(status::INVALID_HANDLE, format!("handle {:#x} is not a live model or mesh instance", h.0)))
    }
}

/// #47. An instance of a model (it may still be loading: it is drawn from the frame its model
/// is ready). flags: 1 visible, 2 never cull, 4 casts shadows, 8 receives shadows, 16 publish
/// pose, 32 owned by a level-of-detail instance (not drawn alone).
///
/// # Safety
///
/// `s` live; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_create_model(s: *mut CbhmdSession, model: u64, world: Mat4, flags: u32, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(model), HandleKind::Model)?;
        let world = mat4_in(&world)?;
        if out.is_null() || flags & !INSTANCE_FLAGS != 0 {
            return Err(Fail::arg("out is null, or flags hold unknown bits"));
        }
        let model = handle(model);
        let h = session.create(HandleKind::ModelInstance, |handle| Command::Scene(Box::new(SceneCommand::InstanceCreate { handle, model, world, flags })))?;
        // SAFETY: as above.
        unsafe { out.write(h.0) };
        Ok(status::OK)
    })
}

/// #48. A mesh placed with a material (flags as #47: 1 visible).
///
/// # Safety
///
/// `s` live; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_create_mesh(s: *mut CbhmdSession, mesh: u64, material: u64, world: Mat4, flags: u32, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(mesh), HandleKind::Mesh)?;
        session.check(handle(material), HandleKind::Material)?;
        let world = mat4_in(&world)?;
        if out.is_null() || flags & !INSTANCE_FLAGS != 0 {
            return Err(Fail::arg("out is null, or flags hold unknown bits"));
        }
        let (mesh, material) = (handle(mesh), handle(material));
        let h = session.create(HandleKind::MeshInstance, |handle| Command::Scene(Box::new(SceneCommand::MeshInstanceCreate { handle, mesh, material, world, flags })))?;
        // SAFETY: as above.
        unsafe { out.write(h.0) };
        Ok(status::OK)
    })
}

/// #48a (added in ABI 1.1). Gives a mesh instance another material.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_material_set(s: *mut CbhmdSession, inst: u64, material: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(inst), HandleKind::MeshInstance)?;
        session.check(handle(material), HandleKind::Material)?;
        session.scene_command(SceneCommand::MeshInstanceMaterial { handle: handle(inst), material: handle(material) })?;
        Ok(status::OK)
    })
}

/// #49. A model or mesh instance's world matrix (relative to its anchor).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_world_set(s: *mut CbhmdSession, inst: u64, world: Mat4) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let h = check_instance(session, inst)?;
        session.scene_command(SceneCommand::InstanceWorld { handle: h, world: mat4_in(&world)? })?;
        Ok(status::OK)
    })
}

/// #50. A model instance's look: tint (rgb) and alpha multiply its base colour (alpha below 1
/// draws it blended), highlight is light added on top of its own emission (linear RGB).
/// `emissive_strength` multiplies its materials' emission.
///
/// # Safety
///
/// `s` live; `l` readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_look_set(s: *mut CbhmdSession, inst: u64, l: *const InstanceLook) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(inst), HandleKind::ModelInstance)?;
        if l.is_null() {
            return Err(Fail::arg("l is null"));
        }
        // SAFETY: as above.
        let l = unsafe { l.read_unaligned() };
        finite(&[l.tint.x, l.tint.y, l.tint.z, l.alpha, l.emissive_strength, l.highlight.x, l.highlight.y, l.highlight.z], "the look")?;
        session.scene_command(SceneCommand::InstanceLook { handle: handle(inst), tint: GVec4::new(l.tint.x, l.tint.y, l.tint.z, l.alpha), emissive_strength: l.emissive_strength, highlight: v3(l.highlight) })?;
        Ok(status::OK)
    })
}

/// #51. The bits of `mask` of a model or mesh instance's flags set to those of `flags`.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_flags_set(s: *mut CbhmdSession, inst: u64, flags: u32, mask: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let h = check_instance(session, inst)?;
        if (flags | mask) & !INSTANCE_FLAGS != 0 || mask & 32 != 0 {
            return Err(Fail::arg("flags or mask hold unknown bits (the LOD bit is fixed at creation)"));
        }
        session.scene_command(SceneCommand::InstanceFlags { handle: h, flags, mask })?;
        Ok(status::OK)
    })
}

/// #52. What a model or mesh instance's world matrix is relative to: 0 world, 1 head, 2 left
/// hand, 3 right hand (hidden while that controller has no pose).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_anchor_set(s: *mut CbhmdSession, inst: u64, anchor: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let h = check_instance(session, inst)?;
        let anchor = match anchor {
            0 => InstanceAnchor::World,
            1 => InstanceAnchor::Head,
            2 => InstanceAnchor::LeftHand,
            3 => InstanceAnchor::RightHand,
            _ => return Err(Fail::arg(format!("anchor {anchor} must be 0 to 3"))),
        };
        session.scene_command(SceneCommand::InstanceAnchor { handle: h, anchor })?;
        Ok(status::OK)
    })
}

/// #53. Shows or hides a node of a model instance (and its descendants); node -1 shows every
/// node.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_node_visibility_set(s: *mut CbhmdSession, inst: u64, node: i32, visible: u8) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(inst), HandleKind::ModelInstance)?;
        if node < -1 {
            return Err(Fail::arg(format!("node {node} must be -1 (all) or a node index")));
        }
        session.scene_command(SceneCommand::NodeVisible { handle: handle(inst), node, visible: visible != 0 })?;
        Ok(status::OK)
    })
}

/// #55. Pose overrides of a model instance: mode 0 sets the listed nodes' local transforms
/// (they replace the clips' values every frame), 1 clears the listed, 2 clears all.
///
/// # Safety
///
/// `s` live; `nodes` and `locals` have `count` entries (`locals` may be null for modes 1, 2).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_pose_override_set(s: *mut CbhmdSession, inst: u64, nodes: *const i32, locals: *const NodeTransform, count: u32, mode: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(inst), HandleKind::ModelInstance)?;
        if mode > 2 {
            return Err(Fail::arg(format!("mode {mode} must be 0 (set), 1 (clear the listed) or 2 (clear all)")));
        }
        let mut list = Vec::new();
        if mode < 2 && count > 0 {
            if nodes.is_null() || (mode == 0 && locals.is_null()) {
                return Err(Fail::arg("nodes or locals is null"));
            }
            for i in 0..count as usize {
                // SAFETY: `i < count`.
                let n = unsafe { nodes.add(i).read_unaligned() };
                if n < 0 {
                    return Err(Fail::arg(format!("node {n} must be 0 or more")));
                }
                let local = if mode == 0 {
                    // SAFETY: as above.
                    let l = unsafe { locals.add(i).read_unaligned() };
                    finite(&[l.translation.x, l.translation.y, l.translation.z, l.rotation.x, l.rotation.y, l.rotation.z, l.rotation.w, l.scale.x, l.scale.y, l.scale.z], "a local transform")?;
                    g::NodeTransform { translation: v3(l.translation), rotation: Quat::from_xyzw(l.rotation.x, l.rotation.y, l.rotation.z, l.rotation.w).normalize(), scale: v3(l.scale) }
                } else {
                    g::NodeTransform::default()
                };
                list.push((n as usize, local));
            }
        }
        session.scene_command(SceneCommand::PoseOverride { handle: handle(inst), nodes: list, mode })?;
        Ok(status::OK)
    })
}

/// #56. The published pose of a model instance made with flag 16 (else `WRONG_STATE`): each
/// node's world matrix (node matrix times the instance's world) and local transform, the
/// pose's version and the frame. Before the first publication: `WRONG_STATE` too. `cap` too
/// small: `BUFFER_TOO_SMALL` with the node count.
///
/// # Safety
///
/// `s` live; `node_worlds` and `node_locals` have `cap` entries (either may be null);
/// `node_count`, `pose_version`, `frame` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_pose_read(s: *mut CbhmdSession, inst: u64, node_worlds: *mut Mat4, node_locals: *mut NodeTransform, cap: u32, node_count: *mut u32, pose_version: *mut u64, frame: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if node_count.is_null() || pose_version.is_null() || frame.is_null() {
            return Err(Fail::arg("node_count, pose_version or frame is null"));
        }
        let (f, pose) = session.pose(handle(inst))?;
        let Some(pose) = pose else {
            return Err(Fail::new(status::WRONG_STATE, "the instance's pose is not published (create it with flag 16, and read after a frame)"));
        };
        // SAFETY: as above.
        unsafe {
            node_count.write(pose.node_worlds.len() as u32);
            pose_version.write(pose.version);
            frame.write(f);
        }
        if pose.node_worlds.len() > cap as usize {
            return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("{} nodes; the buffers hold {cap}", pose.node_worlds.len())));
        }
        for i in 0..pose.node_worlds.len() {
            if !node_worlds.is_null() {
                // SAFETY: `i < cap`.
                unsafe { node_worlds.add(i).write(mat4_out(&pose.node_worlds[i])) };
            }
            if !node_locals.is_null() {
                let l = pose.node_locals.get(i).copied().unwrap_or_default();
                let out = NodeTransform {
                    translation: Vec3 { x: l.translation.x, y: l.translation.y, z: l.translation.z },
                    rotation: Vec4 { x: l.rotation.x, y: l.rotation.y, z: l.rotation.z, w: l.rotation.w },
                    scale: Vec3 { x: l.scale.x, y: l.scale.y, z: l.scale.z },
                };
                // SAFETY: as above.
                unsafe { node_locals.add(i).write(out) };
            }
        }
        Ok(status::OK)
    })
}

/// #57. A model instance's world-space culling bounds as last applied (`WRONG_STATE` while its
/// model loads).
///
/// # Safety
///
/// `s` live; `min`, `max` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_bounds_read(s: *mut CbhmdSession, inst: u64, min: *mut Vec3, max: *mut Vec3) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if min.is_null() || max.is_null() {
            return Err(Fail::arg("min or max is null"));
        }
        let Some((lo, hi)) = session.bounds(handle(inst))? else {
            return Err(Fail::new(status::WRONG_STATE, "the instance's bounds are not known yet (its model is loading, or no frame has run since it was made)"));
        };
        // SAFETY: as above.
        unsafe {
            min.write(Vec3 { x: lo.x, y: lo.y, z: lo.z });
            max.write(Vec3 { x: hi.x, y: hi.y, z: hi.z });
        }
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Levels of detail (#58, #59)
// ---------------------------------------------------------------------------------------

/// #58. A level-of-detail instance: `instances` grouped by level (`per_level_counts`), each made
/// with flag 32; a level is drawn up to its max distance (metres, eye to bounds centre), beyond
/// the last nothing. The first level's first instance stands for the whole (animation, look,
/// visibility). With `fade_band` above 0 the levels cross-fade (dithered) over that share of each
/// switch distance, the hysteresis being turned back into a fraction of the first switch
/// distance; with 0 the switch is hard with a hysteresis band of `hysteresis` metres.
/// `never_cull` keeps it from being culled by the eyes' views.
///
/// # Safety
///
/// `s` live; `instances` has the sum of `per_level_counts`; `per_level_counts` and
/// `max_distances` have `level_count`; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_lod_create(s: *mut CbhmdSession, world: Mat4, instances: *const u64, per_level_counts: *const u32, max_distances: *const f32, level_count: u32, fade_band: f32, hysteresis: f32, never_cull: u8, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let world = mat4_in(&world)?;
        if out.is_null() || per_level_counts.is_null() || max_distances.is_null() || !(1..=8).contains(&level_count) {
            return Err(Fail::arg("out, per_level_counts or max_distances is null, or level_count is not 1 to 8"));
        }
        finite(&[fade_band, hysteresis], "the fade band or the hysteresis")?;
        let mut levels = Vec::new();
        let mut at = 0usize;
        let mut last = 0.0f32;
        for l in 0..level_count as usize {
            // SAFETY: `l < level_count`.
            let n = unsafe { per_level_counts.add(l).read_unaligned() } as usize;
            // SAFETY: as above.
            let d = unsafe { max_distances.add(l).read_unaligned() };
            if n == 0 || instances.is_null() || d.is_nan() || d <= last {
                return Err(Fail::arg("every level needs an instance and a max distance above the previous level's"));
            }
            last = d;
            let mut list = Vec::new();
            for i in 0..n {
                // SAFETY: the caller gives the sum of the counts.
                let h = handle(unsafe { instances.add(at + i).read_unaligned() });
                session.check(h, HandleKind::ModelInstance)?;
                list.push(h);
            }
            at += n;
            levels.push((list, d));
        }
        let h = session.create(HandleKind::Lod, |handle| Command::Scene(Box::new(SceneCommand::LodCreate { handle, world, levels, fade_band, hysteresis: hysteresis.max(0.0), never_cull: never_cull != 0 })))?;
        // SAFETY: as above.
        unsafe { out.write(h.0) };
        Ok(status::OK)
    })
}

/// #59. A level-of-detail instance's world matrix, max distances, bands and culling.
///
/// # Safety
///
/// `s` live; `max_distances` has `level_count` entries.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_lod_update(s: *mut CbhmdSession, lod: u64, world: Mat4, max_distances: *const f32, level_count: u32, fade_band: f32, hysteresis: f32, never_cull: u8) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(lod), HandleKind::Lod)?;
        let world = mat4_in(&world)?;
        if (max_distances.is_null() && level_count > 0) || level_count > 8 {
            return Err(Fail::arg("max_distances is null, or level_count is above 8"));
        }
        finite(&[fade_band, hysteresis], "the fade band or the hysteresis")?;
        // SAFETY: as above.
        let distances: Vec<f32> = (0..level_count as usize).map(|i| unsafe { max_distances.add(i).read_unaligned() }).collect();
        session.scene_command(SceneCommand::LodUpdate { handle: handle(lod), world, distances, fade_band, hysteresis: hysteresis.max(0.0), never_cull: never_cull != 0 })?;
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Animation (#61-63)
// ---------------------------------------------------------------------------------------

fn loop_mode_in(m: u32) -> Result<g::AnimationLoopMode, Fail> {
    match m {
        0 => Ok(g::AnimationLoopMode::Loop),
        1 => Ok(g::AnimationLoopMode::PingPong),
        2 => Ok(g::AnimationLoopMode::Once),
        _ => Err(Fail::arg(format!("loop mode {m} must be 0 (loop), 1 (ping-pong) or 2 (once)"))),
    }
}

/// #61. An animation command for a model instance. op: 0 play, 1 cross-fade (`fade_duration`),
/// 2 blend (`weight`), 3 stop all, 4 stop `layer`, 5 stop state `state_id`, 6 set a state's
/// values (`set_mask`: 1 speed, 2 paused, 4 time = `time` seconds, 8 normalized time = `time`),
/// 7 fade a state to `weight` over `fade_duration` (`stop_when_zero`). `state_id` is allocated
/// by the caller per instance (play, cross-fade, blend name the new state with it).
///
/// # Safety
///
/// `s` live; `c` with its `size`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_anim_command(s: *mut CbhmdSession, inst: u64, c: *const AnimCommand) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(inst), HandleKind::ModelInstance)?;
        // SAFETY: as above.
        let c = unsafe { read_in(c, "c") }?;
        finite(&[c.speed, c.start_time, c.fade_duration, c.weight, c.time], "the animation command")?;
        let play = || -> Result<PlaySpec, Fail> {
            if c.clip < 0 {
                return Err(Fail::arg(format!("clip {} must be 0 or more", c.clip)));
            }
            Ok(PlaySpec { state_id: c.state_id, clip: c.clip as usize, loop_mode: loop_mode_in(c.loop_mode)?, speed: c.speed, start_time: c.start_time, layer: c.layer })
        };
        let op = match c.op {
            0 => AnimOp::Play(play()?),
            1 => AnimOp::CrossFade(play()?, c.fade_duration),
            2 => AnimOp::Blend(play()?, c.weight),
            3 => AnimOp::StopAll,
            4 => AnimOp::StopLayer(c.layer),
            5 => AnimOp::StopState(c.state_id),
            6 => {
                if c.set_mask & !15 != 0 {
                    return Err(Fail::arg("set_mask holds unknown bits"));
                }
                AnimOp::SetState { state_id: c.state_id, mask: c.set_mask, speed: c.speed, paused: c.paused != 0, time: c.time, normalized_time: c.time }
            }
            7 => AnimOp::FadeState { state_id: c.state_id, weight: c.weight, duration: c.fade_duration, stop_when_zero: c.stop_when_zero != 0 },
            op => return Err(Fail::arg(format!("op {op} must be 0 to 7"))),
        };
        session.scene_command(SceneCommand::Anim { handle: handle(inst), op })?;
        Ok(status::OK)
    })
}

/// #62. A model instance's player: speed, pause, the most states it plays at once (1 to 8).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_anim_player_set(s: *mut CbhmdSession, inst: u64, speed: f32, paused: u8, max_states: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(inst), HandleKind::ModelInstance)?;
        finite(&[speed], "the speed")?;
        if !(1..=8).contains(&max_states) {
            return Err(Fail::arg(format!("max_states {max_states} must be 1 to 8")));
        }
        session.scene_command(SceneCommand::Anim { handle: handle(inst), op: AnimOp::Player { speed, paused: paused != 0, max_states } })?;
        Ok(status::OK)
    })
}

/// #63. The published animation states of a model instance after the last frame (none before
/// its first animated frame) and that frame's number. `cap` too small: `BUFFER_TOO_SMALL` with
/// the count.
///
/// # Safety
///
/// `s` live; `out` has `cap` entries (or null with 0); `count`, `frame` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_anim_states_read(s: *mut CbhmdSession, inst: u64, out: *mut AnimState, cap: u32, count: *mut u32, frame: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if count.is_null() || frame.is_null() || (out.is_null() && cap > 0) {
            return Err(Fail::arg("out, count or frame is null"));
        }
        let (f, states) = session.anim_states(handle(inst))?;
        // SAFETY: as above.
        unsafe {
            count.write(states.len() as u32);
            frame.write(f);
        }
        if states.len() > cap as usize {
            return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("{} states; the buffer holds {cap}", states.len())));
        }
        for (i, st) in states.iter().enumerate() {
            let out_s = AnimState { state_id: st.state_id, clip: st.clip, layer: st.layer, flags: st.flags, time: st.time, normalized_time: st.normalized_time, weight: st.weight, speed: st.speed, loop_count: st.loop_count };
            // SAFETY: `i < cap`.
            unsafe { out.add(i).write(out_s) };
        }
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Meshes and materials (#64-66)
// ---------------------------------------------------------------------------------------

/// #64. A mesh: `vertex_count` vertices of 48 bytes (12 little-endian floats: position, normal,
/// uv, colour as 4 floats - the managed side's `MeshVertex`) and `index_count` u32
/// triangle-list indices.
///
/// # Safety
///
/// `s` live; `vertices` has `vertex_count * 48` bytes; `indices` has `index_count` entries;
/// `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_mesh_create(s: *mut CbhmdSession, vertices: *const u8, vertex_count: u32, indices: *const u32, index_count: u32, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if out.is_null() || vertices.is_null() || indices.is_null() || vertex_count == 0 || index_count == 0 {
            return Err(Fail::arg("a mesh needs vertices and indices (and out)"));
        }
        if index_count % 3 != 0 {
            return Err(Fail::arg(format!("{index_count} indices: a triangle list needs a multiple of 3")));
        }
        // SAFETY: as above.
        let raw = unsafe { std::slice::from_raw_parts(vertices, vertex_count as usize * 48) };
        let f = |b: &[u8], i: usize| f32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
        let mut verts = Vec::with_capacity(vertex_count as usize);
        for v in raw.chunks_exact(48) {
            let vals: Vec<f32> = (0..12).map(|i| f(v, i)).collect();
            finite(&vals, "a vertex")?;
            verts.push(g::MeshVertex { position: GVec3::new(vals[0], vals[1], vals[2]), normal: GVec3::new(vals[3], vals[4], vals[5]), tex_coord: GVec2::new(vals[6], vals[7]), color: GVec4::new(vals[8], vals[9], vals[10], vals[11]) });
        }
        // SAFETY: as above.
        let idx = unsafe { std::slice::from_raw_parts(indices, index_count as usize) }.to_vec();
        if let Some(bad) = idx.iter().find(|&&i| i >= vertex_count) {
            return Err(Fail::arg(format!("index {bad} is beyond the {vertex_count} vertices")));
        }
        let data = Box::new(g::MeshData::new(verts, idx));
        let h = session.create(HandleKind::Mesh, |handle| Command::Scene(Box::new(SceneCommand::MeshCreate { handle, data })))?;
        // SAFETY: as above.
        unsafe { out.write(h.0) };
        Ok(status::OK)
    })
}

fn address_in(a: u32) -> g::wgpu::AddressMode {
    match a {
        2 => g::wgpu::AddressMode::Repeat,
        3 => g::wgpu::AddressMode::MirrorRepeat,
        _ => g::wgpu::AddressMode::ClampToEdge,
    }
}

fn filter_in(f: u32) -> g::wgpu::FilterMode {
    if f == 1 { g::wgpu::FilterMode::Nearest } else { g::wgpu::FilterMode::Linear }
}

fn material_in(session: &Session, m: &LitMaterial) -> Result<MaterialSpec, Fail> {
    finite(&[m.base_color.x, m.base_color.y, m.base_color.z, m.base_color.w, m.shininess, m.specular_strength, m.alpha_cutoff], "the material")?;
    finite(&m.texture_transform.m, "the material's texture transform")?;
    let texture = if m.base_color_texture == 0 {
        None
    } else {
        session.check(handle(m.base_color_texture), HandleKind::Texture)?;
        Some(handle(m.base_color_texture))
    };
    let alpha_mode = match m.alpha_mode {
        0 => g::LitAlphaMode::Auto,
        1 => g::LitAlphaMode::Opaque,
        2 => g::LitAlphaMode::Mask,
        3 => g::LitAlphaMode::Blend,
        a => return Err(Fail::arg(format!("alpha mode {a} must be 0 (auto), 1 (opaque), 2 (mask) or 3 (blend)"))),
    };
    let sampler = (m.has_sampler != 0).then(|| g::SamplerInfo {
        address_u: address_in(m.sampler.address_u),
        address_v: address_in(m.sampler.address_v),
        mag_filter: filter_in(m.sampler.mag_filter),
        min_filter: filter_in(m.sampler.min_filter),
        mipmap_filter: if m.sampler.mipmap_filter == 1 { g::wgpu::MipmapFilterMode::Nearest } else { g::wgpu::MipmapFilterMode::Linear },
        mipmaps: true,
    });
    let material = g::LitMaterial {
        base_color: g::Color4::new(m.base_color.x, m.base_color.y, m.base_color.z, m.base_color.w),
        texture: None,
        sampler,
        double_sided: m.double_sided != 0,
        shininess: m.shininess,
        specular_strength: m.specular_strength,
        unlit: m.unlit != 0,
        alpha_mode,
        alpha_cutoff: m.alpha_cutoff,
        texture_transform: m.texture_transform.m,
    };
    Ok(MaterialSpec { material, texture })
}

/// #65. A lit material for meshes (the managed side's `LitMaterial`: base colour and texture,
/// Blinn-Phong shininess and specular strength, alpha mode 0 auto, 1 opaque, 2 mask, 3 blend,
/// unlit, double-sided, a texture-coordinate transform, a sampler when `has_sampler`).
///
/// # Safety
///
/// `s` live; `m` with its `size`; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_material_create(s: *mut CbhmdSession, m: *const LitMaterial, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let spec = material_in(session, &unsafe { read_in(m, "m") }?)?;
        if out.is_null() {
            return Err(Fail::arg("out is null"));
        }
        let h = session.create(HandleKind::Material, |handle| Command::Scene(Box::new(SceneCommand::MaterialCreate { handle, spec })))?;
        // SAFETY: as above.
        unsafe { out.write(h.0) };
        Ok(status::OK)
    })
}

/// #66. A material's new values (every instance that uses it shows them from the next frame).
///
/// # Safety
///
/// `s` live; `m` with its `size`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_material_update(s: *mut CbhmdSession, material: u64, m: *const LitMaterial) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(material), HandleKind::Material)?;
        // SAFETY: as above.
        let spec = material_in(session, &unsafe { read_in(m, "m") }?)?;
        session.scene_command(SceneCommand::MaterialUpdate { handle: handle(material), spec })?;
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// The scene's look (#67, #72-77, #79, #80)
// ---------------------------------------------------------------------------------------

/// #67. The sun and the ambient light (the managed side's `SceneLighting`): the sunlight travels
/// along `light_direction`, its colour is `light_color.rgb * light_intensity`; the ambient light is
/// `ambient_color` from the sky and `ambient_ground_color` (or `ambient_color` without
/// `has_ground_color`) from below, or (`ambient_mode` 0 with an `environment`) the environment's
/// image-based light at `environment_intensity`, turned by `environment_rotation`; `exposure`
/// multiplies the result. Up to seven `additional` directional lights are shaded (each takes
/// one of the sixteen local-light places, before the local lights; no shadows). Sent as three
/// commands of one batch (lighting, directional lights, image light).
///
/// # Safety
///
/// `s` live; `l` with its `size`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_lighting_set(s: *mut CbhmdSession, l: *const Lighting) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let l = unsafe { read_in(l, "l") }?;
        let c = l.light_color;
        finite(&[l.light_direction.x, l.light_direction.y, l.light_direction.z, c.x, c.y, c.z, l.light_intensity, l.ambient_color.x, l.ambient_color.y, l.ambient_color.z, l.ambient_ground_color.x, l.ambient_ground_color.y, l.ambient_ground_color.z, l.exposure], "the lighting")?;
        let sky = v3(l.ambient_color);
        let lighting = g::Lighting {
            sun_direction: v3(l.light_direction),
            sun_color: GVec3::new(c.x, c.y, c.z) * l.light_intensity,
            sky_ambient: sky,
            ground_ambient: if l.has_ground_color != 0 { v3(l.ambient_ground_color) } else { sky },
            exposure: l.exposure,
            // Zero (a caller of an older size) or not finite: +Y (Lighting::up).
            ambient_up: v3(l.ambient_up),
        };
        let extra: Vec<g::DirectionalLight> = l.additional[..(l.additional_count as usize).min(7)]
            .iter()
            .filter(|a| [a.direction.x, a.direction.y, a.direction.z, a.color.x, a.color.y, a.color.z, a.intensity].iter().all(|v| v.is_finite()))
            .map(|a| g::DirectionalLight { direction: v3(a.direction), color: v3(a.color) * a.intensity })
            .collect();
        let image = if l.ambient_mode == 0 && l.environment != 0 {
            session.check(handle(l.environment), HandleKind::Environment)?;
            finite(&[l.environment_intensity, l.environment_rotation], "the environment light")?;
            Some((handle(l.environment), l.environment_intensity.max(0.0), l.environment_rotation))
        } else {
            None
        };
        // Whole or not at all: every value is validated above, before the batch opens. Inside an
        // open batch a command can then fail only because the session stopped being open (closed
        // from another thread, or its frame loop failed): a failed session applies nothing more,
        // and a closing one closes its queue (at worst its last frame applies the part) - so a
        // partial batch is never seen in a running session.
        session.batch_begin()?;
        let sent = session.scene_command(SceneCommand::Lighting(lighting)).and_then(|_| session.scene_command(SceneCommand::DirectionalLights(extra))).and_then(|_| session.scene_command(SceneCommand::ImageLighting(image)));
        session.batch_commit()?;
        sent?;
        Ok(status::OK)
    })
}

/// #72. The sky: mode 0 a gradient from the horizon colour (the fog's, unless `has_horizon`)
/// to `zenith` with the sun's disc when `sun_disc`, 1 an environment as a skybox (`environment`,
/// blurred by `blur` 0..1, at `intensity`, turned by `rotation` about +Y), 2 none (the fog
/// colour).
///
/// # Safety
///
/// `s` live; `k` with its `size`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_sky_set(s: *mut CbhmdSession, k: *const Sky) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let k = unsafe { read_in(k, "k") }?;
        finite(&[k.zenith.x, k.zenith.y, k.zenith.z, k.horizon.x, k.horizon.y, k.horizon.z], "the sky")?;
        let (mode, skybox) = match k.mode {
            0 => (g::SkyMode::Gradient, None),
            2 => (g::SkyMode::None, None),
            1 => {
                session.check(handle(k.environment), HandleKind::Environment)?;
                finite(&[k.blur, k.intensity, k.rotation], "the skybox")?;
                (g::SkyMode::Gradient, Some((handle(k.environment), k.blur.clamp(0.0, 1.0), k.intensity.max(0.0), k.rotation)))
            }
            m => return Err(Fail::arg(format!("sky mode {m} must be 0 (gradient), 1 (environment) or 2 (none)"))),
        };
        // Whole or not at all: every value is validated above, before the batch opens. Inside an
        // open batch a command can then fail only because the session stopped being open (closed
        // from another thread, or its frame loop failed): a failed session applies nothing more,
        // and a closing one closes its queue (at worst its last frame applies the part) - so a
        // partial batch is never seen in a running session.
        session.batch_begin()?;
        let sent = session.scene_command(SceneCommand::Sky(g::SkySettings { mode, zenith: v3(k.zenith), horizon: (k.has_horizon != 0).then(|| v3(k.horizon)), sun_disc: k.sun_disc != 0 })).and_then(|_| session.scene_command(SceneCommand::Skybox(skybox)));
        session.batch_commit()?;
        sent?;
        Ok(status::OK)
    })
}

/// #73. Distance fog towards `color` (also the sky's horizon colour and the clear colour):
/// none at `start` metres, `max_amount` at `end`.
///
/// # Safety
///
/// `s` live; `f` readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_fog_set(s: *mut CbhmdSession, f: *const Fog) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if f.is_null() {
            return Err(Fail::arg("f is null"));
        }
        // SAFETY: as above.
        let f = unsafe { f.read_unaligned() };
        finite(&[f.color.x, f.color.y, f.color.z, f.start, f.end, f.max_amount], "the fog")?;
        if f.enabled != 0 && f.end <= f.start {
            return Err(Fail::arg(format!("the fog's end ({}) must be beyond its start ({})", f.end, f.start)));
        }
        let fog = if f.enabled != 0 { g::Fog { color: v3(f.color), start: f.start, end: f.end, max_amount: f.max_amount.clamp(0.0, 1.0) } } else { g::Fog { color: v3(f.color), ..g::Fog::NONE } };
        session.scene_command(SceneCommand::Fog(fog))?;
        Ok(status::OK)
    })
}

/// #74. The fade over the whole view: rgb (linear) and amount 0..1; at 1 the scene is not
/// drawn.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_fade_set(s: *mut CbhmdSession, color_amount: Vec4) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let c = color_amount;
        finite(&[c.x, c.y, c.z, c.w], "the fade")?;
        session.scene_command(SceneCommand::Fade(g::FadeSettings { color: GVec3::new(c.x, c.y, c.z), amount: c.w.clamp(0.0, 1.0) }))?;
        Ok(status::OK)
    })
}

fn ground_material_in(session: &Session, m: &GroundMaterial) -> Result<GroundMaterialSpec, Fail> {
    finite(&[m.tint.x, m.tint.y, m.tint.z, m.tile_size], "a ground material")?;
    let tex = |h: u64| -> Result<Option<Handle>, Fail> {
        if h == 0 {
            return Ok(None);
        }
        session.check(handle(h), HandleKind::Texture)?;
        Ok(Some(handle(h)))
    };
    Ok(GroundMaterialSpec { base_color: tex(m.base_color)?, normal: tex(m.normal)?, arm: tex(m.arm)?, tile_size: if m.tile_size > 0.0 { m.tile_size } else { 1.0 }, tint: v3(m.tint) })
}

/// #75. A ground, kept on the GPU without being drawn (switch to it with #76): a square of
/// `side` metres (0 or less: endless) at `height`, centred on `center` (x, z), of the primary
/// material, and the secondary in patches of `patch_size` metres when `has_secondary`.
/// Textures by handle (base colour sRGB, normal OpenGL convention, ARM linear).
///
/// # Safety
///
/// `s` live; `gr` with its `size`; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_ground_create(s: *mut CbhmdSession, gr: *const Ground, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let gr = unsafe { read_in(gr, "g") }?;
        if out.is_null() {
            return Err(Fail::arg("out is null"));
        }
        finite(&[gr.center.x, gr.center.y, gr.side, gr.height, gr.patch_size], "the ground")?;
        let spec = GroundSpec {
            center: GVec2::new(gr.center.x, gr.center.y),
            size: gr.side,
            height: gr.height,
            primary: ground_material_in(session, &gr.primary)?,
            secondary: if gr.has_secondary != 0 { Some(ground_material_in(session, &gr.secondary)?) } else { None },
            patch_size: if gr.patch_size > 0.0 { gr.patch_size } else { 8.0 },
        };
        let h = session.create(HandleKind::Ground, |handle| Command::Scene(Box::new(SceneCommand::GroundCreate { handle, spec })))?;
        // SAFETY: as above.
        unsafe { out.write(h.0) };
        Ok(status::OK)
    })
}

/// #76. The ground drawn from now on (0: none).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_ground_use(s: *mut CbhmdSession, ground: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let g = if ground == 0 {
            None
        } else {
            session.check(handle(ground), HandleKind::Ground)?;
            Some(handle(ground))
        };
        session.scene_command(SceneCommand::GroundUse(g))?;
        Ok(status::OK)
    })
}

/// #77. The tone curve (the managed side's `ToneMapOperator`: 0 AcesFitted, 1 KhronosPbrNeutral,
/// 2 Reinhard, 3 AcesNarkowicz = the filmic curve the models were tuned with, 4 Clamp = none), an
/// exposure multiplied into the lighting's, and `hdr`: the HDR path (the eyes drawn into a
/// half-float target and mapped by a tone pass; about 0.8 ms for both eyes on the development
/// GPU; bloom puts the scene on it by itself).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_tone_mapping_set(s: *mut CbhmdSession, op: u32, exposure: f32, hdr: u8) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if !exposure.is_finite() || exposure <= 0.0 {
            return Err(Fail::arg(format!("the exposure {exposure} must be above 0")));
        }
        let operator = match op {
            0 => g::ToneMapOperator::AcesFitted,
            1 => g::ToneMapOperator::KhronosPbrNeutral,
            2 => g::ToneMapOperator::Reinhard,
            3 => g::ToneMapOperator::Filmic,
            4 => g::ToneMapOperator::None,
            _ => return Err(Fail::arg(format!("tone map operator {op} must be 0 to 4"))),
        };
        session.scene_command(SceneCommand::ToneMapping { operator, exposure, hdr: hdr != 0 })?;
        Ok(status::OK)
    })
}

/// #79. Quality and cost settings (every field of the struct is applied; the distances and the
/// LOD distance scale must be above 0).
///
/// # Safety
///
/// `s` live; `q` with its `size`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_quality_set(s: *mut CbhmdSession, q: *const Quality) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let q = unsafe { read_in(q, "q") }?;
        if [q.draw_distance, q.animation_distance, q.lod_distance_scale].iter().any(|v| v.is_nan() || *v <= 0.0) {
            return Err(Fail::arg("the distances and the LOD distance scale must be above 0"));
        }
        let quality = g::QualitySettings {
            lod_distance_scale: q.lod_distance_scale,
            draw_distance: q.draw_distance,
            animation_distance: q.animation_distance,
            normal_maps: q.normal_maps != 0,
            specular: q.specular != 0,
            depth_prepass: q.depth_prepass != 0,
            frustum_culling: q.frustum_culling != 0,
            two_pass_double_sided: q.two_pass_double_sided != 0,
            sort_blended_by_current_pose: q.sort_blended_by_current_pose != 0,
        };
        session.scene_command(SceneCommand::Quality { quality, hidden_area_mask: q.hidden_area_mask != 0 })?;
        Ok(status::OK)
    })
}

/// #80. A manual comfort vignette, 0 to 1 (added to locomotion's).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_vignette_set(s: *mut CbhmdSession, strength: f32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if !strength.is_finite() {
            return Err(Fail::arg("the strength is not a finite number"));
        }
        session.scene_command(SceneCommand::Vignette(strength.clamp(0.0, 1.0)))?;
        Ok(status::OK)
    })
}

/// Checks that `h` is a font with outlines (not the dot font): sprite text needs one.
pub(crate) fn outline_font_check(h: u64) -> Result<(), Fail> {
    font_in(h).map(|_| ())
}
