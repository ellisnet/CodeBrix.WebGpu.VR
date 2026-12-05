using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Shapes;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>
/// One brushstroke of a <see cref="BrushStrokeSet"/> as plain data: the geometry of a
/// <see cref="BrushStrokeShape"/> (centre, length, width, angle, bend, profile), its colour, how much
/// paint it carries, its brush tip and anchors, and when it is painted. Units are the set's own
/// calibrated coordinates; the angle is in DEGREES clockwise on screen from +x.
/// <para>
/// THE GEOMETRY is BrushStrokeShape's formula: in the stroke's own axes (s from -0.5 at the first
/// tip to +0.5 at the other) the centre line sits <c>Bend x Length x (4 s^2 - 1)</c> across the axis
/// and the half width is <c>Width / 2 x sqrt(max(0, 1 - |2 s|^Profile))</c>.
/// </para>
/// <para>
/// PAINTING IT ON: the brush touches down at <see cref="StartTime"/> (session seconds) and lifts at
/// <see cref="EndTime"/>, when the stroke is whole; <see cref="ProgressAt"/> is how much is painted at
/// a time. A record whose start and end are both <see cref="Always"/> is always whole.
/// </para>
/// <para>
/// The properties are plain values (use <c>with</c> to make a changed copy); a
/// <see cref="BrushStrokeSet"/> checks every record once when it is made, with a message that names
/// the record and what is wrong.
/// </para>
/// </summary>
public struct BrushStrokeRecord : IEquatable<BrushStrokeRecord>
{
    /// <summary>The start and end of a stroke that is always whole: a time before every time a session is shown at.</summary>
    public const float Always = -1.0e30f;

    /// <summary>
    /// A stroke always fully painted (start = end = <see cref="Always"/>): straight, the default
    /// profile, load 1, no tip, anchor 0, seed 0.
    /// </summary>
    /// <param name="center">The centre of the stroke (the middle of its axis), set coordinates.</param>
    /// <param name="length">The length, end to end (positive).</param>
    /// <param name="width">The width at the middle (positive).</param>
    /// <param name="angle">The direction, degrees clockwise on screen from +x.</param>
    /// <param name="color">The stroke's own colour (straight sRGB).</param>
    public BrushStrokeRecord(PointF center, float length, float width, float angle, Color color)
    {
        Center = center;
        Length = length;
        Width = width;
        Angle = angle;
        Bend = 0f;
        Profile = BrushStrokeShape.DefaultProfile;
        Color = color;
        Load = 1f;
        Tip = 0;
        FirstAnchor = 0;
        SecondAnchor = 0;
        AnchorBlend = 0f;
        StartTime = Always;
        EndTime = Always;
        Seed = 0;
    }

    /// <summary>The centre of the stroke (the middle of its axis), set coordinates.</summary>
    public PointF Center { get; set; }

    /// <summary>The length, end to end: positive.</summary>
    public float Length { get; set; }

    /// <summary>The width at the middle: positive.</summary>
    public float Width { get; set; }

    /// <summary>The direction, degrees clockwise on screen from +x.</summary>
    public float Angle { get; set; }

    /// <summary>How far it bows sideways at the middle, a fraction of its length (0 = straight).</summary>
    public float Bend { get; set; }

    /// <summary>The exponent of the width profile, positive (<see cref="BrushStrokeShape.DefaultProfile"/> = 4).</summary>
    public float Profile { get; set; }

    /// <summary>The stroke's own colour (straight sRGB).</summary>
    public Color Color { get; set; }

    /// <summary>How much paint it carries, 0..1: a factor on its alpha (and, with a surface finish, on its thickness). 1 by default.</summary>
    public float Load { get; set; }

    /// <summary>Which brush tip of the drawing shape paints it, a 1-based index into the shape's tips: 0 = no picture (a solid lozenge, the default).</summary>
    public ushort Tip { get; set; }

    /// <summary>The first anchor of the drawing shape it follows (an index into the shape's anchors; 0 by default).</summary>
    public ushort FirstAnchor { get; set; }

    /// <summary>The second anchor of the drawing shape it follows (0 by default).</summary>
    public ushort SecondAnchor { get; set; }

    /// <summary>Between the two anchors: 0 = the first only (the default) .. 1 = the second only; the two transforms mixed linearly.</summary>
    public float AnchorBlend { get; set; }

