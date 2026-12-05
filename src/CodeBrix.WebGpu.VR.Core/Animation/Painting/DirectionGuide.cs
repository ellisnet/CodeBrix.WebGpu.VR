using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Paths;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// A hand-placed guide for <see cref="DirectionField.FromGuides"/>: strokes along a path, round a
/// point, away from a point, or one way. Each guide gives a direction at every point within its
/// <see cref="Reach"/> (calibrated units; <see cref="float.PositiveInfinity"/> = everywhere) and pulls
/// with its <see cref="Weight"/> (0 or more), falling off with distance:
/// <c>weight / (1 + d^2) x (1 - (d / reach)^2)^2</c> (the last factor 1 for an infinite reach), d
/// the distance to the path or centre. Angles are DEGREES clockwise on screen from +x; a direction
/// has no head or tail (0 and 180 degrees are the same). Guides are checked when a field is made
/// from them (the error names the guide).
/// </summary>
public sealed class DirectionGuide
{
    private DirectionGuide(DirectionGuideKind kind, PathGeometry path, PointF center, float angle, float inward, float reach, float weight)
    {
        Kind = kind;
        Path = path;
        Center = center;
        Angle = angle;
        Inward = inward;
        Reach = reach;
        Weight = weight;
    }

    /// <summary>Strokes follow a path (its tangent at the nearest point), within <paramref name="reach"/> of it.</summary>
    /// <param name="path">The path (its curves flattened at the default tolerance, 0.25).</param>
    /// <param name="reach">How far from the path it reaches; positive (infinity for everywhere).</param>
    /// <param name="weight">How strongly it pulls; 0 or more.</param>
    /// <returns>The guide.</returns>
    public static DirectionGuide Along(PathGeometry path, float reach, float weight = 1f)
        => new DirectionGuide(DirectionGuideKind.Along, path, default, 0f, 0f, reach, weight);

    /// <summary>
    /// Strokes circle a point (a swirl: tangential), turned <paramref name="inward"/> degrees from the
    /// tangent: 0 = circles; positive = a spiral that comes IN going clockwise round the centre on
    /// screen (and out going anticlockwise - a direction has no head), negative the mirror spiral.
    /// A point exactly at the centre has no direction and no pull.
    /// </summary>
    /// <param name="center">The centre of the swirl.</param>
    /// <param name="reach">How far from the centre it reaches; positive (infinity for everywhere).</param>
    /// <param name="inward">Degrees the direction is turned from the tangent towards the centre.</param>
    /// <param name="weight">How strongly it pulls; 0 or more.</param>
    /// <returns>The guide.</returns>
    public static DirectionGuide Around(PointF center, float reach, float inward = 0f, float weight = 1f)
        => new DirectionGuide(DirectionGuideKind.Around, null, center, 0f, inward, reach, weight);

    /// <summary>Strokes point away from (and so towards) a point: rays of light, a halo. A point exactly at the centre has no direction and no pull.</summary>
    /// <param name="center">The point the rays leave.</param>
    /// <param name="reach">How far from the point it reaches; positive (infinity for everywhere).</param>
    /// <param name="weight">How strongly it pulls; 0 or more.</param>
    /// <returns>The guide.</returns>
    public static DirectionGuide Radial(PointF center, float reach, float weight = 1f)
        => new DirectionGuide(DirectionGuideKind.Radial, null, center, 0f, 0f, reach, weight);

    /// <summary>One direction everywhere within <paramref name="reach"/> of <paramref name="center"/> (a calm sea's horizontal), or everywhere for an infinite reach; the centre is also where its pull is strongest.</summary>
    /// <param name="angle">The direction, degrees.</param>
    /// <param name="center">Where it applies from.</param>
    /// <param name="reach">How far from the centre it reaches; positive (infinity for everywhere).</param>
    /// <param name="weight">How strongly it pulls; 0 or more.</param>
    /// <returns>The guide.</returns>
    public static DirectionGuide Fixed(float angle, PointF center, float reach, float weight = 1f)
        => new DirectionGuide(DirectionGuideKind.Fixed, null, center, angle, 0f, reach, weight);

    /// <summary>What the guide gives.</summary>
    public DirectionGuideKind Kind { get; }

    /// <summary>The path of an <see cref="DirectionGuideKind.Along"/> guide (<c>null</c> otherwise).</summary>
    public PathGeometry Path { get; }

    /// <summary>The centre of an Around, Radial or Fixed guide.</summary>
    public PointF Center { get; }

    /// <summary>The direction of a Fixed guide, degrees.</summary>
    public float Angle { get; }

    /// <summary>An Around guide's turn from the tangent towards the centre, degrees.</summary>
    public float Inward { get; }

    /// <summary>How far the guide reaches, calibrated units.</summary>
    public float Reach { get; }

    /// <summary>How strongly the guide pulls.</summary>
    public float Weight { get; }

