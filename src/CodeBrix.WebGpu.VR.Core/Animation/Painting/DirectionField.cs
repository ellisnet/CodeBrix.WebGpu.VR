using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Planes;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// Which way strokes should lie at every point of a rectangle: a field of ORIENTATIONS over a
/// rectangle of calibrated units - at each cell a direction (no head or tail: 0 and 180 degrees are
/// the same) and a strength 0..1 (how sure the field is there) - made from a picture's structure
/// (<c>FromPicture</c>), from noise (<see cref="FromNoise"/>) or from hand-placed guides
/// (<see cref="FromGuides"/>).
/// <para>
/// THE DOUBLED ANGLE: a direction theta is stored as the vector <c>(cos 2 theta, sin 2 theta)</c>, so
/// orientations blend correctly - a stroke at 179 degrees and one at 1 degree average to 0, not 90.
/// Angles are DEGREES clockwise on screen from +x (a brushstroke's unit); the field gives them in
/// (-90, 90].
/// </para>
/// <para>
/// SAMPLING: bilinear between cell centres on the doubled-angle vectors (and on the strengths);
/// outside its rectangle a field holds its edge values. Made at PLANNING time (once per painting or
/// keyframe), not per frame. Every function is deterministic: one thread, a fixed loop order, float
/// and double arithmetic (math-library calls: Math.Atan2, Math.Cos, Math.Sin, Math.Tan, Hypot, and
/// the planes' Gaussian blur) - the same bits in both packages. Immutable; two fields are equal when
/// their sizes, rectangles and values are.
/// </para>
/// </summary>
public sealed class DirectionField : IEquatable<DirectionField>
{
    //The largest field side, cells
    private const int MaxSide = 8192;

    private readonly int _width;
    private readonly int _height;
    private readonly RectangleF _destination;
    private readonly float[] _c;
    private readonly float[] _s;
    private readonly float[] _strength;

    private delegate void CellFunction(double x, double y, int index, out float c, out float s, out float strength);

    private DirectionField(int width, int height, RectangleF destination, float[] c, float[] s, float[] strength)
    {
        _width = width;
        _height = height;
        _destination = destination;
        _c = c;
        _s = s;
        _strength = strength;
    }

    /// <summary>The field's size, cells.</summary>
    public Size Size => new Size(_width, _height);

    /// <summary>The rectangle the field lies over, calibrated units.</summary>
    public RectangleF Destination => _destination;

    private static float[] Tensor(Size size, float[] values, float smoothing)
    {
        if (smoothing > 0f) { PlaneKernels.Blur(values, values, size.Width, size.Height, smoothing); }
        return values;
    }

    /// <summary>
    /// A field from noise: <see cref="DrawingNoise.Fractal(DrawingNoiseKind, double, double, long, int, double, double)"/>
    /// (or its 3D form with <see cref="NoiseFieldOptions.Z"/>; lacunarity 2, gain 0.5) at each cell
    /// centre's calibrated position times <paramref name="frequency"/>: angle =
    /// <c>BaseAngle + Turns x 180 x noise</c>, strength 1.
    /// </summary>
    /// <param name="size">The field's size, cells (1 x 1 to 8192 x 8192).</param>
    /// <param name="destination">The rectangle the field lies over, calibrated units.</param>
    /// <param name="kind">The noise kind.</param>
    /// <param name="seed">The noise's seed.</param>
    /// <param name="frequency">Noise cells per calibrated unit; a positive, finite number.</param>
    /// <param name="options">The z, turns, base angle and octaves; or <c>null</c> for the defaults.</param>
    /// <returns>The field.</returns>
    /// <exception cref="ArgumentException">Thrown when a value is unusable (the message says which).</exception>
    public static DirectionField FromNoise(Size size, RectangleF destination, DrawingNoiseKind kind, long seed, double frequency,
        NoiseFieldOptions options = null)
    {
        NoiseFieldOptions o = options ?? new NoiseFieldOptions();
        ValidateFrame(size, destination);
        if (!Double.IsFinite(frequency) || frequency <= 0)
        {
            throw new ArgumentException("The frequency must be a positive, finite number (noise cells per calibrated unit).", nameof(frequency));
        }
        if (!Single.IsFinite(o.Turns) || !Single.IsFinite(o.BaseAngle))
        {
            throw new ArgumentException("The turns and the base angle must be finite.", nameof(options));
        }
        if (o.Z.HasValue && !Double.IsFinite(o.Z.Value)) { throw new ArgumentException("The noise's z must be finite.", nameof(options)); }
        if (o.Octaves < 1 || o.Octaves > 30) { throw new ArgumentException("The octaves must be 1 to 30.", nameof(options)); }
        if (!Enum.IsDefined(kind)) { throw new ArgumentException("The noise kind is not defined.", nameof(kind)); }
        int octaves = o.Octaves;
        double? z = o.Z;
        double turns = o.Turns, baseAngle = o.BaseAngle;
        return WithCells(size, destination, (double x, double y, int _, out float c, out float s, out float strength) =>
        {
            double n = z.HasValue
                ? DrawingNoise.Fractal(kind, x * frequency, y * frequency, z.Value, seed, octaves)
                : DrawingNoise.Fractal(kind, x * frequency, y * frequency, seed, octaves);
            Doubled(baseAngle + (turns * 180.0 * n), out c, out s);
            strength = 1f;
        });
    }

