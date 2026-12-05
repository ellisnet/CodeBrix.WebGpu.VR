//! [`GlyphAtlas`]: rasterised glyphs packed into ONE pixel buffer, incrementally - a glyph is
//! rasterised and placed the first time it is asked for, at a size and a subpixel step, and kept.
//! The atlas never needs a GPU: the CALLER uploads its pixels (all of them once, then the changed
//! region, [`GlyphAtlas::take_dirty`]) into a texture of its own, or lets
//! [`GlyphAtlas::create_texture`] and [`GlyphAtlas::upload_to`] do it.

use std::collections::HashMap;
use std::fmt;

use crate::text::font::Font;
use crate::text::packer::ShelfPacker;
use crate::text::raster::{rasterize_glyph, GlyphBitmap, MAX_RASTER_SIZE};

/// How an atlas stores a texel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AtlasPixelFormat {
    /// One byte a texel: the coverage (an R8 texture; a shader of the caller's reads it as alpha).
    Alpha8,
    /// Four bytes a texel, STRAIGHT alpha: white (255, 255, 255) with the coverage as alpha -
    /// empty texels are white with alpha 0, so a linearly filtered edge shows no dark fringe. The
    /// form a sprite batch with straight-alpha blending draws in any colour by its tint (the
    /// default).
    #[default]
    Rgba8,
    /// Four bytes a texel, PREMULTIPLIED alpha: the coverage in all four channels (empty texels are
    /// 0, 0, 0, 0). For premultiplied blending.
    Rgba8Premultiplied,
}

impl AtlasPixelFormat {
    /// The bytes a texel takes: 1 or 4.
    pub const fn bytes_per_pixel(self) -> u32 {
        match self {
            AtlasPixelFormat::Alpha8 => 1,
            AtlasPixelFormat::Rgba8 | AtlasPixelFormat::Rgba8Premultiplied => 4,
        }
    }

    /// An empty texel.
    fn empty(self) -> [u8; 4] {
        match self {
            AtlasPixelFormat::Rgba8 => [255, 255, 255, 0],
            AtlasPixelFormat::Alpha8 | AtlasPixelFormat::Rgba8Premultiplied => [0, 0, 0, 0],
        }
    }

    /// The texel of a coverage value.
    fn texel(self, coverage: u8) -> [u8; 4] {
        match self {
            AtlasPixelFormat::Alpha8 => [coverage, 0, 0, 0],
            AtlasPixelFormat::Rgba8 => [255, 255, 255, coverage],
            AtlasPixelFormat::Rgba8Premultiplied => [coverage; 4],
        }
    }
}

/// How a [`GlyphAtlas`] is made. Write literals with `..GlyphAtlasOptions::default()`: the struct
/// gains fields as the crate grows.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphAtlasOptions {
    /// The starting width in texels (default 512; at least 16).
    pub width: u32,
    /// The starting height in texels (default 512; at least 16).
    pub height: u32,
    /// How wide the atlas may grow (default 2048; never below `width`). WebGPU guarantees 8192.
    pub max_width: u32,
    /// How tall the atlas may grow (default 2048; never below `height`).
    pub max_height: u32,
    /// Empty texels kept between glyphs (default 1), on top of the one empty pixel every glyph
    /// bitmap keeps round its ink.
    pub padding: u32,
    /// The texel format of the pixel buffer (default [`AtlasPixelFormat::Rgba8`]).
    pub format: AtlasPixelFormat,
    /// Horizontal subpixel steps per pixel that [`GlyphAtlas::layout_text`] places glyphs at: 1
    /// (the default) puts every glyph on a whole pixel; 2, 3 or 4 rasterise a glyph once per step
    /// (sharper spacing in small text, up to that many more atlas entries). Taken as 1 to 4.
    pub subpixel_positions: u32,
}

impl Default for GlyphAtlasOptions {
    /// 512 x 512 texels growing up to 2048 x 2048, padding 1, RGBA with straight alpha, glyphs on
    /// whole pixels.
    fn default() -> GlyphAtlasOptions {
        GlyphAtlasOptions { width: 512, height: 512, max_width: 2048, max_height: 2048, padding: 1, format: AtlasPixelFormat::Rgba8, subpixel_positions: 1 }
    }
}

/// A rectangle of the atlas, in texels (x right, y down from the top-left texel).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct AtlasRect {
    /// The left edge.
    pub x: u32,
    /// The top edge.
    pub y: u32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

impl AtlasRect {
    /// A rectangle.
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> AtlasRect {
        AtlasRect { x, y, width, height }
    }

    /// True when it covers no texel.
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// The smallest rectangle that holds both (an empty one adds nothing).
    pub fn union(&self, other: &AtlasRect) -> AtlasRect {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        let (x0, y0) = (self.x.min(other.x), self.y.min(other.y));
        let (x1, y1) = ((self.x + self.width).max(other.x + other.width), (self.y + self.height).max(other.y + other.height));
        AtlasRect { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }
    }

