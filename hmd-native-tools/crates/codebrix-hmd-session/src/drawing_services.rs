//! The 2D drawings' PROCESS-WIDE state and their SYNCHRONOUS services: what the managed side's
//! `CodeBrix.WebGpu.VR.Animation` contract asks of the native engine outside the frame (the C
//! interface's functions #109-#121, `include/codebrix_hmd.h` of `crates/codebrix-hmd`), answered on
//! the CALLING thread against thread-safe state, never through a session's render thread.
//!
//! * DRAWING FONTS ([`font_create`]): the BYTES of a font the application registered with a 2D
//!   `FontRegistry`, the name its text asks for, and the axis values of a variable font. A drawing
//!   (and every text service) is given the fonts it may use as a list of these handles; the
//!   [`FontSet`] made from a list is kept, so a font file is parsed once per list and thread. (The
//!   3D text's fonts, [`crate::fonts`], keep no bytes and know no variations: the two are
//!   separate.)
//! * RESOURCES ([`resource_set`]): pictures, SVG and Lottie documents, brushstroke records and brush
//!   tips a description names by the MANAGED SIDE'S ID (a CBDS RSRC record's handle: process-unique
//!   on that side). Uploaded once, parsed on the calling thread, shared by every session and every
//!   commit until released ([`resource_release`]).
//! * TEXT ([`text_service`]): line shaping, layout of styled runs, missing characters and
//!   measuring, with the drawing fonts - the engine that draws is the one that measures.
//! * GEOMETRY ([`geometry_service`]): combining, simplifying, stroke outlines and offsets of paths.
//! * RENDERS ([`render_drawing`], [`ownership_map`]): a description drawn into pixels or a mask and
//!   read back (WAITS for the GPU), or its hard-edged ownership map (CPU).
//! * SVG, LOTTIE AND PICTURE FACTS ([`svg_service`], [`lottie_warnings`], [`detail_from_edges`]).
//!
//! The binary layouts of the requests and answers are specified in
//! `hmd-native-tools/specs/drawing-services-format.md`; [`Reader`] and [`Writer`] are their field
//! cursors (little-endian, no padding; a string is a u32 byte length - `u32::MAX` for none - and its
//! UTF-8 bytes). Every text index crosses as a UTF-8 BYTE offset into the text as sent.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use codebrix_hmd_animation::kurbo::{BezPath, PathEl};
use codebrix_hmd_animation::paths::{PathBooleanOperation, PathFillRule, PathGeometry, PathInflateOptions, PathStrokeCap, PathStrokeJoin, PathStrokeStyle, PathStrokeStyleOptions, StrokeWidthMode};
use codebrix_hmd_animation::text::{FontVariation, MeasureTextOptions, MissingCharacter, MissingCharacterMode, TextAlign, TextLayoutOptions, TextLayoutResult, TextRunDescriptor, TextShapingMode, TextTrimming, TextVerticalAlign};
use codebrix_hmd_animation::vr::cbds::{self, CbdsDrawing, CbdsError, ResolvedResource, ResourceSlot};
use codebrix_hmd_animation::vr::{Drawing, FontSet};
use codebrix_hmd_animation::MaskMeaning;
use codebrix_hmd_gpu::GpuContext;

use crate::handles::{Handle, HandleKind, HandleTable};

// ---------------------------------------------------------------------------------------------
// Field cursors
// ---------------------------------------------------------------------------------------------

/// Reads a request's fields in order; every read checks that the bytes are there.
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    /// A reader at the start of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Self {
        Reader { bytes, at: 0 }
    }

    fn take(&mut self, n: usize, what: &str) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.bytes.len()).ok_or_else(|| format!("the request ends inside {what} (at byte {})", self.at))?;
        let part = &self.bytes[self.at..end];
        self.at = end;
        Ok(part)
    }

    /// A u8.
    pub fn u8(&mut self, what: &str) -> Result<u8, String> {
        Ok(self.take(1, what)?[0])
    }

    /// A boolean (one byte, 0 false).
    pub fn bool(&mut self, what: &str) -> Result<bool, String> {
        Ok(self.u8(what)? != 0)
    }

    /// A u16.
    pub fn u16(&mut self, what: &str) -> Result<u16, String> {
        let b = self.take(2, what)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    /// A u32.
    pub fn u32(&mut self, what: &str) -> Result<u32, String> {
        let b = self.take(4, what)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A u64.
    pub fn u64(&mut self, what: &str) -> Result<u64, String> {
        let b = self.take(8, what)?;
        Ok(u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }

    /// An f32 (any value, NaN included).
    pub fn f32(&mut self, what: &str) -> Result<f32, String> {
        Ok(f32::from_bits(self.u32(what)?))
    }

    /// A finite f32.
    pub fn finite(&mut self, what: &str) -> Result<f32, String> {
        let v = self.f32(what)?;
        if v.is_finite() { Ok(v) } else { Err(format!("{what} is {v}; it must be a finite number")) }
    }

    /// An f64.
    pub fn f64(&mut self, what: &str) -> Result<f64, String> {
        Ok(f64::from_bits(self.u64(what)?))
    }

    /// A string, or None (length `u32::MAX`).
    pub fn str(&mut self, what: &str) -> Result<Option<&'a str>, String> {
        let n = self.u32(what)?;
        if n == u32::MAX {
            return Ok(None);
        }
        let b = self.take(n as usize, what)?;
        std::str::from_utf8(b).map(Some).map_err(|_| format!("{what} is not UTF-8"))
    }

    /// A string that must be there.
    pub fn text(&mut self, what: &str) -> Result<&'a str, String> {
        self.str(what)?.ok_or_else(|| format!("{what} is missing"))
    }

    /// A count of items each at least `min_bytes` long (refused when the rest cannot hold them).
    pub fn count(&mut self, min_bytes: usize, what: &str) -> Result<usize, String> {
        let n = self.u32(what)? as usize;
        if n.saturating_mul(min_bytes) > self.bytes.len() - self.at {
            return Err(format!("{what} is {n}, more than the request can hold"));
        }
        Ok(n)
    }

    /// Whether every byte was read.
    pub fn done(&self) -> bool {
        self.at == self.bytes.len()
    }
}

/// Writes an answer's fields in order.
#[derive(Default)]
pub struct Writer {
    /// The bytes so far.
    pub bytes: Vec<u8>,
}

impl Writer {
    /// A u8.
    pub fn u8(&mut self, v: u8) {
        self.bytes.push(v);
    }

    /// A boolean.
    pub fn bool(&mut self, v: bool) {
        self.bytes.push(u8::from(v));
    }

    /// A u16.
    pub fn u16(&mut self, v: u16) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    /// A u32.
    pub fn u32(&mut self, v: u32) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    /// An i32.
    pub fn i32(&mut self, v: i32) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    /// An f32.
    pub fn f32(&mut self, v: f32) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    /// An f64.
    pub fn f64(&mut self, v: f64) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    /// A string or none.
    pub fn str(&mut self, v: Option<&str>) {
        match v {
            Some(s) => {
                self.u32(s.len() as u32);
                self.bytes.extend_from_slice(s.as_bytes());
            }
            None => self.u32(u32::MAX),
        }
    }

    /// A rectangle (x, y, width, height).
    pub fn rect(&mut self, r: codebrix_hmd_animation::RectangleF) {
        self.f32(r.x);
        self.f32(r.y);
        self.f32(r.width);
        self.f32(r.height);
    }
}

