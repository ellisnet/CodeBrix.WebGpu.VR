namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>How each line of a paragraph sits in the box's width.</summary>
public enum TextAlign
{
    /// <summary>Each line starts at the box's left edge (the default).</summary>
    Left,

    /// <summary>Each line ends at the box's right edge: moved right by the space left over.</summary>
    Right,

    /// <summary>Each line is centred: moved right by half the space left over.</summary>
    Center,
}

/// <summary>Why a paragraph line ends.</summary>
public enum LineEnd
{
    /// <summary>The text ends here.</summary>
    TextEnd,

    /// <summary>A <c>\n</c> in the text.</summary>
    LineBreak,

    /// <summary>Wrapped at a break opportunity (after spaces, or between clusters with <see cref="ParagraphOptions.BreakAnywhere" />).</summary>
    Wrapped,

    /// <summary>Wrapped INSIDE a word, as a last resort: the word alone is wider than the box.</summary>
    WordBroken,
}

/// <summary>How a paragraph is laid out (<see cref="Font.LayoutParagraph" />, <see cref="Font.FitParagraph" />).</summary>
public sealed class ParagraphOptions
{
    /// <summary>
    /// The box's width in pixels: lines wrap so that none is wider. <see cref="float.PositiveInfinity" /> (the default)
    /// wraps nothing (lines break at <c>\n</c> only, and are aligned within the widest line). Zero, a negative width or
    /// NaN is taken as 0: every line then holds one cluster (one character, or the characters a ligature or a mark joins).
    /// </summary>
    public float Width { get; set; } = float.PositiveInfinity;

    /// <summary>How each line sits in the width. Default <see cref="TextAlign.Left" />.</summary>
    public TextAlign Align { get; set; } = TextAlign.Left;

    /// <summary>Allow a break between ANY two clusters, not only after spaces: for scripts written without spaces (Chinese, Japanese, Thai). Default false.</summary>
    public bool BreakAnywhere { get; set; }

    /// <summary>At most this many lines; the rest of the text is cut (<see cref="Paragraph.Truncated" />). Default null (no limit).</summary>
    public int? MaxLines { get; set; }

    /// <summary>
    /// At most this height in pixels, from the box's top (Ascent above the first baseline) to the last line's descent:
    /// a line that would end below it is cut, with the rest of the text (<see cref="Paragraph.Truncated" />). Default
    /// null (no limit). NaN or a negative height is taken as 0.
    /// </summary>
    public float? MaxHeight { get; set; }

    /// <summary>How each line is shaped (kerning, letter spacing). Default <see cref="ShapingOptions" />'s defaults.</summary>
    public ShapingOptions Shaping { get; set; } = new ShapingOptions();

    /// <summary>A copy of these options (the shaping options copied too).</summary>
    /// <returns>The copy.</returns>
    public ParagraphOptions Clone() => new ParagraphOptions
    {
        Width = Width,
        Align = Align,
        BreakAnywhere = BreakAnywhere,
        MaxLines = MaxLines,
        MaxHeight = MaxHeight,
        Shaping = Shaping?.Clone() ?? new ShapingOptions(),
    };
}
