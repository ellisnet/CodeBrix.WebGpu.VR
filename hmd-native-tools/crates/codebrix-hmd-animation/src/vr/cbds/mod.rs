//! THE CBDS READER: a drawing description blob written by the managed side (C# `CodeBrix.WebGpu.VR.Animation`,
//! `CbdsWriter`) read into a [`DrawingDescription`] and the [`DrawingResources`] it names. The format is specified
//! in hmd-native-tools/specs/cbds-format.md (version 1.2); [`reader`] holds the container and the field cursor.
//!
//! RULES: every index, range, string and enum value is checked; anything malformed - or anything this reader cannot
//! carry - is a [`CbdsError`] that says what and where, never a panic and never a silently different drawing. A blob
//! of a higher minor version is read (trailing record fields and unknown sections are skipped); another major
//! version is refused, and so is a LOWER minor version (the managed and the native library ship together, and an
//! older blob lacks sections this reader needs).
//!
//! RESOURCES: pictures are named by RSRC records. A record whose contents are EMBEDDED in the blob's BLOB section
//! (fixtures, tests, headless replays) is read from there; otherwise the caller resolves it by its handle
//! ([`read_with`]). Fonts are named by FONT records (the family names the drawing's text asks for); the caller
//! registers the font files ([`FontRequest`]).

pub mod reader;
mod enums;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use crate::animation::TrackLoopMode;
use crate::effects::DrawingEffects;
use crate::fills::{ColorStop, LinearGradientFill, RadialGradientFill, ShapeFill};
use crate::strokes::{BrushStrokeRecord, StrokeBoil, StrokeFlow};
use crate::images::{ImageSource, SpriteSheet};
use crate::models::{DrawingCamera, DrawingTransform, DrawingTransformOptions, PathTravelOptions};
use crate::paths::{PathGeometry, PathGeometryBuilder, PathStrokeStyle, PathStrokeStyleOptions};
use crate::planes::{DrawingParticleEmitter, DrawingParticleSystem, DrawingTransition, DrawingTransitionKind};
use crate::shapes::{ArrowShapeOptions, ImageShapeOptions, LineShapeOptions, PolylineShapeOptions, RectangleShapeOptions, ShapeOptions, SpriteShapeOptions, TextShapeOptions};
use crate::text::{TextLayoutOptions, TextRendering, TextRunDescriptor};
use crate::vr::description::*;
use crate::{Color, PointF, Rectangle};

pub use reader::{CbdsError, MAJOR_VERSION, MINOR_VERSION};
use reader::{Container, Cursor, NONE};

/// The deepest nesting of groups a description may have.
pub const MAX_GROUP_DEPTH: usize = 64;

/// A resource a description names (an RSRC record).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceSlot {
    /// What it is: [`RESOURCE_PICTURE`], [`RESOURCE_SVG`], [`RESOURCE_LOTTIE`], [`RESOURCE_STROKES`] or
    /// [`RESOURCE_TIPS`].
    pub kind: u32,
    /// The kind's flags or count (strokes: bit 0 = the records' own weights follow them; tips: the number of tips;
    /// (1.2) SVG: bit 0 = an SVG document set, [`SVG_DOCUMENT_SET`]).
    pub flags: u32,
    /// The managed side's handle of the resource (0 for an embedded one).
    pub handle: u64,
    /// Width, pixels.
    pub width: u32,
    /// Height, pixels.
    pub height: u32,
    /// Whether its contents are embedded in the blob.
    pub embedded: bool,
}

/// RSRC kind: a picture (straight RGBA8, sRGB-encoded, rows top first; width x height).
pub const RESOURCE_PICTURE: u32 = 1;
/// RSRC kind: an SVG document's markup (UTF-8); with [`SVG_DOCUMENT_SET`] in its flags, an SVG document set
/// ([`svg_document_set`]).
pub const RESOURCE_SVG: u32 = 2;
/// (1.2) The flag of an SVG resource (RSRC kind 2) whose contents are an SVG DOCUMENT SET: the document's markup and
/// the separate documents its `<image>` elements name, with their links (specification section 7).
pub const SVG_DOCUMENT_SET: u32 = 1;
/// RSRC kind: a Lottie document's JSON (UTF-8).
pub const RESOURCE_LOTTIE: u32 = 3;
/// RSRC kind: brushstroke records (width = the record count; 64 bytes each, then one own-weight byte each when flag 1).
pub const RESOURCE_STROKES: u32 = 4;
/// RSRC kind: brush tips (width x height = a tip's size at level 0; flags = the number of tips; every mip level's texels).
pub const RESOURCE_TIPS: u32 = 5;
/// RSRC kind: a LIVE picture (C# `LivePicture`): a picture whose pixels change in place by command, without a new
/// description. Not embedded, the caller resolves it to the stand-in of its native
/// [`LivePicture`](crate::images::LivePicture) of that handle; embedded (a fixture), it is a picture of its pixels then.
pub const RESOURCE_LIVE: u32 = 6;

/// The contents of a resource that is NOT embedded in the blob, as the caller keeps them by handle
/// (each must be of the kind its slot names).
#[derive(Clone, Debug)]
pub enum ResolvedResource {
    /// A picture.
    Picture(ImageSource),
    /// Brushstroke records (and their own weights).
    Strokes(StrokeSetResource),
    /// Brush tips.
    Tips(TipsResource),
    /// A parsed SVG document.
    Svg(std::sync::Arc<crate::svg::DrawingSvg>),
    /// A parsed Lottie document.
    Lottie(std::sync::Arc<crate::lottie::DrawingLottie>),
}

/// A font a description's text uses (a FONT record): the caller registers the file under `name`.
#[derive(Clone, Debug, PartialEq)]
pub struct FontRequest {
    /// The name the font was registered under on the managed side (what text asks for).
    pub name: String,
    /// The family the font file declares.
    pub declared_family: String,
    /// Axis values of a variable font: (tag, value).
    pub variations: Vec<([u8; 4], f32)>,
}

/// A read blob: the description, the resources it names, and the session values the description type does not carry.
#[derive(Clone, Debug)]
pub struct CbdsDrawing {
    /// The drawing.
    pub description: DrawingDescription,
    /// Its resources (pictures, sprite sheets), indexed as the description names them.
    pub resources: DrawingResources,
    /// The RSRC records in order.
    pub slots: Vec<ResourceSlot>,
    /// The fonts its text uses.
    pub fonts: Vec<FontRequest>,
    /// The session's time when it was written (C# `DrawingSession.Time`): the drawing's clock when no playback drives it.
    pub time: f64,
    /// The minor version of the blob.
    pub minor_version: u16,
    /// The opacity of the stroke being drawn, 0..255.
    pub active_stroke_opacity: u8,
}

/// Reads a blob whose resources are all embedded (SVG text then has no fonts: see [`read_with_fonts`]).
pub fn read(blob: &[u8]) -> Result<CbdsDrawing, CbdsError> {
    read_with(blob, &|slot| Err(CbdsError::new(format!("resource handle {} is not embedded and no resolver was given", slot.handle))))
}

/// Reads a blob; resources that are not embedded are asked of `resolve` by their slot.
pub fn read_with(blob: &[u8], resolve: &dyn Fn(&ResourceSlot) -> Result<ResolvedResource, CbdsError>) -> Result<CbdsDrawing, CbdsError> {
    read_with_fonts(blob, &crate::vr::FontSet::new(), resolve)
}

/// Reads a blob; resources that are not embedded are asked of `resolve` by their slot; the FONT records' names are
/// looked up in `fonts` where a document embedded in the blob needs font files (an SVG document's text).
pub fn read_with_fonts(blob: &[u8], fonts: &crate::vr::FontSet, resolve: &dyn Fn(&ResourceSlot) -> Result<ResolvedResource, CbdsError>) -> Result<CbdsDrawing, CbdsError> {
    let c = Container::parse(blob)?;
    let mut d = Decoder { c: &c, fonts, resources: DrawingResources::default(), slots: Vec::new(), typed: Vec::new(), seen: HashSet::new(), seen_guides: HashSet::new(), texts: Vec::new(), externals: Vec::new(), svg_docs: std::collections::HashMap::new(), lottie_docs: std::collections::HashMap::new(), calibration: (1, 1) };
    d.read_resources(resolve)?;
    let session = c.section("SESN");
    if session.count != 1 {
        return Err(CbdsError::new(format!("SESN holds {} records; a description has exactly one", session.count)));
    }
    let mut s = c.record("SESN", 0)?;
    let (cal_w, cal_h) = (s.u32()?, s.u32()?);
    if cal_w == 0 || cal_h == 0 || cal_w > 1 << 20 || cal_h > 1 << 20 {
        return Err(CbdsError::new(format!("the calibration size {cal_w} x {cal_h} is not usable")));
    }
    let background = s.color()?;
    let surface_clear = s.color()?;
    let layer_opacity = byte(s.u32()?, "SESN.layer_opacity")?;
    let active_stroke_opacity = byte(s.u32()?, "SESN.active_stroke_opacity")?;
    let opacity = unit(s.f32()?, "SESN.opacity")?;
    let time = s.f64()?;
    if !time.is_finite() {
        return Err(CbdsError::new("SESN.time is not finite"));
    }
    let (camera, transition, timeline, debug, background_image, safe_area) = (s.u32()?, s.u32()?, s.u32()?, s.u32()?, s.u32()?, s.u32()?);

    d.calibration = (cal_w, cal_h);
    let mut description = DrawingDescription { calibration_size: (cal_w, cal_h), background, opacity, layer_opacity, ..DrawingDescription::default() };
    description.curves = d.curves()?;
    description.tracks = d.tracks(&description.curves)?;
    for i in 0..c.section("LAYR").count as u32 {
        let layer = d.layer(i)?;
        if description.layers.iter().any(|l| l.name == layer.name) {
            return Err(CbdsError::new(format!("two layers are named '{}'", layer.name)));
        }
        description.layers.push(layer);
    }
    description.bindings = d.bindings(&description)?;
    description.formations = d.formations()?;
    description.camera = if camera == NONE { None } else { Some(d.camera(camera)?) };
    description.layer_transition = if transition == NONE { None } else { Some(d.transition(transition, &description)?) };
    description.timeline = if timeline == NONE { None } else { Some(d.timeline(timeline)?) };
    description.debug_overlay = if debug == NONE { None } else { Some(d.debug_overlay(debug)?) };
    description.safe_area_overlay = if safe_area == NONE { None } else { Some(d.safe_area_overlay(safe_area)?) };
    description.background_image = if background_image == NONE { None } else { Some(d.image(background_image)?) };
    description.surface_clear = surface_clear;
    let fonts = d.fonts()?;
    Ok(CbdsDrawing {
        description,
        resources: d.resources,
        slots: d.slots,
        fonts,
        time,
        minor_version: c.minor,
        active_stroke_opacity,
    })
}

/// The size of one embedded stroke record, bytes.
pub const STROKE_RECORD_SIZE: usize = 64;

/// Embedded brushstroke records: `count` records of [`STROKE_RECORD_SIZE`] bytes, then (flag 1) one own-weight
/// byte per record (255 = 1). Public so that a caller resolving RSRC records by handle reads uploaded records by the
/// same rule (`i` names the RSRC record in the error).
pub fn stroke_records(i: u32, count: u32, flags: u32, bytes: &[u8]) -> Result<StrokeSetResource, CbdsError> {
    let n = count as usize;
    let weights = flags & 1 == 1;
    if flags & !1 != 0 {
        return Err(CbdsError::new(format!("RSRC {i}: stroke-record flags {flags} are not known (bit 0 = own weights)")));
    }
    let need = n.checked_mul(STROKE_RECORD_SIZE).and_then(|b| b.checked_add(if weights { n } else { 0 }));
    if need != Some(bytes.len()) {
        return Err(CbdsError::new(format!("RSRC {i}: {} embedded bytes for {n} stroke records", bytes.len())));
    }
    let mut records = Vec::with_capacity(n);
    for k in 0..n {
        let b = &bytes[k * STROKE_RECORD_SIZE..(k + 1) * STROKE_RECORD_SIZE];
        let f = |o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        let mut r = BrushStrokeRecord::new(PointF::new(f(0), f(4)), f(8), f(12), f(16), Color::from_rgba(b[28], b[29], b[30], b[31]));
        r.bend = f(20);
        r.profile = f(24);
        r.load = f(32);
        r.tip = u16_at(36);
        r.anchors = [u16_at(38), u16_at(40)];
        r.anchor_blend = f(44);
        r.start = f(48);
        r.end = f(52);
        r.seed = u32::from_le_bytes([b[56], b[57], b[58], b[59]]);
        records.push(r);
    }
    let own_weights = weights.then(|| bytes[n * STROKE_RECORD_SIZE..].iter().map(|w| f32::from(*w) / 255.0).collect());
    Ok(StrokeSetResource { records: records.into(), own_weights })
}

