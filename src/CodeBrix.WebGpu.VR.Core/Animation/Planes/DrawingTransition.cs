using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;

namespace CodeBrix.WebGpu.VR.Animation.Planes;

/// <summary>
/// A frame-to-frame transition - dissolve, wipe, slide, push or fade through a colour - applied
/// at a fraction from 0 (all outgoing frame) to 1 (all incoming frame). It works on 8-bit
/// straight-alpha RGBA frames and on <c>DrawingPlaneImage</c> values, with the same rules:
/// <list type="bullet">
///   <item>A fraction of 0 gives the outgoing frame and 1 the incoming frame, EXACTLY; fractions
///   outside 0..1 are clamped.</item>
///   <item>Pixels are mixed with the premultiplied rule of <c>DrawingPlaneImage.Lerp</c>,
///   so a transparent pixel contributes no colour. Where the two alphas are equal (opaque frames)
///   a byte channel is <c>(byte)(a * (1 - t) + b * t + 0.5)</c>; otherwise colour is
///   premultiplied-mixed, divided by the mixed alpha and rounded half up.</item>
///   <item>Slides and pushes move whole pixels: the offset is <c>floor(fraction * extent + 0.5)</c>
///   pixels, so every output pixel is an exact copy of one input pixel.</item>
/// </list>
/// Transitions are immutable and safe to share between threads. Results are bit-identical in
/// both drawing packages.
/// </summary>
public sealed class DrawingTransition
{
    private readonly Vector4 _colorValue;

    private DrawingTransition(DrawingTransitionKind kind, DrawingTransitionDirection direction, float softness, Color color)
        : this(kind, direction, softness, color, 0f, default, DrawingWipeProfile.Linear)
    {
    }

    private DrawingTransition(DrawingTransitionKind kind, DrawingTransitionDirection direction, float softness, Color color,
        float angleDegrees, PointF center, DrawingWipeProfile profile)
    {
        Kind = kind;
        Direction = direction;
        Softness = softness;
        Color = color;
        AngleDegrees = angleDegrees;
        Center = center;
        Profile = profile;
        Rgba32 c = color.ToRgba32();
        _colorValue = new Vector4(PlaneKernels.ByteToUnit(c.R), PlaneKernels.ByteToUnit(c.G), PlaneKernels.ByteToUnit(c.B), PlaneKernels.ByteToUnit(c.A));
    }

    /// <summary>The kind of transition.</summary>
    public DrawingTransitionKind Kind { get; }

    /// <summary>The direction of travel (four-direction wipes, slides and pushes; <see cref="DrawingTransitionDirection.Right"/> otherwise).</summary>
    public DrawingTransitionDirection Direction { get; }

    /// <summary>The width, in pixels, of a wipe's or an iris's soft edge (0 = a hard edge; 0 for the other kinds).</summary>
    public float Softness { get; }

    /// <summary>The colour a fade passes through (transparent black for the other kinds).</summary>
    public Color Color { get; }

    /// <summary>
    /// The direction an <see cref="DrawingTransitionKind.AngledWipe"/>'s edge travels, degrees
    /// clockwise on screen from +x (0 = left to right, 90 = top to bottom); 0 for the other kinds.
    /// </summary>
    public float AngleDegrees { get; }

    /// <summary>
    /// The point an <see cref="DrawingTransitionKind.Iris"/> grows from, in pixels of the frame
    /// (it may lie outside it); (0, 0) for the other kinds.
    /// </summary>
    public PointF Center { get; }

    /// <summary>
    /// How a soft wipe edge ramps across its band: <see cref="DrawingWipeProfile.Linear"/> (the
    /// default) or <see cref="DrawingWipeProfile.Smooth"/>. Only wipes and irises with a softness
    /// above 0 use it.
    /// </summary>
    public DrawingWipeProfile Profile { get; }

    /// <summary>
    /// A cross-fade: every pixel mixes from the outgoing to the incoming frame by the fraction.
    /// </summary>
    /// <returns>The transition.</returns>
    public static DrawingTransition Dissolve()
        => new DrawingTransition(DrawingTransitionKind.Dissolve, DrawingTransitionDirection.Right, 0f, Color.Transparent);

