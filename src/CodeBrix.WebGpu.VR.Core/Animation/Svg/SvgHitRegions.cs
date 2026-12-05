using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Paths;

namespace CodeBrix.WebGpu.VR.Animation.Svg;

// What a hit test consults beyond a node's own geometry, as the native element tree reports it (the mirrored
// library's SvgSceneHitTestService rules): the node's clips and its mask, all in the node's OWN coordinates (a document
// point mapped through the inverse of the node's total transform), and its pointer-events.

/// <summary>The <c>pointer-events</c> property (the native element tree's values, SVG 1.1's names).</summary>
internal enum SvgPointerEvents : byte
{
    VisiblePainted = 0,
    VisibleFill = 1,
    VisibleStroke = 2,
    Visible = 3,
    Painted = 4,
    Fill = 5,
    Stroke = 6,
    All = 7,
    None = 8,
}

/// <summary>One clip: a point is inside when it is inside ANY of its shapes (no shapes: nothing is inside).</summary>
internal sealed class SvgHitClip
{
    /// <summary>A clip of shapes.</summary>
    /// <param name="shapes">The shapes (their union).</param>
    public SvgHitClip(IReadOnlyList<SvgHitClipShape> shapes) => Shapes = shapes ?? new SvgHitClipShape[0];

    /// <summary>The shapes.</summary>
    public IReadOnlyList<SvgHitClipShape> Shapes { get; }

    /// <summary>Whether a point (the clipped node's own coordinates) is inside.</summary>
    /// <param name="p">The point.</param>
    /// <returns>Whether it is inside.</returns>
    public bool Contains(PointF p)
    {
        foreach (SvgHitClipShape s in Shapes)
        {
            if (s.Contains(p)) { return true; }
        }
        return false;
    }

    /// <summary>Whether a point is inside every clip of a list.</summary>
    /// <param name="clips">The clips.</param>
    /// <param name="p">The point.</param>
    /// <returns>Whether every clip holds it.</returns>
    public static bool All(IReadOnlyList<SvgHitClip> clips, PointF p)
    {
        if (clips == null) { return true; }
        foreach (SvgHitClip c in clips)
        {
            if (!c.Contains(p)) { return false; }
        }
        return true;
    }
}

/// <summary>One shape of a clip: inside by its clip rule (the outline's fill rule), and inside every clip of its own.</summary>
internal sealed class SvgHitClipShape
{
    /// <summary>A clip shape.</summary>
    /// <param name="outline">The outline with the clip rule as its fill rule.</param>
    /// <param name="clips">Its own clips (all must hold).</param>
    public SvgHitClipShape(PathGeometry outline, IReadOnlyList<SvgHitClip> clips)
    {
        Outline = outline;
        Clips = clips ?? new SvgHitClip[0];
    }

    /// <summary>The outline.</summary>
    public PathGeometry Outline { get; }

    /// <summary>Its own clips.</summary>
    public IReadOnlyList<SvgHitClip> Clips { get; }

    /// <summary>Whether a point is inside.</summary>
    /// <param name="p">The point.</param>
    /// <returns>Whether it is inside.</returns>
    public bool Contains(PointF p) => Outline != null && Outline.Contains(p) && SvgHitClip.All(Clips, p);
}

/// <summary>
/// A mask as a hit test sees it: a point is inside when it lies in the mask's rectangle and hits the fill or the stroke
/// of something the mask's content paints (the content's pointer-events do not matter).
/// </summary>
internal sealed class SvgHitMask
{
    /// <summary>A mask.</summary>
    /// <param name="rectangle">The rectangle; <c>null</c> for an empty mask that hides everything.</param>
    /// <param name="shapes">The content's painted shapes.</param>
    public SvgHitMask(RectangleF? rectangle, IReadOnlyList<SvgHitShape> shapes)
    {
        Rectangle = rectangle;
        Shapes = shapes ?? new SvgHitShape[0];
    }

    /// <summary>The mask's rectangle (null: empty).</summary>
    public RectangleF? Rectangle { get; }

    /// <summary>The content's painted shapes.</summary>
    public IReadOnlyList<SvgHitShape> Shapes { get; }

    /// <summary>Whether a point (the masked node's own coordinates) is where the content paints.</summary>
    /// <param name="p">The point.</param>
    /// <returns>Whether it is.</returns>
    public bool Contains(PointF p)
    {
        if (Rectangle is not RectangleF r || p.X < r.Left || p.X >= r.Right || p.Y < r.Top || p.Y >= r.Bottom) { return false; }
        foreach (SvgHitShape s in Shapes)
        {
            if (s.Hits(p)) { return true; }
        }
        return false;
    }
}

/// <summary>One painted shape of a mask's content.</summary>
internal sealed class SvgHitShape
{
    /// <summary>A painted shape.</summary>
    /// <param name="outline">The outline with its fill rule.</param>
    /// <param name="fill">Its fill is painted.</param>
    /// <param name="stroke">Its stroke is painted.</param>
    /// <param name="strokeWidth">The stroke's width, the masked node's units.</param>
    public SvgHitShape(PathGeometry outline, bool fill, bool stroke, float strokeWidth)
    {
        Outline = outline;
        Fill = fill;
        Stroke = stroke;
        StrokeWidth = strokeWidth;
    }

    /// <summary>The outline.</summary>
    public PathGeometry Outline { get; }

    /// <summary>Its fill is painted.</summary>
    public bool Fill { get; }

    /// <summary>Its stroke is painted.</summary>
    public bool Stroke { get; }

    /// <summary>The stroke's width.</summary>
    public float StrokeWidth { get; }

    /// <summary>Whether a point hits the painted fill or stroke.</summary>
    /// <param name="p">The point.</param>
    /// <returns>Whether it hits.</returns>
    public bool Hits(PointF p)
        => Outline != null && ((Fill && Outline.Contains(p)) || (Stroke && StrokeWidth > 0f && Outline.DistanceToEdge(p) <= StrokeWidth / 2f));
}