/// Embedded brush tips: every mip level from `size` down to 1 x 1, each `count x height x width` texels of two bytes.
/// Public so that a caller resolving RSRC records by handle reads uploaded tips by the same rule.
pub fn tip_levels(i: u32, size: (u32, u32), count: u32, bytes: &[u8]) -> Result<TipsResource, CbdsError> {
    let (w, h) = size;
    if !w.is_power_of_two() || !h.is_power_of_two() || w > 2048 || h > 2048 || count == 0 || count > 255 {
        return Err(CbdsError::new(format!("RSRC {i}: {count} brush tips of {w} x {h} are not usable (powers of two up to 2048, 1 to 255 tips)")));
    }
    let mut levels = Vec::new();
    let mut at = 0usize;
    for level in 0..=w.max(h).trailing_zeros() {
        let n = count as usize * ((w >> level).max(1) * (h >> level).max(1) * 2) as usize;
        let part = bytes.get(at..at + n).ok_or_else(|| CbdsError::new(format!("RSRC {i}: the brush tips' level {level} runs past the embedded bytes")))?;
        levels.push(part.to_vec());
        at += n;
    }
    if at != bytes.len() {
        return Err(CbdsError::new(format!("RSRC {i}: {} bytes are left over after the brush tips' levels", bytes.len() - at)));
    }
    Ok(TipsResource { size, count, levels: levels.into() })
}

/// Reads the fields of an SVG document set: u32 lengths and UTF-8 texts, nothing read past the end.
struct SetCursor<'b> {
    bytes: &'b [u8],
    at: usize,
}

impl<'b> SetCursor<'b> {
    fn u32(&mut self, what: &str) -> Result<u32, String> {
        let b = self.bytes.get(self.at..self.at + 4).ok_or_else(|| format!("{what} runs past the end"))?;
        self.at += 4;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn text(&mut self, what: &str) -> Result<&'b str, String> {
        let n = self.u32(what)? as usize;
        let b = self.at.checked_add(n).and_then(|end| self.bytes.get(self.at..end)).ok_or_else(|| format!("{what} ({n} bytes) runs past the end"))?;
        self.at += n;
        std::str::from_utf8(b).map_err(|_| format!("{what} is not UTF-8"))
    }
}

/// The separate documents of an SVG document set - what follows the document's own markup (specification section 7):
/// u32 document count (at most [`MAX_EXTERNAL_DOCUMENTS`](crate::svg::MAX_EXTERNAL_DOCUMENTS)), each document as a
/// u32 byte length and its UTF-8 text (numbered 1, 2, 3 ...); then u32 link count (at most
/// [`MAX_EXTERNAL_LINKS`](crate::svg::MAX_EXTERNAL_LINKS)), each link as u32 from (0 = the document itself), the href
/// (u32 byte length, UTF-8, not empty) and u32 to (0 = the document itself); each document names a document by an href
/// once, and nothing may follow. Public so that a caller reading the same layout elsewhere (the synchronous SVG
/// service) reads it by the same rule.
pub fn svg_external_documents(bytes: &[u8]) -> Result<crate::svg::SvgExternalDocuments, String> {
    let mut r = SetCursor { bytes, at: 0 };
    let documents = r.u32("the separate document count")? as usize;
    if documents > crate::svg::MAX_EXTERNAL_DOCUMENTS {
        return Err(format!("the set holds {documents} separate documents; at most {} are accepted", crate::svg::MAX_EXTERNAL_DOCUMENTS));
    }
    let mut set = crate::svg::SvgExternalDocuments::new();
    for k in 1..=documents {
        let text = r.text(&format!("separate document {k}"))?;
        set.add_document(text)?;
    }
    let links = r.u32("the link count")? as usize;
    if links > crate::svg::MAX_EXTERNAL_LINKS {
        return Err(format!("the set holds {links} links; at most {} are accepted", crate::svg::MAX_EXTERNAL_LINKS));
    }
    for k in 0..links {
        let from = r.u32(&format!("link {k}'s from"))? as usize;
        let href = r.text(&format!("link {k}'s href"))?;
        let to = r.u32(&format!("link {k}'s to"))? as usize;
        set.link(from, href, to).map_err(|e| format!("link {k}: {e}"))?;
    }
    if r.at != bytes.len() {
        return Err(format!("{} bytes follow the set's last link", bytes.len() - r.at));
    }
    Ok(set)
}

/// An SVG document set (RSRC kind 2 with [`SVG_DOCUMENT_SET`]): u32 byte length and the document's own UTF-8 markup,
/// then its separate documents ([`svg_external_documents`]).
pub fn svg_document_set(bytes: &[u8]) -> Result<(String, crate::svg::SvgExternalDocuments), String> {
    let mut r = SetCursor { bytes, at: 0 };
    let markup = r.text("the document's markup").map_err(|e| format!("an SVG document set: {e}"))?;
    let set = svg_external_documents(&bytes[r.at..]).map_err(|e| format!("an SVG document set: {e}"))?;
    Ok((markup.to_string(), set))
}

/// The markup and the separate documents of an SVG resource's contents by its flags: 0 the markup alone,
/// [`SVG_DOCUMENT_SET`] a set ([`svg_document_set`]); other flags are refused. Public so that a caller resolving RSRC
/// records by handle reads an uploaded document by the same rule.
pub fn svg_resource(flags: u32, bytes: &[u8]) -> Result<(String, crate::svg::SvgExternalDocuments), String> {
    match flags {
        0 => Ok((std::str::from_utf8(bytes).map_err(|_| "the SVG document is not UTF-8".to_string())?.to_string(), crate::svg::SvgExternalDocuments::new())),
        SVG_DOCUMENT_SET => svg_document_set(bytes),
        f => Err(format!("SVG resource flags {f} are not known (bit 0 = an SVG document set)")),
    }
}

fn byte(v: u32, field: &str) -> Result<u8, CbdsError> {
    u8::try_from(v).map_err(|_| CbdsError::new(format!("{field} is {v}; it must be 0..255")))
}

fn unit(v: f32, field: &str) -> Result<f32, CbdsError> {
    if (0.0..=1.0).contains(&v) { Ok(v) } else { Err(CbdsError::new(format!("{field} is {v}; it must be within 0..1"))) }
}

fn index(i: u32) -> Option<u32> {
    (i != NONE).then_some(i)
}

struct Decoder<'a, 'c> {
    c: &'c Container<'a>,
    /// The fonts embedded documents are made with.
    fonts: &'c crate::vr::FontSet,
    /// The resources, by kind.
    resources: DrawingResources,
    slots: Vec<ResourceSlot>,
    /// Each RSRC record's index in its kind's list of `resources`.
    typed: Vec<usize>,
    /// ELEM records already read (each belongs to one place).
    seen: HashSet<u32>,
    /// SGDE records already read on the current path (no cycles).
    seen_guides: HashSet<u32>,
    /// The text of every embedded document (SVG markup, Lottie JSON), made into a document when its record is read.
    texts: Vec<String>,
    /// The separate documents of each embedded text, by the same index (empty but for an SVG document set).
    externals: Vec<crate::svg::SvgExternalDocuments>,
    /// SVGD and LOTD records already made into documents: record index -> index into the resources' list.
    svg_docs: std::collections::HashMap<u32, usize>,
    lottie_docs: std::collections::HashMap<u32, usize>,
    /// The drawing's calibrated size (SESN).
    calibration: (u32, u32),
}

impl Decoder<'_, '_> {
    fn read_resources(&mut self, resolve: &dyn Fn(&ResourceSlot) -> Result<ResolvedResource, CbdsError>) -> Result<(), CbdsError> {
        for i in 0..self.c.section("RSRC").count as u32 {
            let mut r = self.c.record("RSRC", i)?;
            let kind = r.u32()?;
            let flags = r.u32()?;
            let handle = r.u64()?;
            let (width, height) = (r.u32()?, r.u32()?);
            let (first, count) = r.range()?;
            let slot = ResourceSlot { kind, flags, handle, width, height, embedded: count > 0 };
            if kind == RESOURCE_SVG && flags & !SVG_DOCUMENT_SET != 0 {
                return Err(CbdsError::new(format!("RSRC {i}: SVG resource flags {flags} are not known (bit 0 = an SVG document set)")));
            }
            if slot.embedded && (kind == RESOURCE_SVG || kind == RESOURCE_LOTTIE) {
                // An embedded document is made when its document record (with its options) is read.
                let bytes = self.c.blob(first, count)?;
                let (text, externals) = if kind == RESOURCE_SVG {
                    svg_resource(flags, bytes).map_err(|e| CbdsError::new(format!("RSRC {i}: {e}")))?
                } else {
                    (std::str::from_utf8(bytes).map_err(|_| CbdsError::new(format!("RSRC {i}: an embedded document is not UTF-8")))?.to_string(), crate::svg::SvgExternalDocuments::new())
                };
                self.texts.push(text);
                self.externals.push(externals);
                self.typed.push(self.texts.len() - 1);
                self.slots.push(slot);
                continue;
            }
            let resolved = if slot.embedded {
                let bytes = self.c.blob(first, count)?;
                self.embedded(i, &slot, bytes)?
            } else {
                resolve(&slot)?
            };
            let index = match (kind, resolved) {
                (RESOURCE_PICTURE | RESOURCE_LIVE, ResolvedResource::Picture(p)) => {
                    if width == 0 || height == 0 || width > 16384 || height > 16384 {
                        return Err(CbdsError::new(format!("RSRC {i}: a {width} x {height} picture is not usable")));
                    }
                    if p.width() != width || p.height() != height {
                        return Err(CbdsError::new(format!("RSRC {i}: the resolved picture is {} x {}, the description says {width} x {height}", p.width(), p.height())));
                    }
                    self.resources.images.push(p);
                    self.resources.images.len() - 1
                }
                (RESOURCE_STROKES, ResolvedResource::Strokes(s)) => {
                    if s.records.len() != width as usize {
                        return Err(CbdsError::new(format!("RSRC {i}: the resolved stroke set has {} records, the description says {width}", s.records.len())));
                    }
                    self.resources.stroke_sets.push(s);
                    self.resources.stroke_sets.len() - 1
                }
                (RESOURCE_TIPS, ResolvedResource::Tips(tips)) => {
                    if tips.size != (width, height) || tips.count != flags {
                        return Err(CbdsError::new(format!("RSRC {i}: the resolved brush tips are {} of {} x {}, the description says {flags} of {width} x {height}", tips.count, tips.size.0, tips.size.1)));
                    }
                    self.resources.tips.push(tips);
                    self.resources.tips.len() - 1
                }
                (RESOURCE_SVG, ResolvedResource::Svg(s)) => {
                    self.resources.svgs.push(s);
                    self.resources.svgs.len() - 1
                }
                (RESOURCE_LOTTIE, ResolvedResource::Lottie(l)) => {
                    self.resources.lotties.push(l);
                    self.resources.lotties.len() - 1
                }
                (RESOURCE_PICTURE | RESOURCE_LIVE | RESOURCE_STROKES | RESOURCE_TIPS | RESOURCE_SVG | RESOURCE_LOTTIE, _) => {
                    return Err(CbdsError::new(format!("RSRC {i}: the resolved resource is not of the slot's kind {kind}")));
                }
                (k, _) => return Err(CbdsError::new(format!("RSRC {i} is of kind {k}; this reader knows 1 picture, 2 SVG, 3 Lottie, 4 stroke records, 5 brush tips, 6 a live picture"))),
            };
            self.typed.push(index);
            self.slots.push(slot);
        }
        Ok(())
    }