    /// <summary>
    /// A wipe: an edge travels across the picture in <paramref name="direction"/>, leaving the
    /// incoming frame behind it. Each pixel's weight depends on the distance <c>c</c> of its centre
    /// from the side the edge starts at (for <see cref="DrawingTransitionDirection.Right"/>,
    /// <c>c = x + 0.5</c>). Hard edge: weight 1 where <c>c &lt; fraction * extent</c>, else 0.
    /// Soft edge of width s: <c>weight = clamp((fraction * (extent + s) - c) / s, 0, 1)</c>, so the
    /// soft band enters fully before the edge and leaves fully at the end.
    /// </summary>
    /// <param name="direction">The way the edge travels.</param>
    /// <param name="softness">The soft edge's width in pixels; 0 = a hard edge.</param>
    /// <returns>The transition.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the direction is unknown or <paramref name="softness"/> is negative, NaN or infinite.</exception>
    public static DrawingTransition Wipe(DrawingTransitionDirection direction, float softness = 0f)
    {
        ValidateDirection(direction);
        if (!(softness >= 0f) || float.IsInfinity(softness)) { throw new ArgumentOutOfRangeException(nameof(softness)); }
        return new DrawingTransition(DrawingTransitionKind.Wipe, direction, softness, Color.Transparent);
    }

    /// <summary>
    /// A wipe in one of the four directions (see <see cref="Wipe(DrawingTransitionDirection, float)"/>)
    /// whose soft band ramps by <paramref name="profile"/>: with
    /// <see cref="DrawingWipeProfile.Linear"/> this is exactly that wipe; with
    /// <see cref="DrawingWipeProfile.Smooth"/> the weight is <c>smoothstep</c> of the linear one,
    /// <c>w * w * (3 - 2 * w)</c>.
    /// </summary>
    /// <param name="direction">The way the edge travels.</param>
    /// <param name="softness">The soft edge's width in pixels; 0 = a hard edge.</param>
    /// <param name="profile">How the soft band ramps.</param>
    /// <returns>The transition.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the direction or profile is unknown or <paramref name="softness"/> is negative, NaN or infinite.</exception>
    public static DrawingTransition Wipe(DrawingTransitionDirection direction, float softness, DrawingWipeProfile profile)
    {
        ValidateDirection(direction);
        ValidateSoftness(softness);
        ValidateProfile(profile);
        return new DrawingTransition(DrawingTransitionKind.Wipe, direction, softness, Color.Transparent, 0f, default, profile);
    }

    /// <summary>
    /// A wipe whose straight edge travels across the frame at ANY angle, leaving the incoming frame
    /// behind it. With <c>t = cx * cos(angle) + cy * sin(angle)</c> for a pixel centre
    /// <c>(cx, cy) = (x + 0.5, y + 0.5)</c>, and <c>tMin</c>, <c>tMax</c> the least and greatest t of the
    /// frame's four corners, the edge is at <c>start = tMin - s + fraction * (tMax - tMin + s)</c>
    /// (s the softness), so it travels from "the band wholly before the frame" to "the band wholly
    /// past it". Hard edge (s = 0): weight 1 where <c>t &lt; start</c>, else 0. Soft edge:
    /// <c>weight = profile(clamp((start + s - t) / s, 0, 1))</c>. At 0, 90, 180 and 270 degrees
    /// with the linear profile this is the arithmetic of the four-direction wipe (computed
    /// differently, so not always to the last bit). The angle's cosine and sine are Math.Cos and
    /// Math.Sin; the rest is double arithmetic, each weight rounded to float once.
    /// </summary>
    /// <param name="angleDegrees">The direction the edge travels, degrees clockwise on screen from +x (0 = left to right, 90 = top to bottom).</param>
    /// <param name="softness">The soft band's width in pixels; 0 = a hard edge.</param>
    /// <param name="profile">How the soft band ramps (linear by default).</param>
    /// <returns>The transition.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the angle is not finite, <paramref name="softness"/> is negative, NaN or infinite, or the profile is unknown.</exception>
    public static DrawingTransition AngledWipe(float angleDegrees, float softness = 0f, DrawingWipeProfile profile = DrawingWipeProfile.Linear)
    {
        if (!float.IsFinite(angleDegrees)) { throw new ArgumentOutOfRangeException(nameof(angleDegrees)); }
        ValidateSoftness(softness);
        ValidateProfile(profile);
        return new DrawingTransition(DrawingTransitionKind.AngledWipe, DrawingTransitionDirection.Right, softness, Color.Transparent,
            angleDegrees, default, profile);
    }

