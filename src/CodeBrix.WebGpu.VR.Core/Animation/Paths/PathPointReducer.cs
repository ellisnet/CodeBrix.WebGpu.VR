using System;
using System.Collections.Generic;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Paths;

/// <summary>
/// POINT REDUCTION (<see cref="PathGeometry.ReducePoints(float)"/>): in each run of straight lines,
/// the corners that lie within a tolerance of the line through their neighbours are dropped
/// (Ramer-Douglas-Peucker). Curves, and the points where they start and end, are kept; so are each
/// contour's start point and the fill rule. A closed contour of lines keeps at least a triangle.
/// Distances in double arithmetic (+, -, *, /, square root), so both packages give the same path.
/// </summary>
internal static class PathPointReducer
{
    internal static PathGeometry Reduce(PathGeometry geometry, float tolerance)
    {
        if (!(tolerance > 0f) || Single.IsInfinity(tolerance)) { return geometry; }
        double limit = tolerance;
        var contours = new List<PathContour>(geometry.Contours.Count);
        foreach (PathContour contour in geometry.Contours)
        {
            var segments = new List<PathSegment>();
            var run = new List<PointF>();
            PointF start = contour.StartPoint;
            PointF current = start;
            run.Add(start);
            bool curves = false;
            foreach (PathSegment segment in contour.SegmentArray)
            {
                if (segment.Kind == PathSegmentKind.Line)
                {
                    run.Add(segment.End);
                    continue;
                }
                current = Flush(segments, run, current, limit, false, start, false);
                segments.Add(segment);
                current = segment.End;
                run.Add(segment.End);
                curves = true;
            }
            Flush(segments, run, current, limit, contour.IsClosed, start, !curves);
            //A closed contour reduced to nothing but its start has nothing to draw
            if (segments.Count > 0) { contours.Add(new PathContour(start, segments.ToArray(), contour.IsClosed, true)); }
        }
        return new PathGeometry(contours.ToArray(), geometry.FillRule);
    }

    //Writes a run of lines (its first point already the current point) reduced, and empties it.
    //  closing: the run ends its contour's close - the closing line back to the start is reduced
    //  with the run but written only when the run had it as a line of its own; a closed contour
    //  of lines only keeps a triangle. Returns the new current point
    private static PointF Flush(List<PathSegment> segments, List<PointF> run, PointF current, double limit, bool closing,
        PointF start, bool linesOnly)
    {
        bool explicitClose = closing && run.Count > 0 && run[run.Count - 1].Equals(start);
        if (closing && !explicitClose && run.Count > 0) { run.Add(start); }
        if (run.Count >= 2)
        {
            bool[] keep = Keep(run, limit);
            if (closing && linesOnly) { KeepATriangle(run, keep); }
            int last = run.Count - 1;
            for (int i = 1; i < run.Count; i++)
            {
                if (keep[i] && (i < last || !closing || explicitClose))
                {
                    segments.Add(PathSegment.Line(current, run[i]));
                    current = run[i];
                }
            }
        }
        run.Clear();
        return current;
    }

    //Ramer-Douglas-Peucker over a run: which points are kept (always both ends). A span whose ends
    //  are the same point measures its points' distances from that point
    private static bool[] Keep(List<PointF> points, double limit)
    {
        var keep = new bool[points.Count];
        int last = points.Count - 1;
        keep[0] = true;
        keep[last] = true;
        var spans = new Stack<(int A, int B)>();
        spans.Push((0, last));
        while (spans.Count > 0)
        {
            (int a, int b) = spans.Pop();
            if (b <= a + 1) { continue; }
            int i = Farthest(points, a, b, out double d);
            if (d > limit)
            {
                keep[i] = true;
                spans.Push((i, b));
                spans.Push((a, i));
            }
        }
        return keep;
    }

    //The point strictly between a and b farthest from the segment between them (the first of
    //  equals), and its distance
    private static int Farthest(List<PointF> points, int a, int b, out double distance)
    {
        int best = a + 1;
        distance = -1.0;
        for (int i = a + 1; i < b; i++)
        {
            double d = SegmentDistance(points[i], points[a], points[b]);
            if (d > distance)
            {
                best = i;
                distance = d;
            }
        }
        return best;
    }

    //The distance from a point to the segment a-b (to a when they are the same point)
    private static double SegmentDistance(PointF p, PointF a, PointF b)
    {
        double abx = (double)b.X - a.X, aby = (double)b.Y - a.Y;
        double apx = (double)p.X - a.X, apy = (double)p.Y - a.Y;
        double length2 = (abx * abx) + (aby * aby);
        if (length2 == 0.0) { return Math.Sqrt((apx * apx) + (apy * apy)); }
        double t = Math.Clamp(((apx * abx) + (apy * aby)) / length2, 0.0, 1.0);
        double dx = apx - (abx * t), dy = apy - (aby * t);
        return Math.Sqrt((dx * dx) + (dy * dy));
    }

    //A closed run of lines (start .. start) keeps at least two points between its ends, when it
    //  has them: the point farthest from the start, then the point farthest from the segment
    //  between those two
    private static void KeepATriangle(List<PointF> points, bool[] keep)
    {
        int last = points.Count - 1;
        if (last < 3) { return; }
        int first = -1;
        int kept = 0;
        for (int i = 1; i < last; i++)
        {
            if (!keep[i]) { continue; }
            if (first < 0) { first = i; }
            kept++;
        }
        if (kept >= 2) { return; }
        int far = first;
        if (far < 0)
        {
            far = Farthest(points, 0, last, out _);
            keep[far] = true;
        }
        int best = 0;
        double bestDistance = -1.0;
        for (int i = 1; i < last; i++)
        {
            if (i == far) { continue; }
            double d = SegmentDistance(points[i], points[0], points[far]);
            if (d > bestDistance)
            {
                best = i;
                bestDistance = d;
            }
        }
        if (best > 0) { keep[best] = true; }
    }
}