    /// An embedded picture, stroke set or set of brush tips read from its BLOB bytes.
    fn embedded(&self, i: u32, slot: &ResourceSlot, bytes: &[u8]) -> Result<ResolvedResource, CbdsError> {
        let (width, height) = (slot.width, slot.height);
        Ok(match slot.kind {
            RESOURCE_PICTURE | RESOURCE_LIVE => {
                if width == 0 || height == 0 || width > 16384 || height > 16384 {
                    return Err(CbdsError::new(format!("RSRC {i}: a {width} x {height} picture is not usable")));
                }
                if bytes.len() as u64 != u64::from(width) * u64::from(height) * 4 {
                    return Err(CbdsError::new(format!("RSRC {i}: {} embedded bytes for a {width} x {height} picture", bytes.len())));
                }
                ResolvedResource::Picture(ImageSource::from_rgba(bytes, width, height)?)
            }
            RESOURCE_STROKES => ResolvedResource::Strokes(stroke_records(i, width, slot.flags, bytes)?),
            RESOURCE_TIPS => ResolvedResource::Tips(tip_levels(i, (width, height), slot.flags, bytes)?),
            k => return Err(CbdsError::new(format!("RSRC {i} is of kind {k}; this reader knows 1 picture, 2 SVG, 3 Lottie, 4 stroke records, 5 brush tips, 6 a live picture"))),
        })
    }

    /// The typed index of RSRC `i` when it is of `kind` (an embedded document's: into `texts`).
    fn resource(&self, i: u32, kind: u32, what: &str) -> Result<usize, CbdsError> {
        match self.slots.get(i as usize) {
            Some(s) if s.kind == kind => Ok(self.typed[i as usize]),
            Some(s) => Err(CbdsError::new(format!("a record names RSRC {i} as {what}, but it is of kind {}", s.kind))),
            None => Err(CbdsError::new(format!("a record names RSRC {i} as {what}, but the description has {} resources", self.slots.len()))),
        }
    }

    fn image(&self, i: u32) -> Result<usize, CbdsError> {
        match self.slots.get(i as usize) {
            Some(s) if s.kind == RESOURCE_LIVE => Ok(self.typed[i as usize]),
            _ => self.resource(i, RESOURCE_PICTURE, "a picture"),
        }
    }

    fn string(&self, r: &mut Cursor) -> Result<Option<String>, CbdsError> {
        let s = r.str_ref()?;
        self.c.string(s)
    }

    fn required_string(&self, r: &mut Cursor, field: &str) -> Result<String, CbdsError> {
        self.string(r)?.ok_or_else(|| CbdsError::new(format!("{field} is missing")))
    }

    fn transform(&self, r: &mut Cursor) -> Result<DrawingTransform, CbdsError> {
        let translation = r.point()?;
        let anchor = r.point()?;
        let rotation = r.finite("rotation")?;
        let scale_x = r.finite("scale_x")?;
        let scale_y = r.finite("scale_y")?;
        Ok(DrawingTransform::new(translation, DrawingTransformOptions { rotation, scale_x, scale_y, anchor })?)
    }

    fn effects(&self, i: u32) -> Result<Option<DrawingEffects>, CbdsError> {
        let Some(i) = index(i) else { return Ok(None) };
        let mut r = self.c.record("EFCT", i)?;
        let blur = r.finite("blur_radius")?;
        let shadow_color = r.color()?;
        let shadow_offset = r.point()?;
        let direction = enums::shadow_direction(r.u32()?, "EFCT.shadow_direction")?;
        let shadow_blur = r.finite("shadow_blur_radius")?;
        let glow_color = r.color()?;
        let glow_radius = r.finite("glow_radius")?;
        let glow_strength = r.finite("glow_strength")?;
        let e = DrawingEffects::default()
            .with_blur_radius(blur)?
            .with_shadow(shadow_offset, shadow_blur, shadow_color)?
            .with_shadow_direction(direction)
            .with_glow(glow_radius, glow_color, glow_strength)?;
        Ok(Some(e))
    }

    fn path(&self, i: u32) -> Result<PathGeometry, CbdsError> {
        let mut r = self.c.record("PATH", i)?;
        let fill_rule = enums::path_fill_rule(r.u32()?, "PATH.fill_rule")?;
        let (vf, vc) = r.range()?;
        let (cf, cc) = r.range()?;
        let verbs = self.c.uints(vf, vc)?;
        let coords = self.c.floats(cf, cc)?;
        if coords.iter().any(|v| !v.is_finite()) {
            return Err(CbdsError::new(format!("PATH {i} holds a coordinate that is not finite")));
        }
        let mut at = 0usize;
        let mut take = |n: usize| -> Result<Vec<PointF>, CbdsError> {
            let end = at + 2 * n;
            let s = coords.get(at..end).ok_or_else(|| CbdsError::new(format!("PATH {i}: its verbs need more points than its {} coordinates", coords.len())))?;
            at = end;
            Ok(s.chunks_exact(2).map(|p| PointF::new(p[0], p[1])).collect())
        };
        let mut b = PathGeometryBuilder::new();
        let mut open = false;
        for v in verbs {
            match v {
                0 => {
                    let p = take(1)?;
                    b.move_to(p[0].x, p[0].y);
                    open = true;
                }
                1..=3 if !open => return Err(CbdsError::new(format!("PATH {i}: a segment before any move"))),
                1 => {
                    let p = take(1)?;
                    b.line_to(p[0].x, p[0].y);
                }
                2 => {
                    let p = take(2)?;
                    b.quadratic_to(p[0], p[1]);
                }
                3 => {
                    let p = take(3)?;
                    b.cubic_to(p[0], p[1], p[2]);
                }
                4 => {
                    b.close();
                    open = false;
                }
                v => return Err(CbdsError::new(format!("PATH {i}: {v} is not a path verb (0 move, 1 line, 2 quadratic, 3 cubic, 4 close)"))),
            }
        }
        if at != coords.len() {
            return Err(CbdsError::new(format!("PATH {i}: {} coordinates are left over after its verbs", coords.len() - at)));
        }
        Ok(b.build().with_fill_rule(fill_rule))
    }

    fn stroke(&self, i: u32) -> Result<PathStrokeStyle, CbdsError> {
        let mut r = self.c.record("STRK", i)?;
        let width = r.finite("width")?;
        let cap = enums::path_stroke_cap(r.u32()?, "STRK.cap")?;
        let join = enums::path_stroke_join(r.u32()?, "STRK.join")?;
        let miter_limit = r.finite("miter_limit")?;
        let (df, dc) = r.range()?;
        let dashes = self.c.floats(df, dc)?;
        let dash_offset = r.finite("dash_offset")?;
        let width_mode = enums::stroke_width_mode(r.u32()?, "STRK.width_mode")?;
        let options = PathStrokeStyleOptions { cap, join, miter_limit, dash_pattern: (!dashes.is_empty()).then_some(dashes), dash_offset, width_mode };
        Ok(PathStrokeStyle::new(width, options)?)
    }

    fn fill(&self, i: u32) -> Result<Option<ShapeFill>, CbdsError> {
        let Some(i) = index(i) else { return Ok(None) };
        let mut r = self.c.record("FILL", i)?;
        let kind = r.u32()?;
        let a = r.point()?;
        let b = r.point()?;
        let spread = enums::gradient_spread(r.u32()?, "FILL.spread")?;
        let interpolation = enums::color_interpolation(r.u32()?, "FILL.interpolation")?;
        let (sf, sc) = r.range()?;
        let mut stops = Vec::with_capacity(sc as usize);
        for k in sf..sf.checked_add(sc).ok_or_else(|| CbdsError::new("FILL stop range overflows"))? {
            let mut s = self.c.record("STOP", k)?;
            let position = s.finite("position")?;
            let color = s.color()?;
            stops.push(ColorStop::new(position, color).ok_or_else(|| CbdsError::new(format!("STOP {k}: position {position} is outside 0..1")))?);
        }
        Ok(Some(match kind {
            1 => ShapeFill::Linear(LinearGradientFill::new(a, b, &stops, spread)?.with_interpolation(interpolation)),
            2 => ShapeFill::Radial(RadialGradientFill::new(a, b.x, &stops, spread)?.with_interpolation(interpolation)),
            k => return Err(CbdsError::new(format!("FILL {i}: kind {k} is not a fill (1 linear, 2 radial)"))),
        }))
    }

    fn mask(&self, i: u32) -> Result<Option<MaskDescription>, CbdsError> {
        let Some(i) = index(i) else { return Ok(None) };
        let mut r = self.c.record("MASK", i)?;
        let kind = r.u32()?;
        let path = r.u32()?;
        let layer = self.string(&mut r)?;
        let inverted = r.bool()?;
        let _antialias = r.bool()?;
        let destination = r.rect()?;
        let (w, h) = (r.u32()?, r.u32()?);
        let (vf, vc) = r.range()?;
        Ok(Some(match kind {
            0 => MaskDescription::Inside(self.path(path)?),
            1 => MaskDescription::Outside(self.path(path)?),
            2 => {
                let name = layer.ok_or_else(|| CbdsError::new(format!("MASK {i}: a layer matte without a layer name")))?;
                if inverted { MaskDescription::FromLayerInverted(name) } else { MaskDescription::FromLayer(name) }
            }
            3 => {
                let values = self.c.floats(vf, vc)?;
                if u64::from(w) * u64::from(h) != values.len() as u64 || w == 0 || h == 0 {
                    return Err(CbdsError::new(format!("MASK {i}: {} values for a {w} x {h} plane", values.len())));
                }
                MaskDescription::Plane { width: w, height: h, values: values.into(), destination, invert: inverted }
            }
            k => return Err(CbdsError::new(format!("MASK {i}: kind {k} is not a mask kind"))),
        }))
    }

    fn layer(&mut self, i: u32) -> Result<LayerDescription, CbdsError> {
        let mut r = self.c.record("LAYR", i)?;
        let name = self.required_string(&mut r, "LAYR.name")?;
        let color = r.color()?;
        let mut l = LayerDescription::new(&name, color);
        l.opacity = unit(r.f32()?, "LAYR.opacity")?;
        l.visible = r.bool()?;
        l.parallax = r.finite("parallax")?;
        l.time_window = r.window()?;
        l.transform = self.transform(&mut r)?;
        l.blend = enums::session_blend_mode(r.u32()?, "LAYR.blend")?;
        l.effects = self.effects(r.u32()?)?;
        l.mask = self.mask(r.u32()?)?;
        l.safe_area_checked = r.bool()?;
        let (first, count) = r.range()?;
        l.frame_operations = self.frame_operations(r.u32()?)?;
        l.surface_finish = self.surface_finish(r.u32()?)?;
        l.refraction = self.refraction(r.u32()?)?;
        l.reflection = self.reflection(r.u32()?)?;
        l.elements = self.elements(first, count, 0)?;
        Ok(l)
    }

    fn elements(&mut self, first: u32, count: u32, depth: usize) -> Result<Vec<ElementDescription>, CbdsError> {
        if depth > MAX_GROUP_DEPTH {
            return Err(CbdsError::new(format!("groups are nested deeper than {MAX_GROUP_DEPTH}")));
        }
        let end = first.checked_add(count).ok_or_else(|| CbdsError::new("an element range overflows"))?;
        let mut list = Vec::with_capacity(count.min(4096) as usize);
        for k in first..end {
            list.push(self.element(k, depth)?);
        }
        Ok(list)
    }

