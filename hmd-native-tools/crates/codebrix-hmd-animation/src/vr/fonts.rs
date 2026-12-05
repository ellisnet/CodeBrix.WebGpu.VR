//! [`FontSet`]: the fonts a drawing's text uses, as BYTES the application handed over - a
//! `Send + Sync` list that any thread can hold. The crate's [`FontRegistry`] (what shapes and the
//! layout engine take) belongs to one thread (it shares parsed faces through `Rc`), so each thread
//! that draws or measures makes its own registry from the set: [`FontSet::registry`] keeps one per
//! thread and set (the render thread's drawings share one; the command thread's measuring calls
//! share another), so a font file is parsed once per thread, not once per call.
//!
//! As everywhere in this crate: no system font, no fallback font; a character the fonts lack is
//! drawn as the chosen missing-character mode says and reported.

use std::cell::RefCell;
use std::sync::Arc;

use crate::text::{FontRegistry, FontVariation};

/// One registered font: its file's bytes, the family name it is known by when overridden, and
/// the variable-font axis values of the instance used.
#[derive(Clone, Debug, PartialEq)]
pub struct FontEntry {
    /// The bytes of the TrueType or OpenType file.
    pub bytes: Arc<Vec<u8>>,
    /// The family name to use instead of the font's own (trimmed), or none.
    pub family_override: Option<String>,
    /// Axis values of a variable font (empty: its default instance).
    pub variations: Vec<FontVariation>,
    /// The family name the font is known by (the override, else the font's own): what text asks for.
    pub family: String,
}

/// The fonts of a drawing (C# `FontRegistry` as it crosses): a cheap shared handle; adding a font
/// makes a new set (sets are values: a drawing keeps the set it was made with).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontSet {
    fonts: Arc<Vec<FontEntry>>,
}

/// How many (set, registry) pairs a thread keeps: a thread rarely uses more than a few sets.
const REGISTRIES_PER_THREAD: usize = 8;

thread_local! {
    static REGISTRIES: RefCell<Vec<(Arc<Vec<FontEntry>>, FontRegistry)>> = const { RefCell::new(Vec::new()) };
}

impl FontSet {
    /// An empty set (text cannot be drawn until a font is added).
    pub fn new() -> FontSet {
        FontSet::default()
    }

    /// The set with one more font; returns the family name the font is known by. The font is
    /// checked now (read once on this thread): the error says what is wrong with the bytes or
    /// the axis values.
    pub fn add(&mut self, bytes: Vec<u8>, family_override: Option<&str>, variations: &[FontVariation]) -> Result<String, String> {
        let probe = FontRegistry::new();
        let name = probe.register_font_with_variations(bytes.clone(), family_override, variations)?;
        let mut fonts = (*self.fonts).clone();
        fonts.push(FontEntry { bytes: Arc::new(bytes), family_override: family_override.map(str::to_string), variations: variations.to_vec(), family: name.clone() });
        self.fonts = Arc::new(fonts);
        Ok(name)
    }

    /// The fonts, in the order they were added (the first is the default family).
    pub fn fonts(&self) -> &[FontEntry] {
        &self.fonts
    }

    /// The first font known by `family` (compared without regard to case), if any.
    pub fn find(&self, family: &str) -> Option<&FontEntry> {
        self.fonts.iter().find(|f| f.family.eq_ignore_ascii_case(family))
    }

    /// Whether the set has no font.
    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty()
    }

    /// This thread's registry of these fonts (made at the first call on a thread, then kept).
    pub fn registry(&self) -> FontRegistry {
        REGISTRIES.with(|r| {
            let mut r = r.borrow_mut();
            if let Some(i) = r.iter().position(|(set, _)| Arc::ptr_eq(set, &self.fonts)) {
                let hit = r.remove(i);
                let registry = hit.1.clone();
                r.push(hit);
                return registry;
            }
            let registry = FontRegistry::new();
            for f in self.fonts.iter() {
                // Every entry was checked when it was added.
                let _ = registry.register_font_with_variations((*f.bytes).clone(), f.family_override.as_deref(), &f.variations);
            }
            if r.len() >= REGISTRIES_PER_THREAD {
                r.remove(0);
            }
            r.push((self.fonts.clone(), registry.clone()));
            registry
        })
    }
}
