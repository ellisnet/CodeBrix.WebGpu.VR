using System;
using System.Collections.Generic;
using System.Linq;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Paths;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Paths;

/// <summary>
/// PathGeometry.ReducePoints: point counts, the largest distance a dropped point lies from the
/// result (within the tolerance), closed and open contours, curves kept, and degenerate paths.
/// </summary>
public class PathGeometryReduceTests
{
    //A closed polygon of n points round a wobbly circle (as path combining makes them)
    private static PathGeometry Wobbly(int n, float radius)
    {
        var points = new PointF[n];
        for (int k = 0; k < n; k++)
        {
            float a = k / (float)n * MathF.Tau;
            float r = radius * (1f + (0.05f * MathF.Sin(a * 7f)));
            points[k] = new PointF(400f + (r * MathF.Cos(a)), 300f + (r * MathF.Sin(a)));
        }
        return PathGeometry.FromPoints(points, true);
    }

    //Each contour's points (its start, then every segment's end) and whether it is closed
    private static List<(List<PointF> Points, bool Closed)> Contours(PathGeometry g)
    {
        var list = new List<(List<PointF>, bool)>();
        foreach (PathContour contour in g.Contours)
        {
            var points = new List<PointF> { contour.StartPoint };
            foreach (PathSegment segment in contour.GetSegments()) { points.Add(segment.End); }
            list.Add((points, contour.IsClosed));
        }
        return list;
    }

    private static double SegmentDistance(PointF p, PointF a, PointF b)
    {
        double abx = b.X - a.X, aby = b.Y - a.Y;
        double length2 = (abx * abx) + (aby * aby);
        double t = length2 == 0 ? 0 : Math.Clamp((((p.X - a.X) * abx) + ((p.Y - a.Y) * aby)) / length2, 0, 1);
        double dx = p.X - (a.X + (abx * t)), dy = p.Y - (a.Y + (aby * t));
        return Math.Sqrt((dx * dx) + (dy * dy));
    }

    //The largest distance from a point of the original to the reduced polyline of the same contour
    private static double Deviation(PathGeometry original, PathGeometry reduced)
    {
        double worst = 0;
        var a = Contours(original);
        var b = Contours(reduced);
        for (int c = 0; c < Math.Min(a.Count, b.Count); c++)
        {
            List<PointF> ring = new List<PointF>(b[c].Points);
            if (b[c].Closed) { ring.Add(ring[0]); }
            foreach (PointF p in a[c].Points)
            {
                double d = Double.PositiveInfinity;
                for (int i = 0; i + 1 < ring.Count; i++) { d = Math.Min(d, SegmentDistance(p, ring[i], ring[i + 1])); }
                worst = Math.Max(worst, d);
            }
        }
        return worst;
    }

    private static int PointCount(PathGeometry g) => Contours(g).Sum(c => c.Points.Count);

    [Fact]
    public void ReducePoints_drops_points_within_the_tolerance_and_keeps_the_start_and_fill_rule()
    {
        //Arrange
        PathGeometry dense = Wobbly(2000, 200f).WithFillRule(PathFillRule.EvenOdd);

        //Act
        PathGeometry fine = dense.ReducePoints(0.05f);
        PathGeometry coarse = dense.ReducePoints(1f);

        //Assert
        PointCount(fine).Should().BeLessThan(PointCount(dense));
        PointCount(coarse).Should().BeLessThan(PointCount(fine) / 2);
        Deviation(dense, fine).Should().BeLessThanOrEqualTo(0.05 + 1e-9);
        Deviation(dense, coarse).Should().BeLessThanOrEqualTo(1.0 + 1e-9);
        coarse.Contours[0].StartPoint.Should().Be(dense.Contours[0].StartPoint);
        coarse.Contours[0].IsClosed.Should().BeTrue();
        coarse.FillRule.Should().Be(PathFillRule.EvenOdd);
        coarse.Contours.Count.Should().Be(1);
    }

    [Fact]
    public void ReducePoints_on_an_open_run_keeps_both_ends_and_the_corners_that_matter()
    {
        //Arrange - a straight run of many points, then a corner, then another straight run
        var b = new PathGeometryBuilder().MoveTo(0, 0);
        for (int i = 1; i < 100; i++) { b.LineTo(i, i % 2 == 0 ? 0.01f : -0.01f); }
        b.LineTo(100, 0);
        for (int i = 1; i <= 100; i++) { b.LineTo(100, i); }
        PathGeometry path = b.Build();

        //Act
        PathGeometry reduced = path.ReducePoints(0.1f);

        //Assert
        var contour = Contours(reduced)[0];
        contour.Closed.Should().BeFalse();
        contour.Points.Should().Equal(new PointF(0, 0), new PointF(100, 0), new PointF(100, 100));
        path.ReducePoints(0.001f).Contours[0].SegmentCount.Should().Be(100 + 1);
    }