    fn element(&mut self, k: u32, depth: usize) -> Result<ElementDescription, CbdsError> {
        if !self.seen.insert(k) {
            return Err(CbdsError::new(format!("ELEM {k} is named by two places (a cycle or a shared element)")));
        }
        let mut r = self.c.record("ELEM", k)?;
        let id = r.u32()?;
        let kind = r.u32()?;
        let payload = r.u32()?;
        let _parent = r.u32()?;
        let transform = self.transform(&mut r)?;
        let opacity = unit(r.f32()?, "ELEM.opacity")?;
        let blend = enums::session_blend_mode(r.u32()?, "ELEM.blend")?;
        let time_window = r.window()?;
        let effects = self.effects(r.u32()?)?;
        let mask = self.mask(r.u32()?)?;
        let safe_area_checked = r.bool()?;
        let (cf, cc) = r.range()?;
        if kind != 12 && cc != 0 {
            return Err(CbdsError::new(format!("ELEM {k} has children but is not a group")));
        }
        if kind != 12 && mask.is_some() {
            return Err(CbdsError::new(format!("ELEM {k} has a mask but is not a group")));
        }
        let kind = self.kind(k, kind, payload, cf, cc, depth)?;
        Ok(ElementDescription { id, transform, opacity, blend, time_window, effects, safe_area_checked, mask, kind })
    }

    fn kind(&mut self, k: u32, kind: u32, p: u32, cf: u32, cc: u32, depth: usize) -> Result<ElementKind, CbdsError> {
        Ok(match kind {
            1 => {
                let mut r = self.c.record("KLIN", p)?;
                let (a, b) = (r.point()?, r.point()?);
                let options = LineShapeOptions { stroke_thickness: r.finite("thickness")?, color: r.optional_color()? };
                ElementKind::Line { x1: a.x, y1: a.y, x2: b.x, y2: b.y, options }
            }
            2 => {
                let mut r = self.c.record("KARR", p)?;
                let (a, b) = (r.point()?, r.point()?);
                let stroke_thickness = r.finite("thickness")?;
                let color = r.optional_color()?;
                let head = r.f32()?;
                let head_length = if head.is_nan() { None } else if head.is_finite() { Some(head) } else { return Err(CbdsError::new("KARR.head_length is infinite")) };
                ElementKind::Arrow { x1: a.x, y1: a.y, x2: b.x, y2: b.y, options: ArrowShapeOptions { stroke_thickness, color, head_length } }
            }
            3 => {
                let mut r = self.c.record("KCIR", p)?;
                let center = r.point()?;
                let radius = r.finite("radius")?;
                let options = ShapeOptions { stroke_thickness: r.finite("thickness")?, color: r.optional_color()?, is_filled: r.bool()? };
                ElementKind::Circle { center, radius, options, fill: self.fill(r.u32()?)? }
            }
            4 => {
                let mut r = self.c.record("KELL", p)?;
                let center = r.point()?;
                let (radius_x, radius_y) = (r.finite("radius_x")?, r.finite("radius_y")?);
                let options = ShapeOptions { stroke_thickness: r.finite("thickness")?, color: r.optional_color()?, is_filled: r.bool()? };
                ElementKind::Ellipse { center, radius_x, radius_y, options, fill: self.fill(r.u32()?)? }
            }
            5 => {
                let mut r = self.c.record("KREC", p)?;
                let rect = r.rect()?;
                let corner_radius = r.finite("corner_radius")?;
                let stroke_thickness = r.finite("thickness")?;
                let color = r.optional_color()?;
                let is_filled = r.bool()?;
                let options = RectangleShapeOptions { stroke_thickness, color, is_filled, corner_radius };
                ElementKind::Rectangle { rect, options, fill: self.fill(r.u32()?)? }
            }
            6 => {
                let mut r = self.c.record("KPLY", p)?;
                let (first, count) = r.range()?;
                let coords = self.c.floats(first, count.checked_mul(2).ok_or_else(|| CbdsError::new("KPLY point count overflows"))?)?;
                if coords.iter().any(|v| !v.is_finite()) {
                    return Err(CbdsError::new(format!("KPLY {p} holds a point that is not finite")));
                }
                let points = coords.chunks_exact(2).map(|c| PointF::new(c[0], c[1])).collect();
                let stroke_thickness = r.finite("thickness")?;
                let color = r.optional_color()?;
                let options = PolylineShapeOptions { stroke_thickness, color, is_closed: r.bool()?, is_filled: r.bool()? };
                ElementKind::Polyline { points, options, fill: self.fill(r.u32()?)? }
            }
            7 => {
                let mut r = self.c.record("KPTH", p)?;
                let geometry = self.path(r.u32()?)?;
                let stroke = match index(r.u32()?) { Some(s) => Some(self.stroke(s)?), None => None };
                let stroke_color = r.optional_color()?;
                let fill_color = r.optional_color()?;
                let fill = self.fill(r.u32()?)?;
                let trim = (r.finite("trim_start")?, r.finite("trim_end")?, r.finite("trim_offset")?);
                if stroke.is_none() && fill_color.is_none() && fill.is_none() {
                    return Err(CbdsError::new(format!("KPTH {p}: a path needs a stroke, a fill or a fill colour")));
                }
                let has_morph = r.bool()?;
                let to = r.u32()?;
                let samples = r.u32()?;
                let fraction = unit(r.f32()?, "KPTH.morph_fraction")?;
                if has_morph && (samples == 1 || samples > 65536) {
                    return Err(CbdsError::new(format!("KPTH {p}: {samples} samples per contour (0, or 2..65536)")));
                }
                let morph = if has_morph { Some(MorphDescription { to: self.path(to)?, samples: samples as usize, fraction }) } else { None };
                ElementKind::Path { geometry, stroke, stroke_color, fill_color, fill, trim, morph }
            }
            8 => {
                let mut r = self.c.record("KTXT", p)?;
                let text = self.string(&mut r)?.unwrap_or_default();
                let origin = r.point()?;
                let size = r.finite("size")?;
                let color = r.optional_color()?;
                let fill = self.fill(r.u32()?)?;
                let align = enums::text_align(r.u32()?, "KTXT.align")?;
                let tracking = r.finite("tracking")?;
                let family_name = self.string(&mut r)?;
                let kerning = r.bool()?;
                let missing_characters = enums::missing_character_mode(r.u32()?, "KTXT.missing_characters")?;
                let shaping = enums::text_shaping_mode(r.u32()?, "KTXT.shaping")?;
                let options = TextShapeOptions { color, align, tracking, family_name, kerning, missing_characters, rendering: TextRendering::Outlines };
                ElementKind::Text { text, origin, size, options, fill, shaping }
            }
            9 => self.text_block(p)?,
            10 => {
                let mut r = self.c.record("KIMG", p)?;
                let image = self.image(r.u32()?)?;
                let destination = r.rect()?;
                let has_source = r.bool()?;
                let source = Rectangle::new(r.i32()?, r.i32()?, r.i32()?, r.i32()?);
                let sampling = enums::image_sampling(r.u32()?, "KIMG.sampling")?;
                let tint = r.optional_color()?;
                ElementKind::Image { image, destination, options: ImageShapeOptions { source_rectangle: has_source.then_some(source), sampling, tint } }
            }
            11 => {
                let mut r = self.c.record("KSPR", p)?;
                let sheet = r.u32()?;
                let destination = r.rect()?;
                let frames_per_second = r.f64()?;
                if !frames_per_second.is_finite() {
                    return Err(CbdsError::new("KSPR.frames_per_second is not finite"));
                }
                let playback = enums::sprite_playback(r.u32()?, "KSPR.playback")?;
                let sampling = enums::image_sampling(r.u32()?, "KSPR.sampling")?;
                let mut s = self.c.record("SPSH", sheet)?;
                let (ff, fc) = s.range()?;
                let mut frames = Vec::new();
                for f in self.c.uints(ff, fc)? {
                    let i = self.image(f)?;
                    frames.push(self.resources.images[i].clone());
                }
                self.resources.sprite_sheets.push(SpriteSheet::new(frames)?);
                ElementKind::Sprite { sheet: self.resources.sprite_sheets.len() - 1, destination, options: SpriteShapeOptions { frames_per_second, playback, sampling } }
            }
            12 => {
                let mut r = self.c.record("KGRP", p)?;
                let color = r.optional_color()?;
                ElementKind::Group { color, children: self.elements(cf, cc, depth + 1)? }
            }
            13 => {
                let mut r = self.c.record("KPAR", p)?;
                let system = self.particle_system(r.u32()?)?;
                let softness = r.finite("softness")?;
                let falloff = match r.u32()? {
                    0 => false,
                    1 => true,
                    e => return Err(CbdsError::new(format!("KPAR {p}: {e} is not a ParticleEdgeMode value (0 gradient, 1 falloff)"))),
                };
                ElementKind::Particles { system, softness: Some(softness), falloff }
            }
            14 => self.noise(p)?,
            15 => {
                let mut r = self.c.record("KBST", p)?;
                let center = r.point()?;
                let (length, width, angle, bend, profile) = (r.finite("length")?, r.finite("width")?, r.finite("angle")?, r.finite("bend")?, r.finite("profile")?);
                let color = r.optional_color()?;
                let fill = self.fill(r.u32()?)?;
                let progress = unit(r.f32()?, "KBST.progress")?;
                ElementKind::BrushStroke { center, length, width, angle, options: crate::shapes::BrushStrokeShapeOptions { bend, profile, color }, fill, progress }
            }
            16 => self.brush_strokes(p)?,
            17 => self.svg(p)?,
            18 => self.lottie(p)?,
            19 => self.captions(p)?,
            20 => {
                let mut r = self.c.record("KOWN", p)?;
                let size = (r.u32()?, r.u32()?);
                let (of, oc) = r.range()?;
                let owners: std::sync::Arc<[i32]> = self.c.uints(of, oc)?.into_iter().map(|v| v as i32).collect();
                let elements = r.u32()? as usize;
                let (cf, cc) = r.range()?;
                let colors = self.c.uints(cf, cc)?.into_iter().map(|v| { let b = v.to_le_bytes(); Color::from_rgba(b[0], b[1], b[2], b[3]) }).collect();
                let destination = r.rect()?;
                let unowned = r.color()?;
                let seam_color = r.optional_color()?;
                let seam_strength = r.finite("seam_strength")?;
                let options = crate::shapes::OwnershipShapeOptions { unowned, seam_color, seam_strength };
                ElementKind::Ownership { size, owners, elements, colors, destination, options }
            }
            other => return Err(CbdsError::new(format!("ELEM {k}: element kind {other} is not in version {MAJOR_VERSION}.{MINOR_VERSION}"))),
        })
    }

    fn text_block(&self, p: u32) -> Result<ElementKind, CbdsError> {
        let mut r = self.c.record("KTBK", p)?;
        let (rf, rc) = r.range()?;
        let layout_index = r.u32()?;
        let origin = r.point()?;
        let color = r.optional_color()?;
        let fill = self.fill(r.u32()?)?;
        let stroke = match index(r.u32()?) { Some(s) => Some(self.stroke(s)?), None => None };
        let fill_color = r.optional_color()?;
        let (first, count) = (r.i32()?, r.i32()?);
        let reveal_unit = enums::text_unit(r.u32()?, "KTBK.reveal_unit")?;
        let reveal_count = r.f32()?;
        let reveal_softness = r.finite("reveal_softness")?;
        if reveal_count.is_nan() || reveal_count == f32::NEG_INFINITY {
            return Err(CbdsError::new(format!("KTBK {p}: the reveal count {reveal_count} is not a count")));
        }
        // C#'s requested range: first 0 or less and a negative count = the whole block.
        let clusters = if first <= 0 && count < 0 { (0, -1) } else { (i64::from(first), i64::from(count)) };
        // Fields of a 72-byte KTBK (later 1.1 writers): the outline's placement and whether it merges overlaps.
        let (stroke_placement, merge_overlaps) = if r.remaining() >= 8 {
            let placement = match r.u32()? {
                0 => crate::text::TextStrokePlacement::Center,
                1 => crate::text::TextStrokePlacement::Outside,
                v => return Err(CbdsError::new(format!("KTBK {p}: stroke placement {v} is not a TextStrokePlacement value"))),
            };
            (placement, r.u32()? != 0)
        } else {
            (crate::text::TextStrokePlacement::Center, false)
        };
        let plain = fill.is_none() && stroke.is_none() && fill_color.is_none() && reveal_count == f32::INFINITY && reveal_softness == 0.0 && clusters == (0, -1) && stroke_placement == crate::text::TextStrokePlacement::Center && !merge_overlaps;
        let look = (!plain).then(|| TextBlockLook { stroke, fill_color, fill, reveal_unit, reveal_count, reveal_softness, clusters, stroke_placement, merge_overlaps });
        let mut runs = Vec::new();
        for k in rf..rf.checked_add(rc).ok_or_else(|| CbdsError::new("KTBK run range overflows"))? {
            let mut t = self.c.record("TRUN", k)?;
            let text = self.string(&mut t)?.unwrap_or_default();
            let family = self.string(&mut t)?;
            let size = t.finite("size")?;
            let color = t.optional_color()?;
            let tracking = t.finite("tracking")?;
            let fill = self.fill(t.u32()?)?;
            let mut run = TextRunDescriptor::new(&text, size, family.as_deref())?.with_tracking(tracking)?;
            if let Some(c) = color {
                run = run.with_color(c);
            }
            if let Some(f) = fill {
                run = run.with_fill(f);
            }
            runs.push(run);
        }
        let mut l = self.c.record("TLOP", layout_index)?;
        let max_width = l.f32()?;
        let max_height = l.f32()?;
        let optional = |v: f32, f: &str| if v.is_nan() { Ok(None) } else if v.is_finite() { Ok(Some(v)) } else { Err(CbdsError::new(format!("TLOP.{f} is infinite"))) };
        let layout = TextLayoutOptions {
            max_width: optional(max_width, "max_width")?,
            max_height: optional(max_height, "max_height")?,
            max_lines: l.u32()? as usize,
            align: enums::text_align(l.u32()?, "TLOP.align")?,
            vertical_align: enums::text_vertical_align(l.u32()?, "TLOP.vertical_align")?,
            line_spacing: l.finite("line_spacing")?,
            line_height: l.finite("line_height")?,
            trimming: enums::text_trimming(l.u32()?, "TLOP.trimming")?,
            ellipsis: self.string(&mut l)?.unwrap_or_default(),
            kerning: l.bool()?,
            missing_characters: enums::missing_character_mode(l.u32()?, "TLOP.missing_characters")?,
        };
        let shaping = enums::text_shaping_mode(l.u32()?, "TLOP.shaping")?;
        Ok(ElementKind::TextBlock { runs, layout, origin, color, look, shaping })
    }

