//! COVERAGE TEXT'S GLYPH ATLAS (Not in C#): the renderer's glyphs, rasterised once and kept in
//! PAGES - each a `codebrix_hmd_gpu::text::GlyphAtlas` of one-byte texels (an R8 texture on the
//! GPU, tinted per glyph in the shader) - under the key (font face, glyph, em size in device
//! pixels to 1/64, subpixel step). The CPU half: the GPU half (glyph_gpu.rs) keeps one texture per
//! page and writes only what changed (the page's dirty region; the whole page after it grew or
//! was emptied).
//!
//! THE LIMITS. A page starts at [`PAGE_START`] texels square and grows (doubling, its glyphs
//! staying where they are) to [`PAGE_MAX`] square (1 MiB of texels, held once on the CPU and once
//! on the GPU). At most [`MAX_PAGES`] pages are kept: when the last page is full a new one is
//! started; at the limit the page used LEAST RECENTLY is emptied and reused (its glyphs are
//! rasterised again when they are drawn again) - never a page used in the frame being built, so
//! a frame that needs more pages than the limit gets them, and the extra pages go at the end of
//! the first later frame that does not use them. A page that is emptied gets a new SERIAL, so the
//! texels behind a serial and a rectangle never change (the checkpoint keys rely on it), but keeps
//! its SLOT - the GPU half keeps the slot's texture and writes the emptied page into it, rather
//! than making a texture again. Glyphs without ink (a space) are remembered too, so they are not
//! rasterised again either; a glyph larger than a page is refused before any page is made, and
//! the refusal is remembered (it is drawn as an outline by the builder, never rasterised again).
//! Besides single glyphs the pages hold MERGED GLYPHS: the coverage of glyphs of one run whose
//! ink shares pixels, combined into one mask (glyph_build.rs), keyed by a hash of its members.
//! A face's number is unique in the program and never reused, so a font dropped or registered
//! again never meets a stale glyph.

use std::collections::HashMap;

use codebrix_hmd_gpu::text::{AtlasError, AtlasGlyph, AtlasPixelFormat, GlyphAtlas, GlyphAtlasOptions, GlyphBitmap};

/// A new page's width and height, texels.
pub(crate) const PAGE_START: u32 = 256;
/// The largest a page grows to, texels square.
pub(crate) const PAGE_MAX: u32 = 1024;
/// The pages kept (beyond them the least recently used is emptied and reused).
pub(crate) const MAX_PAGES: usize = 4;

/// A glyph's key: the face's program-wide number, the glyph (an id, or the crate's tofu key), the
/// em size in 1/64 device pixel, and the subpixel step; for a merged glyph `merged` is the hash of
/// its members (0 for a single glyph).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct GlyphKey {
    pub(crate) face: u64,
    pub(crate) glyph: u32,
    pub(crate) size: u32,
    pub(crate) step: u32,
    pub(crate) merged: u64,
}

/// Where a glyph is: its page's serial, the page's slot (its GPU texture) and its place there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlacedGlyph {
    pub(crate) page: u64,
    pub(crate) slot: u64,
    pub(crate) glyph: AtlasGlyph,
}

/// One page: its serial (new whenever it is emptied), its slot (kept when it is emptied), the
/// atlas and the frame it was last used in.
pub(crate) struct GlyphPage {
    pub(crate) serial: u64,
    pub(crate) slot: u64,
    pub(crate) atlas: GlyphAtlas,
    pub(crate) last_used: u64,
}

/// The pages and the glyphs in them.
#[derive(Default)]
pub(crate) struct GlyphPages {
    pub(crate) pages: Vec<GlyphPage>,
    map: HashMap<GlyphKey, PlacedGlyph>,
    /// Glyphs refused (larger than a page): not rasterised again (emptied when it grows large).
    refused: std::collections::HashSet<GlyphKey>,
    next_serial: u64,
    frame: u64,
    /// Glyphs rasterised in this frame.
    pub(crate) rasterized: usize,
    /// Pages emptied for reuse in this frame.
    pub(crate) evicted: usize,
}

fn page_options() -> GlyphAtlasOptions {
    GlyphAtlasOptions { width: PAGE_START, height: PAGE_START, max_width: PAGE_MAX, max_height: PAGE_MAX, padding: 1, format: AtlasPixelFormat::Alpha8, subpixel_positions: 1 }
}

impl GlyphPages {
    /// A new frame (counts start again).
    pub(crate) fn begin_frame(&mut self, frame: u64) {
        self.frame = frame;
        self.rasterized = 0;
        self.evicted = 0;
    }

