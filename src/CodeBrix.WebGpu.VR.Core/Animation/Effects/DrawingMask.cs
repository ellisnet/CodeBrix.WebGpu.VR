using System;
using System.Runtime.InteropServices;
using System.Threading;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Rendering;

namespace CodeBrix.WebGpu.VR.Animation.Effects;

/// <summary>
/// What part of a layer's or a group's content is shown: only inside (or only outside) a path,
/// only where another layer's elements are (a matte), or scaled by a pixel plane (an alpha mask).
/// Assign it to <see cref="DrawingLayer.Mask"/> or
/// <see cref="CodeBrix.WebGpu.VR.Animation.Shapes.DrawingGroup.Mask"/>; to mask one element, put it
/// in a group. Immutable (a plane is copied when the mask is made); one mask may be shared.
/// <para>
/// OWNERSHIP: a mask belongs to whoever made it - assigning it to a layer or group does not hand
/// it over. A plane mask (<see cref="FromPlaneValues(int, int, float[], RectangleF, bool)"/>) keeps its
/// copy of the plane as a backend bitmap; <see cref="Dispose"/> releases that bitmap at once
/// (otherwise it is released when the mask is collected) - do so when the mask is no longer
/// assigned anywhere, for example after replacing a per-frame plane mask, and never while a
/// render that uses it is running. A disposed plane mask covers nothing: the content it masks
/// is hidden (or shown whole, when inverted). Path and layer masks hold no backend resource, so
/// disposing them changes nothing.
/// </para>
/// <para>
/// A mask is always in the SAME coordinates as the content it masks: a layer's mask in the
/// layer's element coordinates (so it follows the layer's transform and the camera, as its
/// elements do), a group's mask in the group's coordinates (it moves, turns and scales with
/// the group). The content is drawn whole first and the mask then multiplies its coverage once,
/// anti-aliased by default, so overlapping elements never show a seam along the mask's edge.
/// </para>
/// </summary>
public sealed class DrawingMask : IDisposable
{
    private static long s_lastId;

    private readonly int _planeWidth;
    private readonly int _planeHeight;
    private bool _disposed;
    private readonly long _id = Interlocked.Increment(ref s_lastId);

    private float[] _planeValues;

    private DrawingMask(DrawingMaskKind kind, PathGeometry geometry, bool antialias, DrawingLayer layer,
        float[] planeValues, int planeWidth, int planeHeight, RectangleF destination, bool inverted)
    {
        Kind = kind;
        Geometry = geometry;
        IsAntialiased = antialias;
        Layer = layer;
        _planeValues = planeValues;
        _planeWidth = planeValues == null ? 0 : planeWidth;
        _planeHeight = planeValues == null ? 0 : planeHeight;
        Destination = destination;
        IsInverted = inverted;
    }

    /// <summary>What the mask keeps.</summary>
    public DrawingMaskKind Kind { get; }

    /// <summary>The path of an <see cref="DrawingMaskKind.Inside"/> or <see cref="DrawingMaskKind.Outside"/> mask; <c>null</c> otherwise.</summary>
    public PathGeometry Geometry { get; }

    /// <summary>Indicates whether a path mask's edge is anti-aliased (true unless asked otherwise).</summary>
    public bool IsAntialiased { get; }

    /// <summary>The layer whose elements make a <see cref="DrawingMaskKind.Layer"/> mask; <c>null</c> otherwise.</summary>
    public DrawingLayer Layer { get; }

    /// <summary>Where a <see cref="DrawingMaskKind.Plane"/> mask's plane is stretched to, in the masked content's coordinates; empty otherwise.</summary>
    public RectangleF Destination { get; }

    /// <summary>The plane's width in pixels for a <see cref="DrawingMaskKind.Plane"/> mask; 0 otherwise.</summary>
    public int PlaneWidth => _planeWidth;

    /// <summary>The plane's height in pixels for a <see cref="DrawingMaskKind.Plane"/> mask; 0 otherwise.</summary>
    public int PlaneHeight => _planeHeight;

    /// <summary>
    /// Indicates whether the mask keeps the opposite of what it describes: true for
    /// <see cref="DrawingMaskKind.Outside"/>, and for an inverted layer or plane mask.
    /// </summary>
    public bool IsInverted { get; }

    /// <summary>Indicates whether <see cref="Dispose"/> has been called (a disposed plane mask covers nothing).</summary>
    public bool IsDisposed => _disposed;

    /// <summary>Keeps only the content inside a path.</summary>
    /// <param name="geometry">The path (its fill rule decides what is inside).</param>
    /// <param name="antialias"><c>true</c> (the default) for an anti-aliased edge.</param>
    /// <returns>The mask.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="geometry"/> is null.</exception>
    public static DrawingMask Inside(PathGeometry geometry, bool antialias = true)
        => new DrawingMask(DrawingMaskKind.Inside, geometry ?? throw new ArgumentNullException(nameof(geometry)),
            antialias, null, null, 0, 0, RectangleF.Empty, false);

