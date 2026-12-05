//! `DrawingSvgOptions`: how a document is loaded (the defaults are SVG's own: 96 DPI).

use std::sync::Arc;

use crate::svg::svg_external_documents::SvgExternalDocuments;

/// How a document is loaded. `Default` = 96 DPI, a 100 x 100 size for a document that states
/// none, no extra style sheet, no fonts (a document's `<text>` is then reported and not drawn).
#[derive(Clone, Debug, PartialEq)]
pub struct DrawingSvgOptions {
    /// Dots per inch for physical units (mm, in, pt).
    pub dpi: f32,
    /// The width used when the document states neither a width nor a viewBox.
    pub default_width: f32,
    /// The height used when the document states neither a height nor a viewBox.
    pub default_height: f32,
    /// A style sheet applied to the document before its own (static properties only).
    pub style_sheet: Option<String>,
    /// The fonts the document's `<text>` is laid out with: the BYTES of TrueType / OpenType
    /// files (or collections) the application supplies - handed over by the managed side, or
    /// embedded in the program. The crate never looks for a system font. With none, text is reported
    /// ([`NoFontsRegistered`](crate::svg::DrawingSvgWarningKind::NoFontsRegistered)) and not drawn.
    pub fonts: Vec<Arc<Vec<u8>>>,
    /// The family used for text that names no family, a generic family (serif, sans-serif,
    /// monospace, cursive, fantasy) or a family the supplied fonts do not have (reported as
    /// [`FontSubstituted`](crate::svg::DrawingSvgWarningKind::FontSubstituted)). None: the family of
    /// the first supplied font.
    pub font_family: Option<String>,
    /// The family name each supplied font is KNOWN BY instead of its own, by position in `fonts`
    /// (C#'s `RegisterFont(data, familyNameOverride)`): the document's `font-family` names it by
    /// that name. None, or no entry at that position: the font's own family name.
    pub font_families: Vec<Option<String>>,
    /// Draws `mix-blend-mode` (and `isolation`) as the document asks (default true). False ignores the property: every
    /// element blends normally - C#'s `DrawingSvgFeatures` without `MixBlendModes`, where the feature is opt-in.
    pub mix_blend_modes: bool,
    /// Keeps `vector-effect="non-scaling-stroke"` strokes at their width in drawing units (default true). False ignores
    /// the property: such strokes scale with everything else - C#'s `DrawingSvgFeatures` without `NonScalingStrokes`.
    pub non_scaling_strokes: bool,
    /// The separate SVG documents the document's `<image>` elements name by href (`<image
    /// href="badge.svg">`), as TEXTS (the crate reads no file): each is drawn as a `data:` URL SVG
    /// picture is, in the element's box, and its own `<image>` hrefs are looked up in its own
    /// links. An href nothing is supplied for is reported
    /// ([`ImageNeedsPixels`](crate::svg::DrawingSvgWarningKind::ImageNeedsPixels), naming it) and
    /// not drawn. Default: none. The managed side fills it from the files a document loaded from a
    /// file names (C# `DrawingSvg.Load(path)`, the mirrored library's rule).
    pub external_documents: SvgExternalDocuments,
}

impl Default for DrawingSvgOptions {
    fn default() -> DrawingSvgOptions {
        DrawingSvgOptions { dpi: 96.0, default_width: 100.0, default_height: 100.0, style_sheet: None, fonts: Vec::new(), font_family: None, font_families: Vec::new(), mix_blend_modes: true, non_scaling_strokes: true, external_documents: SvgExternalDocuments::default() }
    }
}

impl DrawingSvgOptions {
    /// The defaults with one font for the document's text (its bytes); the font's own family
    /// stands in for every family the document names.
    pub fn with_font(font: Arc<Vec<u8>>) -> DrawingSvgOptions {
        DrawingSvgOptions { fonts: vec![font], ..DrawingSvgOptions::default() }
    }
}