/// The magic numbers and version of the requests and answers.
pub mod magic {
    /// A text request ("CBTX").
    pub const TEXT: u32 = u32::from_le_bytes(*b"CBTX");
    /// A text answer ("CBTL").
    pub const TEXT_ANSWER: u32 = u32::from_le_bytes(*b"CBTL");
    /// A geometry request or answer ("CBGM").
    pub const GEOMETRY: u32 = u32::from_le_bytes(*b"CBGM");
    /// An SVG document's facts ("CBSV").
    pub const SVG: u32 = u32::from_le_bytes(*b"CBSV");
    /// The version of every layout in this module.
    pub const VERSION: u16 = 1;
}

fn header(r: &mut Reader, want: u32, what: &str) -> Result<u16, String> {
    let m = r.u32("the magic number")?;
    if m != want {
        return Err(format!("this is not a {what} (magic {m:#010x})"));
    }
    let version = r.u16("the version")?;
    if version != magic::VERSION {
        return Err(format!("a {what} of version {version}; this library reads version {}", magic::VERSION));
    }
    r.u16("the operation")
}

// ---------------------------------------------------------------------------------------------
// Drawing fonts
// ---------------------------------------------------------------------------------------------

/// One drawing font: what a `FontRegistry` registration of the managed side holds.
#[derive(Clone, Debug)]
struct DrawingFont {
    bytes: Arc<Vec<u8>>,
    name: String,
    variations: Vec<FontVariation>,
}

/// How many font sets are kept made (a set is rebuilt when it is asked for again after that).
const FONT_SETS_KEPT: usize = 64;

struct FontRegistry2d {
    table: HandleTable,
    fonts: Mutex<HashMap<Handle, DrawingFont>>,
    sets: Mutex<Vec<(Vec<Handle>, FontSet)>>,
}

static FONTS: LazyLock<FontRegistry2d> = LazyLock::new(|| FontRegistry2d { table: HandleTable::default(), fonts: Mutex::new(HashMap::new()), sets: Mutex::new(Vec::new()) });

/// A drawing font from the bytes of a TrueType/OpenType file, known by `name` (what text asks
/// for), at the axis values `variations` of a variable font. The font is read once now: the error
/// says what is wrong with the bytes or the values.
pub fn font_create(bytes: Vec<u8>, name: &str, variations: Vec<FontVariation>) -> Result<Handle, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a drawing font needs the name its text asks for".to_string());
    }
    let mut probe = FontSet::new();
    probe.add(bytes.clone(), Some(name), &variations)?;
    let h = FONTS.table.allocate(HandleKind::DrawingFont);
    FONTS.fonts.lock().unwrap_or_else(|e| e.into_inner()).insert(h, DrawingFont { bytes: Arc::new(bytes), name: name.to_string(), variations });
    Ok(h)
}

/// Releases a drawing font (false: not a live one). Drawings made with it keep it.
pub fn font_destroy(h: Handle) -> bool {
    if h.kind() != Some(HandleKind::DrawingFont) || !FONTS.table.kill(h) {
        return false;
    }
    FONTS.fonts.lock().unwrap_or_else(|e| e.into_inner()).remove(&h);
    FONTS.sets.lock().unwrap_or_else(|e| e.into_inner()).retain(|(handles, _)| !handles.contains(&h));
    FONTS.table.release(h);
    true
}

/// The font set of these drawing fonts, in this order (made once per list, then kept).
pub fn font_set(handles: &[Handle]) -> Result<FontSet, String> {
    {
        let sets = FONTS.sets.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, set)) = sets.iter().find(|(h, _)| h.as_slice() == handles) {
            return Ok(set.clone());
        }
    }
    let fonts: Vec<DrawingFont> = {
        let table = FONTS.fonts.lock().unwrap_or_else(|e| e.into_inner());
        handles.iter().map(|h| table.get(h).cloned().ok_or_else(|| format!("{:#x} is not a live drawing font", h.0))).collect::<Result<_, _>>()?
    };
    let mut set = FontSet::new();
    for f in &fonts {
        set.add((*f.bytes).clone(), Some(&f.name), &f.variations)?;
    }
    let mut sets = FONTS.sets.lock().unwrap_or_else(|e| e.into_inner());
    if sets.len() >= FONT_SETS_KEPT {
        sets.remove(0);
    }
    sets.push((handles.to_vec(), set.clone()));
    Ok(set)
}

/// The fonts of a request: a u32 count, then that many u64 handles.
fn read_fonts(r: &mut Reader) -> Result<FontSet, String> {
    let n = r.count(8, "the font count")?;
    let mut handles = Vec::with_capacity(n);
    for _ in 0..n {
        handles.push(Handle(r.u64("a font handle")?));
    }
    font_set(&handles)
}

// ---------------------------------------------------------------------------------------------
// Resources
// ---------------------------------------------------------------------------------------------

/// The uploaded resources by (kind, the managed side's id): the managed side numbers each kind on its own.
static RESOURCES: LazyLock<Mutex<HashMap<(u32, u64), ResolvedResource>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// How an SVG or Lottie document resource is read (from its document record on the managed side).
#[derive(Clone, Debug, Default)]
pub struct DocumentOptions {
    /// SVG: 1 mix-blend modes, 2 non-scaling strokes.
    pub svg_features: u32,
    /// SVG: the fonts its text may use.
    pub fonts: Option<FontSet>,
    /// SVG: the family its text uses when it names none it has.
    pub font_family: Option<String>,
    /// Lottie: the most copies one repeater may make.
    pub lottie_max_repeater_copies: u32,
    /// Lottie: draw solid-colour layers.
    pub lottie_draw_solid_layers: bool,
}

