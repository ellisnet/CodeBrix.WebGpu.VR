namespace CodeBrix.WebGpu.VR.Animation.Text;

/// <summary>
/// How text is turned into glyph outlines once a run has been shaped: the run is always shaped as
/// a whole for its advances (kerning, ligatures), and the mode decides where each cluster's GLYPHS
/// come from. <see cref="WholeParagraph"/> is the default (and what the WebPlatform renderer does);
/// <see cref="PerCluster"/> reproduces the text layout of earlier versions.
/// </summary>
public enum TextShapingMode
{
    /// <summary>
    /// Each run's part of a paragraph (a line, for a single-line text shape) is shaped ONCE, in the
    /// direction of its first strong character, and every cluster keeps the glyphs and positions
    /// that shaping gave it - through reveals, staggers, pieces and text along a path (the
    /// default). A base and its combining marks are one cluster, the marks placed on the base.
    /// Every glyph sits on the baseline the layout reports. A run whose first strong character is
    /// right to left (Hebrew, Arabic) is shaped right to left and its clusters are placed right to
    /// left within the line, while they stay in text order for breaking, revealing and counting. A
    /// run that MIXES directions is not reordered (there is no bidirectional reordering): it is
    /// shaped in the one direction of its first strong character.
    /// </summary>
    WholeParagraph = 0,

    /// <summary>
    /// Each cluster's characters are shaped again on their own and drawn at the pen position the
    /// whole run gave them - the text layout of earlier versions, kept bit for bit for output
    /// pinned with them. Forms that depend on neighbouring clusters are lost: a combining mark
    /// typed as a character of its own is a cluster of its own, drawn beside its base (and its
    /// measured width pulls the text after it left); a glyph taller than the font's ascender is
    /// drawn lower than the baseline; every run is placed left to right (a right-to-left run comes
    /// out scrambled).
    /// <para>
    /// In the VR library the native text engine draws this mode by the same rules (the earlier font stack's ordering
    /// of the run, its mapping of glyphs to clusters, its glyph widths and its line box), so a drawing that uses it
    /// crosses to the headset as it is. One registry cannot cross with it: one made with
    /// <see cref="FontRegistry.UseLegacyEmptyGlyphLayout"/>, whose empty glyphs' boxes depended on the order glyphs
    /// were looked up in the process - committing such a drawing throws an
    /// <see cref="System.InvalidOperationException"/> that says so.
    /// </para>
    /// </summary>
    PerCluster = 1,
}
