using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Formations;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Strokes;

namespace CodeBrix.WebGpu.VR.Animation.Shapes;

/// <summary>
/// A <see cref="BrushStrokeSet"/> - tens of thousands of brushstrokes - drawn as ONE element at the
/// session's time: every stroke painted on, anchored, boiled and turned by its flow, in its own
/// colour or in a colour picked from a picture, drawn by the library's own STROKE RASTERISER in
/// shared managed code (tile-parallel, the same bits at any thread count and in both packages) and
/// composited 1:1 in output pixels. The single-stroke <see cref="BrushStrokeShape"/> is unchanged.
/// <para>
/// It is ONE element: it takes the properties every element has (transform, opacity, time window,
/// effects, blend mode, its group's and layer's masks, bindings). Paint order inside the set is
/// record order; only the records up to the last one that has started are looked at (sort a set by
/// start - a <c>PaintingTimeline</c> does). Below full opacity the set is drawn whole and then faded
/// (strokes never show through each other). Each stroke is the ANALYTIC outline of
/// BrushStrokeShape's formula with its edge smoothed over an output pixel (the CPU twin,
/// <see cref="BrushStrokeRecord.ToShape"/>, is a polygon of it: the tips differ slightly); a stroke
/// narrower than one output pixel is drawn one pixel wide at a lower alpha; a tip
/// (<see cref="Tips"/>) is stretched over the stroke and sampled trilinearly; the brush's head is a
/// straight cut or a fade (<see cref="BrushStrokesOptions.HeadSoftness"/>).
/// </para>
/// <para>
/// COLOUR: each record's own colour, or PICKED from a picture at each stroke's position
/// (<see cref="Pickup"/>). THE LOOK: a render-time line drawing leaves stroke sets out; drawn flat,
/// each stroke is its own (or picked) colour without its tip. IN MASKS AND OWNERSHIP MAPS the set is
/// one element whose area at the time is the union of its painted strokes' CPU twins
/// (<see cref="GetCoverageAreasAt"/>; boil and flow left out). The shape is dynamic from birth: its
/// layer redraws whenever the time changes the painting.
/// </para>
/// <para>
/// COST: about one pass over each stroke's pixels per frame - see the consumer guide's cost note;
/// every frame is drawn whole (no checkpoint cache).
/// </para>
/// <para>
/// A STROKE-LEVEL TRANSITION (<see cref="Morph"/>):
/// two sets paired stroke by stroke, drawn at <see cref="MorphFraction"/> (bind
/// <c>AnimatedProperty.MorphFraction</c>; judged by eye, see <see cref="BrushStrokeMorph"/>). ON A
/// LAYER WITH A SURFACE FINISH the set also adds its paint to the layer's height record (tip height
/// x coverage x load x opacity x impasto), which the finish lights.
/// </para>
/// </summary>
public sealed class BrushStrokesShape : DrawingShape
{
    /// <summary>The most anchors a shape has.</summary>
    public const int MaxAnchors = 256;

    private BrushStrokesOptions _options;
    private BrushTips _tips;
    private StrokeAnchor[] _anchors = Array.Empty<StrokeAnchor>();
    private StrokePickup _pickup;
    private readonly BrushStrokeMorph _morph;
    private readonly float[] _delays;
    private readonly float _spread;
    private float _morphFraction;

    /// <summary>A set drawn with options (no tips, no anchors: every stroke in the set's coordinates; each record's own colour).</summary>
    /// <param name="set">The strokes.</param>
    /// <param name="options">How the set is drawn; or <c>null</c> for the defaults. Copied.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="set"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when an option is unusable (the message says which).</exception>
    public BrushStrokesShape(BrushStrokeSet set, BrushStrokesOptions options = null)
        : base(1f, (Color?)null)
    {
        Set = set ?? throw new ArgumentNullException(nameof(set));
        BrushStrokesOptions copy = (options ?? new BrushStrokesOptions()).Clone();
        copy.Validate();
        _options = copy;
        MarkChanged();
    }