/// Uploads (or replaces) the resource the managed side names `id`: `kind` and `flags` as a CBDS RSRC
/// record says (1 picture: straight RGBA8, `width` x `height`; 2 SVG markup, or with flag 1 an SVG
/// document set - the markup and the separate documents it names; 3 Lottie JSON; 4
/// brushstroke records; 5 brush tips), the contents read and checked NOW, on the calling thread.
pub fn resource_set(id: u64, kind: u32, flags: u32, width: u32, height: u32, bytes: &[u8], options: &DocumentOptions) -> Result<(), String> {
    if id == 0 {
        return Err("a resource's id must not be 0".to_string());
    }
    let resolved = match kind {
        cbds::RESOURCE_PICTURE => {
            if width == 0 || height == 0 || width > 16384 || height > 16384 || bytes.len() as u64 != u64::from(width) * u64::from(height) * 4 {
                return Err(format!("a picture of {width} x {height} needs {} bytes of RGBA (1 to 16384 pixels a side); {} were given", u64::from(width) * u64::from(height) * 4, bytes.len()));
            }
            ResolvedResource::Picture(codebrix_hmd_animation::images::ImageSource::from_rgba(bytes, width, height)?)
        }
        cbds::RESOURCE_SVG => {
            // The markup alone (flags 0), or (flag 1) an SVG document set: the markup and the separate
            // documents its <image> elements name, read by the CBDS reader's own rule.
            let (markup, external_documents) = cbds::svg_resource(flags, bytes)?;
            if options.svg_features & !3 != 0 {
                return Err(format!("SVG feature flags {} are not known (1 blend modes, 2 non-scaling strokes)", options.svg_features));
            }
            let fonts = options.fonts.as_ref().map(|f| f.fonts().iter().map(|e| e.bytes.clone()).collect()).unwrap_or_default();
            let font_families = options.fonts.as_ref().map(|f| f.fonts().iter().map(|e| e.family_override.clone()).collect()).unwrap_or_default();
            let o = codebrix_hmd_animation::svg::DrawingSvgOptions { fonts, font_families, font_family: options.font_family.clone(), mix_blend_modes: options.svg_features & 1 != 0, non_scaling_strokes: options.svg_features & 2 != 0, external_documents, ..Default::default() };
            ResolvedResource::Svg(Arc::new(codebrix_hmd_animation::svg::DrawingSvg::from_svg(&markup, &o)?))
        }
        cbds::RESOURCE_LOTTIE => {
            let json = std::str::from_utf8(bytes).map_err(|_| "the Lottie document is not UTF-8".to_string())?;
            let o = codebrix_hmd_animation::lottie::DrawingLottieOptions { max_repeater_copies: options.lottie_max_repeater_copies, draw_solid_layers: options.lottie_draw_solid_layers };
            ResolvedResource::Lottie(Arc::new(codebrix_hmd_animation::lottie::DrawingLottie::from_json(json, &o)?))
        }
        cbds::RESOURCE_STROKES => ResolvedResource::Strokes(cbds::stroke_records(0, width, flags, bytes).map_err(|e| e.0)?),
        cbds::RESOURCE_TIPS => ResolvedResource::Tips(cbds::tip_levels(0, (width, height), flags, bytes).map_err(|e| e.0)?),
        // A LIVE picture's pixels as they are now: what renders and maps made outside a session draw
        // for it (a session shows its own live picture of the id, written in place by commands).
        cbds::RESOURCE_LIVE => {
            if width == 0 || height == 0 || width > 8192 || height > 8192 || bytes.len() as u64 != u64::from(width) * u64::from(height) * 4 {
                return Err(format!("a live picture of {width} x {height} needs {} bytes of RGBA (1 to 8192 pixels a side); {} were given", u64::from(width) * u64::from(height) * 4, bytes.len()));
            }
            ResolvedResource::Picture(codebrix_hmd_animation::images::ImageSource::from_rgba(bytes, width, height)?)
        }
        k => return Err(format!("resource kind {k} is not known (1 picture, 2 SVG, 3 Lottie, 4 stroke records, 5 brush tips)")),
    };
    RESOURCES.lock().unwrap_or_else(|e| e.into_inner()).insert((kind, id), resolved);
    Ok(())
}

/// Forgets a resource (false: none of that kind had the id). Drawings made with it keep it.
pub fn resource_release(kind: u32, id: u64) -> bool {
    RESOURCES.lock().unwrap_or_else(|e| e.into_inner()).remove(&(kind, id)).is_some()
}

/// Whether a resource of this kind and id is uploaded.
pub fn resource_exists(kind: u32, id: u64) -> bool {
    RESOURCES.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&(kind, id))
}

/// The SVG document a resource holds.
pub fn resource_svg(id: u64) -> Option<Arc<codebrix_hmd_animation::svg::DrawingSvg>> {
    match RESOURCES.lock().unwrap_or_else(|e| e.into_inner()).get(&(cbds::RESOURCE_SVG, id)) {
        Some(ResolvedResource::Svg(s)) => Some(s.clone()),
        _ => None,
    }
}

/// The Lottie document a resource holds.
pub fn resource_lottie(id: u64) -> Option<Arc<codebrix_hmd_animation::lottie::DrawingLottie>> {
    match RESOURCES.lock().unwrap_or_else(|e| e.into_inner()).get(&(cbds::RESOURCE_LOTTIE, id)) {
        Some(ResolvedResource::Lottie(l)) => Some(l.clone()),
        _ => None,
    }
}

/// The resolver a blob is read with: every RSRC record that is not embedded names an uploaded
/// resource of its kind.
fn resolve(slot: &ResourceSlot) -> Result<ResolvedResource, CbdsError> {
    let map = RESOURCES.lock().unwrap_or_else(|e| e.into_inner());
    match map.get(&(slot.kind, slot.handle)) {
        Some(r) => Ok(r.clone()),
        None => Err(CbdsError::new(format!("resource {:#x} (kind {}) was never uploaded, or was released", slot.handle, slot.kind))),
    }
}

/// Reads a description blob on the calling thread: resources from the uploaded ones, the fonts the
/// FONT records name checked against `fonts`. A LIVE picture is read as the snapshot of its pixels
/// uploaded last (resource kind 6).
pub fn read_description(blob: &[u8], fonts: &FontSet) -> Result<CbdsDrawing, String> {
    read_description_with(blob, fonts, &|_| Ok(None))
}

/// Reads a description blob for a session's drawing: as [`read_description`], and says whether it
/// names live pictures (a live picture never sent as a snapshot reads as a transparent stand-in of
/// its size here: the session's frame loop reads the blob again with its own live pictures).
pub fn read_for_session(blob: &[u8], fonts: &FontSet) -> Result<(CbdsDrawing, bool), String> {
    let live = std::cell::Cell::new(false);
    let read = read_description_with(blob, fonts, &|slot| {
        if slot.kind != cbds::RESOURCE_LIVE {
            return Ok(None);
        }
        live.set(true);
        if resource_exists(cbds::RESOURCE_LIVE, slot.handle) {
            return Ok(None);
        }
        let (w, h) = (slot.width.clamp(1, 8192), slot.height.clamp(1, 8192));
        Ok(Some(ResolvedResource::Picture(codebrix_hmd_animation::images::ImageSource::from_rgba(&vec![0u8; w as usize * h as usize * 4], w, h)?)))
    })?;
    Ok((read, live.get()))
}

/// Reads a description blob: a resource `first` answers (Some) is taken from it, the others from the
/// uploaded ones.
pub fn read_description_with(blob: &[u8], fonts: &FontSet, first: &dyn Fn(&ResourceSlot) -> Result<Option<ResolvedResource>, String>) -> Result<CbdsDrawing, String> {
    let resolver = |slot: &ResourceSlot| match first(slot) {
        Ok(Some(r)) => Ok(r),
        Ok(None) => resolve(slot),
        Err(e) => Err(CbdsError::new(e)),
    };
    let read = cbds::read_with_fonts(blob, fonts, &resolver).map_err(|e| format!("the drawing description cannot be read: {}", e.0))?;
    for f in &read.fonts {
        if fonts.find(&f.name).is_none() {
            return Err(format!("the drawing's text uses the font '{}', which is not among the drawing fonts given with it", f.name));
        }
    }
    Ok(read)
}

// ---------------------------------------------------------------------------------------------
// Enumerations as the managed side numbers them
// ---------------------------------------------------------------------------------------------

fn missing_mode(v: u32) -> Result<MissingCharacterMode, String> {
    // C#: FontDefault 0, ShowTofu 1, Blank 2 (the Rust enum orders them differently).
    match v {
        0 => Ok(MissingCharacterMode::FontDefault),
        1 => Ok(MissingCharacterMode::ShowTofu),
        2 => Ok(MissingCharacterMode::Blank),
        _ => Err(format!("missing-character mode {v} is not known (0 font default, 1 tofu, 2 blank)")),
    }
}

fn text_align(v: u32) -> Result<TextAlign, String> {
    match v {
        0 => Ok(TextAlign::Left),
        1 => Ok(TextAlign::Center),
        2 => Ok(TextAlign::Right),
        3 => Ok(TextAlign::Justify),
        _ => Err(format!("text align {v} is not known (0 left, 1 centre, 2 right, 3 justify)")),
    }
}

fn vertical_align(v: u32) -> Result<TextVerticalAlign, String> {
    match v {
        0 => Ok(TextVerticalAlign::Top),
        1 => Ok(TextVerticalAlign::Center),
        2 => Ok(TextVerticalAlign::Bottom),
        _ => Err(format!("vertical align {v} is not known (0 top, 1 centre, 2 bottom)")),
    }
}

