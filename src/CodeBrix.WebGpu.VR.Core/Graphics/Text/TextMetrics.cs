using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>
/// The size of a text at an em size, in pixels (<see cref="Font.MeasureText" />).
/// Lines break at <c>\n</c> (a <c>\r</c> before it is dropped); each line is shaped on its own.
/// </summary>
public sealed class TextMetrics
{
    internal TextMetrics(float size, float width, float height, float ascent, float descent, float lineGap, float lineHeight, float[] lineWidths)
    {
        Size = size;
        Width = width;
        Height = height;
        Ascent = ascent;
        Descent = descent;
        LineGap = lineGap;
        LineHeight = lineHeight;
        LineWidths = lineWidths;
    }

    /// <summary>The em size, in pixels.</summary>
    public float Size { get; }

    /// <summary>The widest line's advance width (the pen's advance, not the ink: a trailing space counts, an overhang does not).</summary>
    public float Width { get; }

    /// <summary>From the top of the first line (its ascent) to the bottom of the last (its descent): <c>Ascent + Descent + (LineCount - 1) * LineHeight</c>.</summary>
    public float Height { get; }

    /// <summary>The font's ascent above each baseline.</summary>
    public float Ascent { get; }

    /// <summary>The font's descent below each baseline (a positive number).</summary>
    public float Descent { get; }

    /// <summary>The font's extra gap between lines.</summary>
    public float LineGap { get; }

    /// <summary>The distance from one baseline to the next.</summary>
    public float LineHeight { get; }

    /// <summary>How many lines the text has (1 for a text without a line break, also for an empty one).</summary>
    public int LineCount => LineWidths.Count;

    /// <summary>Each line's advance width, first line first.</summary>
    public IReadOnlyList<float> LineWidths { get; }
}
