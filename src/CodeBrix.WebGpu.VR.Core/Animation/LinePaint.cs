using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Paths;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// The line drawing of <see cref="SessionPaint.Line(LinePaint)"/>: the stroke every shape is
/// outlined with, its colour, and what becomes of the fills. The stroke style may be fixed-width
/// (<see cref="StrokeWidthMode.Fixed"/>: the same line weight everywhere in the drawing's units,
/// whatever the elements' scaling; <see cref="StrokeWidthMode.OutputPixels"/>: in output pixels)
/// or scale with each element (the default of a stroke style: a shape drawn twice as large gets a
/// line twice as wide; for text the element is the text shape or block). Immutable.
/// </summary>
public sealed class LinePaint
{
    /// <summary>
    /// Lines in a stroke style and a colour; the fills left out, or filled with
    /// <paramref name="fill"/>.
    /// </summary>
    /// <param name="stroke">The stroke every outline is drawn with (width, caps, joins, dashes, width mode).</param>
    /// <param name="color">The colour of the lines (its alpha multiplies each shape's own alpha).</param>
    /// <param name="fill">The one colour every filled shape is filled with under its outline (paper white, for a drawing on paper where nearer shapes hide the lines behind them); or <c>null</c> (the default) to leave the fills out - a drawing of lines alone.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="stroke"/> is null.</exception>
    public LinePaint(PathStrokeStyle stroke, Color color, Color? fill = null)
    {
        Stroke = stroke ?? throw new ArgumentNullException(nameof(stroke));
        Color = color;
        Fill = fill;
    }

    /// <summary>The stroke every outline is drawn with.</summary>
    public PathStrokeStyle Stroke { get; }

    /// <summary>The colour of the lines; its alpha multiplies each shape's own alpha.</summary>
    public Color Color { get; }

    /// <summary>The colour filled shapes are filled with under their outlines; or <c>null</c> to leave the fills out.</summary>
    public Color? Fill { get; }

    /// <summary>The same lines with every fill replaced by one flat colour.</summary>
    /// <param name="fill">The paper colour.</param>
    /// <returns>A new line paint.</returns>
    public LinePaint WithFill(Color fill) => new LinePaint(Stroke, Color, fill);
}