fn trimming(v: u32) -> Result<TextTrimming, String> {
    match v {
        0 => Ok(TextTrimming::None),
        1 => Ok(TextTrimming::CharacterEllipsis),
        2 => Ok(TextTrimming::WordEllipsis),
        _ => Err(format!("trimming {v} is not known (0 none, 1 character ellipsis, 2 word ellipsis)")),
    }
}

fn boolean_op(v: u32) -> Result<PathBooleanOperation, String> {
    match v {
        0 => Ok(PathBooleanOperation::Union),
        1 => Ok(PathBooleanOperation::Intersection),
        2 => Ok(PathBooleanOperation::Difference),
        3 => Ok(PathBooleanOperation::ExclusiveOr),
        _ => Err(format!("boolean operation {v} is not known (0 union, 1 intersection, 2 difference, 3 exclusive or)")),
    }
}

/// The managed side's `PathStrokeJoin`.
pub fn join(v: u32) -> Result<PathStrokeJoin, String> {
    match v {
        0 => Ok(PathStrokeJoin::Round),
        1 => Ok(PathStrokeJoin::Miter),
        2 => Ok(PathStrokeJoin::Bevel),
        _ => Err(format!("stroke join {v} is not known (0 round, 1 miter, 2 bevel)")),
    }
}

/// The managed side's `PathStrokeCap`.
pub fn cap(v: u32) -> Result<PathStrokeCap, String> {
    match v {
        0 => Ok(PathStrokeCap::Round),
        1 => Ok(PathStrokeCap::Butt),
        2 => Ok(PathStrokeCap::Square),
        _ => Err(format!("stroke cap {v} is not known (0 round, 1 butt, 2 square)")),
    }
}

/// The managed side's `StrokeWidthMode` (ScalesWithElement 0, Fixed 1, OutputPixels 2).
pub fn width_mode(v: u32) -> Result<StrokeWidthMode, String> {
    // C#: ScalesWithElement 0, Fixed 1, OutputPixels 2.
    match v {
        0 => Ok(StrokeWidthMode::ScalesWithElement),
        1 => Ok(StrokeWidthMode::Fixed),
        2 => Ok(StrokeWidthMode::OutputPixels),
        _ => Err(format!("stroke width mode {v} is not known (0 scales with the element, 1 fixed, 2 output pixels)")),
    }
}

fn fill_rule(v: u32) -> Result<PathFillRule, String> {
    match v {
        0 => Ok(PathFillRule::NonZero),
        1 => Ok(PathFillRule::EvenOdd),
        _ => Err(format!("fill rule {v} is not known (0 non-zero, 1 even-odd)")),
    }
}

/// The managed side's `SessionBlendMode` (Normal 0 .. Add 6, the same order).
pub fn blend_mode(v: u32) -> Result<codebrix_hmd_animation::SessionBlendMode, String> {
    use codebrix_hmd_animation::SessionBlendMode as B;
    Ok(match v {
        0 => B::Normal,
        1 => B::Multiply,
        2 => B::Screen,
        3 => B::Overlay,
        4 => B::Darken,
        5 => B::Lighten,
        6 => B::Add,
        _ => return Err(format!("blend mode {v} is not known (0 normal, 1 multiply, 2 screen, 3 overlay, 4 darken, 5 lighten, 6 add)")),
    })
}

/// The managed side's `MaskMeaning` (Coverage 0, VisibleAlpha 1, HardEdged 2).
pub fn mask_meaning(v: u32) -> Result<MaskMeaning, String> {
    match v {
        0 => Ok(MaskMeaning::Coverage),
        1 => Ok(MaskMeaning::VisibleAlpha),
        2 => Ok(MaskMeaning::HardEdged),
        _ => Err(format!("mask meaning {v} is not known (0 coverage, 1 visible alpha, 2 hard-edged)")),
    }
}

/// The managed side's `TextShapingMode` (0 whole paragraph, 1 per cluster: the earlier text layout).
fn shaping(v: u32) -> Result<TextShapingMode, String> {
    match v {
        0 => Ok(TextShapingMode::WholeParagraph),
        1 => Ok(TextShapingMode::PerCluster),
        _ => Err(format!("text shaping mode {v} is not known (0 whole paragraph, 1 per cluster)")),
    }
}

// ---------------------------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------------------------

/// Text operations (the request's operation field).
pub mod text_op {
    /// Lay out styled runs as a block.
    pub const LAYOUT: u16 = 0;
    /// Shape and outline one line.
    pub const SHAPE_LINE: u16 = 1;
    /// The characters a family lacks.
    pub const MISSING: u16 = 2;
    /// The advance width of one line.
    pub const MEASURE: u16 = 3;
}

fn write_path(w: &mut Writer, path: &BezPath) {
    let mut verbs = Vec::new();
    let mut points = Vec::new();
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                verbs.push(0u8);
                points.extend([p.x as f32, p.y as f32]);
            }
            PathEl::LineTo(p) => {
                verbs.push(1);
                points.extend([p.x as f32, p.y as f32]);
            }
            PathEl::QuadTo(a, p) => {
                verbs.push(2);
                points.extend([a.x as f32, a.y as f32, p.x as f32, p.y as f32]);
            }
            PathEl::CurveTo(a, b, p) => {
                verbs.push(3);
                points.extend([a.x as f32, a.y as f32, b.x as f32, b.y as f32, p.x as f32, p.y as f32]);
            }
            PathEl::ClosePath => verbs.push(4),
        }
    }
    w.u32(verbs.len() as u32);
    w.bytes.extend_from_slice(&verbs);
    w.u32(points.len() as u32);
    for p in points {
        w.f32(p);
    }
}

fn write_missing(w: &mut Writer, missing: &[MissingCharacter]) {
    w.u32(missing.len() as u32);
    for m in missing {
        w.u32(m.text_index as u32);
        w.u32(m.character as u32);
    }
}

fn layout_options(r: &mut Reader) -> Result<(TextLayoutOptions, TextShapingMode), String> {
    let max_width = r.f32("max_width")?;
    let max_height = r.f32("max_height")?;
    let max_lines = r.u32("max_lines")? as usize;
    let align = text_align(r.u32("align")?)?;
    let vertical_align = vertical_align(r.u32("vertical_align")?)?;
    let line_spacing = r.finite("line_spacing")?;
    let line_height = r.finite("line_height")?;
    let trimming = trimming(r.u32("trimming")?)?;
    let ellipsis = r.str("ellipsis")?.unwrap_or("").to_string();
    let kerning = r.bool("kerning")?;
    let missing_characters = missing_mode(r.u32("missing_characters")?)?;
    let shaping = shaping(r.u32("shaping")?)?;
    Ok((TextLayoutOptions {
        max_width: (!max_width.is_nan()).then_some(max_width),
        max_height: (!max_height.is_nan()).then_some(max_height),
        max_lines,
        align,
        vertical_align,
        line_spacing,
        line_height,
        trimming,
        ellipsis,
        kerning,
        missing_characters,
        ..TextLayoutOptions::default()
    }, shaping))
}

