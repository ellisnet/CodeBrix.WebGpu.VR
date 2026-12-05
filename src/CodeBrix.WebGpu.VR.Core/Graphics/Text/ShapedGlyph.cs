namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>One glyph of a shaped line (<see cref="ShapedText" />), in drawing order (left to right, also on a right-to-left line).</summary>
/// <param name="GlyphId">The glyph in the font (0 is <c>.notdef</c>, what a character the font lacks becomes).</param>
/// <param name="X">Where the glyph's origin is, in pixels to the right of the line's start (the pen position plus the glyph's own offset).</param>
/// <param name="Y">The glyph's offset in pixels DOWN from the baseline (marks placed above a letter have a negative value; most glyphs 0).</param>
/// <param name="Advance">How far this glyph moves the pen, in pixels (letter spacing included on the last glyph of a cluster).</param>
/// <param name="TextIndex">The UTF-16 index in the text of the cluster the glyph belongs to.</param>
/// <param name="IsMissing">True for glyph 0 of a character the font lacks.</param>
public readonly record struct ShapedGlyph(int GlyphId, float X, float Y, float Advance, int TextIndex, bool IsMissing);
