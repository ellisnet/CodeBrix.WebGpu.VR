//! `DrawingSvgWarning` and `DrawingSvgWarningKind`: what a loaded document asked for that is not
//! drawn or not played as written (C# `DrawingSvgWarning(Kind, Message)`).
//!
//! THE KINDS CORRESPOND ONE TO ONE to the managed `DrawingSvgWarningKind` of the VR contract, by
//! NAME (a warning crosses the C interface as its kind's [`name`](DrawingSvgWarningKind::name)):
//! the kinds of the C# library the contract mirrors come first, in its order, then the kinds this
//! crate needs, which the managed enumeration has too (appended there in the same order).
//! [`DrawingSvgWarningKind::ALL`] lists them; the managed test suite checks that both lists hold
//! the same names. Kinds of the mirrored library that this crate never raises are kept so that
//! the two lists stay one: each one's text says why it is not raised here.

/// Why something in a document is not drawn or played as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DrawingSvgWarningKind {
    /// C#: a filter primitive is not evaluated. NOT RAISED here: every primitive usvg reads is
    /// drawn (svg/svg_filter.rs lists them); kept for the C# vocabulary.
    UnsupportedFilterPrimitive,
    /// C#: a Perlin-noise shader outside feTurbulence dropped. NOT RAISED here (feTurbulence is
    /// drawn; there is no other place a document can ask for that noise); kept for the C#
    /// vocabulary.
    TurbulenceDropped,
    /// C#: glyph-id text runs (not reached here: usvg lays out every run from its characters).
    GlyphIdTextRunUnsupported,
    /// C#: text on a path (not reached here: usvg lays out `<textPath>` itself).
    TextOnPathUnsupported,
    /// C#: text with no registered font. Here: the document has `<text>` and the load was given
    /// no font ([`DrawingSvgOptions::fonts`](crate::svg::DrawingSvgOptions::fonts)), so the text
    /// is not drawn.
    NoFontsRegistered,
    /// The document names a font family the supplied fonts do not have: that text is drawn in
    /// the application's family ([`DrawingSvgOptions::font_family`](crate::svg::DrawingSvgOptions::font_family),
    /// or the first supplied font's); there is never a system-font fallback.
    FontSubstituted,
    /// An animation targets an id that usvg cleared because the element sits inside content a
    /// `<use>` instances (or is the `<use>`d element itself): it cannot be animated. Give the
    /// `<use>` element an id of its own and animate that.
    AnimationTargetInsideUse,
    /// NOT RAISED by this crate: `<pattern>` fills and strokes are drawn (the tile rendered into a picture
    /// and repeated). Kept so the list stays the managed enumeration's, member for member.
    PatternNotDrawn,
    /// NOT RAISED by this crate: luminance masks are drawn by their luminance (the renderer's luminance
    /// mask composite). Kept so the list stays the managed enumeration's, member for member.
    LuminanceMaskApproximated,
    /// An image (encoded bytes or an external href): the crate decodes and fetches nothing; the
    /// application supplies the pixels, or the image is not drawn. An href that names a separate
    /// SVG document whose text was not supplied
    /// ([`DrawingSvgOptions::external_documents`](crate::svg::DrawingSvgOptions::external_documents))
    /// is reported here too, the message naming the href.
    ImageNeedsPixels,
    /// An image that is itself an SVG document is not drawn: a separate document that names a
    /// document it is itself drawn inside (a cycle), one nested deeper than
    /// [`MAX_EXTERNAL_DEPTH`](crate::svg::MAX_EXTERNAL_DEPTH), one past the
    /// [`MAX_EXTERNAL_PARSES`](crate::svg::MAX_EXTERNAL_PARSES) of a load, or one whose text could not
    /// be read; the message names the href. (A `data:` URL SVG picture and a supplied separate
    /// document are drawn as the nested document's vector content.)
    NestedSvgImageNotDrawn,
    /// An animation element or CSS animation is ignored (an event or other non-time begin, an
    /// attribute that cannot be overridden, values that do not parse, a script ...).
    AnimationIgnored,
    /// An animation is played in an approximated way (stated in the message).
    AnimationApproximated,
    /// CSS the animation reader does not use (other at-rules, selectors it cannot match).
    CssIgnored,
    /// `<script>` or an event attribute (`onclick` ...): scripts never run.
    ScriptIgnored,
    /// A filter primitive ATTRIBUTE is not honoured while the primitive is drawn: `kernelUnitLength`
    /// of feConvolveMatrix and the lighting primitives (the kernel and the surface normals step one
    /// pixel of the filter's raster, as in the C# library, which raises the same kind).
    FilterAttributeIgnored,
    /// A supplied font declares the same family, weight, width and slope as one supplied before
    /// it, and REPLACES it (the later font is the one text is drawn with; C#'s rule); the message
    /// names both by their position in [`DrawingSvgOptions::fonts`](crate::svg::DrawingSvgOptions::fonts).
    FontReplaced,
}