fn write_layout(w: &mut Writer, result: &TextLayoutResult) {
    w.str(Some(result.text()));
    w.f32(result.width());
    w.f32(result.height());
    w.u32(result.word_count() as u32);
    w.bool(result.is_truncated());
    w.u32(result.shown_text_length() as u32);
    w.u32(result.lines().len() as u32);
    for l in result.lines() {
        w.u32(l.text_index() as u32);
        w.u32(l.text_length() as u32);
        w.f32(l.top());
        w.f32(l.height());
        w.f32(l.baseline_offset());
        w.f32(l.left());
        w.f32(l.width());
        w.f32(l.ascent());
        w.f32(l.descent());
        w.u32(l.first_cluster() as u32);
        w.u32(l.cluster_count() as u32);
        w.bool(l.ends_paragraph());
    }
    w.u32(result.clusters().len() as u32);
    for c in result.clusters() {
        w.u32(c.text_index() as u32);
        w.u32(c.text_length() as u32);
        w.str(Some(c.text()));
        w.u32(c.line_index() as u32);
        w.i32(c.word_index().map_or(-1, |i| i as i32));
        w.u32(c.run_index() as u32);
        w.bool(c.is_white_space());
        w.bool(c.is_ellipsis());
        let o = c.origin();
        w.f32(o.x);
        w.f32(o.y);
        w.f32(c.advance());
        w.rect(c.bounds());
        match c.ink_bounds() {
            Some(r) => {
                w.bool(true);
                w.rect(r);
            }
            None => {
                w.bool(false);
                w.rect(codebrix_hmd_animation::RectangleF::new(0.0, 0.0, 0.0, 0.0));
            }
        }
        write_path(w, c.get_outline().bez_path());
    }
    write_missing(w, result.missing_characters());
}

/// Answers a text request (#110; see the module's text and the format specification): the
/// answer's bytes, or why the request cannot be answered.
pub fn text_service(request: &[u8]) -> Result<Vec<u8>, String> {
    let mut r = Reader::new(request);
    let op = header(&mut r, magic::TEXT, "text request")?;
    let fonts = read_fonts(&mut r)?;
    let registry = fonts.registry();
    let mut w = Writer::default();
    w.u32(magic::TEXT_ANSWER);
    w.u16(magic::VERSION);
    w.u16(op);
    match op {
        text_op::LAYOUT => {
            let (options, shaping) = layout_options(&mut r)?;
            let n = r.count(16, "the run count")?;
            let mut runs = Vec::with_capacity(n);
            for _ in 0..n {
                let text = r.text("a run's text")?;
                let family = r.str("a run's family")?;
                let size = r.finite("a run's size")?;
                let tracking = r.finite("a run's tracking")?;
                runs.push(TextRunDescriptor::new(text, size, family)?.with_tracking(tracking)?);
            }
            let result = codebrix_hmd_animation::text::TextLayoutEngine::layout_runs_with_shaping(&registry, &runs, Some(&options), shaping)?;
            write_layout(&mut w, &result);
        }
        text_op::SHAPE_LINE => {
            let text = r.text("the text")?;
            let size = r.finite("the size")?;
            let family = r.str("the family")?;
            let tracking = r.finite("the tracking")?;
            let kerning = r.bool("kerning")?;
            let missing = missing_mode(r.u32("the missing-character mode")?)?;
            let shaping = shaping(r.u32("the shaping mode")?)?;
            let options = codebrix_hmd_animation::shapes::TextShapeOptions { family_name: family.map(str::to_string), tracking, kerning, missing_characters: missing, ..Default::default() };
            let shape = codebrix_hmd_animation::shapes::TextShape::new_with_shaping(text, 0.0, 0.0, size, &registry, options, shaping)?;
            w.f32(shape.width());
            w.str(Some(shape.family_name()));
            w.bool(shape.is_right_to_left());
            let outline = shape.get_outline();
            let ink = !outline.is_empty();
            w.bool(ink);
            w.rect(if ink { outline.get_bounds() } else { codebrix_hmd_animation::RectangleF::new(0.0, 0.0, 0.0, 0.0) });
            write_path(&mut w, outline.bez_path());
            write_missing(&mut w, shape.missing_characters());
        }
        text_op::MISSING => {
            let text = r.text("the text")?;
            let family = r.str("the family")?;
            write_missing(&mut w, &registry.get_missing_characters(text, family)?);
        }
        text_op::MEASURE => {
            let text = r.text("the text")?;
            let size = r.finite("the size")?;
            let tracking = r.finite("the tracking")?;
            let family = r.str("the family")?;
            let kerning = r.bool("kerning")?;
            let shaping = shaping(r.u32("the shaping mode")?)?;
            w.f32(registry.measure_text_with_shaping(text, size, &MeasureTextOptions { tracking, family_name: family.map(str::to_string), kerning }, shaping)?);
        }
        _ => return Err(format!("text operation {op} is not known (0 layout, 1 shape a line, 2 missing characters, 3 measure)")),
    }
    if !r.done() {
        return Err("the text request has bytes after its last field".to_string());
    }
    Ok(w.bytes)
}

// ---------------------------------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------------------------------

/// Geometry operations (numbered as the geometry request of #111 numbers them: see
/// `specs/drawing-services-format.md`).
pub mod geometry_op {
    /// Combine (a boolean operation over the geometries in order).
    pub const COMBINE: u16 = 3;
    /// The filled outline of a stroke.
    pub const STROKE_OUTLINE: u16 = 4;
    /// Grow or shrink by a distance.
    pub const INFLATE: u16 = 5;
    /// Remove self-overlaps by the fill rule.
    pub const SIMPLIFY: u16 = 8;
}

/// A geometry: u32 fill rule, u32 contour count; per contour f32 start x, y, u8 closed, u32 segment
/// count; per segment u8 kind (0 line, 1 quadratic, 2 cubic) and its points (end; control, end;
/// control 1, control 2, end).
fn read_geometry(r: &mut Reader) -> Result<PathGeometry, String> {
    let rule = fill_rule(r.u32("a fill rule")?)?;
    let contours = r.count(13, "a contour count")?;
    let mut path = BezPath::new();
    for _ in 0..contours {
        let (x, y) = (r.finite("a start point")?, r.finite("a start point")?);
        let closed = r.bool("closed")?;
        let segments = r.count(9, "a segment count")?;
        path.move_to((f64::from(x), f64::from(y)));
        for _ in 0..segments {
            let kind = r.u8("a segment kind")?;
            let mut p = || -> Result<(f64, f64), String> { Ok((f64::from(r.finite("a point")?), f64::from(r.finite("a point")?))) };
            match kind {
                0 => path.line_to(p()?),
                1 => {
                    let (c, e) = (p()?, p()?);
                    path.quad_to(c, e);
                }
                2 => {
                    let (a, b, e) = (p()?, p()?, p()?);
                    path.curve_to(a, b, e);
                }
                k => return Err(format!("segment kind {k} is not known (0 line, 1 quadratic, 2 cubic)")),
            }
        }
        if closed {
            path.close_path();
        }
    }
    Ok(PathGeometry::from_bez_path(path, rule))
}