    /// <summary>
    /// A field from hand-placed guides: at each cell the guides' doubled-angle vectors summed, each
    /// weighted by its pull (see <see cref="DirectionGuide"/>). The direction is the sum's; the
    /// strength is how far the guides agree there (the sum's length over the total pull: 1 for one
    /// guide, less where they disagree; 0 where no guide reaches - the direction there is 0).
    /// </summary>
    /// <param name="size">The field's size, cells (1 x 1 to 8192 x 8192).</param>
    /// <param name="destination">The rectangle the field lies over, calibrated units.</param>
    /// <param name="guides">The guides (none gives direction 0, strength 0 everywhere).</param>
    /// <returns>The field.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="guides"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the size or destination is unusable, or a guide is (the message names it).</exception>
    public static DirectionField FromGuides(Size size, RectangleF destination, IReadOnlyList<DirectionGuide> guides)
    {
        if (guides == null) { throw new ArgumentNullException(nameof(guides)); }
        ValidateFrame(size, destination);
        var prepared = new DirectionGuide.Prepared[guides.Count];
        for (int i = 0; i < prepared.Length; i++)
        {
            if (guides[i] == null) { throw new ArgumentException($"Direction guide {i} is null.", nameof(guides)); }
            prepared[i] = guides[i].Prepare(i);
        }
        return WithCells(size, destination, (double x, double y, int _, out float c, out float s, out float strength) =>
        {
            double sc = 0, ss = 0, total = 0;
            foreach (DirectionGuide.Prepared guide in prepared)
            {
                if (guide.TrySample(x, y, out double angle, out double w))
                {
                    double r = (2.0 * angle) * (Math.PI / 180.0);
                    sc += w * Math.Cos(r);
                    ss += w * Math.Sin(r);
                    total += w;
                }
            }
            double length = Double.Hypot(sc, ss);
            if (!(total > 0) || !(length > 0))
            {
                c = 1f;
                s = 0f;
                strength = 0f;
                return;
            }
            c = (float)(sc / length);
            s = (float)(ss / length);
            strength = (float)Math.Min(length / total, 1.0);
        });
    }

    /// <summary>The same field with every direction turned by <paramref name="degrees"/> (clockwise on screen).</summary>
    /// <param name="degrees">The turn, degrees.</param>
    /// <returns>The turned field.</returns>
    public DirectionField Rotated(float degrees)
    {
        Doubled(degrees, out float rc, out float rs);
        var c = new float[_c.Length];
        var s = new float[_s.Length];
        for (int k = 0; k < c.Length; k++)
        {
            c[k] = (_c[k] * rc) - (_s[k] * rs);
            s[k] = (_c[k] * rs) + (_s[k] * rc);
        }
        return new DirectionField(_width, _height, _destination, c, s, (float[])_strength.Clone());
    }