    /// <summary>
    /// An IRIS: a circle grows from <paramref name="center"/> until it covers the whole frame, the
    /// incoming frame inside it. With r the distance of a pixel centre from the centre and
    /// <c>far</c> the distance of the farthest frame corner, the circle's inner edge is at
    /// <c>inner = -s + fraction * (far + s)</c>. Hard edge: weight 1 where <c>r &lt; inner</c>; soft
    /// edge: <c>weight = profile(clamp((inner + s - r) / s, 0, 1))</c>. For an iris closing, swap
    /// the frames and run the fraction from 1 to 0. Double arithmetic with Math.Sqrt (exact);
    /// each weight rounded to float once.
    /// </summary>
    /// <param name="center">The circle's centre, pixels of the frame (it may lie outside the frame).</param>
    /// <param name="softness">The soft band's width in pixels; 0 = a hard edge.</param>
    /// <param name="profile">How the soft band ramps (linear by default).</param>
    /// <returns>The transition.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the centre is not finite, <paramref name="softness"/> is negative, NaN or infinite, or the profile is unknown.</exception>
    public static DrawingTransition Iris(PointF center, float softness = 0f, DrawingWipeProfile profile = DrawingWipeProfile.Linear)
    {
        if (!float.IsFinite(center.X) || !float.IsFinite(center.Y)) { throw new ArgumentOutOfRangeException(nameof(center)); }
        ValidateSoftness(softness);
        ValidateProfile(profile);
        return new DrawingTransition(DrawingTransitionKind.Iris, DrawingTransitionDirection.Right, softness, Color.Transparent,
            0f, center, profile);
    }

    /// <summary>
    /// A slide: the incoming frame travels in <paramref name="direction"/> and covers the outgoing
    /// frame, which stays still.
    /// </summary>
    /// <param name="direction">The way the incoming frame travels.</param>
    /// <returns>The transition.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the direction is unknown.</exception>
    public static DrawingTransition Slide(DrawingTransitionDirection direction)
    {
        ValidateDirection(direction);
        return new DrawingTransition(DrawingTransitionKind.Slide, direction, 0f, Color.Transparent);
    }

    /// <summary>
    /// A push: the incoming frame travels in <paramref name="direction"/> and pushes the outgoing
    /// frame out of the picture ahead of it.
    /// </summary>
    /// <param name="direction">The way both frames travel.</param>
    /// <returns>The transition.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the direction is unknown.</exception>
    public static DrawingTransition Push(DrawingTransitionDirection direction)
    {
        ValidateDirection(direction);
        return new DrawingTransition(DrawingTransitionKind.Push, direction, 0f, Color.Transparent);
    }

    /// <summary>
    /// A fade through a colour: for fractions below 0.5 the outgoing frame mixes towards
    /// <paramref name="color"/> by <c>2 * fraction</c>; from 0.5 the colour mixes towards the
    /// incoming frame by <c>2 * fraction - 1</c>. At exactly 0.5 the frame is the colour. A
    /// transparent colour fades through transparency.
    /// </summary>
    /// <param name="color">The colour in the middle (straight alpha; float images use <c>byte / 255f</c>).</param>
    /// <returns>The transition.</returns>
    public static DrawingTransition FadeThroughColor(Color color)
        => new DrawingTransition(DrawingTransitionKind.FadeThroughColor, DrawingTransitionDirection.Right, 0f, color);