/// Writes a geometry in the request's form (contours without a segment are left out: a contour has
/// at least one).
fn write_geometry(w: &mut Writer, g: &PathGeometry) {
    struct Contour {
        start: (f32, f32),
        closed: bool,
        segments: Vec<(u8, Vec<f32>)>,
    }
    let mut contours: Vec<Contour> = Vec::new();
    let mut current: Option<Contour> = None;
    let mut last = (0.0f32, 0.0f32);
    let p = |q: codebrix_hmd_animation::kurbo::Point| (q.x as f32, q.y as f32);
    for el in g.bez_path().elements() {
        match *el {
            PathEl::MoveTo(a) => {
                contours.extend(current.take());
                last = p(a);
                current = Some(Contour { start: last, closed: false, segments: Vec::new() });
            }
            PathEl::LineTo(a) => {
                let c = current.get_or_insert_with(|| Contour { start: last, closed: false, segments: Vec::new() });
                let e = p(a);
                c.segments.push((0, vec![e.0, e.1]));
                last = e;
            }
            PathEl::QuadTo(a, b) => {
                let c = current.get_or_insert_with(|| Contour { start: last, closed: false, segments: Vec::new() });
                let (a, e) = (p(a), p(b));
                c.segments.push((1, vec![a.0, a.1, e.0, e.1]));
                last = e;
            }
            PathEl::CurveTo(a, b, d) => {
                let c = current.get_or_insert_with(|| Contour { start: last, closed: false, segments: Vec::new() });
                let (a, b, e) = (p(a), p(b), p(d));
                c.segments.push((2, vec![a.0, a.1, b.0, b.1, e.0, e.1]));
                last = e;
            }
            PathEl::ClosePath => {
                if let Some(mut c) = current.take() {
                    c.closed = true;
                    last = c.start;
                    contours.push(c);
                }
            }
        }
    }
    contours.extend(current.take());
    contours.retain(|c| !c.segments.is_empty());
    w.u32(match g.fill_rule() {
        PathFillRule::NonZero => 0,
        PathFillRule::EvenOdd => 1,
    });
    w.u32(contours.len() as u32);
    for c in &contours {
        w.f32(c.start.0);
        w.f32(c.start.1);
        w.bool(c.closed);
        w.u32(c.segments.len() as u32);
        for (kind, points) in &c.segments {
            w.u8(*kind);
            for v in points {
                w.f32(*v);
            }
        }
    }
}

/// Answers a geometry request (#111): "CBGM", version, operation, f64 tolerance (NaN: the
/// engine's default), u32 geometry count, the geometries, then the operation's parameters; the
/// answer is "CBGM", version, operation and one geometry.
pub fn geometry_service(request: &[u8]) -> Result<Vec<u8>, String> {
    let mut r = Reader::new(request);
    let op = header(&mut r, magic::GEOMETRY, "geometry request")?;
    let tolerance = r.f64("the tolerance")?;
    let tolerance = if tolerance.is_nan() {
        None
    } else if tolerance.is_finite() && tolerance > 0.0 {
        Some(tolerance as f32)
    } else {
        return Err(format!("the tolerance is {tolerance}; it must be above 0 (NaN for the default)"));
    };
    let n = r.count(8, "the geometry count")?;
    let mut geometries = Vec::with_capacity(n);
    for _ in 0..n {
        geometries.push(read_geometry(&mut r)?);
    }
    let result = match op {
        geometry_op::COMBINE => {
            let operation = boolean_op(r.u32("the boolean operation")?)?;
            match geometries.len() {
                0 => return Err("combining needs at least one geometry".to_string()),
                2 => geometries[0].combine_with(&geometries[1], operation, tolerance)?,
                _ => PathGeometry::combine_all(&geometries, operation, tolerance)?,
            }
        }
        geometry_op::STROKE_OUTLINE | geometry_op::INFLATE | geometry_op::SIMPLIFY if geometries.len() != 1 => {
            return Err(format!("operation {op} takes exactly one geometry ({} were given)", geometries.len()));
        }
        geometry_op::STROKE_OUTLINE => {
            let width = r.finite("the stroke width")?;
            let cap = cap(r.u32("the cap")?)?;
            let join = join(r.u32("the join")?)?;
            let miter_limit = r.finite("the miter limit")?;
            let dash_offset = r.finite("the dash offset")?;
            let width_mode = width_mode(r.u32("the width mode")?)?;
            let dashes = r.count(4, "the dash count")?;
            let mut pattern = Vec::with_capacity(dashes);
            for _ in 0..dashes {
                pattern.push(r.finite("a dash length")?);
            }
            let style = PathStrokeStyle::new(width, PathStrokeStyleOptions { cap, join, miter_limit, dash_pattern: (!pattern.is_empty()).then_some(pattern), dash_offset, width_mode })?;
            geometries[0].to_stroke_outline(&style, tolerance)?
        }
        geometry_op::INFLATE => {
            let distance = r.finite("the distance")?;
            let join = join(r.u32("the join")?)?;
            let miter_limit = r.finite("the miter limit")?;
            let mut options = PathInflateOptions { join, miter_limit, ..PathInflateOptions::default() };
            if let Some(t) = tolerance {
                options.tolerance = t;
            }
            geometries[0].inflate(distance, options)?
        }
        geometry_op::SIMPLIFY => geometries[0].simplify(tolerance)?,
        _ => return Err(format!("geometry operation {op} is not answered natively (3 combine, 4 stroke outline, 5 inflate, 8 simplify; measuring, points, trims, bounds and containment are the managed side's own arithmetic)")),
    };
    if !r.done() {
        return Err("the geometry request has bytes after its last field".to_string());
    }
    let mut w = Writer::default();
    w.u32(magic::GEOMETRY);
    w.u16(magic::VERSION);
    w.u16(op);
    write_geometry(&mut w, &result);
    Ok(w.bytes)
}

// ---------------------------------------------------------------------------------------------
// Renders and maps
// ---------------------------------------------------------------------------------------------

/// What a render request asks for (#109).
#[derive(Clone, Debug, PartialEq)]
pub struct RenderRequest {
    /// Output width, pixels (1..8192).
    pub width: u32,
    /// Output height, pixels.
    pub height: u32,
    /// 0 straight-alpha sRGB RGBA8 pixels; 1 a mask (`meaning`) as f32 values.
    pub what: u32,
    /// The mask's meaning (the managed side's numbers).
    pub meaning: u32,
    /// Draw the background colour.
    pub include_background: bool,
    /// Keep the description's safe-area overlay.
    pub safe_area_overlay: bool,
    /// Keep the description's debug overlay.
    pub debug_overlay: bool,
    /// One layer alone (a mask or map of that layer), or all.
    pub layer: Option<String>,
}

/// The process-wide GPU for renders asked without a session (made at the first such render).
static SERVICE_GPU: LazyLock<Mutex<Option<GpuContext>>> = LazyLock::new(|| Mutex::new(None));

/// Lets the services' own GPU device go (the next render without a session makes a new one); a
/// render in progress keeps it until it finishes. The device is otherwise kept for the process's
/// life: ONE device, reused by every render without a session (so many calls never make more).
pub fn release_service_gpu() {
    SERVICE_GPU.lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// The process-wide 2D service objects held now (for leak checks): drawing fonts, uploaded
/// resources, and whether the services' own GPU device exists.
pub fn debug_counts() -> (usize, usize, bool) {
    let fonts = FONTS.fonts.lock().unwrap_or_else(|e| e.into_inner()).len();
    let resources = RESOURCES.lock().unwrap_or_else(|e| e.into_inner()).len();
    let gpu = SERVICE_GPU.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    (fonts, resources, gpu)
}

/// The GPU renders are made on when no session lends its own: a headless device made once.
pub fn service_gpu() -> Result<GpuContext, String> {
    let mut gpu = SERVICE_GPU.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(g) = gpu.as_ref()
        && !g.is_lost()
    {
        return Ok(g.clone());
    }
    let made = GpuContext::open_headless(codebrix_hmd_gpu::wgpu::Features::empty()).map_err(|e| format!("no GPU for 2D renders: {e}"))?;
    *gpu = Some(made.clone());
    Ok(made)
}

/// The description with only `layer` drawn: the others hidden (a hidden layer still serves as a
/// matte), the layer itself shown.
fn only_layer(drawing: &mut CbdsDrawing, layer: &str) -> Result<(), String> {
    if !drawing.description.layers.iter().any(|l| l.name == layer) {
        return Err(format!("the drawing has no layer '{layer}'"));
    }
    for l in &mut drawing.description.layers {
        l.visible = l.name == layer;
    }
    Ok(())
}

/// Renders a description at its time (#109), on `gpu`, WAITING for the GPU: RGBA bytes (`what` 0)
/// or mask values as little-endian f32 bytes (`what` 1).
pub fn render_drawing(gpu: &GpuContext, mut drawing: CbdsDrawing, fonts: &FontSet, request: &RenderRequest) -> Result<Vec<u8>, String> {
    let (width, height) = (request.width, request.height);
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err(format!("a render is 1 to 8192 pixels wide and high (it was {width} x {height})"));
    }
    if !request.safe_area_overlay {
        drawing.description.safe_area_overlay = None;
    }
    if !request.debug_overlay {
        drawing.description.debug_overlay = None;
    }
    drawing.description.render.include_background = request.include_background;
    if let Some(layer) = &request.layer {
        only_layer(&mut drawing, layer)?;
    }
    let mut d = Drawing::new(&drawing.description, &drawing.resources, fonts)?;
    d.set_time(drawing.time);
    match request.what {
        0 => d.export_pixels(gpu, width, height),
        1 => {
            let values = d.export_mask(gpu, (width, height), mask_meaning(request.meaning)?)?;
            Ok(values.iter().flat_map(|v| v.to_le_bytes()).collect())
        }
        w => Err(format!("render kind {w} is not known (0 pixels, 1 a mask)")),
    }
}