    //Checks the guide and flattens an Along guide's path; the error names the guide
    internal Prepared Prepare(int index)
    {
        if (!(Reach > 0f))
        {
            throw new ArgumentException($"Direction guide {index}: the reach must be a positive distance (float.PositiveInfinity for everywhere).");
        }
        if (!Single.IsFinite(Weight) || Weight < 0f)
        {
            throw new ArgumentException($"Direction guide {index}: the weight must be finite, 0 or more.");
        }
        if (Kind != DirectionGuideKind.Along && (!Single.IsFinite(Center.X) || !Single.IsFinite(Center.Y)))
        {
            throw new ArgumentException($"Direction guide {index}: the centre must be a finite point.");
        }
        if (Kind == DirectionGuideKind.Around && !Single.IsFinite(Inward))
        {
            throw new ArgumentException($"Direction guide {index}: the inward turn must be a finite number of degrees.");
        }
        if (Kind == DirectionGuideKind.Fixed && !Single.IsFinite(Angle))
        {
            throw new ArgumentException($"Direction guide {index}: the angle must be a finite number of degrees.");
        }
        PointF[] segments = null;
        if (Kind == DirectionGuideKind.Along)
        {
            var list = new List<PointF>();
            if (Path != null)
            {
                foreach (PathPolyline polyline in Path.Flatten())
                {
                    PointF[] points = polyline.GetPoints();
                    for (int i = 0; i + 1 < points.Length; i++) { AddSegment(list, points[i], points[i + 1]); }
                    if (polyline.IsClosed && points.Length > 2) { AddSegment(list, points[points.Length - 1], points[0]); }
                }
            }
            if (list.Count == 0)
            {
                throw new ArgumentException($"Direction guide {index}: the path has no length to follow - give it at least one line or curve.");
            }
            segments = list.ToArray();
        }
        return new Prepared(this, segments);
    }

    private static void AddSegment(List<PointF> list, PointF a, PointF b)
    {
        if (a.X == b.X && a.Y == b.Y) { return; }
        list.Add(a);
        list.Add(b);
    }

    //A guide made ready for sampling (an Along guide's path flattened into segments once)
    internal sealed class Prepared
    {
        private readonly DirectionGuide _guide;
        private readonly PointF[] _segments;

        internal Prepared(DirectionGuide guide, PointF[] segments)
        {
            _guide = guide;
            _segments = segments;
        }

        //At a point: the guide's direction (degrees) and its pull; false when it has none there
        internal bool TrySample(double x, double y, out double angle, out double pull)
        {
            angle = 0;
            pull = 0;
            DirectionGuide g = _guide;
            double d;
            switch (g.Kind)
            {
                case DirectionGuideKind.Along:
                {
                    double bestDistance = Double.PositiveInfinity, bestAngle = 0;
                    for (int k = 0; k < _segments.Length; k += 2)
                    {
                        double ax = _segments[k].X, ay = _segments[k].Y, bx = _segments[k + 1].X, by = _segments[k + 1].Y;
                        double dx = bx - ax, dy = by - ay;
                        double t = Math.Clamp((((x - ax) * dx) + ((y - ay) * dy)) / ((dx * dx) + (dy * dy)), 0.0, 1.0);
                        double distance = Double.Hypot(x - (ax + (dx * t)), y - (ay + (dy * t)));
                        if (distance < bestDistance)
                        {
                            bestDistance = distance;
                            bestAngle = Math.Atan2(dy, dx) * (180.0 / Math.PI);
                        }
                    }
                    angle = bestAngle;
                    d = bestDistance;
                    break;
                }
                case DirectionGuideKind.Around:
                {
                    double dx = x - g.Center.X, dy = y - g.Center.Y;
                    d = Double.Hypot(dx, dy);
                    if (d == 0) { return false; }
                    angle = (Math.Atan2(dy, dx) * (180.0 / Math.PI)) + 90.0 + g.Inward;
                    break;
                }
                case DirectionGuideKind.Radial:
                {
                    double dx = x - g.Center.X, dy = y - g.Center.Y;
                    d = Double.Hypot(dx, dy);
                    if (d == 0) { return false; }
                    angle = Math.Atan2(dy, dx) * (180.0 / Math.PI);
                    break;
                }
                default:
                    d = Double.Hypot(x - g.Center.X, y - g.Center.Y);
                    angle = g.Angle;
                    break;
            }
            return TryPull(d, g.Reach, g.Weight, out pull);
        }

        private static bool TryPull(double d, float reach, float weight, out double pull)
        {
            pull = 0;
            if (!(d < reach)) { return false; }
            double taper = 1.0;
            if (!Single.IsInfinity(reach))
            {
                double q = d / reach;
                double inner = 1.0 - (q * q);
                taper = inner * inner;
            }
            double w = weight / (1.0 + (d * d)) * taper;
            if (!(w > 0)) { return false; }
            pull = w;
            return true;
        }
    }
}