    /// <summary>
    /// Applies the transition to two 8-bit straight-alpha RGBA frames (tightly packed, row-major).
    /// For Dissolve, Wipe and FadeThroughColor the destination may be the same memory as either
    /// frame; for Slide and Push it must not overlap them.
    /// </summary>
    /// <param name="from">The outgoing frame, at least <c>width * height * 4</c> bytes.</param>
    /// <param name="to">The incoming frame, at least <c>width * height * 4</c> bytes.</param>
    /// <param name="destination">Receives the frame, at least <c>width * height * 4</c> bytes.</param>
    /// <param name="width">The frame width in pixels.</param>
    /// <param name="height">The frame height in pixels.</param>
    /// <param name="fraction">0 = outgoing, 1 = incoming; clamped to 0..1.</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a dimension is less than 1 or <paramref name="fraction"/> is NaN.</exception>
    /// <exception cref="ArgumentException">Thrown when a buffer is too small, or a slide or push destination overlaps a frame.</exception>
    public void Apply(ReadOnlySpan<byte> from, ReadOnlySpan<byte> to, Span<byte> destination, int width, int height, float fraction)
    {
        if (width < 1) { throw new ArgumentOutOfRangeException(nameof(width)); }
        if (height < 1) { throw new ArgumentOutOfRangeException(nameof(height)); }
        if ((long)width * height * 4 > Array.MaxLength) { throw new ArgumentOutOfRangeException(nameof(height)); }
        int length = width * height * 4;
        if (from.Length < length) { throw new ArgumentException("The outgoing frame is too small.", nameof(from)); }
        if (to.Length < length) { throw new ArgumentException("The incoming frame is too small.", nameof(to)); }
        if (destination.Length < length) { throw new ArgumentException("The destination is too small.", nameof(destination)); }
        float f = ClampFraction(fraction);
        from = from.Slice(0, length);
        to = to.Slice(0, length);
        destination = destination.Slice(0, length);

        switch (Kind)
        {
            case DrawingTransitionKind.Dissolve:
                for (int o = 0; o < length; o += 4) { PlaneKernels.MixBytes(from, to, destination, o, f); }
                break;
            case DrawingTransitionKind.FadeThroughColor:
                FadeBytes(from, to, destination, f);
                break;
            case DrawingTransitionKind.Wipe:
                WipeBytes(from, to, destination, width, height, f);
                break;
            case DrawingTransitionKind.AngledWipe:
            case DrawingTransitionKind.Iris:
                EdgeBytes(from, to, destination, width, height, f);
                break;
            default:
                if (destination.Overlaps(from) || destination.Overlaps(to))
                {
                    throw new ArgumentException("A slide or push needs a destination separate from both frames.", nameof(destination));
                }
                MoveBytes(from, to, destination, width, height, f);
                break;
        }
    }

    //---------------------------------------------------------------------------------------------

    private static void ValidateDirection(DrawingTransitionDirection direction)
    {
        if (direction < DrawingTransitionDirection.Left || direction > DrawingTransitionDirection.Down)
        {
            throw new ArgumentOutOfRangeException(nameof(direction));
        }
    }

    private static void ValidateSoftness(float softness)
    {
        if (!(softness >= 0f) || float.IsInfinity(softness)) { throw new ArgumentOutOfRangeException(nameof(softness)); }
    }

    private static void ValidateProfile(DrawingWipeProfile profile)
    {
        if (profile != DrawingWipeProfile.Linear && profile != DrawingWipeProfile.Smooth) { throw new ArgumentOutOfRangeException(nameof(profile)); }
    }

    private static float ClampFraction(float fraction)
    {
        if (float.IsNaN(fraction)) { throw new ArgumentOutOfRangeException(nameof(fraction)); }
        return fraction < 0f ? 0f : (fraction > 1f ? 1f : fraction);
    }

    private bool IsHorizontal => Direction == DrawingTransitionDirection.Left || Direction == DrawingTransitionDirection.Right;