    /// <summary>
    /// A STROKE-LEVEL TRANSITION between the two sets of a <see cref="BrushStrokeMorph"/>, drawn at the
    /// shape's <see cref="MorphFraction"/> (0 = the first set exactly, 1 = the second exactly; 0 at
    /// first - bind <c>AnimatedProperty.MorphFraction</c> to it, as for a morphing path, or set it).
    /// Every pair slides, turns, resizes and recolours (in Oklab) from one stroke to the other; a
    /// stroke without a partner paints itself off or on. A SPREAD staggers the pairs: the arrival
    /// order, prepared over the box of the pairs' midpoints with the morph's seed, ranks them, and with
    /// spread <c>s</c> (0 or more, below 1) the pair ranked <c>d</c> (0..1) moves over
    /// <c>s d .. s d + 1 - s</c> of the fraction; without an order every pair moves together. Tips,
    /// anchors, pickup and options are the shape's, as for any set. <see cref="Set"/> is the first set.
    /// </summary>
    /// <param name="morph">The paired sets.</param>
    /// <param name="options">How the sets are drawn; or <c>null</c> for the defaults. Copied.</param>
    /// <param name="spreadOrder">The order that ranks the pairs for the spread (e.g. a directional sweep); or <c>null</c> for none.</param>
    /// <param name="spread">How much of the fraction the ranking spreads the pairs over, 0 or more and below 1 (0 with no order).</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="morph"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when an option is unusable, or a spread is given without an order.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="spread"/> is not 0 or more and below 1.</exception>
    /// <returns>The shape.</returns>
    public static BrushStrokesShape Morph(BrushStrokeMorph morph, BrushStrokesOptions options = null, IArrivalOrder spreadOrder = null, float spread = 0f)
    {
        if (morph == null) { throw new ArgumentNullException(nameof(morph)); }
        if (!(spread >= 0f && spread < 1f))
        {
            throw new ArgumentOutOfRangeException(nameof(spread), "A stroke transition's spread must be a fraction, 0 or more and below 1 (0 moves every pair together).");
        }
        if (spreadOrder == null && spread != 0f)
        {
            throw new ArgumentException("A stroke transition's spread needs an arrival order to rank the pairs by.", nameof(spreadOrder));
        }
        return new BrushStrokesShape(morph, options, spreadOrder == null ? 0f : spread,
            spreadOrder == null ? new float[morph.Count] : SpreadDelays(morph, spreadOrder));
    }

    private BrushStrokesShape(BrushStrokeMorph morph, BrushStrokesOptions options, float spread, float[] delays)
        : this(morph.From, options)
    {
        _morph = morph;
        _spread = spread;
        _delays = delays;
        MarkChanged();
    }

    /// <summary>The strokes (for a stroke-level transition, its first set).</summary>
    public BrushStrokeSet Set { get; }

    /// <summary>The stroke-level transition this shape draws; <c>null</c> for a plain set.</summary>
    public BrushStrokeMorph Transition => _morph;

    /// <summary>The spread of a stroke-level transition (0 without one).</summary>
    public float Spread => _spread;

    /// <summary>
    /// How far a stroke-level transition has gone, 0..1 (clamped; NaN counts as 0): 0 draws the first
    /// set exactly, 1 the second. A plain set keeps the value and draws as before. Setting it redraws
    /// the shape's layer.
    /// </summary>
    public float MorphFraction
    {
        get => _morphFraction;
        set
        {
            float v = Single.IsNaN(value) ? 0f : Math.Clamp(value, 0f, 1f);
            if (v == _morphFraction) { return; }
            _morphFraction = v;
            MarkChanged();
        }
    }

