using System;
using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>One glyph of a paragraph, with its exact place.</summary>
/// <param name="GlyphId">The glyph in the font (0 = <c>.notdef</c>, what a character the font lacks becomes).</param>
/// <param name="X">The glyph's origin (pen position plus the glyph's own offset), pixels right of the box's left edge, alignment included. Unrounded.</param>
/// <param name="Y">The glyph's origin, pixels DOWN from the first line's baseline (its line's baseline plus the glyph's own offset; marks above a letter are higher). Unrounded.</param>
/// <param name="Advance">How far the glyph moves the pen, pixels.</param>
/// <param name="TextIndex">The UTF-16 index in the whole text of the cluster it belongs to.</param>
/// <param name="Line">The line it is on (0 = the first).</param>
/// <param name="IsMissing">True for glyph 0 of a character the font lacks.</param>
public readonly record struct ParagraphGlyph(int GlyphId, float X, float Y, float Advance, int TextIndex, int Line, bool IsMissing);

/// <summary>One line of a paragraph.</summary>
/// <param name="TextStart">The line's first UTF-16 index in the whole text.</param>
/// <param name="TextEnd">One past its last laid-out index: spaces at the end of the line, a <c>\r</c> and the <c>\n</c> are not part of it.</param>
/// <param name="NextStart">Where the next line's text starts (after the spaces and the <c>\n</c> that ended this one).</param>
/// <param name="Width">Its advance width in pixels, without the spaces at its end (they never count towards a line's width or its alignment).</param>
/// <param name="X">How far alignment moved it right: 0 for Left, the space left over for Right, half of it for Center (never negative: a line wider than the box starts at the left edge).</param>
/// <param name="Baseline">Its baseline, pixels DOWN from the first line's (<c>line * LineHeight</c>; unrounded).</param>
/// <param name="FirstGlyph">Its first glyph in <see cref="Paragraph.Glyphs" />.</param>
/// <param name="GlyphCount">How many glyphs it has.</param>
/// <param name="RightToLeft">True when the line was laid out right to left.</param>
/// <param name="End">Why it ends.</param>
public readonly record struct ParagraphLine(int TextStart, int TextEnd, int NextStart, float Width, float X, float Baseline, int FirstGlyph, int GlyphCount, bool RightToLeft, LineEnd End);

/// <summary>
/// A laid-out paragraph (<see cref="Font.LayoutParagraph" />): every glyph with its exact place, the lines, the sizes,
/// and what was cut. Positions are from the paragraph's ORIGIN: x from the box's LEFT EDGE, y DOWN from the FIRST
/// LINE'S BASELINE. The box's top is <see cref="Ascent" /> above the origin: to put the box's top-left corner at
/// (left, top), draw at origin (left, top + Ascent).
/// </summary>
public sealed class Paragraph
{
    /// <summary>A line may be this much wider than the box (pixels) and still count as fitting: float noise.</summary>
    internal const float WidthTolerance = 1.0e-3f;

    internal Paragraph(float size, float boxWidth, TextAlign align, ParagraphGlyph[] glyphs, ParagraphLine[] lines, float contentWidth, float height, float ascent, float descent, float lineHeight, bool truncated, int textEnd, MissingCharacter[] missing)
    {
        Size = size;
        BoxWidth = boxWidth;
        Align = align;
        Glyphs = glyphs;
        Lines = lines;
        ContentWidth = contentWidth;
        Height = height;
        Ascent = ascent;
        Descent = descent;
        LineHeight = lineHeight;
        Truncated = truncated;
        TextEnd = textEnd;
        Missing = missing;
    }

    /// <summary>The em size, pixels (0 for a size that was not a positive number: an empty paragraph).</summary>
    public float Size { get; }

    /// <summary>The box width it was laid out in (0 for a width that was not a positive number; <see cref="float.PositiveInfinity" /> when nothing wraps).</summary>
    public float BoxWidth { get; }

    /// <summary>The alignment it was laid out with.</summary>
    public TextAlign Align { get; }