    //Weight of the incoming frame for a pixel whose centre is `centre` pixels from the start side
    private float WipeWeight(float centre, int extent, float fraction)
    {
        if (Softness > 0f)
        {
            float lead = fraction * (extent + Softness);
            float w = PlaneKernels.Clamp01((lead - centre) / Softness);
            return Profile == DrawingWipeProfile.Smooth ? (float)Smoothstep(w) : w;
        }
        return centre < fraction * extent ? 1f : 0f;
    }

    private static double Smoothstep(double x)
    {
        x = x < 0.0 ? 0.0 : (x > 1.0 ? 1.0 : x);
        return x * x * (3.0 - (2.0 * x));
    }

    //Where an angled wipe's or an iris's edge is for one frame and fraction (frame units: pixels of
    //  a plane frame, device pixels of a layer's frame). `scale` multiplies the softness and the
    //  iris centre (1 for a plane frame; device pixels per calibrated unit for a layer)
    internal readonly struct EdgeGeometry
    {
        private readonly DrawingTransition _owner;
        private readonly double _cos, _sin, _start, _width, _centerX, _centerY;

        internal EdgeGeometry(DrawingTransition owner, double frameWidth, double frameHeight, double fraction, double scale)
        {
            _owner = owner;
            double s = owner.Softness * scale;
            _width = s;
            _cos = 0.0;
            _sin = 0.0;
            _centerX = 0.0;
            _centerY = 0.0;
            if (owner.Kind == DrawingTransitionKind.Iris)
            {
                _centerX = owner.Center.X * scale;
                _centerY = owner.Center.Y * scale;
                double far = Math.Max(Math.Max(Distance(0.0, 0.0, _centerX, _centerY), Distance(frameWidth, 0.0, _centerX, _centerY)),
                    Math.Max(Distance(frameWidth, frameHeight, _centerX, _centerY), Distance(0.0, frameHeight, _centerX, _centerY)));
                _start = -s + (fraction * (far + s));
                return;
            }
            double angle = owner.AngleDegrees * Math.PI / 180.0;
            _cos = Math.Cos(angle);
            _sin = Math.Sin(angle);
            double t0 = 0.0, t1 = frameWidth * _cos, t2 = (frameWidth * _cos) + (frameHeight * _sin), t3 = frameHeight * _sin;
            double tMin = Math.Min(Math.Min(t0, t1), Math.Min(t2, t3)), tMax = Math.Max(Math.Max(t0, t1), Math.Max(t2, t3));
            _start = tMin - s + (fraction * (tMax - tMin + s));
        }

        private static double Distance(double x, double y, double cx, double cy)
        {
            double dx = x - cx, dy = y - cy;
            return Math.Sqrt((dx * dx) + (dy * dy));
        }

        //The incoming frame's weight at a point of the frame (a pixel centre)
        internal float WeightAt(double x, double y)
        {
            double along;
            if (_owner.Kind == DrawingTransitionKind.Iris)
            {
                along = Distance(x, y, _centerX, _centerY);
            }
            else
            {
                along = (x * _cos) + (y * _sin);
            }
            if (!(_width > 0.0)) { return along < _start ? 1f : 0f; }
            double w = (_start + _width - along) / _width;
            w = w < 0.0 ? 0.0 : (w > 1.0 ? 1.0 : w);
            return (float)(_owner.Profile == DrawingWipeProfile.Smooth ? Smoothstep(w) : w);
        }
    }

    //The incoming layer's weight at a point of a layer's frame (frame units relative to the frame's
    //  origin; `scale` as for EdgeGeometry), for the kinds a layer transition weighs: dissolves
    //  (the fraction), the four-direction wipes and the angled and iris wipes
    internal Func<double, double, float> CreateLayerWeigher(double frameWidth, double frameHeight, float fraction, double scale)
    {
        if (Kind == DrawingTransitionKind.AngledWipe || Kind == DrawingTransitionKind.Iris)
        {
            var geometry = new EdgeGeometry(this, frameWidth, frameHeight, fraction, scale);
            return (x, y) => geometry.WeightAt(x, y);
        }
        return (x, y) => LayerWeight(x, y, frameWidth, frameHeight, fraction, scale);
    }

