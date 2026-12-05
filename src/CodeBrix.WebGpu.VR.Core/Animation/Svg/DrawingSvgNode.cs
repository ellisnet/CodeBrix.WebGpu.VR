using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>
/// One element of a loaded document as the compiler placed it: what it is, where it landed, and what it links to.
/// The tree is the one the mirrored library's scene compiler makes (one node per compiled element: anchors, uses,
/// switches, markers drawn on a path, the elements a <c>use</c> instances), built natively from the document by its
/// rules. Nodes are read-only, and one node is handed out per compiled element, so two lookups that reach the same
/// element return the same instance. (The source library's <c>Element</c> member - the parsed C# SVG element - does
/// not exist here: the document is parsed natively.)
/// </summary>
public sealed class DrawingSvgNode
{
    private readonly List<DrawingSvgNode> _children = new List<DrawingSvgNode>();

    /// <summary>A node as the native parse describes it.</summary>
    /// <param name="kind">What the element became.</param>
    /// <param name="id">The element's id, or null.</param>
    /// <param name="elementName">The tag name.</param>
    /// <param name="href">An anchor's link target, or null.</param>
    /// <param name="target">An anchor's browsing context, or null.</param>
    /// <param name="title">An anchor's tooltip, or null.</param>
    /// <param name="geometryBounds">The node's own geometry, local coordinates.</param>
    /// <param name="documentBounds">The area it occupies, document coordinates.</param>
    /// <param name="transform">Its own transform relative to its parent.</param>
    /// <param name="totalTransform">The accumulated transform from the root.</param>
    /// <param name="isVisible">Whether it is visible.</param>
    /// <param name="isRenderable">Whether it paints anything of its own.</param>
    internal DrawingSvgNode(DrawingSvgNodeKind kind, string id, string elementName, string href, string target, string title,
        DrawingRect geometryBounds, DrawingRect documentBounds, Matrix3x2 transform, Matrix3x2 totalTransform, bool isVisible, bool isRenderable)
    {
        Kind = kind;
        Id = id;
        ElementName = elementName;
        Href = href;
        Target = target;
        Title = title;
        GeometryBounds = geometryBounds;
        DocumentBounds = documentBounds;
        Transform = transform;
        TotalTransform = totalTransform;
        IsVisible = isVisible;
        IsRenderable = isRenderable;
    }

    /// <summary>What the element became in the parsed scene.</summary>
    public DrawingSvgNodeKind Kind { get; }

    /// <summary>The element's <c>id</c> attribute; <c>null</c> when it has none.</summary>
    public string Id { get; }

    /// <summary>The element's tag name (<c>rect</c>, <c>g</c>, <c>text</c>, ...).</summary>
    public string ElementName { get; }

    /// <summary>The link target of an <see cref="DrawingSvgNodeKind.Anchor"/> node; <c>null</c> for every other kind.</summary>
    public string Href { get; }

    /// <summary>The browsing context an <see cref="DrawingSvgNodeKind.Anchor"/> node asks for; <c>null</c> for every other kind.</summary>
    public string Target { get; }

    /// <summary>The tooltip of an <see cref="DrawingSvgNodeKind.Anchor"/> node; <c>null</c> for every other kind.</summary>
    public string Title { get; }

    /// <summary>The node this one hangs from; <c>null</c> for the scene root.</summary>
    public DrawingSvgNode Parent { get; private set; }

    /// <summary>The node's children, in document order.</summary>
    public IReadOnlyList<DrawingSvgNode> Children => _children;

    /// <summary>
    /// The node's own geometry, in its own local coordinate space - before <see cref="Transform"/> is applied. A text's
    /// box is the drawn text's (its advances with kerning, the font's ascent and descent) made a whole number of units
    /// wide; the mirrored library measures each piece of a text split by element boundaries (a <c>tspan</c>) on its own,
    /// so for such a text its box can be wider by the kerning lost at each boundary plus up to one unit per extra piece.
    /// </summary>
    public DrawingRect GeometryBounds { get; }

    /// <summary>
    /// The area the node occupies in the document's coordinate space (an axis-aligned bounding box: a rotated or
    /// skewed node's box covers more than its ink).
    /// </summary>
    public DrawingRect DocumentBounds { get; }

    /// <summary>The transform the element itself contributes, relative to its parent.</summary>
    public Matrix3x2 Transform { get; }

    /// <summary>The accumulated transform from the document root down to this node.</summary>
    public Matrix3x2 TotalTransform { get; }

    /// <summary>Whether the element is visible (<c>visibility</c> is not <c>hidden</c> and <c>display</c> is not <c>none</c>).</summary>
    public bool IsVisible { get; }

    /// <summary>
    /// Whether the element paints anything of its own. Containers that only position their children, and elements
    /// the compiler resolved away, are not renderable.
    /// </summary>
    public bool IsRenderable { get; }

    // display is not none (a node that is not displayed hides its whole subtree from hit tests)
    internal bool IsDisplayed { get; init; } = true;

    // A point can hit its fill / its stroke (and the stroke's width)
    internal bool HitsFill { get; init; }

    internal bool HitsStroke { get; init; }

    internal float StrokeWidth { get; init; }

    // A path's or shape's outline in its own coordinates (null for other kinds)
    internal Paths.PathGeometry Outline { get; init; }

    // Which parts of it a point may hit (pointer-events, inherited)
    internal SvgPointerEvents PointerEvents { get; init; } = SvgPointerEvents.VisiblePainted;

    // The clips a point must be inside to reach the node or anything under it, own coordinates (all must hold)
    internal IReadOnlyList<SvgHitClip> Clips { get; init; } = new SvgHitClip[0];

    // Its mask as a hit test sees it (null: none), own coordinates
    internal SvgHitMask Mask { get; init; }

    //Hangs a child under this node (while the scene is being built)
    internal void AddChild(DrawingSvgNode child)
    {
        child.Parent = this;
        _children.Add(child);
    }
}