    /// <summary>The direction at a point, degrees clockwise from +x in (-90, 90] (bilinear on the doubled-angle vectors; edge values outside the rectangle).</summary>
    /// <param name="x">The x coordinate, calibrated units.</param>
    /// <param name="y">The y coordinate, calibrated units.</param>
    /// <returns>The direction.</returns>
    public float AngleAt(float x, float y)
    {
        VectorAt(x, y, out float c, out float s);
        return HalfAngle(c, s);
    }

    /// <summary>The strength at a point, 0..1 (bilinear; edge values outside the rectangle).</summary>
    /// <param name="x">The x coordinate, calibrated units.</param>
    /// <param name="y">The y coordinate, calibrated units.</param>
    /// <returns>The strength.</returns>
    public float StrengthAt(float x, float y) => PictureMeasures.Bilinear(_strength, _width, _height, _destination, x, y);

    /// <summary>
    /// The angle and bend of a stroke of <paramref name="length"/> centred at a point that follows the
    /// field: the angle is the field's at the centre; the bend comes from the turn between the
    /// directions at its two ends (<c>center -/+ length / 2</c> along that angle) - a circular arc's
    /// bow, <c>bend = tan(turn / 4) / 2</c>, the turn from the first tip's end to the other's
    /// (clockwise positive) - a brushstroke's sign, so the stroke curves the way the field does.
    /// </summary>
    /// <param name="center">The stroke's centre, calibrated units.</param>
    /// <param name="length">The stroke's length.</param>
    /// <returns>The angle (degrees) and the bend (a fraction of the length; 0 when not finite).</returns>
    public (float Angle, float Bend) StrokePose(PointF center, float length)
    {
        float angle = AngleAt(center.X, center.Y);
        double radians = angle * (Math.PI / 180.0);
        float dx = (float)(Math.Cos(radians) * length / 2.0), dy = (float)(Math.Sin(radians) * length / 2.0);
        float first = AngleAt(center.X - dx, center.Y - dy);
        float last = AngleAt(center.X + dx, center.Y + dy);
        double turn = WrapTurn(last - first);
        float bend = (float)(Math.Tan((turn / 4.0) * (Math.PI / 180.0)) / 2.0);
        return (angle, Single.IsFinite(bend) ? bend : 0f);
    }

    /// <summary>
    /// A streamline from a point: <paramref name="steps"/> steps of <paramref name="step"/> calibrated
    /// units along the field (midpoint rule), each step keeping the heading of the one before (a
    /// direction has no head, so the line does not turn back); the first heading is the field's angle
    /// at the start.
    /// </summary>
    /// <param name="start">The start, calibrated units.</param>
    /// <param name="step">The step length; a positive, finite distance (otherwise only the start is returned).</param>
    /// <param name="steps">The number of steps (0 or more).</param>
    /// <returns><c>steps + 1</c> points, the start first.</returns>
    public PointF[] Trace(PointF start, float step, int steps)
    {
        if (!Single.IsFinite(step) || step <= 0f || steps <= 0) { return new[] { start }; }
        var points = new PointF[steps + 1];
        points[0] = start;
        double first = AngleAt(start.X, start.Y) * (Math.PI / 180.0);
        double hx = Math.Cos(first), hy = Math.Sin(first);
        double px = start.X, py = start.Y, h = step;
        for (int i = 0; i < steps; i++)
        {
            Direction(px, py, hx, hy, out double d0x, out double d0y);
            double mx = px + (d0x * h / 2.0), my = py + (d0y * h / 2.0);
            Direction(mx, my, d0x, d0y, out double d1x, out double d1y);
            px += d1x * h;
            py += d1y * h;
            hx = d1x;
            hy = d1y;
            points[i + 1] = new PointF((float)px, (float)py);
        }
        return points;
    }