    fn noise(&self, p: u32) -> Result<ElementKind, CbdsError> {
        let mut r = self.c.record("KNOI", p)?;
        let rect = r.rect()?;
        let kind = enums::drawing_noise_kind(r.u32()?, "KNOI.kind")?;
        let seed = r.i64()?;
        let frequency = r.finite("frequency")?;
        let z = r.optional64("z")?;
        let octaves = r.u32()?;
        let (lacunarity, gain) = (r.finite64("lacunarity")?, r.finite64("gain")?);
        let (offset_x, offset_y) = (r.finite64("offset_x")?, r.finite64("offset_y")?);
        let (sf, sc) = r.range()?;
        let stops = self.stops(sf, sc)?;
        let interpolation = enums::color_interpolation(r.u32()?, "KNOI.interpolation")?;
        let fill = crate::planes::DrawingNoiseFillOptions { z, octaves, lacunarity, gain, offset_x, offset_y };
        Ok(ElementKind::Noise { rect, kind, seed, frequency, options: crate::shapes::NoiseShapeOptions { fill, stops, interpolation } })
    }

    /// A range of STOP records.
    fn stops(&self, first: u32, count: u32) -> Result<Vec<ColorStop>, CbdsError> {
        let mut stops = Vec::with_capacity(count.min(4096) as usize);
        for k in first..first.checked_add(count).ok_or_else(|| CbdsError::new("a stop range overflows"))? {
            let mut s = self.c.record("STOP", k)?;
            let position = s.finite("position")?;
            let color = s.color()?;
            stops.push(ColorStop::new(position, color).ok_or_else(|| CbdsError::new(format!("STOP {k}: position {position} is outside 0..1")))?);
        }
        Ok(stops)
    }

    fn brush_strokes(&self, p: u32) -> Result<ElementKind, CbdsError> {
        let mut r = self.c.record("KBSS", p)?;
        let set = self.resource(r.u32()?, RESOURCE_STROKES, "a stroke set")?;
        let tips = match index(r.u32()?) { Some(i) => Some(self.resource(i, RESOURCE_TIPS, "brush tips")?), None => None };
        let time_offset = r.finite64("time_offset")?;
        let head_softness = r.finite("head_softness")?;
        let tip_mirroring = r.bool()?;
        let has_boil = r.bool()?;
        let boil = StrokeBoil { rate: r.finite("boil_rate")?, offset: r.finite("boil_offset")?, turn: r.finite("boil_turn")?, size: r.finite("boil_size")?, seed: r.u32()? };
        let has_flow = r.bool()?;
        let flow = StrokeFlow { seed: r.u32()?, frequency: r.finite("flow_frequency")?, speed: r.finite("flow_speed")?, turn: r.finite("flow_turn")? };
        let options = crate::shapes::BrushStrokesOptions { time_offset, head_softness, tip_mirroring, boil: has_boil.then_some(boil), flow: has_flow.then_some(flow) };
        let (af, ac) = r.range()?;
        if ac as usize > crate::shapes::BrushStrokesShape::MAX_ANCHORS {
            return Err(CbdsError::new(format!("KBSS {p}: {ac} anchors; a stroke set has at most {}", crate::shapes::BrushStrokesShape::MAX_ANCHORS)));
        }
        let mut anchors = Vec::with_capacity(ac as usize);
        for k in af..af.checked_add(ac).ok_or_else(|| CbdsError::new("KBSS anchor range overflows"))? {
            let mut a = self.c.record("BSAN", k)?;
            let kind = a.u32()?;
            let id = a.u32()?;
            let transform = self.transform(&mut a)?;
            anchors.push(match kind {
                0 => AnchorDescription::Fixed(transform),
                1 => AnchorDescription::FollowElement(id),
                k2 => return Err(CbdsError::new(format!("BSAN {k}: {k2} is not an anchor kind (0 fixed, 1 follow an element)"))),
            });
        }
        let pickup = match index(r.u32()?) {
            None => None,
            Some(i) => {
                let mut q = self.c.record("PICK", i)?;
                let source = self.image(q.u32()?)?;
                let place = q.rect()?;
                let taps = q.u32()?;
                let own_weight = q.finite("own_weight")?;
                let rules = self.color_rules(q.u32()?)?;
                Some(PickupDescription { source, place, taps, own_weight, rules })
            }
        };
        let transition = match index(r.u32()?) {
            None => None,
            Some(i) => {
                let mut m = self.c.record("BMOR", i)?;
                let from = self.resource(m.u32()?, RESOURCE_STROKES, "a stroke set")?;
                let to = self.resource(m.u32()?, RESOURCE_STROKES, "a stroke set")?;
                let (pf, pc) = m.range()?;
                let raw = self.c.uints(pf, pc.checked_mul(2).ok_or_else(|| CbdsError::new("BMOR pair range overflows"))?)?;
                let pairs = raw.chunks_exact(2).map(|q| (index(q[0]), index(q[1]))).collect();
                let seed = m.i64()?;
                let spread = m.finite("spread")?;
                let (df, dc) = m.range()?;
                let delays = self.c.floats(df, dc)?;
                let fraction = unit(m.f32()?, "BMOR.fraction")?;
                Some(StrokeTransitionDescription { from, to, pairs, seed, spread, delays, fraction })
            }
        };
        Ok(ElementKind::BrushStrokes { set, options, tips, anchors, pickup, transition })
    }

    fn color_rules(&self, i: u32) -> Result<Option<crate::painting::ColorRules>, CbdsError> {
        let Some(i) = index(i) else { return Ok(None) };
        let mut r = self.c.record("RULE", i)?;
        let has_palette = r.bool()?;
        let (pf, pc) = r.range()?;
        let pigments = self.c.uints(pf, pc)?.into_iter().map(|v| { let b = v.to_le_bytes(); Color::from_rgba(b[0], b[1], b[2], b[3]) }).collect();
        let snap = r.finite("snap")?;
        let mode = enums::palette_mode(r.u32()?, "RULE.mode")?;
        let has_broken = r.bool()?;
        let broken = crate::painting::BrokenColor { hue: r.finite("hue")?, chroma: r.finite("chroma")?, lightness: r.finite("lightness")?, seed: r.u32()? };
        let palette = has_palette.then(|| crate::painting::PaintPalette { pigments, snap, mode });
        Ok(Some(crate::painting::ColorRules { palette, broken: has_broken.then_some(broken) }))
    }

    fn frame_operations(&self, i: u32) -> Result<Option<crate::effects::DrawingFrameOperations>, CbdsError> {
        let Some(i) = index(i) else { return Ok(None) };
        let mut r = self.c.record("FROP", i)?;
        let mut o = crate::effects::DrawingFrameOperations::default();
        let has_tone = r.bool()?;
        let (k, gain) = (r.finite("tone_k")?, r.finite("tone_gain")?);
        if has_tone {
            o = o.with_tone_curve(k, gain);
        }
        let has_gamma = r.bool()?;
        let gamma = r.finite("gamma")?;
        if has_gamma {
            o = o.with_gamma(gamma)?;
        }
        let has_vignette = r.bool()?;
        let v = crate::effects::FrameVignette { center_x: r.finite("center_x")?, center_y: r.finite("center_y")?, radius_x: r.finite("radius_x")?, radius_y: r.finite("radius_y")?, strength: r.finite("strength")?, minimum: r.finite("minimum")? };
        if has_vignette {
            o = o.with_vignette(v)?;
        }
        let has_bloom = r.bool()?;
        let (sigma, bloom_gain) = (r.finite("sigma")?, r.finite("bloom_gain")?);
        if has_bloom {
            o = o.with_bloom(sigma, bloom_gain)?;
        }
        Ok(Some(o))
    }

    fn surface_finish(&self, i: u32) -> Result<Option<crate::effects::SurfaceFinish>, CbdsError> {
        let Some(i) = index(i) else { return Ok(None) };
        let mut r = self.c.record("SFIN", i)?;
        let mut f = crate::effects::SurfaceFinish { light_angle: r.finite("light_angle")?, light_elevation: r.finite("light_elevation")?, relief: r.finite("relief")?, impasto: r.finite("impasto")?, gloss: r.finite("gloss")?, ..crate::effects::SurfaceFinish::default() };
        let has_weave = r.bool()?;
        let weave = crate::effects::CanvasWeave { spacing: r.finite("spacing")?, depth: r.finite("depth")?, irregularity: r.finite("irregularity")?, angle: r.finite("angle")?, seed: r.u32()? };
        f.weave = has_weave.then_some(weave);
        f.validate()?;
        Ok(Some(f))
    }

    fn water_source(&self, i: u32) -> Result<crate::water::WaterSource, CbdsError> {
        let mut r = self.c.record("WSRC", i)?;
        let kind = r.u32()?;
        let field = r.u32()?;
        let picture = r.u32()?;
        let place = r.rect()?;
        let height = r.finite("height")?;
        let source = match kind {
            1 => crate::water::WaterSource::Ripples(self.ripple_field(field)?),
            2 => crate::water::WaterSource::Picture { picture: self.resources.images[self.image(picture)?].clone(), place, height },
            k => return Err(CbdsError::new(format!("WSRC {i}: {k} is not a water source kind (1 ripples, 2 a height picture)"))),
        };
        source.validate()?;
        Ok(source)
    }

