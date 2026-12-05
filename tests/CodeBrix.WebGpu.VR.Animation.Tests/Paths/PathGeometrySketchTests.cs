using System;
using System.Collections.Generic;
using System.Linq;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Paths;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Paths;

/// <summary>
/// PathGeometry.Sketch: the same seed gives the same line, another seed or pass another one; the
/// line strays at most about the roughness; sharp corners stay sharp points; boiling follows the
/// clock time; the settings' checks.
/// </summary>
public class PathGeometrySketchTests
{
    private static PathGeometry Square() => PathGeometry.Rectangle(new RectangleF(0, 0, 200, 200));

    //Points along the path at many places (flattened finely)
    private static IEnumerable<PointF> Samples(PathGeometry g)
        => g.Flatten(0.01f).SelectMany(p => p.GetPoints());

    //The distance from a point to the square's outline
    private static double OffSquare(PointF p)
    {
        bool inside = p.X >= 0 && p.X <= 200 && p.Y >= 0 && p.Y <= 200;
        if (inside) { return new[] { Math.Abs(p.X), Math.Abs(p.X - 200), Math.Abs(p.Y), Math.Abs(p.Y - 200) }.Min(); }
        double dx = Math.Max(Math.Max(-p.X, p.X - 200), 0), dy = Math.Max(Math.Max(-p.Y, p.Y - 200), 0);
        return Math.Sqrt((dx * dx) + (dy * dy));
    }

    private static SketchOptions Options(float roughness = 2f, float wobble = 30f, int passes = 2, long seed = 1)
        => new SketchOptions { Roughness = roughness, WobbleLength = wobble, Passes = passes, Seed = seed };

    [Fact]
    public void The_same_seed_gives_the_same_line_and_another_seed_another()
    {
        //Arrange
        SketchOptions options = Options(4f, 20f, 1);

        //Act
        string a = Square().Sketch(options).ToSvgPathData();
        string b = Square().Sketch(options).ToSvgPathData();
        string c = Square().Sketch(Options(4f, 20f, 1, 2)).ToSvgPathData();

        //Assert
        a.Should().Be(b);
        a.Should().NotBe(c);
    }

    [Fact]
    public void Each_pass_is_the_path_again_roughened_differently()
    {
        //Act
        PathGeometry one = Square().Sketch(Options(passes: 1));
        PathGeometry three = Square().Sketch(Options(passes: 3));

        //Assert
        one.Contours.Count.Should().Be(1);
        three.Contours.Count.Should().Be(3);
        three.Contours[0].GetSegments().Should().Equal(one.Contours[0].GetSegments());
        three.Contours[1].GetSegments().Should().NotEqual(three.Contours[0].GetSegments());
    }

    [Fact]
    public void The_line_strays_from_the_path_but_never_by_much_more_than_the_roughness()
    {
        //Act
        PathGeometry sketch = Square().Sketch(Options(5f, 25f, 2));
        double max = Samples(sketch).Select(OffSquare).Max();

        //Assert - it does stray, and within the roughness (a little more where the curve swings between samples)
        max.Should().BeGreaterThan(1.0);
        max.Should().BeLessThanOrEqualTo(5.0 * 1.3);
    }

    [Fact]
    public void Sharp_corners_stay_sharp_points()
    {
        //Act
        PathGeometry sketch = Square().Sketch(Options(3f, 40f, 1));
        PathSegment[] segments = sketch.Contours[0].GetSegments();
        var ends = new List<PointF> { sketch.Contours[0].StartPoint };
        ends.AddRange(segments.Select(s => s.End));

        //Assert - every corner is an end point within half the roughness on each axis
        foreach (PointF corner in new[] { new PointF(0, 0), new PointF(200, 0), new PointF(200, 200), new PointF(0, 200) })
        {
            double near = ends.Min(p => Math.Sqrt(Math.Pow(p.X - corner.X, 2) + Math.Pow(p.Y - corner.Y, 2)));
            near.Should().BeLessThanOrEqualTo((3.0 * 0.5 * Math.Sqrt(2)) + 1e-4);
        }
        //At the corner (200, 0) the curve arrives along +x and leaves along +y
        int i = Array.FindIndex(segments, s => Math.Sqrt(Math.Pow(s.End.X - 200, 2) + Math.Pow(s.End.Y, 2)) < 3.0);
        PathSegment arriving = segments[i];
        PathSegment leaving = segments[i + 1];
        double ix = arriving.End.X - arriving.Control2.X, iy = arriving.End.Y - arriving.Control2.Y;
        double ox = leaving.Control1.X - leaving.Start.X, oy = leaving.Control1.Y - leaving.Start.Y;
        double angle = Math.Abs(Math.Atan2((ix * oy) - (iy * ox), (ix * ox) + (iy * oy))) * 180 / Math.PI;
        angle.Should().BeGreaterThan(60.0);
    }