    /// Its texture coordinates in an atlas of that size: (u0, v0, u1, v1), 0 to 1.
    pub fn uv(&self, atlas_width: u32, atlas_height: u32) -> (f32, f32, f32, f32) {
        let (w, h) = (atlas_width.max(1) as f32, atlas_height.max(1) as f32);
        (self.x as f32 / w, self.y as f32 / h, (self.x + self.width) as f32 / w, (self.y + self.height) as f32 / h)
    }
}

/// A glyph in the atlas: where its bitmap is, and where the bitmap goes relative to the glyph's
/// pen position (as [`GlyphBitmap`]'s `left` and `top`: pixels right of the pen, pixels DOWN from
/// the baseline). A glyph without ink has an empty `rect`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct AtlasGlyph {
    /// The bitmap's rectangle in the atlas (empty for a glyph without ink).
    pub rect: AtlasRect,
    /// From the pen position to the bitmap's left edge, pixels.
    pub left: i32,
    /// From the baseline to the bitmap's top edge, pixels (down is positive).
    pub top: i32,
}

/// Why a glyph could not be put into an atlas. Its text (Display) says what to do.
#[derive(Clone, Debug, PartialEq)]
pub enum AtlasError {
    /// The size is not a positive number, or above [`MAX_RASTER_SIZE`].
    InvalidSize {
        /// The size asked for.
        size: f32,
    },
    /// One glyph is larger than the atlas may ever grow.
    GlyphTooLarge {
        /// The glyph's bitmap width with padding.
        width: u32,
        /// The glyph's bitmap height with padding.
        height: u32,
        /// The atlas's largest width.
        max_width: u32,
        /// The atlas's largest height.
        max_height: u32,
    },
    /// The atlas is at its largest size and has no room left.
    Full {
        /// The atlas's width.
        width: u32,
        /// The atlas's height.
        height: u32,
        /// How many glyphs it holds.
        glyphs: usize,
    },
}

impl fmt::Display for AtlasError {
    /// A message that says what to do.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AtlasError::InvalidSize { size } => write!(f, "The text size {size} cannot be drawn: pass an em size in pixels above 0 and at most {MAX_RASTER_SIZE}."),
            AtlasError::GlyphTooLarge { width, height, max_width, max_height } => write!(f, "A glyph of {width} x {height} texels does not fit into a glyph atlas of at most {max_width} x {max_height}: draw the text at a smaller size and scale it, or allow a larger atlas (GlyphAtlasOptions max_width and max_height)."),
            AtlasError::Full { width, height, glyphs } => write!(f, "The glyph atlas is full ({width} x {height} texels, {glyphs} glyphs): clear() it and lay the text out again, allow a larger atlas (GlyphAtlasOptions max_width and max_height), or draw fewer sizes."),
        }
    }
}

impl std::error::Error for AtlasError {}

/// The key a glyph is kept under: the font, the glyph, the size in 1/64 pixel and the subpixel
/// step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct GlyphKey {
    font: u64,
    glyph: u32,
    size: u32,
    step: u32,
}

/// The size a glyph is rasterised at for a size asked for: to the nearest 1/64 pixel; None for a
/// size that cannot be drawn.
pub(crate) fn size_key(size: f32) -> Option<u32> {
    if !size.is_finite() || size <= 0.0 || size > MAX_RASTER_SIZE {
        return None;
    }
    Some(((size * 64.0).round() as u32).max(1))
}

/// Glyphs rasterised once and packed into one pixel buffer (see the module's documentation; the
/// text facility's units and subpixel policy are in [`crate::text`]).
///
/// THE UPLOAD CONTRACT. [`pixels`](GlyphAtlas::pixels) is the whole atlas, `width x height`
/// texels of [`format`](GlyphAtlas::format), rows from the top, tightly packed. Keep ONE texture
/// of the atlas's size. Whenever the atlas changed - after laying text out - call
/// [`take_dirty`](GlyphAtlas::take_dirty): None means nothing changed; Some(rect) is the region to
/// write ([`region_pixels`](GlyphAtlas::region_pixels) gives its texels). When the atlas has GROWN
/// ([`size`](GlyphAtlas::size) differs from the texture's) make the texture again at the new size
/// from all the pixels (the dirty region is then the whole atlas). A glyph already placed never
/// moves, so quads laid out earlier stay right after a growth - only their texture coordinates
/// change if the caller keeps them normalised (keep texels, [`AtlasRect`], instead).
pub struct GlyphAtlas {
    options: GlyphAtlasOptions,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    packer: ShelfPacker,
    glyphs: HashMap<GlyphKey, AtlasGlyph>,
    dirty: Option<AtlasRect>,
    revision: u64,
}