/// The managed-side ids of every element of a description (groups' children included).
fn element_ids(drawing: &CbdsDrawing) -> Vec<u32> {
    fn walk(elements: &[codebrix_hmd_animation::vr::ElementDescription], out: &mut Vec<u32>) {
        for e in elements {
            out.push(e.id);
            if let codebrix_hmd_animation::vr::ElementKind::Group { children, .. } = &e.kind {
                walk(children, out);
            }
        }
    }
    let mut out = Vec::new();
    for l in &drawing.description.layers {
        walk(&l.elements, &mut out);
    }
    out
}

/// The hard-edged ownership map of a description at its time (#121; CPU): u32 width, u32 height,
/// u32 element count; per element its managed-side id (u32; 0 for one the managed side did not
/// name), its layer's name (string) and the six numbers of the matrix that took its coordinates to
/// the map's pixels (f64 m11, m12, m21, m22, m31, m32); then one i32 per pixel (-1 none, else the
/// owning element's index), rows from the top.
pub fn ownership_map(mut drawing: CbdsDrawing, fonts: &FontSet, width: u32, height: u32, layer: Option<&str>) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err(format!("an ownership map is 1 to 8192 pixels wide and high (it was {width} x {height})"));
    }
    if let Some(layer) = layer {
        only_layer(&mut drawing, layer)?;
    }
    let mut d = Drawing::new(&drawing.description, &drawing.resources, fonts)?;
    d.set_time(drawing.time);
    let map = d.export_ownership_map((width, height))?;
    let ids: HashMap<_, u32> = element_ids(&drawing).into_iter().filter_map(|id| d.element_id(id).map(|e| (e, id))).collect();
    let mut w = Writer::default();
    w.u32(map.width());
    w.u32(map.height());
    w.u32(map.element_count() as u32);
    for i in 0..map.element_count() {
        w.u32(ids.get(&map.get_element(i)?).copied().unwrap_or(0));
        w.str(Some(map.get_layer(i)?));
        for v in map.get_matrix(i)? {
            w.f64(v);
        }
    }
    for v in map.owners() {
        w.i32(*v);
    }
    Ok(w.bytes)
}

// ---------------------------------------------------------------------------------------------
// SVG and Lottie documents, picture edges
// ---------------------------------------------------------------------------------------------

/// SVG operations (#113a).
pub mod svg_op {
    /// The document's facts: box, animation facts, warnings, the node tree (the element tree).
    pub const INFO: u16 = 0;
    /// The document's own animations evaluated at a time: the overrides of every animated part.
    pub const FRAME: u16 = 1;
}

fn affine(w: &mut Writer, a: codebrix_hmd_animation::kurbo::Affine) {
    for v in a.as_coeffs() {
        w.f32(v as f32);
    }
}

/// An SVG node's hit-test clips: `u32` count; per clip `u32` shape count, per shape its outline (the
/// geometry form, the clip rule as its fill rule) and its own clips (the same form, nested).
fn write_hit_clips(w: &mut Writer, clips: &[codebrix_hmd_animation::svg::SvgHitClip]) {
    w.u32(clips.len() as u32);
    for clip in clips {
        w.u32(clip.shapes.len() as u32);
        for shape in &clip.shapes {
            write_geometry(w, &PathGeometry::from_bez_path(shape.path.clone(), if shape.even_odd { PathFillRule::EvenOdd } else { PathFillRule::NonZero }));
            write_hit_clips(w, &shape.clips);
        }
    }
}

fn optional_rect(w: &mut Writer, r: Option<codebrix_hmd_animation::RectangleF>) {
    w.bool(r.is_some());
    w.rect(r.unwrap_or(codebrix_hmd_animation::RectangleF::new(0.0, 0.0, 0.0, 0.0)));
}

fn kurbo_rect(r: codebrix_hmd_animation::kurbo::Rect) -> codebrix_hmd_animation::RectangleF {
    codebrix_hmd_animation::RectangleF::new(r.x0 as f32, r.y0 as f32, r.width() as f32, r.height() as f32)
}

fn color_u32(c: codebrix_hmd_animation::Color) -> u32 {
    u32::from_le_bytes([c.r, c.g, c.b, c.a])
}