    //Each slot's delay under a spread: its rank (0..1) by the arrival order's key at the slot's
    //  midpoint (between its two strokes' centres), the order prepared over the box of the midpoints
    //  with the morph's seed; a key that is not a number ranks last; ties by slot
    private static float[] SpreadDelays(BrushStrokeMorph morph, IArrivalOrder order)
    {
        int n = morph.Count;
        var delays = new float[n];
        if (n == 0) { return delays; }
        var mx = new float[n];
        var my = new float[n];
        float left = Single.PositiveInfinity, top = Single.PositiveInfinity, right = Single.NegativeInfinity, bottom = Single.NegativeInfinity;
        for (int k = 0; k < n; k++)
        {
            morph.GetEnds(morph.PairAt(k), out BrushStrokeRecord a, out BrushStrokeRecord b);
            mx[k] = (a.Center.X + b.Center.X) / 2f;
            my[k] = (a.Center.Y + b.Center.Y) / 2f;
            left = MathF.Min(left, mx[k]);
            top = MathF.Min(top, my[k]);
            right = MathF.Max(right, mx[k]);
            bottom = MathF.Max(bottom, my[k]);
        }
        var bounds = new RectangleF(left - 0.5f, top - 0.5f, (right - left) + 1f, (bottom - top) + 1f);
        var keys = new float[n];
        FormationArea area = null;
        try
        {
            area = FormationArea.FromGeometry(PathGeometry.Rectangle(bounds));
        }
        catch (ArgumentException)
        {
            area = null;
        }
        if (area != null)
        {
            order.Prepare(area, morph.Seed);
            for (int k = 0; k < n; k++) { keys[k] = order.GetKey(mx[k], my[k], area.DistanceToEdge(mx[k], my[k])); }
        }
        var ranked = new int[n];
        for (int k = 0; k < n; k++) { ranked[k] = k; }
        Array.Sort(ranked, (x, y) =>
        {
            float kx = keys[x], ky = keys[y];
            bool nx = Single.IsNaN(kx), ny = Single.IsNaN(ky);
            if (nx && ny) { return x.CompareTo(y); }
            if (nx) { return 1; }
            if (ny) { return -1; }
            int c = kx.CompareTo(ky);
            return c != 0 ? c : x.CompareTo(y);
        });
        float last = Math.Max(n - 1, 1);
        for (int rank = 0; rank < n; rank++) { delays[ranked[rank]] = rank / last; }
        return delays;
    }

    //Each slot's delay (crate-internal: the tests read the ranking)
    internal IReadOnlyList<float> Delays => _delays;

    /// <summary>
    /// The brush tips the strokes are painted with (a record's <see cref="BrushStrokeRecord.Tip"/> is
    /// 1-based into them; 0, or an index past them, is a solid stroke); or <c>null</c> (the default)
    /// for none. Setting it redraws the shape's layer.
    /// </summary>
    public BrushTips Tips
    {
        get => _tips;
        set
        {
            if (ReferenceEquals(_tips, value)) { return; }
            _tips = value;
            MarkChanged();
        }
    }

    /// <summary>
    /// The anchors the strokes move with (a record's <see cref="BrushStrokeRecord.FirstAnchor"/> and
    /// <see cref="BrushStrokeRecord.SecondAnchor"/> index them; an index past the list is the identity).
    /// Empty by default. Setting copies the list (null clears it) and redraws the shape's layer.
    /// </summary>
    /// <exception cref="ArgumentException">Thrown when set to more than <see cref="MaxAnchors"/> anchors, or a list holding null.</exception>
    public IReadOnlyList<StrokeAnchor> Anchors
    {
        get => _anchors;
        set
        {
            var copy = new List<StrokeAnchor>(value ?? Array.Empty<StrokeAnchor>());
            if (copy.Count > MaxAnchors)
            {
                throw new ArgumentException($"A stroke shape has at most {MaxAnchors} anchors ({copy.Count} were given): group strokes that move together under one anchor.", nameof(value));
            }
            if (copy.Contains(null)) { throw new ArgumentException("An anchor list must not hold null.", nameof(value)); }
            _anchors = copy.ToArray();
            MarkChanged();
        }
    }

    /// <summary>
    /// Where the colours come from: a <see cref="StrokePickup"/> picks each stroke's colour from a
    /// picture; <c>null</c> (the default) uses each record's own colour. Setting checks and copies the
    /// pickup and redraws the shape's layer; the getter returns a copy.
    /// </summary>
    /// <exception cref="ArgumentException">Thrown when set to an unusable pickup (the message says what to change).</exception>
    public StrokePickup Pickup
    {
        get => _pickup?.Clone();
        set
        {
            StrokePickup copy = value?.Clone();
            copy?.Validate();
            _pickup = copy;
            MarkChanged();
        }
    }

