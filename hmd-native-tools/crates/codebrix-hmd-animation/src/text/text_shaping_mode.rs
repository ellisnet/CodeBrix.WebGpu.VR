//! `TextShapingMode`: where a cluster's glyphs come from once a run has been shaped (C#
//! `TextShapingMode`).

/// How text is turned into glyphs once a run has been shaped (C# `TextShapingMode`, the same
/// members and values). [`WholeParagraph`](TextShapingMode::WholeParagraph) is the default and
/// what every function without a shaping argument does;
/// [`PerCluster`](TextShapingMode::PerCluster) reproduces the text layout of CodeBrix.Imaging.Drawing's
/// earlier versions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum TextShapingMode {
    /// Each run's part of a paragraph (a line, for a single-line text shape) is shaped ONCE, in
    /// the direction of its first strong character, and every cluster keeps the glyphs and
    /// positions that shaping gave it (the default). A base and its combining marks are one
    /// cluster, the marks placed on the base; every glyph sits on the baseline.
    #[default]
    WholeParagraph = 0,
    /// Each cluster's characters are laid out again on their own and drawn at the pen position
    /// the whole run gave them - the text layout of earlier versions. Clusters and their widths
    /// follow the earlier font stack's mapping of glyphs to characters: a combining mark typed as
    /// a character of its own after a base the font has no single glyph for is a cluster of its
    /// own, drawn beside its base, and its width (its ink's right edge, often negative) pulls the
    /// text after it left; a glyph taller than the font's ascender is drawn lower than the
    /// baseline by its excess; runs are placed left to right, so a right-to-left stretch comes out
    /// scrambled. A single line that is neither tracked nor drawing its missing characters in a
    /// mode of its own is laid out as one line (marks on their bases; the whole line lower when one
    /// glyph is taller than the ascender). The exact rules are those of the earlier font stack:
    /// see the crate's text module.
    PerCluster = 1,
}