impl fmt::Debug for GlyphAtlas {
    /// The size, format and glyph count (not the pixels).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GlyphAtlas").field("width", &self.width).field("height", &self.height).field("format", &self.options.format).field("glyphs", &self.glyphs.len()).field("dirty", &self.dirty).finish_non_exhaustive()
    }
}

impl GlyphAtlas {
    /// An empty atlas (every texel empty; the whole atlas dirty, so the first upload writes it).
    pub fn new(options: GlyphAtlasOptions) -> GlyphAtlas {
        let mut options = options;
        options.width = options.width.max(16);
        options.height = options.height.max(16);
        options.max_width = options.max_width.max(options.width);
        options.max_height = options.max_height.max(options.height);
        options.subpixel_positions = options.subpixel_positions.clamp(1, 4);
        let (width, height) = (options.width, options.height);
        let pixels = filled(options.format, width, height);
        GlyphAtlas { packer: ShelfPacker::new(width, height), options, width, height, pixels, glyphs: HashMap::new(), dirty: Some(AtlasRect::new(0, 0, width, height)), revision: 1 }
    }

    /// The options it was made with (sizes raised to their minimums, the steps taken as 1 to 4).
    pub fn options(&self) -> &GlyphAtlasOptions {
        &self.options
    }

    /// The width in texels now (it grows as glyphs are added).
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The height in texels now.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// (width, height) in texels now.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The texel format.
    pub fn format(&self) -> AtlasPixelFormat {
        self.options.format
    }

    /// The whole atlas: `width * height * bytes_per_pixel` bytes, rows from the top.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// How many glyphs it holds (every font, size and step; glyphs without ink included).
    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    /// A number that changes whenever the pixels or the size change (to tell whether an upload
    /// is due without taking the dirty region).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The region changed since the last [`take_dirty`](GlyphAtlas::take_dirty) (None: nothing).
    pub fn dirty_region(&self) -> Option<AtlasRect> {
        self.dirty
    }

    /// Takes the region changed since the last call (None: nothing changed): write it into the
    /// texture now.
    pub fn take_dirty(&mut self) -> Option<AtlasRect> {
        self.dirty.take()
    }

    /// Marks the whole atlas changed (after the texture was lost or made again).
    pub fn mark_all_dirty(&mut self) {
        self.dirty = Some(AtlasRect::new(0, 0, self.width, self.height));
    }

