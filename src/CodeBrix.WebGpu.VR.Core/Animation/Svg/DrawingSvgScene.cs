using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>
/// The structure behind a loaded document: which element ended up where, what each one links to, and what sits
/// under a point - the tree the mirrored library's scene compiler makes, built natively by its rules. A node's
/// <see cref="DrawingSvgNode.DocumentBounds"/> is in the document's coordinate space (<see cref="DrawingSvg.Bounds"/>),
/// so it can be turned straight into a hit box, a link region or a tooltip region over the drawn picture. Read-only.
/// </summary>
public sealed class DrawingSvgScene
{
    private readonly List<DrawingSvgNode> _order = new List<DrawingSvgNode>();

    /// <summary>A scene over a root node (its tree complete).</summary>
    /// <param name="root">The root.</param>
    internal DrawingSvgScene(DrawingSvgNode root)
    {
        Root = root ?? throw new ArgumentNullException(nameof(root));
        var stack = new Stack<DrawingSvgNode>();
        stack.Push(root);
        while (stack.Count > 0)
        {
            DrawingSvgNode node = stack.Pop();
            _order.Add(node);
            for (int i = node.Children.Count - 1; i >= 0; i--) { stack.Push(node.Children[i]); }
        }
    }

    /// <summary>The root of the scene.</summary>
    public DrawingSvgNode Root { get; }

    /// <summary>Every node, depth first in document order.</summary>
    /// <returns>The nodes.</returns>
    public IEnumerable<DrawingSvgNode> Traverse() => _order;

    /// <summary>Finds the first node with an id.</summary>
    /// <param name="id">The id.</param>
    /// <param name="node">The node, or null.</param>
    /// <returns>Whether one was found.</returns>
    public bool TryGetNodeById(string id, out DrawingSvgNode node)
    {
        foreach (DrawingSvgNode candidate in _order)
        {
            if (candidate.Id != null && String.Equals(candidate.Id, id, StringComparison.Ordinal))
            {
                node = candidate;
                return true;
            }
        }
        node = null;
        return false;
    }

    /// <summary>
    /// Finds every node whose geometry contains a point, in the document's coordinate space (the mirrored library's
    /// rule and order: a node's children before the node, in document order). A path or shape is hit inside its fill
    /// (by its fill rule) or within half its stroke's width of its outline, exactly; a text or an image inside its
    /// box; containers never by themselves - each as its <c>pointer-events</c> allows (by default only what is
    /// painted and visible). Nodes that are not renderable are not hit; a subtree that is not displayed, whose box
    /// does not hold the point, whose <c>clip-path</c> (or an image's viewport) leaves the point outside, or whose
    /// <c>mask</c> paints nothing there, is not entered.
    /// </summary>
    /// <param name="point">The point, document coordinates.</param>
    /// <returns>The nodes under the point.</returns>
    public IEnumerable<DrawingSvgNode> HitTest(DrawingPoint point)
    {
        var hits = new List<DrawingSvgNode>();
        Collect(Root, point, hits);
        return hits;
    }

    /// <summary>
    /// Finds every renderable node whose document bounds intersect a rectangle, in the document's coordinate space
    /// (a node's children before the node, in document order).
    /// </summary>
    /// <param name="rect">The rectangle, document coordinates.</param>
    /// <returns>The nodes the rectangle touches.</returns>
    public IEnumerable<DrawingSvgNode> HitTest(DrawingRect rect)
    {
        var hits = new List<DrawingSvgNode>();
        Collect(Root, rect, hits);
        return hits;
    }

    /// <summary>Finds the topmost node under a point - what a click at that position would land on.</summary>
    /// <param name="point">The point, document coordinates.</param>
    /// <returns>The topmost node under the point; or <c>null</c> when nothing is there.</returns>
    public DrawingSvgNode HitTestTopmost(DrawingPoint point) => Topmost(Root, point);

    private static bool Contains(DrawingRect r, DrawingPoint p) => r.Width > 0 && r.Height > 0 && p.X >= r.Left && p.X < r.Right && p.Y >= r.Top && p.Y < r.Bottom;

    private static bool CanEnter(DrawingSvgNode node, DrawingPoint point) => node.IsDisplayed && CanHit(node, point);