    [Fact]
    public void A_smooth_closed_contour_wraps_round_without_a_corner()
    {
        //Act
        PathGeometry sketch = PathGeometry.Circle(new PointF(100, 100), 80).Sketch(Options(passes: 1));
        RectangleF bounds = sketch.GetBounds();

        //Assert
        sketch.Contours[0].IsClosed.Should().BeTrue();
        Math.Abs(bounds.Width - 160).Should().BeLessThan(10f);
        Math.Abs(bounds.Height - 160).Should().BeLessThan(10f);
    }

    [Fact]
    public void An_open_path_keeps_its_ends_as_anchors()
    {
        //Arrange
        PathGeometry line = new PathGeometryBuilder().MoveTo(0, 0).LineTo(300, 0).Build();

        //Act
        PathGeometry sketch = line.Sketch(Options(4f, 30f, 1));
        PathContour contour = sketch.Contours[0];

        //Assert - about ten wobbles (300 / 30), open, starting and ending near the ends
        contour.SegmentCount.Should().Be(10);
        contour.GetSegments().Should().OnlyContain(s => s.Kind == PathSegmentKind.Cubic);
        contour.IsClosed.Should().BeFalse();
        Math.Sqrt(Math.Pow(contour.StartPoint.X, 2) + Math.Pow(contour.StartPoint.Y, 2)).Should().BeLessThanOrEqualTo(3.0);
        Math.Sqrt(Math.Pow(contour.EndPoint.X - 300, 2) + Math.Pow(contour.EndPoint.Y, 2)).Should().BeLessThanOrEqualTo(3.0);
    }

    [Fact]
    public void Boiling_changes_the_line_rate_times_a_second_and_a_seek_shows_the_same_line()
    {
        //Arrange
        var options = new SketchOptions();
        string At(double t) => Square().Sketch(options.Boiled(t, 10f)).ToSvgPathData();

        //Assert - within a tenth of a second the same line; the next tenth another; back again the same
        At(1.00).Should().Be(At(1.09));
        At(1.09).Should().NotBe(At(1.10));
        At(1.05).Should().Be(At(1.05));
        options.Boiled(1.25, 10f).Seed.Should().Be(options.Seed + 12);
        options.Boiled(5.0, 0f).Seed.Should().Be(options.Seed);
        options.Boiled(Double.NaN, 10f).Seed.Should().Be(options.Seed);
        SketchOptions.GetBoilStep(-0.05, 10f).Should().Be(-1);
    }

    [Fact]
    public void Roughness_zero_keeps_the_line_in_place()
    {
        //Act
        PathGeometry sketch = Square().Sketch(Options(0f, 30f, 1));

        //Assert
        Samples(sketch).Select(OffSquare).Max().Should().BeLessThan(1e-3);
    }

    [Fact]
    public void The_settings_are_checked_and_the_defaults_are_the_documented_ones()
    {
        //Act
        Action rough = () => Square().Sketch(new SketchOptions { Roughness = -1f });
        Action wobble = () => Square().Sketch(new SketchOptions { WobbleLength = 0f });
        Action passes = () => Square().Sketch(new SketchOptions { Passes = 0 });
        Action corner = () => Square().Sketch(new SketchOptions { CornerAngle = Single.NaN });
        var defaults = new SketchOptions();

        //Assert
        rough.Should().Throw<ArgumentOutOfRangeException>();
        wobble.Should().Throw<ArgumentOutOfRangeException>();
        passes.Should().Throw<ArgumentOutOfRangeException>();
        corner.Should().Throw<ArgumentOutOfRangeException>();
        PathGeometry.Empty.Sketch().IsEmpty.Should().BeTrue();
        (defaults.Roughness, defaults.WobbleLength, defaults.Passes, defaults.Seed, defaults.CornerAngle).Should().Be((2f, 30f, 2, 1L, 30f));
    }

    [Fact]
    public void Sketching_keeps_the_fill_rule()
    {
        //Assert
        Square().WithFillRule(PathFillRule.EvenOdd).Sketch().FillRule.Should().Be(PathFillRule.EvenOdd);
        Square().Sketch().FillRule.Should().Be(PathFillRule.NonZero);
    }
}