    internal float LayerWeight(double x, double y, double frameWidth, double frameHeight, float fraction, double scale)
    {
        switch (Kind)
        {
            case DrawingTransitionKind.Dissolve:
                return fraction;
            case DrawingTransitionKind.Wipe:
            {
                bool horizontal = IsHorizontal;
                double extent = horizontal ? frameWidth : frameHeight;
                double centre = Direction switch
                {
                    DrawingTransitionDirection.Right => x,
                    DrawingTransitionDirection.Left => frameWidth - x,
                    DrawingTransitionDirection.Down => y,
                    _ => frameHeight - y,
                };
                double s = Softness * scale;
                if (!(s > 0.0)) { return centre < fraction * extent ? 1f : 0f; }
                double w = ((fraction * (extent + s)) - centre) / s;
                w = w < 0.0 ? 0.0 : (w > 1.0 ? 1.0 : w);
                return (float)(Profile == DrawingWipeProfile.Smooth ? Smoothstep(w) : w);
            }
            case DrawingTransitionKind.AngledWipe:
            case DrawingTransitionKind.Iris:
                return new EdgeGeometry(this, frameWidth, frameHeight, fraction, scale).WeightAt(x, y);
            default:
                return 1f;
        }
    }

    //One weight per pixel for an angled wipe or an iris, at the pixel centres
    private float[] EdgeWeightValues(int width, int height, float fraction)
    {
        var geometry = new EdgeGeometry(this, width, height, fraction, 1.0);
        var weights = new float[width * height];
        PlaneKernels.ForRows(height, weights.Length, y =>
        {
            double cy = y + 0.5;
            int row = y * width;
            for (int x = 0; x < width; x++) { weights[row + x] = geometry.WeightAt(x + 0.5, cy); }
        });
        return weights;
    }

    private void EdgeBytes(ReadOnlySpan<byte> from, ReadOnlySpan<byte> to, Span<byte> destination, int width, int height, float fraction)
    {
        float[] weights = EdgeWeightValues(width, height, fraction);
        for (int i = 0, o = 0; i < weights.Length; i++, o += 4)
        {
            PlaneKernels.MixBytes(from, to, destination, o, weights[i]);
        }
    }

    //The incoming frame's weight per pixel of a frame of this size (0..1), for any wipe kind -
    //  what SessionWipe cuts its two pictures with
    internal float[] GetWipeWeights(int width, int height, float fraction)
    {
        float f = ClampFraction(fraction);
        if (Kind == DrawingTransitionKind.AngledWipe || Kind == DrawingTransitionKind.Iris) { return EdgeWeightValues(width, height, f); }
        if (Kind != DrawingTransitionKind.Wipe) { throw new InvalidOperationException("Only wipes have per-pixel weights."); }
        float[] line = WipeLine(width, height, f);
        var weights = new float[width * height];
        bool horizontal = IsHorizontal;
        for (int y = 0; y < height; y++)
        {
            Span<float> row = weights.AsSpan(y * width, width);
            if (horizontal) { line.AsSpan().CopyTo(row); }
            else { row.Fill(line[y]); }
        }
        return weights;
    }

    //One weight per column (horizontal wipes) or per row (vertical wipes)
    private float[] WipeLine(int width, int height, float fraction)
    {
        int extent = IsHorizontal ? width : height;
        var weights = new float[extent];
        for (int i = 0; i < extent; i++)
        {
            bool fromStart = Direction == DrawingTransitionDirection.Right || Direction == DrawingTransitionDirection.Down;
            float centre = fromStart ? i + 0.5f : (extent - i) - 0.5f;
            weights[i] = WipeWeight(centre, extent, fraction);
        }
        return weights;
    }

    private void WipeBytes(ReadOnlySpan<byte> from, ReadOnlySpan<byte> to, Span<byte> destination, int width, int height, float fraction)
    {
        float[] line = WipeLine(width, height, fraction);
        bool horizontal = IsHorizontal;
        for (int y = 0, o = 0; y < height; y++)
        {
            for (int x = 0; x < width; x++, o += 4)
            {
                PlaneKernels.MixBytes(from, to, destination, o, horizontal ? line[x] : line[y]);
            }
        }
    }