    //The field's direction at a point as a unit vector turned to agree with a heading
    private void Direction(double x, double y, double headingX, double headingY, out double dx, out double dy)
    {
        double r = AngleAt((float)x, (float)y) * (Math.PI / 180.0);
        dx = Math.Cos(r);
        dy = Math.Sin(r);
        if ((dx * headingX) + (dy * headingY) < 0)
        {
            dx = -dx;
            dy = -dy;
        }
    }

    /// <inheritdoc />
    public bool Equals(DirectionField other)
    {
        if (other is null) { return false; }
        if (ReferenceEquals(this, other)) { return true; }
        if (_width != other._width || _height != other._height || !_destination.Equals(other._destination)) { return false; }
        for (int k = 0; k < _c.Length; k++)
        {
            if (_c[k] != other._c[k] || _s[k] != other._s[k] || _strength[k] != other._strength[k]) { return false; }
        }
        return true;
    }

    /// <inheritdoc />
    public override bool Equals(object obj) => Equals(obj as DirectionField);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(_width, _height, _destination);

    private void VectorAt(float x, float y, out float c, out float s)
    {
        c = PictureMeasures.Bilinear(_c, _width, _height, _destination, x, y);
        s = PictureMeasures.Bilinear(_s, _width, _height, _destination, x, y);
    }

    private void UnitVectorAt(float x, float y, out float c, out float s)
    {
        VectorAt(x, y, out c, out s);
        float length = Single.Hypot(c, s);
        if (length > 1.0e-6f)
        {
            c /= length;
            s /= length;
            return;
        }
        //Cancelling neighbours: the nearest cell's own vector
        PictureMeasures.Axis(x, _destination.X, _destination.Width, _width, out int i, out _, out _);
        PictureMeasures.Axis(y, _destination.Y, _destination.Height, _height, out int j, out _, out _);
        int k = (j * _width) + i;
        c = _c[k];
        s = _s[k];
    }

    private static DirectionField WithCells(Size size, RectangleF destination, CellFunction cell)
    {
        int w = size.Width, h = size.Height;
        var c = new float[w * h];
        var s = new float[w * h];
        var strength = new float[w * h];
        for (int j = 0; j < h; j++)
        {
            for (int i = 0; i < w; i++)
            {
                double x = destination.X + ((i + 0.5) * destination.Width / w);
                double y = destination.Y + ((j + 0.5) * destination.Height / h);
                int k = (j * w) + i;
                cell(x, y, k, out c[k], out s[k], out strength[k]);
            }
        }
        return new DirectionField(w, h, destination, c, s, strength);
    }

    private static void ValidateFrame(Size size, RectangleF destination)
    {
        if (size.Width < 1 || size.Height < 1 || size.Width > MaxSide || size.Height > MaxSide)
        {
            throw new ArgumentException($"A direction field must be 1 x 1 to {MaxSide} x {MaxSide} cells.", nameof(size));
        }
        if (!Single.IsFinite(destination.X) || !Single.IsFinite(destination.Y) || !Single.IsFinite(destination.Width)
            || !Single.IsFinite(destination.Height) || !(destination.Width > 0f) || !(destination.Height > 0f))
        {
            throw new ArgumentException("The destination must be a finite rectangle with a positive width and height.", nameof(destination));
        }
    }

    //A direction (degrees) from its doubled-angle vector, in (-90, 90]; 0 for a zero vector
    private static float HalfAngle(float c, float s)
    {
        double a = Math.Atan2(s, c) * (180.0 / Math.PI) * 0.5;
        return (float)(a <= -90.0 ? a + 180.0 : a);
    }

    //The doubled-angle vector of a direction in degrees (double inside)
    private static void Doubled(double degrees, out float c, out float s)
    {
        double r = (2.0 * degrees) * (Math.PI / 180.0);
        c = (float)Math.Cos(r);
        s = (float)Math.Sin(r);
    }

    //A direction difference wrapped to (-90, 90] (directions have no head)
    private static float WrapTurn(float degrees)
    {
        float d = degrees % 180f;
        if (d > 90f) { d -= 180f; }
        else if (d <= -90f) { d += 180f; }
        return d;
    }
}