    fn ripple_field(&self, i: u32) -> Result<crate::water::RippleField, CbdsError> {
        use crate::water::{RippleDrop, RippleField, RippleOptions, RippleRain, RippleSwell, SwellWave};
        let mut r = self.c.record("RIPL", i)?;
        let place = r.rect()?;
        let options = RippleOptions { speed: r.finite("speed")?, wavelength: r.finite("wavelength")?, rings: r.finite("rings")?, decay: r.finite("decay")?, height: r.finite("height")?, walls: r.bool()? };
        let (df, dc) = r.range()?;
        let mut drops = Vec::with_capacity(dc.min(4096) as usize);
        for k in df..df.checked_add(dc).ok_or_else(|| CbdsError::new("RIPL drop range overflows"))? {
            let mut d = self.c.record("RDRP", k)?;
            drops.push(RippleDrop { center: d.point()?, time: d.finite64("time")?, strength: d.finite("strength")?, size: d.finite("size")? });
        }
        let has_rain = r.bool()?;
        let rate = r.finite("rate")?;
        let start = r.finite64("start")?;
        let end = r.optional64("end")?;
        let strength = (r.finite("min_strength")?, r.finite("max_strength")?);
        let size = (r.finite("min_size")?, r.finite("max_size")?);
        let has_area = r.bool()?;
        let area = r.rect()?;
        let seed = r.i64()?;
        let has_swell = r.bool()?;
        let (wf, wc) = r.range()?;
        let mut field = RippleField::new(place, options)?.with_drops(drops)?;
        if has_rain {
            field = field.with_rain(RippleRain { rate, start, end, strength, size, area: has_area.then_some(area), seed })?;
        }
        if has_swell {
            let mut waves = Vec::with_capacity(wc.min(64) as usize);
            for k in wf..wf.checked_add(wc).ok_or_else(|| CbdsError::new("RIPL wave range overflows"))? {
                let mut w = self.c.record("SWEL", k)?;
                waves.push(SwellWave { angle: w.finite("angle")?, wavelength: w.finite("wavelength")?, height: w.finite("height")?, speed: w.finite("speed")?, phase: w.finite("phase")? });
            }
            field = field.with_swell(RippleSwell::new(waves))?;
        }
        Ok(field)
    }

    fn refraction(&self, i: u32) -> Result<Option<crate::water::WaterRefraction>, CbdsError> {
        use crate::water::{CausticLight, WaterGlints, WaterRefraction};
        let Some(i) = index(i) else { return Ok(None) };
        let mut r = self.c.record("WREF", i)?;
        let mut w = WaterRefraction::new(self.water_source(r.u32()?)?);
        w.strength = r.finite("strength")?;
        w.shading = r.finite("shading")?;
        w.light_angle = r.finite("light_angle")?;
        w.light_elevation = r.finite("light_elevation")?;
        let has_glints = r.bool()?;
        let glints = WaterGlints { amount: r.finite("glint_amount")?, sharpness: r.finite("glint_sharpness")?, color: r.color()? };
        w.glints = has_glints.then_some(glints);
        let has_caustics = r.bool()?;
        let caustics = CausticLight { strength: r.finite("caustic_strength")?, frequency: r.finite("caustic_frequency")?, speed: r.finite("caustic_speed")?, focus: r.finite("caustic_focus")?, seed: r.i64()?, color: r.color()? };
        w.caustics = has_caustics.then_some(caustics);
        w.follows_layer = r.bool()?;
        w.validate()?;
        Ok(Some(w))
    }

    fn reflection(&self, i: u32) -> Result<Option<crate::water::WaterReflection>, CbdsError> {
        let Some(i) = index(i) else { return Ok(None) };
        let mut r = self.c.record("WRFL", i)?;
        let mut w = crate::water::WaterReflection::new(r.finite("line")?);
        w.gap = r.finite("gap")?;
        w.opacity = r.finite("opacity")?;
        w.fade_distance = r.finite("fade_distance")?;
        w.tint = r.color()?;
        w.streak = r.finite("streak")?;
        w.water = match index(r.u32()?) { Some(s) => Some(self.water_source(s)?), None => None };
        w.water_strength = r.finite("water_strength")?;
        w.follows_layer = r.bool()?;
        w.validate()?;
        Ok(Some(w))
    }

    fn safe_area_overlay(&mut self, i: u32) -> Result<crate::safe_areas::SafeAreaOverlay, CbdsError> {
        let mut r = self.c.record("SAFE", i)?;
        let guide = self.safe_area_guide(r.u32()?, 0)?;
        let mut o = crate::safe_areas::SafeAreaOverlay::new(guide);
        o.mask_color = r.color()?;
        o.set_opacity(r.finite("opacity")?)?;
        o.outline_color = r.color()?;
        o.set_outline_width(r.finite("outline_width")?)?;
        o.time = r.optional64("time")?;
        o.duration = r.optional64("duration")?;
        Ok(o)
    }

    fn safe_area_guide(&mut self, i: u32, depth: usize) -> Result<crate::safe_areas::SafeAreaGuide, CbdsError> {
        use crate::safe_areas::{SafeAreaCrop, SafeAreaGuide, SafeAreaGuideOptions, SafeAreaMargins, SafeAreaTimeRule};
        if depth > MAX_GROUP_DEPTH {
            return Err(CbdsError::new(format!("safe-area guides are combined deeper than {MAX_GROUP_DEPTH}")));
        }
        if !self.seen_guides.insert(i) {
            return Err(CbdsError::new(format!("SGDE {i} contains itself")));
        }
        let mut r = self.c.record("SGDE", i)?;
        let name = self.required_string(&mut r, "SGDE.name")?;
        let source = self.string(&mut r)?.unwrap_or_default();
        let margins = SafeAreaMargins::new(r.finite("top")?, r.finite("bottom")?, r.finite("left")?, r.finite("right")?)?;
        let (cf, cc) = r.range()?;
        let rule_kind = r.u32()?;
        let (a, b) = (r.finite64("rule_start")?, r.finite64("rule_end")?);
        let (pf, pc) = r.range()?;
        let guide = if pc > 0 {
            let mut parts = Vec::with_capacity(pc.min(64) as usize);
            for part in self.c.uints(pf, pc)? {
                parts.push(self.safe_area_guide(part, depth + 1)?);
            }
            SafeAreaGuide::combine(&name, &parts)?
        } else {
            let mut crops = Vec::with_capacity(cc.min(64) as usize);
            for k in cf..cf.checked_add(cc).ok_or_else(|| CbdsError::new("SGDE crop range overflows"))? {
                let mut c = self.c.record("SCRP", k)?;
                let crop_name = self.required_string(&mut c, "SCRP.name")?;
                crops.push(SafeAreaCrop::new(&crop_name, c.finite("aspect_width")?, c.finite("aspect_height")?)?);
            }
            let time_rule = match rule_kind {
                0 => None,
                1 => Some(SafeAreaTimeRule::between(a, b)?),
                2 => Some(SafeAreaTimeRule::final_seconds(a)?),
                k => return Err(CbdsError::new(format!("SGDE {i}: {k} is not a time rule kind (0 none, 1 between, 2 final seconds)"))),
            };
            SafeAreaGuide::new(&name, margins, SafeAreaGuideOptions { source, crops, time_rule })?
        };
        self.seen_guides.remove(&i);
        Ok(guide)
    }

    /// The pictures of a range of LIMG records: (key, index into the resources' pictures).
    fn keyed_images(&self, first: u32, count: u32) -> Result<Vec<(String, usize)>, CbdsError> {
        let mut list = Vec::with_capacity(count.min(1024) as usize);
        for k in first..first.checked_add(count).ok_or_else(|| CbdsError::new("an LIMG range overflows"))? {
            let mut r = self.c.record("LIMG", k)?;
            let key = self.required_string(&mut r, "LIMG.key")?;
            list.push((key, self.image(r.u32()?)?));
        }
        Ok(list)
    }

    /// An SVGD record as an index into the resources' SVG documents (an embedded document is parsed here, once, with
    /// the font files its FONT records name).
    fn svg_document(&mut self, i: u32) -> Result<usize, CbdsError> {
        if let Some(index) = self.svg_docs.get(&i) {
            return Ok(*index);
        }
        let mut r = self.c.record("SVGD", i)?;
        let rsrc = r.u32()?;
        let typed = self.resource(rsrc, RESOURCE_SVG, "an SVG document")?;
        let features = r.u32()?;
        if features & !3 != 0 {
            return Err(CbdsError::new(format!("SVGD {i}: feature flags {features} are not known (1 blend modes, 2 non-scaling strokes)")));
        }
        let (ff, fc) = r.range()?;
        let font_records = self.c.uints(ff, fc)?;
        let family = self.string(&mut r)?;
        let index = if self.slots[rsrc as usize].embedded {
            let mut fonts = Vec::with_capacity(font_records.len());
            let mut font_families = Vec::with_capacity(font_records.len());
            for f in font_records {
                let mut font = self.c.record("FONT", f)?;
                let name = self.required_string(&mut font, "FONT.name")?;
                // A font the caller's set lacks: the document's text reports it (as for no fonts at all).
                if let Some(entry) = self.fonts.find(&name) {
                    fonts.push(entry.bytes.clone());
                    font_families.push(entry.family_override.clone());
                }
            }
            let options = crate::svg::DrawingSvgOptions { fonts, font_families, font_family: family, mix_blend_modes: features & 1 != 0, non_scaling_strokes: features & 2 != 0, external_documents: self.externals[typed].clone(), ..crate::svg::DrawingSvgOptions::default() };
            let svg = crate::svg::DrawingSvg::from_svg(&self.texts[typed], &options)?;
            self.resources.svgs.push(std::sync::Arc::new(svg));
            self.resources.svgs.len() - 1
        } else {
            typed
        };
        self.svg_docs.insert(i, index);
        Ok(index)
    }

    fn svg(&mut self, p: u32) -> Result<ElementKind, CbdsError> {
        let mut r = self.c.record("KSVG", p)?;
        let document = self.svg_document(r.u32()?)?;
        let destination = r.rect()?;
        let aspect = enums::drawing_svg_aspect(r.u32()?, "KSVG.aspect")?;
        let has_source = r.bool()?;
        let source = r.rect()?;
        let clip_to_document = r.bool()?;
        let play = r.bool()?;
        let has_clock = r.bool()?;
        let clock = r.finite64("clock")?;
        let time_offset = r.finite64("time_offset")?;
        let time_scale = r.finite64("time_scale")?;
        let looped = r.bool()?;
        let hold = r.optional64("hold")?;
        let (pf, pc) = r.range()?;
        let mut parts = Vec::with_capacity(pc.min(1024) as usize);
        for k in pf..pf.checked_add(pc).ok_or_else(|| CbdsError::new("KSVG part range overflows"))? {
            let mut s = self.c.record("SPRT", k)?;
            let id = self.required_string(&mut s, "SPRT.id")?;
            let translation = s.point()?;
            let (rotation, scale_x, scale_y) = (s.finite("rotation")?, s.finite("scale_x")?, s.finite("scale_y")?);
            let has_pivot = s.bool()?;
            let pivot = s.point()?;
            let opacity = unit(s.f32()?, "SPRT.opacity")?;
            let visible = s.bool()?;
            let (trim_start, trim_end) = (unit(s.f32()?, "SPRT.trim_start")?, unit(s.f32()?, "SPRT.trim_end")?);
            if !self.resources.svgs[document].has_part(&id) {
                return Err(CbdsError::new(format!("SPRT {k}: the document has no part '{id}'")));
            }
            parts.push(SvgPartOverrideDescription { id, translation, rotation, scale_x, scale_y, pivot: has_pivot.then_some(pivot), opacity, visible, trim_start, trim_end });
        }
        let (lf, lc) = r.range()?;
        let images = self.keyed_images(lf, lc)?;
        let view = SvgViewDescription { source: has_source.then_some(source), clip_to_document, play, clock: has_clock.then_some(clock), time_offset, time_scale, looped, hold, parts, images };
        Ok(ElementKind::Svg { document, destination, aspect, view })
    }

    /// A LOTD record as an index into the resources' Lottie documents (an embedded document is read here, once).
    fn lottie_document(&mut self, i: u32) -> Result<usize, CbdsError> {
        if let Some(index) = self.lottie_docs.get(&i) {
            return Ok(*index);
        }
        let mut r = self.c.record("LOTD", i)?;
        let rsrc = r.u32()?;
        let typed = self.resource(rsrc, RESOURCE_LOTTIE, "a Lottie document")?;
        let options = crate::lottie::DrawingLottieOptions { max_repeater_copies: r.u32()?, draw_solid_layers: r.bool()? };
        let index = if self.slots[rsrc as usize].embedded {
            let lottie = crate::lottie::DrawingLottie::from_json(&self.texts[typed], &options)?;
            self.resources.lotties.push(std::sync::Arc::new(lottie));
            self.resources.lotties.len() - 1
        } else {
            typed
        };
        self.lottie_docs.insert(i, index);
        Ok(index)
    }