    /// <summary>A copy of the shape's options.</summary>
    /// <returns>The options.</returns>
    public BrushStrokesOptions GetOptions() => _options.Clone();

    /// <summary>Replaces the shape's options (copied) and redraws its layer.</summary>
    /// <param name="options">The options; or <c>null</c> for the defaults.</param>
    /// <exception cref="ArgumentException">Thrown when an option is unusable.</exception>
    public void SetOptions(BrushStrokesOptions options)
    {
        BrushStrokesOptions copy = (options ?? new BrushStrokesOptions()).Clone();
        copy.Validate();
        _options = copy;
        MarkChanged();
    }

    /// <summary>
    /// The box of every whole stroke in the shape's coordinates: the set's anchor boxes through their
    /// FIXED anchors (a followed element's box is given untransformed - it moves with the element).
    /// Boil and flow may move strokes a little beyond it.
    /// </summary>
    /// <returns>The bounds, calibrated units (empty for an empty set).</returns>
    public override RectangleF? GetBounds()
    {
        if (_morph == null) { return BoundsOf(Set); }
        RectangleF a = BoundsOf(_morph.From), b = BoundsOf(_morph.To);
        if (a.Width <= 0f && a.Height <= 0f) { return b; }
        if (b.Width <= 0f && b.Height <= 0f) { return a; }
        return RectangleF.Union(a, b);
    }

    private RectangleF BoundsOf(BrushStrokeSet set)
    {
        IReadOnlyList<RectangleF> anchorBounds = set.AnchorBounds;
        if (_anchors.Length == 0 || anchorBounds.Count == 0) { return set.Bounds; }
        RectangleF? result = null;
        for (int i = 0; i < anchorBounds.Count; i++)
        {
            RectangleF b = anchorBounds[i];
            if (b.Width <= 0f && b.Height <= 0f) { continue; }
            RectangleF r = i < _anchors.Length && _anchors[i].Kind == StrokeAnchorKind.Fixed && !_anchors[i].Transform.IsIdentity
                ? _anchors[i].Transform.TransformBounds(b)
                : b;
            result = result.HasValue ? RectangleF.Union(result.Value, r) : r;
        }
        return result ?? set.Bounds;
    }

    /// <summary>The outlines of every whole stroke's CPU twin through the fixed anchors, as one geometry (empty for an empty set). O(strokes).</summary>
    /// <returns>The outline.</returns>
    public override PathGeometry GetOutline()
    {
        IReadOnlyList<PathGeometry> areas = GetCoverageAreas(PathGeometry.DefaultFlattenTolerance);
        if (areas.Count == 0) { return PathGeometry.Empty; }
        var list = new PathGeometry[areas.Count];
        for (int i = 0; i < list.Length; i++) { list[i] = areas[i]; }
        return PathGeometry.Combine(list);
    }

    /// <summary>The area the WHOLE painting covers (every stroke painted in full; see <see cref="GetCoverageAreasAt"/>).</summary>
    /// <param name="tolerance">Not used (the polygons are filled).</param>
    /// <returns>The strokes' outlines.</returns>
    public override IReadOnlyList<PathGeometry> GetCoverageAreas(float tolerance) => GetCoverageAreasAt(Double.PositiveInfinity, tolerance);