impl DrawingSvgWarningKind {
    /// Every kind, in the order of the managed enumeration.
    pub const ALL: [DrawingSvgWarningKind; 17] = [
        DrawingSvgWarningKind::UnsupportedFilterPrimitive,
        DrawingSvgWarningKind::TurbulenceDropped,
        DrawingSvgWarningKind::GlyphIdTextRunUnsupported,
        DrawingSvgWarningKind::TextOnPathUnsupported,
        DrawingSvgWarningKind::NoFontsRegistered,
        DrawingSvgWarningKind::AnimationIgnored,
        DrawingSvgWarningKind::AnimationApproximated,
        DrawingSvgWarningKind::CssIgnored,
        DrawingSvgWarningKind::ScriptIgnored,
        DrawingSvgWarningKind::FilterAttributeIgnored,
        DrawingSvgWarningKind::FontReplaced,
        DrawingSvgWarningKind::FontSubstituted,
        DrawingSvgWarningKind::AnimationTargetInsideUse,
        DrawingSvgWarningKind::PatternNotDrawn,
        DrawingSvgWarningKind::LuminanceMaskApproximated,
        DrawingSvgWarningKind::ImageNeedsPixels,
        DrawingSvgWarningKind::NestedSvgImageNotDrawn,
    ];

    /// The kind's name as it crosses the C interface: the managed enumeration's member name.
    pub fn name(self) -> &'static str {
        match self {
            DrawingSvgWarningKind::UnsupportedFilterPrimitive => "UnsupportedFilterPrimitive",
            DrawingSvgWarningKind::TurbulenceDropped => "TurbulenceDropped",
            DrawingSvgWarningKind::GlyphIdTextRunUnsupported => "GlyphIdTextRunUnsupported",
            DrawingSvgWarningKind::TextOnPathUnsupported => "TextOnPathUnsupported",
            DrawingSvgWarningKind::NoFontsRegistered => "NoFontsRegistered",
            DrawingSvgWarningKind::FontSubstituted => "FontSubstituted",
            DrawingSvgWarningKind::AnimationTargetInsideUse => "AnimationTargetInsideUse",
            DrawingSvgWarningKind::PatternNotDrawn => "PatternNotDrawn",
            DrawingSvgWarningKind::LuminanceMaskApproximated => "LuminanceMaskApproximated",
            DrawingSvgWarningKind::ImageNeedsPixels => "ImageNeedsPixels",
            DrawingSvgWarningKind::NestedSvgImageNotDrawn => "NestedSvgImageNotDrawn",
            DrawingSvgWarningKind::AnimationIgnored => "AnimationIgnored",
            DrawingSvgWarningKind::AnimationApproximated => "AnimationApproximated",
            DrawingSvgWarningKind::CssIgnored => "CssIgnored",
            DrawingSvgWarningKind::ScriptIgnored => "ScriptIgnored",
            DrawingSvgWarningKind::FilterAttributeIgnored => "FilterAttributeIgnored",
            DrawingSvgWarningKind::FontReplaced => "FontReplaced",
        }
    }
}

/// One warning: its kind and a sentence that says what was found and what happens to it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DrawingSvgWarning {
    /// The kind.
    pub kind: DrawingSvgWarningKind,
    /// What was found and what happens to it.
    pub message: String,
}

impl DrawingSvgWarning {
    /// A warning.
    pub fn new(kind: DrawingSvgWarningKind, message: impl Into<String>) -> DrawingSvgWarning {
        DrawingSvgWarning { kind, message: message.into() }
    }
}

/// A deduplicating list of warnings (crate-internal).
#[derive(Clone, Debug, Default)]
pub(crate) struct WarningList {
    pub(crate) items: Vec<DrawingSvgWarning>,
}

impl WarningList {
    pub(crate) fn add(&mut self, kind: DrawingSvgWarningKind, message: impl Into<String>) {
        let w = DrawingSvgWarning::new(kind, message);
        if !self.items.contains(&w) {
            self.items.push(w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_is_listed_once_and_crosses_by_its_own_name() {
        let names: Vec<&str> = DrawingSvgWarningKind::ALL.iter().map(|k| k.name()).collect();
        for (i, k) in DrawingSvgWarningKind::ALL.iter().enumerate() {
            assert_eq!(k.name(), format!("{k:?}"), "the name is the member's own");
            assert!(!names[..i].contains(&k.name()), "{k:?} is listed twice");
        }
    }
}
