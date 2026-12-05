//! The glyph atlas's rectangle packer (internal): SHELVES - rows of the atlas, each as tall as the
//! first glyph that opened it - filled from the left; a glyph goes on the shelf that wastes the
//! least height, or on a new shelf below the last. Packing never moves a placed rectangle, so the
//! atlas can grow (taller, then wider) and keep every glyph where it was.

/// One shelf: its top, its height and how far it is filled from the left.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shelf {
    y: u32,
    height: u32,
    used: u32,
}

/// The shelves of an atlas of `width` x `height` texels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShelfPacker {
    width: u32,
    height: u32,
    shelves: Vec<Shelf>,
}

impl ShelfPacker {
    /// An empty atlas of that size.
    pub(crate) fn new(width: u32, height: u32) -> ShelfPacker {
        ShelfPacker { width, height, shelves: Vec::new() }
    }

    /// The atlas's size.
    #[cfg(test)]
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Places a `width` x `height` rectangle (the caller adds the padding); its top-left corner,
    /// or None when it does not fit at the present size.
    pub(crate) fn place(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width > self.width || height > self.height {
            return None;
        }
        // The shelf that fits and wastes the least height; a shelf much taller than the glyph is
        // passed over (within half again its height), so that small glyphs do not fill tall rows.
        let best = self
            .shelves
            .iter()
            .enumerate()
            .filter(|(_, s)| s.height >= height && s.height <= height + height / 2 + 2 && s.used + width <= self.width)
            .min_by_key(|(_, s)| s.height - height)
            .map(|(i, _)| i);
        if let Some(i) = best {
            let shelf = &mut self.shelves[i];
            let at = (shelf.used, shelf.y);
            shelf.used += width;
            return Some(at);
        }
        let top = self.shelves.last().map(|s| s.y + s.height).unwrap_or(0);
        if top + height > self.height {
            // Room left on a taller shelf is better than none.
            let fallback = self.shelves.iter().enumerate().filter(|(_, s)| s.height >= height && s.used + width <= self.width).min_by_key(|(_, s)| s.height - height).map(|(i, _)| i)?;
            let shelf = &mut self.shelves[fallback];
            let at = (shelf.used, shelf.y);
            shelf.used += width;
            return Some(at);
        }
        self.shelves.push(Shelf { y: top, height, used: width });
        Some((0, top))
    }

    /// Grows the atlas to a new size (never smaller): placed rectangles stay where they are.
    pub(crate) fn grow(&mut self, width: u32, height: u32) {
        self.width = self.width.max(width);
        self.height = self.height.max(height);
    }

    /// Forgets every placed rectangle.
    pub(crate) fn clear(&mut self) {
        self.shelves.clear();
    }
}