    /// <summary>Session seconds the brush touches down (<see cref="Always"/> by default).</summary>
    public float StartTime { get; set; }

    /// <summary>Session seconds it lifts, the stroke whole (<see cref="Always"/> by default).</summary>
    public float EndTime { get; set; }

    /// <summary>The stroke's own variation number (boil, broken colour, tip mirroring). 0 by default.</summary>
    public uint Seed { get; set; }

    /// <summary>
    /// How much is painted at a time, 0..1 from the first tip: when <see cref="EndTime"/> is at or
    /// before <see cref="StartTime"/>, 1 from the start on and 0 before; otherwise
    /// <c>clamp((t - start) / (end - start), 0, 1)</c> (computed in double). A time that is NaN gives 0.
    /// </summary>
    /// <param name="seconds">The time, session seconds (minus the drawing shape's time offset).</param>
    /// <returns>The painted fraction.</returns>
    public readonly float ProgressAt(double seconds)
    {
        double start = StartTime, end = EndTime;
        if (!(seconds >= start)) { return 0f; }
        if (end <= start) { return 1f; }
        return (float)Math.Clamp((seconds - start) / (end - start), 0.0, 1.0);
    }

    /// <summary>True when the brush has touched down at a time (<c>start &lt;= time</c>; the stroke may still show nothing at exactly its start).</summary>
    /// <param name="seconds">The time.</param>
    /// <returns>Whether it has started.</returns>
    public readonly bool HasStarted(double seconds) => seconds >= StartTime;

    /// <summary>
    /// The CPU twin: the <see cref="BrushStrokeShape"/> this record draws at a time (for masks,
    /// tests, small counts) - its geometry, its colour with the alpha multiplied by the load
    /// (rounded half away from zero), painted to <see cref="ProgressAt"/>. Tips, anchors and seeds
    /// are the drawing shape's business and play no part.
    /// </summary>
    /// <param name="seconds">The time.</param>
    /// <returns>The shape.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the geometry is unusable (BrushStrokeShape's checks).</exception>
    public readonly BrushStrokeShape ToShape(double seconds)
    {
        Rgba32 c = Color.ToRgba32();
        float load = Single.IsNaN(Load) ? 0f : Math.Clamp(Load, 0f, 1f);
        byte alpha = (byte)Math.Clamp(MathF.Round(c.A * load, MidpointRounding.AwayFromZero), 0f, 255f);
        var shape = new BrushStrokeShape(Center.X, Center.Y, Length, Width, Angle, Bend, Profile, Color.FromRgba(c.R, c.G, c.B, alpha));
        shape.Progress = ProgressAt(seconds);
        return shape;
    }

    /// <summary>
    /// A record of a shape's geometry and colour, always whole, the other values as the constructor
    /// sets them. A record has a colour of its own, so a shape that takes its layer's colour or is
    /// painted by a fill gives opaque black: set the record's colour. The shape's progress is not
    /// carried: a record's painting-on is its start and end.
    /// </summary>
    /// <param name="shape">The shape.</param>
    /// <returns>The record.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="shape"/> is null.</exception>
    public static BrushStrokeRecord FromShape(BrushStrokeShape shape)
    {
        if (shape == null) { throw new ArgumentNullException(nameof(shape)); }
        return new BrushStrokeRecord(new PointF(shape.CenterX, shape.CenterY), shape.Length, shape.Width, shape.Angle,
            shape.Fill == null && shape.Color.HasValue ? shape.Color.Value : CodeBrix.Imaging.Color.Black)
        {
            Bend = shape.Bend,
            Profile = shape.Profile,
        };
    }