    fn lottie(&mut self, p: u32) -> Result<ElementKind, CbdsError> {
        use crate::lottie::{LottiePlayOptions, LottieRange};
        let mut r = self.c.record("KLOT", p)?;
        let document = self.lottie_document(r.u32()?)?;
        let destination = r.rect()?;
        let aspect = enums::drawing_lottie_aspect(r.u32()?, "KLOT.aspect")?;
        let playback = enums::lottie_playback(r.u32()?, "KLOT.playback")?;
        let speed = r.finite64("speed")?;
        let range_kind = r.u32()?;
        let (start, end) = (r.finite64("range_start")?, r.finite64("range_end")?);
        let marker = self.string(&mut r)?;
        let range = match range_kind {
            0 => LottieRange::Whole,
            1 => LottieRange::Frames { start, end },
            2 => LottieRange::Marker(marker.ok_or_else(|| CbdsError::new(format!("KLOT {p}: a marker range without a marker name")))?),
            k => return Err(CbdsError::new(format!("KLOT {p}: {k} is not a range kind (0 whole, 1 frames, 2 a marker)"))),
        };
        let options = LottiePlayOptions { playback, speed, range, begin_time: r.finite64("begin_time")?, start_offset: r.finite64("start_offset")?, whole_frames: r.bool()? };
        let (lf, lc) = r.range()?;
        let images = self.keyed_images(lf, lc)?;
        Ok(ElementKind::Lottie { document, destination, aspect, options, images })
    }

    fn layout_position(&self, r: &mut Cursor) -> Result<crate::layout::LayoutPosition, CbdsError> {
        use crate::layout::{LayoutAnchor, LayoutPosition, LayoutPositionOptions};
        let anchor = LayoutAnchor::new(r.finite("anchor_x")?, r.finite("anchor_y")?)?;
        let reference = enums::layout_reference(r.u32()?, "position.reference")?;
        let options = LayoutPositionOptions { reference, offset_x: r.finite("offset_x")?, offset_y: r.finite("offset_y")?, fraction_x: r.finite("fraction_x")?, fraction_y: r.finite("fraction_y")? };
        Ok(LayoutPosition::new(anchor, options)?)
    }

    /// A CSTY record, and the C# placement it names (0 the layout's safe area, 1 the frame).
    fn caption_style(&self, i: u32) -> Result<(crate::captions::CaptionStyle, u32), CbdsError> {
        let mut r = self.c.record("CSTY", i)?;
        let family_name = self.string(&mut r)?;
        let size = r.finite("size")?;
        let text_color = r.color()?;
        let text_fill = self.fill(r.u32()?)?;
        let outline_color = r.optional_color()?;
        let outline_width = r.finite("outline_width")?;
        let background_color = r.optional_color()?;
        let (padding_x, padding_y, corner_radius, max_width_fraction) = (r.finite("padding_x")?, r.finite("padding_y")?, r.finite("corner_radius")?, r.finite("max_width_fraction")?);
        let align = enums::text_align(r.u32()?, "CSTY.align")?;
        let line_spacing = r.finite("line_spacing")?;
        let max_lines = r.u32()? as usize;
        let position = self.layout_position(&mut r)?;
        let cue_spacing = r.finite("cue_spacing")?;
        let placement = r.u32()?;
        if placement > 1 {
            return Err(CbdsError::new(format!("CSTY {i}: {placement} is not a CaptionPlacement value (0 safe area, 1 frame)")));
        }
        let margin = r.finite("margin")?;
        let shaping = enums::text_shaping_mode(r.u32()?, "CSTY.shaping")?;
        let missing_characters = enums::missing_character_mode(r.u32()?, "CSTY.missing_characters")?;
        let style = crate::captions::CaptionStyle { family_name, size, text_color, text_fill, outline_color, outline_width, background_color, padding_x, padding_y, corner_radius, max_width_fraction, align, line_spacing, max_lines, position, cue_spacing, margin, missing_characters, shaping };
        Ok((style, placement))
    }

    fn captions(&self, p: u32) -> Result<ElementKind, CbdsError> {
        use crate::captions::{CaptionCue, CaptionPlacement, CaptionTrack};
        let mut r = self.c.record("KCAP", p)?;
        let (cf, cc) = r.range()?;
        let style_index = r.u32()?;
        let has_layout = r.bool()?;
        let (w, h) = (r.u32()?, r.u32()?);
        let safe_area = r.rect()?;
        let mut cues = Vec::with_capacity(cc.min(4096) as usize);
        for k in cf..cf.checked_add(cc).ok_or_else(|| CbdsError::new("KCAP cue range overflows"))? {
            let mut c = self.c.record("CCUE", k)?;
            let (start, end) = (c.finite64("start")?, c.finite64("end")?);
            let text = self.string(&mut c)?.unwrap_or_default();
            let identifier = self.string(&mut c)?;
            let mut cue = CaptionCue::new(start, end, &text, identifier.as_deref())?;
            let has_position = c.bool()?;
            let position = self.layout_position(&mut c)?;
            if has_position {
                cue = cue.with_position(position);
            }
            let has_align = c.bool()?;
            let align = enums::text_align(c.u32()?, "CCUE.align")?;
            if has_align {
                cue = cue.with_align(align);
            }
            if let Some(s) = index(c.u32()?) {
                cue = cue.with_style(self.caption_style(s)?.0);
            }
            if let Some(settings) = self.string(&mut c)? {
                cue = cue.with_settings(&settings);
            }
            cues.push(cue);
        }
        let (style, placement) = match index(style_index) {
            Some(s) => {
                let (style, placement) = self.caption_style(s)?;
                (Some(style), placement)
            }
            None => (None, 0),
        };
        let layout = if has_layout {
            Some(crate::layout::DrawingLayout::with_safe_area((w, h), safe_area)?)
        } else {
            None
        };
        // C#'s placement: SafeArea (its default) is the layout's safe area - the layout given, else the whole frame.
        let placement = if placement == 1 {
            CaptionPlacement::Frame
        } else {
            let area = match &layout {
                Some(l) => l.safe_area(),
                None => crate::RectangleF::new(0.0, 0.0, self.calibration.0 as f32, self.calibration.1 as f32),
            };
            CaptionPlacement::SafeAreaGuide(area)
        };
        Ok(ElementKind::Captions { track: CaptionTrack::new(cues), layout, style, placement })
    }

    fn pose(&self, r: &mut Cursor) -> Result<crate::formations::FormationPose, CbdsError> {
        let (x, y, rotation, scale_x, scale_y) = (r.finite("x")?, r.finite("y")?, r.finite("rotation")?, r.finite("scale_x")?, r.finite("scale_y")?);
        Ok(crate::formations::FormationPose::new(x, y, rotation, scale_x, scale_y))
    }

    fn formations(&self) -> Result<Vec<FormationDescription>, CbdsError> {
        let mut list = Vec::new();
        for i in 0..self.c.section("FORM").count as u32 {
            let mut f = self.c.record("FORM", i)?;
            let (mf, mc) = f.range()?;
            let mut members = Vec::with_capacity(mc.min(65536) as usize);
            for k in mf..mf.checked_add(mc).ok_or_else(|| CbdsError::new("FORM member range overflows"))? {
                members.push(self.formation_member(k)?);
            }
            list.push(FormationDescription { members });
        }
        Ok(list)
    }

    fn formation_member(&self, k: u32) -> Result<FormationMemberDescription, CbdsError> {
        use crate::formations::{CurvedArrivalOptions, SpiralArrivalOptions};
        let mut r = self.c.record("FMEM", k)?;
        let kind = r.u32()?;
        let (start_time, arrival_time) = (r.finite64("start_time")?, r.finite64("arrival_time")?);
        let start = self.pose(&mut r)?;
        let target = self.pose(&mut r)?;
        let easing = enums::easing_kind(r.u32()?, "FMEM.easing")?;
        let (a, start_angle, turns, start_scale) = (r.finite("bend_or_radius")?, r.finite("start_angle")?, r.finite("turns")?, r.finite("start_scale")?);
        let spins_with_path = r.bool()?;
        let fall = r.u32()?;
        let (pf, pc) = r.range()?;
        let (tf, tc) = r.range()?;
        let path = match kind {
            1 => ArrivalPathDescription::Straight { start, target, start_time, arrival_time, easing },
            2 => ArrivalPathDescription::Curved { start, target, start_time, arrival_time, options: CurvedArrivalOptions { bend: a, easing } },
            3 => ArrivalPathDescription::Spiral { target, start_time, arrival_time, start_radius: a, options: SpiralArrivalOptions { start_angle, turns, start_scale, spins_with_path, easing } },
            4 => {
                let mut s = self.c.record("FSWY", fall)?;
                let mut parameters = [0.0f64; 12];
                for (n, p) in parameters.iter_mut().enumerate() {
                    *p = s.finite64(["sink_speed", "sway", "swing_period", "bob", "rock", "spin", "flip_rate", "flip_phase", "drift", "flutter", "flutter_rate", "phase"][n])?;
                }
                let (af, ac) = s.range()?;
                let air = self.c.floats(af, ac)?;
                if air.iter().any(|v| !v.is_finite()) || ac == 1 {
                    return Err(CbdsError::new(format!("FSWY {fall}: an air offset needs 2 or more finite samples")));
                }
                let air_offset = (ac > 0).then(|| air.iter().map(|v| f64::from(*v)).collect());
                ArrivalPathDescription::SwayingFall { target, start_time, arrival_time, parameters, air_offset }
            }
            5 => {
                let values = self.c.floats(pf, pc.checked_mul(5).ok_or_else(|| CbdsError::new("FMEM pose range overflows"))?)?;
                if pc < 2 || values.iter().any(|v| !v.is_finite()) || !(arrival_time > start_time) {
                    return Err(CbdsError::new(format!("FMEM {k}: a sampled way in needs 2 or more finite poses and an arrival after its start")));
                }
                let poses = values.chunks_exact(5).map(|p| crate::formations::FormationPose::new(p[0], p[1], p[2], p[3], p[4])).collect();
                ArrivalPathDescription::Sampled { start_time, arrival_time, poses }
            }
            other => return Err(CbdsError::new(format!("FMEM {k}: {other} is not a way-in kind (1 straight, 2 curved, 3 spiral, 4 swaying fall, 5 sampled)"))),
        };
        Ok(FormationMemberDescription { path, travelling: self.c.uints(tf, tc)? })
    }

    fn particle_system(&self, i: u32) -> Result<DrawingParticleSystem, CbdsError> {
        let mut r = self.c.record("PSYS", i)?;
        let mut system = DrawingParticleSystem::new(r.i64()?);
        let (ef, ec) = r.range()?;
        for k in ef..ef.checked_add(ec).ok_or_else(|| CbdsError::new("PSYS emitter range overflows"))? {
            let mut e = self.c.record("PEMT", k)?;
            let mut m = DrawingParticleEmitter::new();
            m.set_x(e.finite("x")?);
            m.set_y(e.finite("y")?);
            m.set_spawn_radius(e.finite("spawn_radius")?)?;
            m.set_rate(e.finite("rate")?)?;
            m.set_burst(e.u32()?);
            m.set_start_time(e.f64()?)?;
            m.set_end_time(e.f64()?)?;
            m.set_lifetime(e.f64()?)?;
            m.set_lifetime_variation(e.f64()?)?;
            m.set_direction(e.finite("direction")?);
            m.set_spread(e.finite("spread")?);
            m.set_speed(e.finite("speed")?);
            m.set_speed_variation(e.finite("speed_variation")?)?;
            m.set_gravity_x(e.finite("gravity_x")?);
            m.set_gravity_y(e.finite("gravity_y")?);
            m.set_drift_x(e.finite("drift_x")?);
            m.set_drift_y(e.finite("drift_y")?);
            m.set_start_size(e.finite("start_size")?);
            m.set_end_size(e.finite("end_size")?);
            m.set_size_variation(e.finite("size_variation")?)?;
            m.set_start_opacity(e.finite("start_opacity")?);
            m.set_end_opacity(e.finite("end_opacity")?);
            m.set_start_color(e.color()?);
            m.set_end_color(e.color()?);
            system.add_emitter(m);
        }
        Ok(system)
    }