    /// <summary>
    /// The area the painted strokes cover at a session time, in the shape's coordinates: each started
    /// stroke's CPU twin outline (<see cref="BrushStrokeRecord.ToShape"/> at the set's time) through its
    /// FIXED anchors, blended (a followed element's anchor counts as the identity here; boil and flow
    /// are not applied). What masks and ownership maps fill. O(strokes): for exports, not per frame.
    /// </summary>
    /// <param name="seconds">The session time.</param>
    /// <param name="tolerance">Not used (the polygons are filled).</param>
    /// <returns>One geometry per painted stroke.</returns>
    public IReadOnlyList<PathGeometry> GetCoverageAreasAt(double seconds, float tolerance)
    {
        double t = seconds - _options.TimeOffset;
        Matrix3x2[] fixedAnchors = ResolveAnchors(true);
        var areas = new List<PathGeometry>();
        //The strokes at the time (a transition: each slot's stroke at its own fraction)
        var records = new List<(BrushStrokeRecord Record, float Painted)>();
        if (_morph == null)
        {
            foreach (BrushStrokeRecord r in Set.Records) { records.Add((r, 1f)); }
        }
        else
        {
            for (int k = 0; k < _morph.Count; k++)
            {
                BrushStrokeRecord r = _morph.RecordAt(k, BrushStrokeMorph.PairFraction(_morphFraction, _spread, _delays[k]), out float painted);
                records.Add((r, painted));
            }
        }
        foreach ((BrushStrokeRecord r, float painted) in records)
        {
            float progress = r.ProgressAt(t) * painted;
            if (!(progress > 0f)) { continue; }
            BrushStrokeShape twin = r.ToShape(t);
            if (painted != 1f) { twin.Progress = progress; }
            PathGeometry outline = twin.GetOutline();
            if (outline == null || outline.IsEmpty) { continue; }
            Matrix3x2 m = Blend(AnchorAt(fixedAnchors, r.FirstAnchor), AnchorAt(fixedAnchors, r.SecondAnchor), r.AnchorBlend);
            areas.Add(m.IsIdentity ? outline : outline.Transformed(m));
        }
        return areas;
    }

    //The frame's strokes made ready: the set's, or a transition's slots at the fraction

    //The set's frame at a session time through a map to device pixels

    //The anchors' matrices now (fixedOnly: a followed element as the identity)
    private Matrix3x2[] ResolveAnchors(bool fixedOnly)
    {
        var result = new Matrix3x2[_anchors.Length];
        for (int i = 0; i < result.Length; i++) { result[i] = fixedOnly ? _anchors[i].ResolveFixed() : _anchors[i].Resolve(); }
        return result;
    }

    private static Matrix3x2 AnchorAt(Matrix3x2[] anchors, ushort index) => index < anchors.Length ? anchors[index] : Matrix3x2.Identity;

    //Two anchors mixed coefficient by coefficient, blend 0 = the first only .. 1 = the second
    private static Matrix3x2 Blend(Matrix3x2 a, Matrix3x2 b, float blend)
    {
        float t = Math.Clamp(blend, 0f, 1f);
        if (t == 0f) { return a; }
        if (t == 1f) { return b; }
        return new Matrix3x2(a.M11 + ((b.M11 - a.M11) * t), a.M12 + ((b.M12 - a.M12) * t), a.M21 + ((b.M21 - a.M21) * t),
            a.M22 + ((b.M22 - a.M22) * t), a.M31 + ((b.M31 - a.M31) * t), a.M32 + ((b.M32 - a.M32) * t));
    }

    //True when the painting no longer changes with the time: every stroke whole, no boil, no flow
    private bool IsStillAt(double time)
    {
        BrushStrokesOptions o = _options;
        if (o.Flow != null || (o.Boil != null && o.Boil.Rate > 0f)) { return false; }
        float end = _morph == null ? Set.LastEndTime : MathF.Max(_morph.From.LastEndTime, _morph.To.LastEndTime);
        return (float)(time - o.TimeOffset) >= end;
    }

    internal override long GetRenderStamp(double time)
    {
        ulong hash = (ulong)Stamp;
        if (!IsStillAt(time)) { hash = MixStamp(hash, (ulong)BitConverter.DoubleToInt64Bits(time)); }
        foreach (StrokeAnchor anchor in _anchors)
        {
            if (anchor.Kind == StrokeAnchorKind.FollowElement) { hash = MixStamp(hash, (ulong)anchor.Element.GetRenderStamp(time)); }
        }
        return (long)hash;
    }
}