    // The point may reach the node or anything under it: inside its document box, then - mapped into the node's own
    //  coordinates - inside every clip and where its mask paints (the mirrored library's CanHitTestPoint)
    private static bool CanHit(DrawingSvgNode node, DrawingPoint point)
    {
        if (!Contains(node.DocumentBounds, point)) { return false; }
        if (node.Clips.Count == 0 && node.Mask == null) { return true; }
        if (!Local(node, point, out PointF local)) { return false; }
        return SvgHitClip.All(node.Clips, local) && (node.Mask == null || node.Mask.Contains(local));
    }

    private static bool Local(DrawingSvgNode node, DrawingPoint point, out PointF local)
    {
        if (!Matrix3x2.Invert(node.TotalTransform, out Matrix3x2 inverse))
        {
            local = default;
            return false;
        }
        Vector2 v = Vector2.Transform(new Vector2(point.X, point.Y), inverse);
        local = new PointF(v.X, v.Y);
        return true;
    }

    private static void Collect(DrawingSvgNode node, DrawingPoint point, List<DrawingSvgNode> hits)
    {
        if (!CanEnter(node, point)) { return; }
        foreach (DrawingSvgNode child in node.Children) { Collect(child, point, hits); }
        if (HitsPainted(node, point)) { hits.Add(node); }
    }

    private static void Collect(DrawingSvgNode node, DrawingRect rect, List<DrawingSvgNode> hits)
    {
        foreach (DrawingSvgNode child in node.Children) { Collect(child, rect, hits); }
        DrawingRect b = node.DocumentBounds;
        if (node.IsRenderable && b.Width > 0 && b.Height > 0 && b.Left < rect.Right && b.Right > rect.Left && b.Top < rect.Bottom && b.Bottom > rect.Top)
        {
            hits.Add(node);
        }
    }

    private static DrawingSvgNode Topmost(DrawingSvgNode node, DrawingPoint point)
    {
        if (!CanEnter(node, point)) { return null; }
        for (int i = node.Children.Count - 1; i >= 0; i--)
        {
            DrawingSvgNode hit = Topmost(node.Children[i], point);
            if (hit != null) { return hit; }
        }
        return HitsPainted(node, point) ? node : null;
    }

    // The node itself is hit at the point, by its pointer-events: its fill area or its stroke area (exactly, for an
    //  outline; its box for a text or an image), painted or not, visible or not, as the value asks
    private static bool HitsPainted(DrawingSvgNode node, DrawingPoint point)
    {
        if (!node.IsRenderable || !CanHit(node, point)) { return false; }
        bool needsVisible, fillArea, strokeArea, paintedOnly;
        switch (node.PointerEvents)
        {
            case SvgPointerEvents.None: return false;
            case SvgPointerEvents.VisibleFill: (needsVisible, fillArea, strokeArea, paintedOnly) = (true, true, false, false); break;
            case SvgPointerEvents.VisibleStroke: (needsVisible, fillArea, strokeArea, paintedOnly) = (true, false, true, false); break;
            case SvgPointerEvents.Visible: (needsVisible, fillArea, strokeArea, paintedOnly) = (true, true, true, false); break;
            case SvgPointerEvents.Painted: (needsVisible, fillArea, strokeArea, paintedOnly) = (false, true, true, true); break;
            case SvgPointerEvents.Fill: (needsVisible, fillArea, strokeArea, paintedOnly) = (false, true, false, false); break;
            case SvgPointerEvents.Stroke: (needsVisible, fillArea, strokeArea, paintedOnly) = (false, false, true, false); break;
            case SvgPointerEvents.All: (needsVisible, fillArea, strokeArea, paintedOnly) = (false, true, true, false); break;
            default: (needsVisible, fillArea, strokeArea, paintedOnly) = (true, true, true, true); break;
        }
        if (needsVisible && !node.IsVisible) { return false; }
        switch (node.Kind)
        {
            case DrawingSvgNodeKind.Path:
            case DrawingSvgNodeKind.Shape:
                {
                    if (node.Outline == null || !Local(node, point, out PointF p)) { return false; }
                    if (fillArea && (!paintedOnly || node.HitsFill) && node.Outline.Contains(p)) { return true; }
                    // The stroke's area: half its width either side (no stroke painted: none wide)
                    float width = node.HitsStroke ? node.StrokeWidth : 0f;
                    return strokeArea && (!paintedOnly || node.HitsStroke) && node.Outline.DistanceToEdge(p) <= width / 2f;
                }
            case DrawingSvgNodeKind.Text:
            case DrawingSvgNodeKind.Image:
                return fillArea;
            default:
                return false;
        }
    }
}
