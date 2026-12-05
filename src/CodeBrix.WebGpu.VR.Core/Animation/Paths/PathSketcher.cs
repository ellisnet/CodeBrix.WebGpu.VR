using System;
using System.Collections.Generic;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Paths;

/// <summary>
/// SKETCHING (<see cref="PathGeometry.Sketch(SketchOptions)"/>): every contour is flattened, split
/// at its sharp corners (which stay sharp points), each run between corners resampled every
/// wobble length, every sample pushed sideways by up to the roughness (a deterministic hash of
/// the seed, the pass, the contour and the sample), and a smooth Catmull-Rom curve (as cubic
/// Beziers) drawn through the samples; a closed contour without corners wraps round smoothly. Each
/// pass is the same path roughened differently. Everything is a function of the path and the
/// options, in shared double arithmetic; the corner test calls Math.Atan2 (the documented
/// math-library exception).
/// </summary>
internal static class PathSketcher
{
    private struct Vec
    {
        public double X;
        public double Y;

        public Vec(double x, double y)
        {
            X = x;
            Y = y;
        }
    }

    private sealed class Polyline
    {
        public List<Vec> Points;
        public bool Closed;
    }

    internal static PathGeometry Sketch(PathGeometry geometry, SketchOptions options)
    {
        if (options == null) { throw new ArgumentNullException(nameof(options)); }
        options.Validate();
        double wobble = options.WobbleLength;
        double rough = options.Roughness;
        double corner = options.CornerAngle * (Math.PI / 180.0);
        ulong seed = unchecked((ulong)options.Seed);
        List<Polyline> contours = Flatten(geometry, (float)Math.Clamp(wobble * 0.01, 1e-3, 0.25));
        var builder = new PathGeometryBuilder { FillRule = geometry.FillRule == PathFillRule.EvenOdd ? PathFillRule.EvenOdd : PathFillRule.NonZero };
        for (int pass = 0; pass < options.Passes; pass++)
        {
            for (int c = 0; c < contours.Count; c++)
            {
                SketchContour(builder, contours[c], seed, (ulong)pass, (ulong)c, wobble, rough, corner);
            }
        }
        return builder.Build();
    }

    //splitmix64: a deterministic hash of a word
    private static ulong Mix(ulong z)
    {
        unchecked
        {
            z += 0x9E3779B97F4A7C15UL;
            z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9UL;
            z = (z ^ (z >> 27)) * 0x94D049BB133111EBUL;
            return z ^ (z >> 31);
        }
    }

    //A value in -1..1 from the seed and four indices
    private static double Random(ulong seed, ulong pass, ulong contour, ulong salt, ulong k)
    {
        ulong h = Mix(seed);
        h = Mix(h ^ pass);
        h = Mix(h ^ contour);
        h = Mix(h ^ salt);
        h = Mix(h ^ k);
        return ((h >> 11) / 4503599627370496.0) - 1.0;
    }

    //Each contour flattened, consecutive repeats dropped (a closed contour without its repeated
    //  first point); contours of fewer than two points are left out
    private static List<Polyline> Flatten(PathGeometry geometry, float tolerance)
    {
        var result = new List<Polyline>();
        foreach (PathPolyline polyline in geometry.Flatten(tolerance))
        {
            var points = new List<Vec>(polyline.Count);
            for (int i = 0; i < polyline.Count; i++)
            {
                var p = new Vec(polyline[i].X, polyline[i].Y);
                if (points.Count > 0 && Length2(Sub(p, points[points.Count - 1])) < 1e-18) { continue; }
                points.Add(p);
            }
            if (polyline.IsClosed && points.Count > 2 && Length2(Sub(points[0], points[points.Count - 1])) < 1e-18)
            {
                points.RemoveAt(points.Count - 1);
            }
            if (points.Count >= 2) { result.Add(new Polyline { Points = points, Closed = polyline.IsClosed }); }
        }
        return result;
    }

    //The turn at b between its neighbours, radians (0 = straight on)
    private static double Turn(Vec a, Vec b, Vec c)
    {
        Vec u = Sub(b, a), v = Sub(c, b);
        if (Length2(u) < 1e-18 || Length2(v) < 1e-18) { return 0.0; }
        return Math.Abs(Math.Atan2((u.X * v.Y) - (u.Y * v.X), (u.X * v.X) + (u.Y * v.Y)));
    }

    //Points every spacing (at least one interval) along a run of points, with each sample's unit
    //  normal; the ends are the run's ends
    private static List<(Vec Point, Vec Normal)> Resample(List<Vec> run, double spacing)
    {
        var lengths = new double[run.Count - 1];
        double total = 0.0;
        for (int i = 0; i < lengths.Length; i++)
        {
            lengths[i] = Length(Sub(run[i + 1], run[i]));
            total += lengths[i];
        }
        double count = Math.Round(total / spacing, MidpointRounding.AwayFromZero);
        int n = Double.IsNaN(count) || count < 1.0 ? 1 : count > Int32.MaxValue / 2 ? Int32.MaxValue / 2 : (int)count;
        var result = new List<(Vec, Vec)>(n + 1);
        int segment = 0;
        double start = 0.0;
        for (int k = 0; k <= n; k++)
        {
            double at = total * k / n;
            while (segment + 1 < lengths.Length && start + lengths[segment] < at)
            {
                start += lengths[segment];
                segment++;
            }
            double length = Math.Max(lengths[segment], 1e-12);
            double f = Math.Clamp((at - start) / length, 0.0, 1.0);
            Vec a = run[segment], b = run[segment + 1];
            Vec d = Sub(b, a);
            var point = new Vec(a.X + (d.X * f), a.Y + (d.Y * f));
            double l = Length(d);
            Vec normal = l > 0.0 ? new Vec(-d.Y / l, d.X / l) : new Vec(0.0, 0.0);
            result.Add((point, normal));
        }
        return result;
    }

