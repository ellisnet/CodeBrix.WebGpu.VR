using System;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// How a session's shapes are PAINTED when it is rendered (<see cref="SessionRenderOptions.Paint"/>):
/// as authored, as a line drawing, or in flat colours. The scene is NOT changed: the same session
/// can be drawn differently each frame, or twice in one frame (one side of a
/// <see cref="SessionWipe"/> each). One look per render.
/// <para>
/// What each look does to each kind of drawing:
/// </para>
/// <list type="bullet">
///   <item>A FILLED shape (circles, ellipses, rectangles, polylines and paths filled, brushstrokes,
///   text): <see cref="SessionPaintKind.Line"/> draws its outline in the line style, the fill left
///   out or filled with the paper colour; <see cref="SessionPaintKind.Flat"/> fills it with one
///   solid colour from its own fill (a gradient's average).</item>
///   <item>An OUTLINED shape (outlines, lines, arrows, freehand strokes, a path's stroke): Line
///   draws the same path in the line style; Flat draws it as authored.</item>
///   <item>TEXT: Line draws outlined letters (each glyph's outline); Flat draws it in its fill's
///   colour.</item>
///   <item>A PICTURE or SPRITE: Line leaves it out; Flat fills its rectangle with the average colour
///   of the part it shows.</item>
///   <item>NOISE (<c>NoiseShape</c>): Line leaves it out; Flat fills its rectangle with the average
///   of its colour ramp.</item>
///   <item>An OWNERSHIP map (<c>OwnershipShape</c>): Line leaves it out; Flat fills it with the
///   average of its owners' colours, weighted by the pixels each owns.</item>
///   <item>PARTICLES: Line leaves them out; Flat draws them as authored (already solid colours).</item>
///   <item>An SVG DOCUMENT (an SVG element): Line paints its fills in the paper colour with their
///   outlines in the line style, its strokes in the line style, its text as outlined glyphs, and
///   leaves its images out; Flat paints its fills in their representative colours and its images as
///   their average; its mask content keeps its coverage.</item>
///   <item>Other shapes (custom shapes): drawn as authored in every look.</item>
/// </list>
/// <para>
/// A gradient's representative colour is its average over its length (the stops' colours and
/// alphas, straight between them, held at the ends; alpha-weighted colour, mean alpha); a
/// picture's is the average of its pixels. MASKS keep their coverage in every look: the content
/// of a mask (a path, a matte layer, a plane) is never repainted, so a masked element keeps its
/// shape. A shape's opacity (and its fill's alpha) is kept: a faded shape gives a faded line. The
/// background fill, the background image and the overlays are never repainted.
/// </para>
/// </summary>
public sealed class SessionPaint
{
    /// <summary>Every shape as it was authored (the default).</summary>
    public static readonly SessionPaint AsAuthored = new SessionPaint(SessionPaintKind.AsAuthored, null);

    /// <summary>Every shape one solid colour taken from its own fill; outlines as authored.</summary>
    public static readonly SessionPaint Flat = new SessionPaint(SessionPaintKind.Flat, null);

    private SessionPaint(SessionPaintKind kind, LinePaint linePaint)
    {
        Kind = kind;
        LinePaint = linePaint;
    }

    /// <summary>A line drawing: every shape as an outline in one stroke style and colour.</summary>
    /// <param name="linePaint">The stroke, colour and paper of the lines.</param>
    /// <returns>The look.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="linePaint"/> is null.</exception>
    public static SessionPaint Line(LinePaint linePaint)
        => new SessionPaint(SessionPaintKind.Line, linePaint ?? throw new ArgumentNullException(nameof(linePaint)));

    /// <summary>The kind of look.</summary>
    public SessionPaintKind Kind { get; }

    /// <summary>The line drawing's stroke, colour and paper (<see cref="SessionPaintKind.Line"/>); <c>null</c> for the other kinds.</summary>
    public LinePaint LinePaint { get; }
}
