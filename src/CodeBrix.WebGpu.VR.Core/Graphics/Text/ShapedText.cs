using System;
using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>One shaped line (<see cref="Font.ShapeText" />): its glyphs in drawing order, its width, its direction and the characters the font lacks.</summary>
public sealed class ShapedText
{
    internal ShapedText(float size, ShapedGlyph[] glyphs, float width, bool rightToLeft, MissingCharacter[] missing)
    {
        Size = size;
        Glyphs = glyphs;
        Width = width;
        RightToLeft = rightToLeft;
        Missing = missing;
    }

    /// <summary>The em size it was shaped at, in pixels (0 for a size that is not a positive number).</summary>
    public float Size { get; }

    /// <summary>The glyphs, left to right.</summary>
    public IReadOnlyList<ShapedGlyph> Glyphs { get; }

    /// <summary>The line's advance width in pixels (where the pen ends).</summary>
    public float Width { get; }

    /// <summary>True when the line's first strong character belongs to a right-to-left script (Hebrew, Arabic...): the line was laid out right to left.</summary>
    public bool RightToLeft { get; }

    /// <summary>The characters the font lacks, in text order (each drawn as glyph 0, <c>.notdef</c>).</summary>
    public IReadOnlyList<MissingCharacter> Missing { get; }

    /// <summary>An empty result.</summary>
    /// <param name="size">The size.</param>
    /// <returns>The empty line.</returns>
    internal static ShapedText Empty(float size) => new ShapedText(size, Array.Empty<ShapedGlyph>(), 0f, false, Array.Empty<MissingCharacter>());
}