    //Catmull-Rom through the points as cubics appended to the builder (which is at points[0]):
    //  the end tangents from the run itself, or wrapping round when periodic
    private static void Spline(PathGeometryBuilder builder, List<Vec> points, bool periodic)
    {
        int n = points.Count;
        Vec At(int i) => periodic ? points[((i % n) + n) % n] : points[Math.Clamp(i, 0, n - 1)];
        int segments = periodic ? n : n - 1;
        for (int i = 0; i < segments; i++)
        {
            Vec p0 = At(i - 1), p1 = At(i), p2 = At(i + 1), p3 = At(i + 2);
            var c1 = new Vec(p1.X + ((p2.X - p0.X) / 6.0), p1.Y + ((p2.Y - p0.Y) / 6.0));
            var c2 = new Vec(p2.X - ((p3.X - p1.X) / 6.0), p2.Y - ((p3.Y - p1.Y) / 6.0));
            builder.CubicTo(ToPoint(c1), ToPoint(c2), ToPoint(p2));
        }
    }

    private static void SketchContour(PathGeometryBuilder builder, Polyline contour, ulong seed, ulong pass, ulong index,
        double wobble, double rough, double corner)
    {
        List<Vec> pts = contour.Points;
        int n = pts.Count;
        //The corners (an open contour's ends are anchors too)
        var anchors = new List<int>();
        for (int i = 0; i < n; i++)
        {
            bool isAnchor = contour.Closed
                ? Turn(pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]) > corner
                : i == 0 || i == n - 1 || Turn(pts[i - 1], pts[i], pts[i + 1]) > corner;
            if (isAnchor) { anchors.Add(i); }
        }
        double Jitter(ulong salt, ulong k) => Random(seed, pass, index, salt, k);

        if (contour.Closed && anchors.Count == 0)
        {
            //A smooth loop: samples all the way round, wrapped; at least three, so a small loop stays a loop
            var ring = new List<Vec>(pts) { pts[0] };
            double length = 0.0;
            for (int i = 0; i + 1 < ring.Count; i++) { length += Length(Sub(ring[i + 1], ring[i])); }
            List<(Vec Point, Vec Normal)> samples = Resample(ring, Math.Max(Math.Min(wobble, length / 3.0), 1e-9));
            int count = samples.Count - 1;
            var moved = new List<Vec>(count);
            for (int k = 0; k < count; k++)
            {
                double amount = rough * Jitter(1, (ulong)k);
                moved.Add(new Vec(samples[k].Point.X + (samples[k].Normal.X * amount), samples[k].Point.Y + (samples[k].Normal.Y * amount)));
            }
            builder.MoveTo(ToPoint(moved[0]));
            Spline(builder, moved, true);
            builder.Close();
            return;
        }

        //A corner's own jitter, shared by the two runs that meet there
        Vec AnchorPoint(int i)
        {
            double half = rough * 0.5;
            return new Vec(pts[i].X + (Jitter(2, (ulong)i) * half), pts[i].Y + (Jitter(3, (ulong)i) * half));
        }

        //The runs between anchors (for a closed contour, wrapping from the last to the first)
        var runs = new List<List<int>>();
        if (contour.Closed) { anchors.Add(anchors[0] + n); }
        for (int w = 0; w + 1 < anchors.Count; w++)
        {
            var run = new List<int>();
            for (int i = anchors[w]; i <= anchors[w + 1]; i++) { run.Add(contour.Closed ? i % n : i); }
            runs.Add(run);
        }

        bool started = false;
        for (int r = 0; r < runs.Count; r++)
        {
            List<int> run = runs[r];
            var points = new List<Vec>(run.Count);
            foreach (int i in run) { points.Add(pts[i]); }
            List<(Vec Point, Vec Normal)> samples = Resample(points, wobble);
            int last = samples.Count - 1;
            var moved = new List<Vec>(samples.Count);
            for (int k = 0; k < samples.Count; k++)
            {
                if (k == 0) { moved.Add(AnchorPoint(run[0])); }
                else if (k == last) { moved.Add(AnchorPoint(run[run.Count - 1])); }
                else
                {
                    double amount = rough * Jitter(4 + (ulong)r, (ulong)k);
                    moved.Add(new Vec(samples[k].Point.X + (samples[k].Normal.X * amount), samples[k].Point.Y + (samples[k].Normal.Y * amount)));
                }
            }
            if (!started)
            {
                builder.MoveTo(ToPoint(moved[0]));
                started = true;
            }
            Spline(builder, moved, false);
        }
        if (contour.Closed) { builder.Close(); }
    }

    private static Vec Sub(Vec a, Vec b) => new Vec(a.X - b.X, a.Y - b.Y);

    private static double Length2(Vec v) => (v.X * v.X) + (v.Y * v.Y);

    private static double Length(Vec v) => Math.Sqrt(Length2(v));

    private static PointF ToPoint(Vec v) => new PointF((float)v.X, (float)v.Y);
}