    fn curves(&self) -> Result<Vec<SampledCurve>, CbdsError> {
        let mut curves = Vec::new();
        for i in 0..self.c.section("CURV").count as u32 {
            let mut r = self.c.record("CURV", i)?;
            let (first, count) = r.range()?;
            let samples = self.c.floats(first, count)?;
            if samples.len() < 2 || samples.iter().any(|v| !v.is_finite()) {
                return Err(CbdsError::new(format!("CURV {i}: a curve needs at least 2 finite samples ({} given)", samples.len())));
            }
            curves.push(SampledCurve { samples: samples.into() });
        }
        Ok(curves)
    }

    fn easing(&self, r: &mut Cursor, curves: &[SampledCurve], what: &str) -> Result<EasingDescription, CbdsError> {
        let kind = r.u32()?;
        let named = r.u32()?;
        let bezier = (r.f32()?, r.f32()?, r.f32()?, r.f32()?);
        let steps = r.i32()?;
        let position = r.u32()?;
        let curve = r.u32()?;
        Ok(match kind {
            0 => EasingDescription::Kind(enums::easing_kind(named, &format!("{what}.easing"))?),
            1 => EasingDescription::Hold,
            2 => EasingDescription::CubicBezier(f64::from(bezier.0), f64::from(bezier.1), f64::from(bezier.2), f64::from(bezier.3)),
            3 => EasingDescription::Steps(steps, enums::step_position(position, &format!("{what}.step_position"))?),
            4 => {
                if curve as usize >= curves.len() {
                    return Err(CbdsError::new(format!("{what} names curve {curve}, but the description has {}", curves.len())));
                }
                EasingDescription::Sampled(curve as usize)
            }
            k => return Err(CbdsError::new(format!("{what}: easing type {k} is not one (0 named, 1 hold, 2 Bezier, 3 steps, 4 sampled)"))),
        })
    }

    fn tracks(&self, curves: &[SampledCurve]) -> Result<Vec<TrackDescription>, CbdsError> {
        let mut tracks = Vec::new();
        for i in 0..self.c.section("TRCK").count as u32 {
            let mut r = self.c.record("TRCK", i)?;
            let kind = match r.u32()? {
                0 => TrackKind::Bool,
                1 => TrackKind::Float,
                2 => TrackKind::Point,
                3 => TrackKind::Color,
                k => return Err(CbdsError::new(format!("TRCK {i}: {k} is not a track kind"))),
            };
            let loop_mode: TrackLoopMode = enums::track_loop_mode(r.u32()?, "TRCK.loop_mode")?;
            let (kf, kc) = r.range()?;
            let mut keys = Vec::new();
            let mut last = f64::NEG_INFINITY;
            for k in kf..kf.checked_add(kc).ok_or_else(|| CbdsError::new("TRCK key range overflows"))? {
                let mut key = self.c.record("KEYF", k)?;
                let time = key.f64()?;
                if !time.is_finite() || time < last {
                    return Err(CbdsError::new(format!("KEYF {k}: key times must be finite and in order")));
                }
                last = time;
                let value = [key.finite("value0")?, key.finite("value1")?, key.finite("value2")?, key.finite("value3")?];
                let easing = self.easing(&mut key, curves, "KEYF")?;
                keys.push(KeyDescription { time, value, easing });
            }
            tracks.push(TrackDescription { kind, loop_mode, keys });
        }
        Ok(tracks)
    }

    fn bindings(&self, d: &DrawingDescription) -> Result<Vec<BindingDescription>, CbdsError> {
        let track = |i: u32| -> Result<usize, CbdsError> {
            if (i as usize) < d.tracks.len() { Ok(i as usize) } else { Err(CbdsError::new(format!("a binding names track {i}, but there are {}", d.tracks.len()))) }
        };
        let mut list = Vec::new();
        for i in 0..self.c.section("BIND").count as u32 {
            let mut r = self.c.record("BIND", i)?;
            let kind = r.u32()?;
            let target_kind = r.u32()?;
            let target_id = r.u32()?;
            let layer = self.string(&mut r)?;
            let property = enums::animated_property(r.u32()?, "BIND.property")?;
            let t = r.u32()?;
            let mode = enums::binding_mode(r.u32()?, "BIND.mode")?;
            let path = r.u32()?;
            let options = r.u32()?;
            let (ef, ec) = r.range()?;
            list.push(match kind {
                0 => {
                    let target = match target_kind {
                        0 => TargetDescription::Element(target_id),
                        1 => TargetDescription::Layer(layer.ok_or_else(|| CbdsError::new(format!("BIND {i}: a layer binding without a layer name")))?),
                        2 => TargetDescription::Camera,
                        k => return Err(CbdsError::new(format!("BIND {i}: {k} is not a target kind"))),
                    };
                    BindingDescription::Track { target, property, track: track(t)?, mode }
                }
                1 => {
                    let mut o = self.c.record("PTRV", options)?;
                    let options = PathTravelOptions { orient_to_path: o.bool()?, rotation_offset: o.finite("rotation_offset")?, extend_beyond_ends: o.bool()?, roll_radius: o.finite("roll_radius")?, upright_at_progress: o.finite("upright_at_progress")? };
                    BindingDescription::AlongPath { element: target_id, path: self.path(path)?, progress: track(t)?, options }
                }
                3 => {
                    let mut o = self.c.record("PTRN", options)?;
                    let opt = |v: u32| -> Result<Option<usize>, CbdsError> { index(v).map(track).transpose() };
                    let options = TrainOptionsDescription {
                        spacing: o.finite("spacing")?,
                        spacing_scale: opt(o.u32()?)?,
                        stagger: o.f64()?,
                        order: enums::stagger_order(o.u32()?, "PTRN.order")?,
                        orient_to_path: o.bool()?,
                        rotation_offset: o.finite("rotation_offset")?,
                        extend_beyond_ends: o.bool()?,
                        roll_radius: o.finite("roll_radius")?,
                        roll_on_baseline: o.bool()?,
                        upright_at_progress: o.finite("upright_at_progress")?,
                        scale_along_path: opt(o.u32()?)?,
                        opacity_along_path: opt(o.u32()?)?,
                        anchor_at_center: o.bool()?,
                        settle_in_place: o.bool()?,
                    };
                    BindingDescription::Train { elements: self.c.uints(ef, ec)?, path: self.path(path)?, progress: track(t)?, options }
                }
                4 => {
                    if target_kind != 0 {
                        return Err(CbdsError::new(format!("BIND {i}: an SVG part binding targets an element (target kind 0)")));
                    }
                    let part = self.string(&mut r)?.ok_or_else(|| CbdsError::new(format!("BIND {i}: an SVG part binding without a part id")))?;
                    BindingDescription::SvgPart { element: target_id, part, property, track: track(t)? }
                }
                k => return Err(CbdsError::new(format!("BIND {i}: binding kind {k} is not in version {MAJOR_VERSION}.{MINOR_VERSION}"))),
            });
        }
        Ok(list)
    }

    fn camera(&self, i: u32) -> Result<DrawingCamera, CbdsError> {
        let mut r = self.c.record("CAMR", i)?;
        let mut camera = DrawingCamera::new();
        camera.set_pan(r.point()?)?;
        camera.set_zoom(r.finite("zoom")?)?;
        camera.set_rotation(r.finite("rotation")?)?;
        let has_pivot = r.bool()?;
        let pivot = r.point()?;
        camera.set_pivot(has_pivot.then_some(pivot))?;
        Ok(camera)
    }

    fn transition(&self, i: u32, d: &DrawingDescription) -> Result<LayerTransitionDescription, CbdsError> {
        let mut r = self.c.record("TRAN", i)?;
        let outgoing = self.required_string(&mut r, "TRAN.outgoing")?;
        let incoming = self.required_string(&mut r, "TRAN.incoming")?;
        for name in [&outgoing, &incoming] {
            if !d.layers.iter().any(|l| &l.name == name) {
                return Err(CbdsError::new(format!("TRAN names layer '{name}', which the description does not have")));
            }
        }
        let kind = enums::drawing_transition_kind(r.u32()?, "TRAN.kind")?;
        let direction = enums::drawing_transition_direction(r.u32()?, "TRAN.direction")?;
        let softness = r.finite("softness")?;
        let color = r.color()?;
        let fixed = r.finite("fraction")?;
        let track = r.u32()?;
        let angle = r.finite("angle_degrees")?;
        let center = r.point()?;
        let profile = enums::drawing_wipe_profile(r.u32()?, "TRAN.profile")?;
        let transition = match kind {
            DrawingTransitionKind::Dissolve => DrawingTransition::dissolve(),
            DrawingTransitionKind::Wipe => DrawingTransition::wipe_with_profile(direction, softness, profile)?,
            DrawingTransitionKind::Slide => DrawingTransition::slide(direction),
            DrawingTransitionKind::Push => DrawingTransition::push(direction),
            DrawingTransitionKind::FadeThroughColor => DrawingTransition::fade_through_color(color),
            DrawingTransitionKind::AngledWipe => DrawingTransition::angled_wipe(angle, softness, profile)?,
            DrawingTransitionKind::Iris => DrawingTransition::iris(center, softness, profile)?,
        };
        let progress = match index(track) {
            Some(t) if (t as usize) < d.tracks.len() => FractionDescription::Track(t as usize),
            Some(t) => return Err(CbdsError::new(format!("TRAN names track {t}, but there are {}", d.tracks.len()))),
            None => FractionDescription::Fixed(fixed),
        };
        Ok(LayerTransitionDescription { outgoing, incoming, transition, progress })
    }

    fn timeline(&self, i: u32) -> Result<TimelineDescription, CbdsError> {
        let curves = self.curves()?;
        let mut r = self.c.record("TIML", i)?;
        let duration = r.f64()?;
        let frames_per_second = r.f64()?;
        if !(duration.is_finite() && duration > 0.0 && frames_per_second.is_finite() && frames_per_second > 0.0) {
            return Err(CbdsError::new(format!("TIML {i}: duration {duration} and frame rate {frames_per_second} must be positive")));
        }
        let (cf, cc) = r.range()?;
        let mut cues = Vec::new();
        for k in cf..cf.checked_add(cc).ok_or_else(|| CbdsError::new("TIML cue range overflows"))? {
            let mut c = self.c.record("CUES", k)?;
            let name = self.required_string(&mut c, "CUES.name")?;
            let (start, end) = (c.f64()?, c.f64()?);
            if !(start.is_finite() && end.is_finite() && end >= start) {
                return Err(CbdsError::new(format!("CUES {k}: {start}..{end} is not a stretch of time")));
            }
            let easing = self.easing(&mut c, &curves, "CUES")?;
            cues.push(CueDescription { name, start, end, easing });
        }
        Ok(TimelineDescription { duration, frames_per_second, cues })
    }

    fn debug_overlay(&self, i: u32) -> Result<DebugOverlayDescription, CbdsError> {
        let mut r = self.c.record("DBGO", i)?;
        Ok(DebugOverlayDescription {
            family_name: self.string(&mut r)?,
            corner: enums::debug_overlay_corner(r.u32()?, "DBGO.corner")?,
            show_timecode: r.bool()?,
            show_frame_number: r.bool()?,
            show_cues: r.bool()?,
            text_size: r.finite("text_size")?,
            text_color: r.color()?,
            plate_color: r.color()?,
        })
    }

    fn fonts(&self) -> Result<Vec<FontRequest>, CbdsError> {
        let mut fonts = Vec::new();
        for i in 0..self.c.section("FONT").count as u32 {
            let mut r = self.c.record("FONT", i)?;
            let name = self.required_string(&mut r, "FONT.name")?;
            let declared_family = self.string(&mut r)?.unwrap_or_default();
            let _resource = r.u32()?;
            let (vf, vc) = r.range()?;
            let raw = self.c.uints(vf, vc.checked_mul(2).ok_or_else(|| CbdsError::new("FONT variation range overflows"))?)?;
            let variations = raw.chunks_exact(2).map(|p| (p[0].to_le_bytes(), f32::from_bits(p[1]))).collect();
            fonts.push(FontRequest { name, declared_family, variations });
        }
        Ok(fonts)
    }
}