/// Answers an SVG request (#113a): "CBSV", version, operation; the document as a resource
/// already uploaded (u64 its managed id: kind 2) - or, id 0, its markup (string), u32 feature flags,
/// the drawing fonts (u32 count, u64 handles) and a family (string) - then for FRAME an f64 time;
/// then, for id 0 and when the document names separate SVG documents, a u32 byte length and those
/// documents in the CBDS SVG document set's layout after its markup (a request without them reads as
/// one that names none). The answer's layout is in the format specification.
pub fn svg_service(request: &[u8]) -> Result<Vec<u8>, String> {
    let mut r = Reader::new(request);
    let op = header(&mut r, magic::SVG, "SVG request")?;
    let id = r.u64("the document id")?;
    // FRAME's time, when the document follows: read before the document is made, since the
    // separate documents come after it.
    let mut early_time = None;
    let svg = if id != 0 {
        resource_svg(id).ok_or_else(|| format!("SVG document {id:#x} was never uploaded, or was released"))?
    } else {
        let markup = r.text("the markup")?;
        let features = r.u32("the features")?;
        let fonts = read_fonts(&mut r)?;
        let family = r.str("the family")?;
        if op == svg_op::FRAME {
            early_time = Some(r.f64("the time")?);
        }
        let external_documents = if r.done() {
            codebrix_hmd_animation::svg::SvgExternalDocuments::new()
        } else {
            let n = r.u32("the separate documents' length")? as usize;
            cbds::svg_external_documents(r.take(n, "the separate documents")?).map_err(|e| format!("the separate SVG documents: {e}"))?
        };
        let o = codebrix_hmd_animation::svg::DrawingSvgOptions { fonts: fonts.fonts().iter().map(|e| e.bytes.clone()).collect(), font_families: fonts.fonts().iter().map(|e| e.family_override.clone()).collect(), font_family: family.map(str::to_string), mix_blend_modes: features & 1 != 0, non_scaling_strokes: features & 2 != 0, external_documents, ..Default::default() };
        Arc::new(codebrix_hmd_animation::svg::DrawingSvg::from_svg(markup, &o)?)
    };
    let mut w = Writer::default();
    w.u32(magic::SVG);
    w.u16(magic::VERSION);
    w.u16(op);
    match op {
        svg_op::INFO => {
            w.rect(svg.bounds());
            w.bool(svg.declares_size());
            optional_rect(&mut w, svg.drawn_bounds());
            optional_rect(&mut w, svg.natural_source());
            w.bool(svg.has_animations());
            w.f64(svg.animation_duration().unwrap_or(f64::NAN));
            w.u32(svg.animations().smil_count() as u32);
            w.u32(svg.animations().css_count() as u32);
            w.u32(svg.warnings().len() as u32);
            for warning in svg.warnings() {
                w.str(Some(warning.kind.name()));
                w.str(Some(&warning.message));
            }
            // The node tree as the mirrored C# library compiles the document (the element tree):
            // parents before children, so a parent's index is always below its children's.
            let tree = svg.element_tree();
            w.u32(tree.nodes().len() as u32);
            w.u32(0);
            for node in tree.nodes() {
                w.i32(node.parent.map_or(-1, |p| p as i32));
                w.u8(node.kind as u8);
                w.str(node.id.as_deref());
                w.str(node.element_name.as_deref());
                w.str(node.href.as_deref());
                w.str(node.target.as_deref());
                w.str(node.title.as_deref());
                w.bool(node.visible);
                w.bool(node.displayed);
                w.bool(node.renderable);
                optional_rect(&mut w, node.geometry_bounds.map(kurbo_rect));
                optional_rect(&mut w, node.document_bounds.map(kurbo_rect));
                affine(&mut w, node.transform);
                affine(&mut w, node.total_transform);
                // What a point hits: the outline (local coordinates), its fill and its stroke.
                w.bool(node.fill_hit);
                w.bool(node.stroke_hit);
                w.f32(node.stroke_width as f32);
                match &node.outline {
                    Some((path, even_odd)) => {
                        w.bool(true);
                        let rule = if *even_odd { PathFillRule::EvenOdd } else { PathFillRule::NonZero };
                        write_geometry(&mut w, &PathGeometry::from_bez_path(path.clone(), rule));
                    }
                    None => w.bool(false),
                }
                // What a hit test consults besides the node's own geometry (all in the node's own
                // coordinates): its pointer-events, its clips (all must hold) and its mask.
                w.u8(node.pointer_events as u8);
                write_hit_clips(&mut w, &node.clips);
                match &node.mask {
                    Some(m) => {
                        w.bool(true);
                        optional_rect(&mut w, m.rect.map(kurbo_rect));
                        w.u32(m.shapes.len() as u32);
                        for shape in &m.shapes {
                            write_geometry(&mut w, &PathGeometry::from_bez_path(shape.path.clone(), if shape.even_odd { PathFillRule::EvenOdd } else { PathFillRule::NonZero }));
                            w.bool(shape.fill);
                            w.bool(shape.stroke);
                            w.f32(shape.stroke_width as f32);
                        }
                    }
                    None => w.bool(false),
                }
            }
        }
        svg_op::FRAME => {
            let time = match early_time {
                Some(t) => t,
                None => r.f64("the time")?,
            };
            if !time.is_finite() {
                return Err(format!("the time is {time}; it must be finite"));
            }
            let frame = svg.evaluate_animations(time);
            w.f64(frame.time);
            let mut ids: Vec<&String> = frame.parts.keys().collect();
            ids.sort();
            w.u32(ids.len() as u32);
            for id in ids {
                let p = &frame.parts[id];
                w.str(Some(id));
                w.bool(p.transform.is_some());
                affine(&mut w, p.transform.unwrap_or_default());
                w.bool(p.motion.is_some());
                affine(&mut w, p.motion.unwrap_or_default());
                w.f32(p.opacity.unwrap_or(f32::NAN));
                // fill: 0 not animated, 1 none, 2 a colour
                w.u8(match p.fill {
                    None => 0,
                    Some(None) => 1,
                    Some(Some(_)) => 2,
                });
                w.u32(p.fill.flatten().map_or(0, color_u32));
                w.f32(p.fill_opacity.unwrap_or(f32::NAN));
                w.u8(match p.stroke {
                    None => 0,
                    Some(None) => 1,
                    Some(Some(_)) => 2,
                });
                w.u32(p.stroke.flatten().map_or(0, color_u32));
                w.f32(p.stroke_opacity.unwrap_or(f32::NAN));
                w.f32(p.stroke_width.unwrap_or(f32::NAN));
                w.f32(p.stroke_dash_offset.unwrap_or(f32::NAN));
                // dash array: 0 not animated, 1 none, 2 values
                match &p.stroke_dash_array {
                    None => w.u8(0),
                    Some(None) => w.u8(1),
                    Some(Some(v)) => {
                        w.u8(2);
                        w.u32(v.len() as u32);
                        for d in v {
                            w.f32(*d);
                        }
                    }
                }
                w.u8(p.visible.map_or(0, |v| 1 + u8::from(v)));
                w.u8(p.visibility.map_or(0, |v| 1 + u8::from(v)));
            }
        }
        _ => return Err(format!("SVG operation {op} is not known (0 the document's facts, 1 its animations at a time)")),
    }
    if !r.done() {
        return Err("the SVG request has bytes after its last field".to_string());
    }
    Ok(w.bytes)
}

/// The warnings of reading a Lottie document (#115a): its JSON and options in; u32 count, then per
/// warning its kind's name and its message (strings) out.
pub fn lottie_warnings(json: &str, max_repeater_copies: u32, draw_solid_layers: bool) -> Result<Vec<u8>, String> {
    let o = codebrix_hmd_animation::lottie::DrawingLottieOptions { max_repeater_copies, draw_solid_layers };
    let lottie = codebrix_hmd_animation::lottie::DrawingLottie::from_json(json, &o)?;
    let mut w = Writer::default();
    w.u32(lottie.warnings().len() as u32);
    for warning in lottie.warnings() {
        w.str(Some(warning.kind.name()));
        w.str(Some(&warning.message));
    }
    Ok(w.bytes)
}

/// The edge strength of a picture, 0..1 (#120a; the painting planner's detail map from edges): RGBA in,
/// `width` x `height` f32 values out (little-endian bytes).
pub fn detail_from_edges(rgba: &[u8], width: u32, height: u32, smoothing: f32, full_detail_percentile: f32) -> Result<Vec<u8>, String> {
    let picture = codebrix_hmd_animation::planes::DrawingPlaneImage::from_rgba(rgba, width, height)?;
    let plane = codebrix_hmd_animation::painting::DetailMap::from_picture_edges_with(&picture, &codebrix_hmd_animation::painting::EdgeDetailOptions { smoothing, full_detail_percentile })?;
    Ok(plane.data().iter().flat_map(|v| v.to_le_bytes()).collect())
}

/// Where a part of an SVG element of a description is drawn at the description's time, drawing
/// units (#113b; C# `DrawingSvgShape.GetPartBounds`); None when the element is not an SVG document
/// or the part draws nothing.
pub fn svg_part_bounds(drawing: CbdsDrawing, fonts: &FontSet, element: u32, part: &str) -> Result<Option<codebrix_hmd_animation::RectangleF>, String> {
    let mut d = Drawing::new(&drawing.description, &drawing.resources, fonts)?;
    d.set_time(drawing.time);
    Ok(d.svg_part_bounds(element, part))
}