    /// <summary>Keeps only the content outside a path.</summary>
    /// <param name="geometry">The path (its fill rule decides what is inside).</param>
    /// <param name="antialias"><c>true</c> (the default) for an anti-aliased edge.</param>
    /// <returns>The mask.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="geometry"/> is null.</exception>
    public static DrawingMask Outside(PathGeometry geometry, bool antialias = true)
        => new DrawingMask(DrawingMaskKind.Outside, geometry ?? throw new ArgumentNullException(nameof(geometry)),
            antialias, null, null, 0, 0, RectangleF.Empty, true);

    /// <summary>
    /// Keeps the content only where another layer's elements cover it - their coverage as they
    /// are drawn (anti-aliased edges and their colours' alpha count), in the masked content's
    /// coordinates, at the render's time (time windows apply). The mask layer's own opacity,
    /// transform, mask, effects and visibility are not used, and it may or may not be in the
    /// session: hide it (<see cref="DrawingLayer.IsVisible"/> <c>false</c>, which also spares the
    /// live render its cache), give it Opacity 0, or leave it out of the session to use it only as
    /// a matte.
    /// </summary>
    /// <param name="layer">The layer whose elements are the mask.</param>
    /// <param name="invert"><c>true</c> to keep the content only where the layer does NOT cover it.</param>
    /// <returns>The mask.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="layer"/> is null.</exception>
    public static DrawingMask FromLayer(DrawingLayer layer, bool invert = false)
        => new DrawingMask(DrawingMaskKind.Layer, null, true, layer ?? throw new ArgumentNullException(nameof(layer)),
            null, 0, 0, RectangleF.Empty, invert);

    //The state a render cache compares: the mask's identity, plus (for a layer mask) that
    //  layer's content at the time
    internal long GetStamp(double time)
    {
        ulong hash = DrawingElement.MixStamp(0x243F6A8885A308D3UL, (ulong)_id);
        if (Kind == DrawingMaskKind.Plane && _planeValues == null) { hash = DrawingElement.MixStamp(hash, 1UL); }
        if (Kind != DrawingMaskKind.Layer) { return (long)hash; }
        hash = DrawingElement.MixStamp(hash, (ulong)Layer.ResetVersion);
        DrawingElement[] elements = Layer.GetElements();
        hash = DrawingElement.MixStamp(hash, (ulong)elements.Length);
        foreach (DrawingElement element in elements)
        {
            if (!element.IsDynamic) { continue; }
            bool visible = element.IsVisibleAt(time);
            hash = DrawingElement.MixStamp(hash, visible ? 1UL : 2UL);
            if (visible) { hash = DrawingElement.MixStamp(hash, (ulong)element.GetRenderStamp(time)); }
        }
        return (long)hash;
    }

    /// <summary>
    /// A mask from a plane of values (an alpha mask): <paramref name="width"/> x <paramref name="height"/> values
    /// 0..1, row by row from the top, stretched over <paramref name="destination"/> (the masked content's
    /// coordinates); the content is scaled by the value under it, or by one minus it when inverted. (The source
    /// library's form takes a <c>DrawingPlane</c>, a CPU picture type the VR contract does not carry; its values
    /// are given here as an array.)
    /// </summary>
    /// <param name="width">The values' width, 1 or more.</param>
    /// <param name="height">The values' height, 1 or more.</param>
    /// <param name="values">The values, width x height, copied.</param>
    /// <param name="destination">Where the values are stretched to.</param>
    /// <param name="invert">True to keep the content where the values are low.</param>
    /// <returns>The mask.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="values"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when a size is less than 1, the array is not width x height long, or the destination is not finite.</exception>
    public static DrawingMask FromPlaneValues(int width, int height, float[] values, RectangleF destination, bool invert = false)
    {
        if (values == null) { throw new ArgumentNullException(nameof(values)); }
        if (width < 1 || height < 1) { throw new ArgumentException($"A plane mask needs at least 1 x 1 values ({width} x {height} was given)."); }
        if (values.Length != width * height) { throw new ArgumentException($"The plane mask holds {values.Length} values; {width} x {height} needs {width * height}.", nameof(values)); }
        if (!Single.IsFinite(destination.X) || !Single.IsFinite(destination.Y) || !Single.IsFinite(destination.Width) || !Single.IsFinite(destination.Height))
        {
            throw new ArgumentException("The destination must be finite.", nameof(destination));
        }
        return new DrawingMask(DrawingMaskKind.Plane, null, true, null, (float[])values.Clone(), width, height, destination, invert);
    }

    //A plane mask's values (null after Dispose and for the other kinds)
    internal float[] PlaneValues => _planeValues;

    /// <summary>
    /// Releases a plane mask's values now instead of when the mask is collected; after this the mask covers
    /// nothing. Does nothing for path and layer masks and when called again. Do not dispose a mask while a
    /// drawing that uses it is being committed.
    /// </summary>
    public void Dispose()
    {
        _disposed = true;
        _planeValues = null;
    }
}