    /// <summary>
    /// A box that holds the whole stroke (bend included), set coordinates: the box of the stroke's own
    /// rectangle - its length along the axis, across it from the bow's furthest point to the width's
    /// edges - turned by its angle (computed in double). It is the outline's own box for a stroke
    /// along an axis, and may be a little larger for a turned one.
    /// </summary>
    /// <returns>The box.</returns>
    public readonly RectangleF GetBounds()
    {
        double halfLength = Length / 2.0;
        double halfWidth = Width / 2.0;
        double bow = -(double)Bend * Length;
        double acrossLow = Math.Min(bow, 0.0) - halfWidth, acrossHigh = Math.Max(bow, 0.0) + halfWidth;
        double radians = Angle * (Math.PI / 180.0);
        double cos = Math.Cos(radians), sin = Math.Sin(radians);
        double left = Double.PositiveInfinity, top = Double.PositiveInfinity, right = Double.NegativeInfinity, bottom = Double.NegativeInfinity;
        foreach (double along in new[] { -halfLength, halfLength })
        {
            foreach (double across in new[] { acrossLow, acrossHigh })
            {
                double x = Center.X + (along * cos) - (across * sin);
                double y = Center.Y + (along * sin) + (across * cos);
                left = Math.Min(left, x);
                right = Math.Max(right, x);
                top = Math.Min(top, y);
                bottom = Math.Max(bottom, y);
            }
        }
        return new RectangleF((float)left, (float)top, (float)(right - left), (float)(bottom - top));
    }

    //The checks a set makes, with the reference crate's messages; null when the record is usable
    internal readonly string Validate()
    {
        if (!Single.IsFinite(Center.X) || !Single.IsFinite(Center.Y)) { return "A brushstroke's centre must be a finite point."; }
        if (!Single.IsFinite(Length) || Length <= 0f) { return "A brushstroke's length must be a positive, finite distance."; }
        if (!Single.IsFinite(Width) || Width <= 0f) { return "A brushstroke's width must be a positive, finite distance."; }
        if (!Single.IsFinite(Angle)) { return "A brushstroke's angle must be a finite number of degrees."; }
        if (!Single.IsFinite(Bend)) { return "A brushstroke's bend must be a finite fraction of its length (0 for straight)."; }
        if (!Single.IsFinite(Profile) || Profile <= 0f) { return "A brushstroke's profile must be a positive, finite exponent (4 is the default)."; }
        if (!Single.IsFinite(StartTime) || !Single.IsFinite(EndTime))
        {
            return "A brushstroke's start and end must be finite seconds (BrushStrokeRecord.Always for a stroke that is always whole).";
        }
        if (EndTime < StartTime) { return "A brushstroke's end must not be before its start."; }
        if (!(Load >= 0f && Load <= 1f)) { return "A brushstroke's load must be a fraction, 0..1."; }
        if (!(AnchorBlend >= 0f && AnchorBlend <= 1f)) { return "A brushstroke's anchor blend must be a fraction, 0..1 (0 = the first anchor only)."; }
        return null;
    }

    /// <inheritdoc />
    public readonly bool Equals(BrushStrokeRecord other)
        => Center.Equals(other.Center) && Length.Equals(other.Length) && Width.Equals(other.Width) && Angle.Equals(other.Angle)
            && Bend.Equals(other.Bend) && Profile.Equals(other.Profile) && Color.ToRgba32().Equals(other.Color.ToRgba32())
            && Load.Equals(other.Load) && Tip == other.Tip && FirstAnchor == other.FirstAnchor && SecondAnchor == other.SecondAnchor
            && AnchorBlend.Equals(other.AnchorBlend) && StartTime.Equals(other.StartTime) && EndTime.Equals(other.EndTime) && Seed == other.Seed;

    /// <inheritdoc />
    public override readonly bool Equals(object obj) => obj is BrushStrokeRecord other && Equals(other);

    /// <inheritdoc />
    public override readonly int GetHashCode()
        => HashCode.Combine(HashCode.Combine(Center, Length, Width, Angle, Bend, Profile), Color.ToRgba32().PackedValue,
            HashCode.Combine(Load, Tip, FirstAnchor, SecondAnchor, AnchorBlend, StartTime, EndTime, Seed));

    /// <summary>True when two records hold the same values.</summary>
    /// <param name="left">The first record.</param>
    /// <param name="right">The second record.</param>
    /// <returns>Whether they are equal.</returns>
    public static bool operator ==(BrushStrokeRecord left, BrushStrokeRecord right) => left.Equals(right);

    /// <summary>True when two records differ.</summary>
    /// <param name="left">The first record.</param>
    /// <param name="right">The second record.</param>
    /// <returns>Whether they differ.</returns>
    public static bool operator !=(BrushStrokeRecord left, BrushStrokeRecord right) => !left.Equals(right);

    /// <inheritdoc />
    public override readonly string ToString() => $"stroke at {Center} length {Length} width {Width} angle {Angle}";
}
