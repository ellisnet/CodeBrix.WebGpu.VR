namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>How a line of text is shaped (<see cref="Font.ShapeText" />, <see cref="Font.MeasureText" /> and paragraphs).</summary>
public sealed class ShapingOptions
{
    /// <summary>The font's kerning (its <c>kern</c> feature and GPOS pair adjustments). Default true.</summary>
    public bool Kerning { get; set; } = true;

    /// <summary>
    /// Extra space added after every cluster (a character, or the characters a ligature or a mark joins), in pixels;
    /// negative tightens. Default 0. A value that is not a finite number is taken as 0.
    /// </summary>
    public float LetterSpacing { get; set; }

    /// <summary>A copy of these options.</summary>
    /// <returns>The copy.</returns>
    public ShapingOptions Clone() => new ShapingOptions { Kerning = Kerning, LetterSpacing = LetterSpacing };
}