    /// <summary>The glyphs, line after line, left to right within a line.</summary>
    public IReadOnlyList<ParagraphGlyph> Glyphs { get; }

    /// <summary>The lines laid out (at least one, unless a line or height limit allowed none).</summary>
    public IReadOnlyList<ParagraphLine> Lines { get; }

    /// <summary>The widest line's width (without the spaces at line ends).</summary>
    public float ContentWidth { get; }

    /// <summary>From the box's top to the last line's descent: <c>Ascent + Descent + (lines - 1) * LineHeight</c>; 0 when no line was laid out.</summary>
    public float Height { get; }

    /// <summary>The font's ascent above each baseline.</summary>
    public float Ascent { get; }

    /// <summary>The font's descent below each baseline (positive).</summary>
    public float Descent { get; }

    /// <summary>The distance from one baseline to the next.</summary>
    public float LineHeight { get; }

    /// <summary>True when text was CUT by <see cref="ParagraphOptions.MaxLines" /> or <see cref="ParagraphOptions.MaxHeight" />: the lines laid out end before the text does.</summary>
    public bool Truncated { get; }

    /// <summary>One past the last UTF-16 index of text laid out: the text's length unless it was truncated (then the last line's TextEnd: where an ellipsis would go).</summary>
    public int TextEnd { get; }

    /// <summary>The characters the font lacks in the lines laid out, in text order, UTF-16 indices in the whole text (each drawn as the font's <c>.notdef</c> glyph).</summary>
    public IReadOnlyList<MissingCharacter> Missing { get; }

    /// <summary>The text it was laid out from (a text texture lays it out again natively, identically).</summary>
    internal string SourceText { get; set; }

    /// <summary>The options it was laid out with (null: the defaults).</summary>
    internal ParagraphOptions SourceOptions { get; set; }

    /// <summary>True when any character was missing from the font.</summary>
    public bool HasMissingCharacters => Missing.Count > 0;

    /// <summary>True when the WHOLE text fits the box: nothing was cut, no word had to be broken inside itself, and no line is wider than the box (a single cluster wider than the box makes one).</summary>
    /// <returns>True when it fits.</returns>
    public bool Fits()
    {
        if (Truncated) return false;
        float limit = BoxWidth + WidthTolerance;
        foreach (ParagraphLine line in Lines)
        {
            if (line.End == LineEnd.WordBroken || line.Width > limit) return false;
        }

        return true;
    }

    /// <summary>The glyphs of one line (empty for a line that does not exist).</summary>
    /// <param name="line">The line.</param>
    /// <returns>Its glyphs.</returns>
    public ReadOnlySpan<ParagraphGlyph> LineGlyphs(int line)
    {
        if (line < 0 || line >= Lines.Count) return ReadOnlySpan<ParagraphGlyph>.Empty;
        ParagraphLine l = Lines[line];
        return ((ParagraphGlyph[])Glyphs).AsSpan(l.FirstGlyph, l.GlyphCount);
    }

    /// <summary>An empty paragraph (a size that cannot be laid out).</summary>
    /// <returns>The paragraph.</returns>
    internal static Paragraph Empty() => new Paragraph(0f, 0f, TextAlign.Left, Array.Empty<ParagraphGlyph>(), Array.Empty<ParagraphLine>(), 0f, 0f, 0f, 0f, 0f, false, 0, Array.Empty<MissingCharacter>());
}

/// <summary>The largest size at which a text fits, and the paragraph laid out at it (<see cref="Font.FitParagraph" />).</summary>
/// <param name="Size">The size chosen, pixels (a multiple of 1/64 pixel).</param>
/// <param name="Fits">True when the whole text fits at that size (<see cref="Paragraph.Fits" />); false when it does not fit even at the minimum size (then Size is the minimum and the paragraph is cut or has broken words).</param>
/// <param name="Paragraph">The paragraph laid out at Size.</param>
public sealed record ParagraphFit(float Size, bool Fits, Paragraph Paragraph);