    [Fact]
    public void A_closed_contour_keeps_at_least_a_triangle()
    {
        //Arrange - a small square, far below the tolerance
        PathGeometry square = PathGeometry.Rectangle(new RectangleF(10, 10, 1, 1));

        //Act
        PathGeometry reduced = square.ReducePoints(100f);

        //Assert
        var list = Contours(reduced);
        list.Count.Should().Be(1);
        list[0].Closed.Should().BeTrue();
        list[0].Points.Count.Should().Be(3);
        list[0].Points[0].Should().Be(new PointF(10, 10));
        reduced.ReducePoints(100f).IsEmpty.Should().BeFalse();
    }

    [Fact]
    public void A_closed_contour_written_back_to_its_start_keeps_that_line()
    {
        //Arrange - a square whose last line returns to the start before it is closed
        PathGeometry path = new PathGeometryBuilder().MoveTo(0, 0).LineTo(50, 0).LineTo(100, 0).LineTo(100, 100).LineTo(0, 100)
            .LineTo(0, 50).LineTo(0, 0).Close().Build();

        //Act
        PathGeometry reduced = path.ReducePoints(0.5f);

        //Assert
        var contour = Contours(reduced)[0];
        contour.Closed.Should().BeTrue();
        contour.Points.Should().Equal(new PointF(0, 0), new PointF(100, 0), new PointF(100, 100), new PointF(0, 100), new PointF(0, 0));
    }

    [Fact]
    public void Curves_and_their_end_points_are_left_alone()
    {
        //Arrange - lines, a cubic, more lines, closed
        PathGeometry path = new PathGeometryBuilder().MoveTo(0, 0).LineTo(10, 0.001f).LineTo(20, 0)
            .CubicTo(new PointF(30, 10), new PointF(40, 10), new PointF(50, 0))
            .LineTo(60, 0.001f).LineTo(70, 0).LineTo(70, -20).Close().Build();
        PathGeometry circle = PathGeometry.Circle(new PointF(0, 0), 30);

        //Act
        PathGeometry reduced = path.ReducePoints(0.5f);

        //Assert
        PathSegment[] segments = reduced.Contours[0].GetSegments();
        segments.Length.Should().Be(4);
        segments[0].Should().Be(PathSegment.Line(new PointF(0, 0), new PointF(20, 0)));
        segments[1].Should().Be(PathSegment.Cubic(new PointF(20, 0), new PointF(30, 10), new PointF(40, 10), new PointF(50, 0)));
        segments[2].Should().Be(PathSegment.Line(new PointF(50, 0), new PointF(70, 0)));
        segments[3].Should().Be(PathSegment.Line(new PointF(70, 0), new PointF(70, -20)));
        reduced.Contours[0].IsClosed.Should().BeTrue();
        circle.ReducePoints(5f).ToSvgPathData().Should().Be(circle.ToSvgPathData());
    }

    [Fact]
    public void Degenerate_paths_and_tolerances_give_the_path_back()
    {
        //Arrange
        PathGeometry line = new PathGeometryBuilder().MoveTo(0, 0).LineTo(10, 0).Build();
        PathGeometry triangle = new PathGeometryBuilder().MoveTo(0, 0).LineTo(10, 0).LineTo(10, 10).Close().Build();
        PathGeometry dense = Wobbly(300, 50f);
        PathGeometry point = new PathGeometryBuilder().MoveTo(1, 1).LineTo(1, 1).LineTo(1, 1).LineTo(1, 1).Close().Build();

        //Assert
        PathGeometry.Empty.ReducePoints(1f).IsEmpty.Should().BeTrue();
        line.ReducePoints(100f).ToSvgPathData().Should().Be(line.ToSvgPathData());
        triangle.ReducePoints(100f).ToSvgPathData().Should().Be(triangle.ToSvgPathData());
        foreach (float bad in new[] { 0f, -1f, Single.NaN, Single.PositiveInfinity })
        {
            dense.ReducePoints(bad).Should().BeSameAs(dense);
        }
        Contours(point.ReducePoints(1f))[0].Points.Count.Should().Be(4);
    }


    [Fact]
    public void Every_contour_of_a_combined_path_is_reduced_on_its_own()
    {
        //Arrange - two dense rings far apart, and a union result's polygons
        PathGeometry rings = new PathGeometryBuilder().AddPath(Wobbly(500, 100f)).AddPath(Wobbly(500, 20f)).Build();
        PathGeometry union = PathGeometry.Circle(new PointF(0, 0), 400).Union(PathGeometry.Circle(new PointF(320, 0), 400));

        //Act
        PathGeometry reduced = rings.ReducePoints(0.5f);
        PathGeometry reducedUnion = union.ReducePoints(0.5f);

        //Assert
        reduced.Contours.Count.Should().Be(2);
        Deviation(rings, reduced).Should().BeLessThanOrEqualTo(0.5 + 1e-9);
        Deviation(union, reducedUnion).Should().BeLessThanOrEqualTo(0.5 + 1e-9);
        PointCount(reducedUnion).Should().BeLessThan(PointCount(union));
    }
}
