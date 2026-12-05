using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Animation.Models;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>
/// What a stroke set's strokes move with: a transform from the set's own coordinates into the
/// drawing shape's, evaluated every time the shape is drawn. A record names up to two anchors
/// (<see cref="BrushStrokeRecord.FirstAnchor"/>, <see cref="BrushStrokeRecord.SecondAnchor"/>) and
/// blends between them (<see cref="BrushStrokeRecord.AnchorBlend"/>: the two matrices mixed
/// coefficient by coefficient, as skinning does). An anchor index the shape has no anchor for is the
/// identity; a shape with no anchors draws every stroke in the set's coordinates.
/// </summary>
public sealed class StrokeAnchor
{
    private StrokeAnchor(StrokeAnchorKind kind, DrawingTransform transform, DrawingElement element)
    {
        Kind = kind;
        Transform = transform;
        Element = element;
    }

    /// <summary>A fixed transform (the identity leaves the strokes where the set put them).</summary>
    /// <param name="transform">The transform.</param>
    /// <returns>The anchor.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="transform"/> is null.</exception>
    public static StrokeAnchor Fixed(DrawingTransform transform)
        => new StrokeAnchor(StrokeAnchorKind.Fixed, transform ?? throw new ArgumentNullException(nameof(transform)), null);

    /// <summary>
    /// The CURRENT transform of an element - its own <see cref="DrawingElement.Transform"/> when the
    /// shape is drawn (at the session's time its bindings have set it): strokes placed in that
    /// element's own coordinates move as its children would. Put the stroke shape at the same level as
    /// the element (the same layer, or the same group) so that their parents agree. Only the element's
    /// own transform is followed, not its parents' nor changes of its geometry; the element is
    /// followed whether it is drawn or not (give it opacity 0 to show only the strokes).
    /// </summary>
    /// <param name="element">The element.</param>
    /// <returns>The anchor.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="element"/> is null.</exception>
    public static StrokeAnchor FollowElement(DrawingElement element)
        => new StrokeAnchor(StrokeAnchorKind.FollowElement, null, element ?? throw new ArgumentNullException(nameof(element)));

    /// <summary>What the anchor follows.</summary>
    public StrokeAnchorKind Kind { get; }

    /// <summary>A fixed anchor's transform (<c>null</c> for a followed element).</summary>
    public DrawingTransform Transform { get; }

    /// <summary>A followed element (<c>null</c> for a fixed anchor).</summary>
    public DrawingElement Element { get; }

    //The anchor's matrix now: a fixed transform's, or the followed element's own transform
    internal Matrix3x2 Resolve()
        => Kind == StrokeAnchorKind.Fixed ? Transform.ToMatrix() : Element.Transform.ToMatrix();

    //The same, with a followed element read as the identity (for areas and bounds that do not move)
    internal Matrix3x2 ResolveFixed() => Kind == StrokeAnchorKind.Fixed ? Transform.ToMatrix() : Matrix3x2.Identity;
}