    private void FadeBytes(ReadOnlySpan<byte> from, ReadOnlySpan<byte> to, Span<byte> destination, float fraction)
    {
        Rgba32 c = Color.ToRgba32();
        bool first = fraction < 0.5f;
        float t = first ? fraction * 2f : (fraction * 2f) - 1f;
        for (int o = 0; o < destination.Length; o += 4)
        {
            if (first)
            {
                PlaneKernels.MixBytes(from[o], from[o + 1], from[o + 2], from[o + 3], c.R, c.G, c.B, c.A, t, destination, o);
            }
            else
            {
                PlaneKernels.MixBytes(c.R, c.G, c.B, c.A, to[o], to[o + 1], to[o + 2], to[o + 3], t, destination, o);
            }
        }
    }

    //A copy instruction for slides and pushes: `length` pixels from (sourceX, sourceY) of the
    //  incoming (FromIncoming) or outgoing frame to (destinationX, destinationY)
    private readonly struct Segment
    {
        public Segment(bool fromIncoming, int sourceX, int sourceY, int destinationX, int destinationY, int length)
        {
            FromIncoming = fromIncoming;
            SourceX = sourceX;
            SourceY = sourceY;
            DestinationX = destinationX;
            DestinationY = destinationY;
            Length = length;
        }

        public bool FromIncoming { get; }

        public int SourceX { get; }

        public int SourceY { get; }

        public int DestinationX { get; }

        public int DestinationY { get; }

        public int Length { get; }
    }

    private List<Segment> MoveSegments(int width, int height, float fraction)
    {
        var segments = new List<Segment>();
        bool push = Kind == DrawingTransitionKind.Push;
        if (IsHorizontal)
        {
            int offset = Offset(fraction, width);
            for (int y = 0; y < height; y++)
            {
                if (Direction == DrawingTransitionDirection.Right)
                {
                    //incoming enters from the left edge
                    AddSegment(segments, true, width - offset, y, 0, y, offset);
                    AddSegment(segments, false, push ? 0 : offset, y, offset, y, width - offset);
                }
                else
                {
                    //incoming enters from the right edge
                    AddSegment(segments, false, push ? offset : 0, y, 0, y, width - offset);
                    AddSegment(segments, true, 0, y, width - offset, y, offset);
                }
            }
        }
        else
        {
            int offset = Offset(fraction, height);
            for (int y = 0; y < height; y++)
            {
                if (Direction == DrawingTransitionDirection.Down)
                {
                    //incoming enters from the top edge
                    if (y < offset) { AddSegment(segments, true, 0, y + height - offset, 0, y, width); }
                    else { AddSegment(segments, false, 0, push ? y - offset : y, 0, y, width); }
                }
                else
                {
                    //incoming enters from the bottom edge
                    if (y >= height - offset) { AddSegment(segments, true, 0, y - (height - offset), 0, y, width); }
                    else { AddSegment(segments, false, 0, push ? y + offset : y, 0, y, width); }
                }
            }
        }
        return segments;
    }

    private static void AddSegment(List<Segment> segments, bool fromIncoming, int sourceX, int sourceY, int destinationX, int destinationY, int length)
    {
        if (length > 0) { segments.Add(new Segment(fromIncoming, sourceX, sourceY, destinationX, destinationY, length)); }
    }

    private static int Offset(float fraction, int extent)
    {
        int offset = (int)MathF.Floor((fraction * extent) + 0.5f);
        return offset < 0 ? 0 : (offset > extent ? extent : offset);
    }

    private void MoveBytes(ReadOnlySpan<byte> from, ReadOnlySpan<byte> to, Span<byte> destination, int width, int height, float fraction)
    {
        foreach (Segment s in MoveSegments(width, height, fraction))
        {
            ReadOnlySpan<byte> source = s.FromIncoming ? to : from;
            source.Slice(((s.SourceY * width) + s.SourceX) * 4, s.Length * 4)
                .CopyTo(destination.Slice(((s.DestinationY * width) + s.DestinationX) * 4, s.Length * 4));
        }
    }

}