    /// The texels of a region, tightly packed rows from its top (what a texture write of that
    /// region takes). The region is clipped to the atlas.
    pub fn region_pixels(&self, rect: AtlasRect) -> Vec<u8> {
        let bpp = self.options.format.bytes_per_pixel() as usize;
        let x0 = rect.x.min(self.width) as usize;
        let y0 = rect.y.min(self.height) as usize;
        let x1 = (rect.x.saturating_add(rect.width)).min(self.width) as usize;
        let y1 = (rect.y.saturating_add(rect.height)).min(self.height) as usize;
        let stride = self.width as usize * bpp;
        let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0) * bpp);
        for y in y0..y1 {
            out.extend_from_slice(&self.pixels[y * stride + x0 * bpp..y * stride + x1 * bpp]);
        }
        out
    }

    /// Forgets every glyph and empties every texel (the size stays; the whole atlas is dirty).
    /// Quads laid out before refer to glyphs that are gone: lay the text out again.
    pub fn clear(&mut self) {
        self.glyphs.clear();
        self.packer.clear();
        self.pixels = filled(self.options.format, self.width, self.height);
        self.mark_all_dirty();
        self.revision += 1;
    }

    /// Glyph `glyph_id` of `font` at an em size in pixels, on a whole pixel: rasterised and placed
    /// the first time, then taken from the atlas. Glyph 0 is the font's `.notdef` glyph.
    pub fn glyph(&mut self, font: &Font, glyph_id: u32, size: f32) -> Result<AtlasGlyph, AtlasError> {
        self.glyph_at_step(font, glyph_id, size, 0)
    }

    /// The same, rasterised with its pen moved `step / subpixel_positions` of a pixel to the
    /// right (`step` 0 to `subpixel_positions - 1`; larger values are taken modulo the steps).
    pub fn glyph_at_step(&mut self, font: &Font, glyph_id: u32, size: f32, step: u32) -> Result<AtlasGlyph, AtlasError> {
        let Some(size_key) = size_key(size) else {
            return Err(AtlasError::InvalidSize { size });
        };
        let steps = self.options.subpixel_positions;
        let step = step % steps;
        let key = GlyphKey { font: font.id(), glyph: glyph_id, size: size_key, step };
        if let Some(found) = self.glyphs.get(&key) {
            return Ok(*found);
        }
        let bitmap = rasterize_glyph(font, glyph_id, size_key as f32 / 64.0, step as f32 / steps as f32);
        let placed = self.insert(&bitmap)?;
        self.glyphs.insert(key, placed);
        Ok(placed)
    }

    /// Packs a bitmap the CALLER rasterised - an outline of its own (a glyph of another font
    /// reader, a variable font's instance, a synthetic box) through
    /// [`rasterize_outline`](crate::text::rasterize_outline) - growing the atlas when it must, and
    /// writes its texels (marked dirty, as for any glyph). The atlas does NOT remember it under a
    /// key: the caller keeps the returned [`AtlasGlyph`] under a key of its own (it is not counted
    /// by [`glyph_count`](GlyphAtlas::glyph_count), and [`clear`](GlyphAtlas::clear) forgets it too).
    /// An empty bitmap takes no room (an empty `rect`). The errors are those of
    /// [`glyph`](GlyphAtlas::glyph): [`AtlasError::GlyphTooLarge`], [`AtlasError::Full`] (then
    /// clear the atlas, or start another one). The 2D drawings' renderer (codebrix-hmd-animation)
    /// packs its glyph pages this way; the C interface does not offer it.
    pub fn insert_bitmap(&mut self, bitmap: &GlyphBitmap) -> Result<AtlasGlyph, AtlasError> {
        self.insert(bitmap)
    }

    /// Packs a bitmap (growing the atlas when it must) and writes its texels.
    pub(crate) fn insert(&mut self, bitmap: &GlyphBitmap) -> Result<AtlasGlyph, AtlasError> {
        if bitmap.is_empty() {
            return Ok(AtlasGlyph { rect: AtlasRect::default(), left: bitmap.left, top: bitmap.top });
        }
        let (w, h) = (bitmap.width + self.options.padding, bitmap.height + self.options.padding);
        if w > self.options.max_width || h > self.options.max_height {
            return Err(AtlasError::GlyphTooLarge { width: w, height: h, max_width: self.options.max_width, max_height: self.options.max_height });
        }
        let (x, y) = loop {
            if let Some(at) = self.packer.place(w, h) {
                break at;
            }
            let (mut width, mut height) = (self.width, self.height);
            if w > width && width < self.options.max_width {
                width = (width * 2).min(self.options.max_width);
            } else if height < self.options.max_height {
                height = (height * 2).min(self.options.max_height);
            } else if width < self.options.max_width {
                width = (width * 2).min(self.options.max_width);
            } else {
                return Err(AtlasError::Full { width: self.width, height: self.height, glyphs: self.glyphs.len() });
            }
            self.grow(width, height);
        };
        self.write(x, y, bitmap);
        Ok(AtlasGlyph { rect: AtlasRect::new(x, y, bitmap.width, bitmap.height), left: bitmap.left, top: bitmap.top })
    }

    /// Grows the pixel buffer to a new size, keeping every texel where it is.
    fn grow(&mut self, width: u32, height: u32) {
        let bpp = self.options.format.bytes_per_pixel() as usize;
        let mut pixels = filled(self.options.format, width, height);
        let (old_stride, new_stride) = (self.width as usize * bpp, width as usize * bpp);
        for y in 0..self.height as usize {
            pixels[y * new_stride..y * new_stride + old_stride].copy_from_slice(&self.pixels[y * old_stride..(y + 1) * old_stride]);
        }
        self.pixels = pixels;
        self.width = width;
        self.height = height;
        self.packer.grow(width, height);
        self.mark_all_dirty();
        self.revision += 1;
    }

    /// Writes a bitmap's texels at (x, y) and marks them dirty.
    fn write(&mut self, x: u32, y: u32, bitmap: &GlyphBitmap) {
        let format = self.options.format;
        let bpp = format.bytes_per_pixel() as usize;
        let stride = self.width as usize * bpp;
        for row in 0..bitmap.height as usize {
            for column in 0..bitmap.width as usize {
                let texel = format.texel(bitmap.coverage[row * bitmap.width as usize + column]);
                let at = (y as usize + row) * stride + (x as usize + column) * bpp;
                self.pixels[at..at + bpp].copy_from_slice(&texel[..bpp]);
            }
        }
        let rect = AtlasRect::new(x, y, bitmap.width, bitmap.height);
        self.dirty = Some(match self.dirty {
            Some(d) => d.union(&rect),
            None => rect,
        });
        self.revision += 1;
    }
}

/// A buffer of empty texels.
fn filled(format: AtlasPixelFormat, width: u32, height: u32) -> Vec<u8> {
    let bpp = format.bytes_per_pixel() as usize;
    let empty = format.empty();
    let mut pixels = vec![0u8; width as usize * height as usize * bpp];
    if empty != [0, 0, 0, 0] {
        for texel in pixels.chunks_exact_mut(bpp) {
            texel.copy_from_slice(&empty[..bpp]);
        }
    }
    pixels
}