    /// The glyph under `key`, rasterised by `rasterize` and placed the first time; None when it
    /// cannot be placed at all (larger than a page: not drawn as coverage). Marks its page used.
    pub(crate) fn glyph(&mut self, key: GlyphKey, rasterize: impl FnOnce() -> GlyphBitmap) -> Option<PlacedGlyph> {
        if let Some(found) = self.map.get(&key).copied() {
            self.touch(found.page);
            return Some(found);
        }
        if self.refused.contains(&key) {
            return None;
        }
        let bitmap = rasterize();
        self.rasterized += 1;
        let Some(placed) = self.place(&bitmap) else {
            if self.refused.len() >= 4096 {
                self.refused.clear();
            }
            self.refused.insert(key);
            return None;
        };
        self.map.insert(key, placed);
        Some(placed)
    }

    /// True when the glyph under `key` is held (marks nothing used).
    pub(crate) fn contains(&self, key: &GlyphKey) -> bool {
        self.map.contains_key(key)
    }

    /// The coverage texels of a placed glyph (its page's pixels under its rectangle).
    pub(crate) fn coverage(&self, placed: &PlacedGlyph) -> Vec<u8> {
        self.pages.iter().find(|p| p.serial == placed.page).map_or_else(Vec::new, |p| p.atlas.region_pixels(placed.glyph.rect))
    }

    fn touch(&mut self, serial: u64) {
        let frame = self.frame;
        if let Some(p) = self.pages.iter_mut().find(|p| p.serial == serial) {
            p.last_used = frame;
        }
    }

    /// Places a bitmap: the last page, else a new page, else the least recently used page
    /// (emptied), else a page beyond the limit.
    fn place(&mut self, bitmap: &GlyphBitmap) -> Option<PlacedGlyph> {
        // Larger than a page (with its padding): refused before any page is made.
        if bitmap.width + 1 > PAGE_MAX || bitmap.height + 1 > PAGE_MAX {
            return None;
        }
        if let Some(page) = self.pages.last_mut() {
            match page.atlas.insert_bitmap(bitmap) {
                Ok(glyph) => {
                    page.last_used = self.frame;
                    return Some(PlacedGlyph { page: page.serial, slot: page.slot, glyph });
                }
                Err(AtlasError::Full { .. }) => {}
                Err(_) => return None,
            }
        }
        let index = self.fresh_page();
        let page = &mut self.pages[index];
        let glyph = page.atlas.insert_bitmap(bitmap).ok()?;
        page.last_used = self.frame;
        let placed = PlacedGlyph { page: page.serial, slot: page.slot, glyph };
        // The page now holding new glyphs goes last, where the next glyphs are placed.
        let page = self.pages.remove(index);
        self.pages.push(page);
        Some(placed)
    }

    /// The index of an empty page: a new one below the limit (or when every page is used in this
    /// frame), else the least recently used page, emptied under a new serial.
    fn fresh_page(&mut self) -> usize {
        self.next_serial += 1;
        let serial = self.next_serial;
        let frame = self.frame;
        let reusable = self.pages.iter().enumerate().filter(|(_, p)| p.last_used != frame).min_by_key(|(_, p)| p.last_used).map(|(i, _)| i);
        match reusable {
            Some(i) if self.pages.len() >= MAX_PAGES => {
                let old = self.pages[i].serial;
                self.map.retain(|_, g| g.page != old);
                let page = &mut self.pages[i];
                page.atlas.clear();
                page.serial = serial;
                self.evicted += 1;
                i
            }
            _ => {
                // A new page: its slot is its first serial.
                self.pages.push(GlyphPage { serial, slot: serial, atlas: GlyphAtlas::new(page_options()), last_used: frame });
                self.pages.len() - 1
            }
        }
    }

    /// The end of a frame: pages beyond the limit that this frame did not use go (least recently
    /// used first).
    pub(crate) fn end_frame(&mut self) {
        let frame = self.frame;
        while self.pages.len() > MAX_PAGES {
            let Some((i, _)) = self.pages.iter().enumerate().filter(|(_, p)| p.last_used != frame).min_by_key(|(_, p)| p.last_used) else {
                break;
            };
            let old = self.pages.remove(i).serial;
            self.map.retain(|_, g| g.page != old);
        }
    }

    /// The glyphs remembered (with ink or without; tests).
    #[cfg(test)]
    pub(crate) fn glyph_count(&self) -> usize {
        self.map.len()
    }

    /// The em sizes (1/64 pixel) of the glyphs remembered (tests).
    #[cfg(test)]
    pub(crate) fn sizes(&self) -> Vec<u32> {
        self.map.keys().map(|k| k.size).collect()
    }

    /// The subpixel steps of the glyphs remembered (tests).
    #[cfg(test)]
    pub(crate) fn steps(&self) -> Vec<u32> {
        self.map.keys().map(|k| k.step).collect()
    }

    /// The bytes the pages' texels take on the CPU (and again on the GPU once uploaded).
    pub(crate) fn bytes(&self) -> usize {
        self.pages.iter().map(|p| p.atlas.pixels().len()).sum()
    }
}
