using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>What an <see cref="OutlineCommand" /> does.</summary>
public enum OutlineCommandKind
{
    /// <summary>Starts a contour at <see cref="OutlineCommand.Point" />.</summary>
    MoveTo,

    /// <summary>A straight line to <see cref="OutlineCommand.Point" />.</summary>
    LineTo,

    /// <summary>A quadratic curve through <see cref="OutlineCommand.Control1" /> to <see cref="OutlineCommand.Point" />.</summary>
    QuadTo,

    /// <summary>A cubic curve through <see cref="OutlineCommand.Control1" /> and <see cref="OutlineCommand.Control2" /> to <see cref="OutlineCommand.Point" />.</summary>
    CurveTo,

    /// <summary>Closes the contour (a line back to its start, when it is not there).</summary>
    Close,
}

/// <summary>One drawing command of a <see cref="GlyphOutline" />, in font units (y up). A contour starts with MoveTo and ends with Close.</summary>
/// <param name="Kind">What the command does.</param>
/// <param name="Point">The end point (MoveTo, LineTo, QuadTo, CurveTo); zero for Close.</param>
/// <param name="Control1">The (first) control point of a curve; zero otherwise.</param>
/// <param name="Control2">The second control point of a cubic curve; zero otherwise.</param>
public readonly record struct OutlineCommand(OutlineCommandKind Kind, Vector2 Point, Vector2 Control1, Vector2 Control2)
{
    /// <summary>Starts a contour.</summary>
    /// <param name="x">x, font units.</param>
    /// <param name="y">y, font units (up).</param>
    /// <returns>The command.</returns>
    public static OutlineCommand MoveTo(float x, float y) => new OutlineCommand(OutlineCommandKind.MoveTo, new Vector2(x, y), Vector2.Zero, Vector2.Zero);

    /// <summary>A straight line.</summary>
    /// <param name="x">x, font units.</param>
    /// <param name="y">y, font units (up).</param>
    /// <returns>The command.</returns>
    public static OutlineCommand LineTo(float x, float y) => new OutlineCommand(OutlineCommandKind.LineTo, new Vector2(x, y), Vector2.Zero, Vector2.Zero);

    /// <summary>A quadratic curve.</summary>
    /// <param name="cx">The control point's x.</param>
    /// <param name="cy">The control point's y.</param>
    /// <param name="x">The end point's x.</param>
    /// <param name="y">The end point's y.</param>
    /// <returns>The command.</returns>
    public static OutlineCommand QuadTo(float cx, float cy, float x, float y) => new OutlineCommand(OutlineCommandKind.QuadTo, new Vector2(x, y), new Vector2(cx, cy), Vector2.Zero);

    /// <summary>A cubic curve.</summary>
    /// <param name="c0x">The first control point's x.</param>
    /// <param name="c0y">The first control point's y.</param>
    /// <param name="c1x">The second control point's x.</param>
    /// <param name="c1y">The second control point's y.</param>
    /// <param name="x">The end point's x.</param>
    /// <param name="y">The end point's y.</param>
    /// <returns>The command.</returns>
    public static OutlineCommand CurveTo(float c0x, float c0y, float c1x, float c1y, float x, float y) => new OutlineCommand(OutlineCommandKind.CurveTo, new Vector2(x, y), new Vector2(c0x, c0y), new Vector2(c1x, c1y));

    /// <summary>Closes the contour.</summary>
    /// <returns>The command.</returns>
    public static OutlineCommand Close() => new OutlineCommand(OutlineCommandKind.Close, Vector2.Zero, Vector2.Zero, Vector2.Zero);
}

/// <summary>The box around every point of an outline (control points included), font units, y up.</summary>
/// <param name="MinX">The smallest x.</param>
/// <param name="MinY">The smallest y (the lowest point).</param>
/// <param name="MaxX">The largest x.</param>
/// <param name="MaxY">The largest y (the highest point).</param>
public readonly record struct OutlineBounds(float MinX, float MinY, float MaxX, float MaxY);
