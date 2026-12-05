using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Painting;

/// <summary>
/// DirectionField and DirectionGuide: synthetic pictures (an edge, a disc, a flat picture), the
/// doubled-angle blend, guides' directions, weights and reach, a stroke's pose on a circular field,
/// streamlines, noise fields, rotation and determinism (the reference crate's painting/tests_fields.rs).
/// </summary>
public class DirectionFieldTests
{
    private static bool SameDirection(float a, float b, float tolerance)
    {
        float d = (a - b) % 180f;
        if (d < 0f) { d += 180f; }
        return d <= tolerance || d >= 180f - tolerance;
    }

    private static RectangleF Square(float size) => new RectangleF(0f, 0f, size, size);

    private static DirectionGuide Fixed(float angle) => DirectionGuide.Fixed(angle, new PointF(0f, 0f), float.PositiveInfinity);

    [Fact]
    public void Guides_give_their_directions_with_weight_and_reach()
    {
        //Arrange
        var c = new PointF(50f, 50f);
        PathGeometry horizontal = new PathGeometryBuilder().MoveTo(new PointF(0f, 50f)).LineTo(new PointF(100f, 50f)).Build();
        PathGeometry diagonal = new PathGeometryBuilder().MoveTo(new PointF(0f, 0f)).LineTo(new PointF(100f, 100f)).Build();

        //Act
        DirectionField around = DirectionField.FromGuides(new Size(100, 100), Square(100f), new[] { DirectionGuide.Around(c, float.PositiveInfinity) });
        DirectionField spiral = DirectionField.FromGuides(new Size(100, 100), Square(100f), new[] { DirectionGuide.Around(c, float.PositiveInfinity, 20f) });
        DirectionField radial = DirectionField.FromGuides(new Size(100, 100), Square(100f), new[] { DirectionGuide.Radial(c, 10f) });
        DirectionField along = DirectionField.FromGuides(new Size(50, 50), Square(100f), new[] { DirectionGuide.Along(horizontal, 30f) });
        DirectionField slanted = DirectionField.FromGuides(new Size(50, 50), Square(100f), new[] { DirectionGuide.Along(diagonal, float.PositiveInfinity) });
        var p = new PointF(5f, 5f);
        DirectionField weighted = DirectionField.FromGuides(new Size(1, 1), Square(10f), new[] { DirectionGuide.Fixed(0f, p, 100f, 1f), DirectionGuide.Fixed(90f, p, 100f, 3f) });
        DirectionField nearFar = DirectionField.FromGuides(new Size(10, 1), new RectangleF(0f, 0f, 100f, 10f),
            new[] { DirectionGuide.Fixed(0f, new PointF(0f, 5f), float.PositiveInfinity), DirectionGuide.Fixed(60f, new PointF(100f, 5f), float.PositiveInfinity) });

        //Assert
        SameDirection(around.AngleAt(80.5f, 50.5f), 90f, 1.5f).Should().BeTrue();
        SameDirection(around.AngleAt(50.5f, 20.5f), 0f, 1.5f).Should().BeTrue();
        SameDirection(around.AngleAt(71.5f, 71.5f), 135f, 1.5f).Should().BeTrue();
        SameDirection(spiral.AngleAt(80.5f, 50.5f), 110f, 1.5f).Should().BeTrue();
        SameDirection(radial.AngleAt(55.5f, 50.5f), 0f, 6f).Should().BeTrue();
        radial.StrengthAt(90.5f, 90.5f).Should().Be(0f);
        along.AngleAt(51f, 61f).Should().BeApproximately(0f, 1e-3f);
        along.StrengthAt(51f, 61f).Should().BeGreaterThan(0.999f);
        along.StrengthAt(51f, 95f).Should().Be(0f);
        slanted.AngleAt(31f, 51f).Should().BeApproximately(45f, 1e-3f);
        SameDirection(weighted.AngleAt(5f, 5f), 90f, 1e-3f).Should().BeTrue();
        weighted.StrengthAt(5f, 5f).Should().BeApproximately(0.5f, 1e-4f);
        nearFar.AngleAt(5f, 5f).Should().BeLessThan(5f);
        nearFar.AngleAt(95f, 5f).Should().BeGreaterThan(55f);
    }

    [Fact]
    public void StrokePose_on_a_circular_field_is_an_arc()
    {
        //Arrange
        DirectionField field = DirectionField.FromGuides(new Size(400, 400), new RectangleF(-200f, -200f, 400f, 400f),
            new[] { DirectionGuide.Around(new PointF(0f, 0f), float.PositiveInfinity) });
        const float Radius = 100f, Length = 20f;
        float expected = MathF.Tan(MathF.Atan(Length / (2f * Radius)) / 2f) / 2f;

        foreach (float degrees in new[] { 0f, 90f, 210f })
        {
            float r = degrees * MathF.PI / 180f;
            var center = new PointF(Radius * MathF.Cos(r), Radius * MathF.Sin(r));

            //Act
            (float angle, float bend) = field.StrokePose(center, Length);
            PointF[] points = new BrushStrokeShape(center.X, center.Y, Length, 2f, angle, bend).GetPoints();

            //Assert
            SameDirection(angle, degrees + 90f, 0.2f).Should().BeTrue();
            (MathF.Abs(bend) - expected).Should().BeApproximately(0f, 1e-3f);
            int n = BrushStrokeShape.PointsPerSide;
            PointF upper = points[n / 2], lower = points[(2 * n) - 1 - (n / 2) - 1];
            var middle = new PointF((upper.X + lower.X) / 2f, (upper.Y + lower.Y) / 2f);
            float Distance(PointF q) => MathF.Sqrt((q.X * q.X) + (q.Y * q.Y));
            (Distance(middle) - Distance(points[0])).Should().BeApproximately(0f, 0.02f);
        }
        (float straightAngle, float straightBend) = DirectionField.FromGuides(new Size(4, 4), Square(40f), new[] { Fixed(30f) }).StrokePose(new PointF(20f, 20f), 10f);
        straightAngle.Should().BeApproximately(30f, 1e-3f);
        straightBend.Should().BeApproximately(0f, 1e-5f);
    }

    [Fact]
    public void Trace_stays_on_a_circle()
    {
        //Arrange
        DirectionField field = DirectionField.FromGuides(new Size(400, 400), new RectangleF(-200f, -200f, 400f, 400f),
            new[] { DirectionGuide.Around(new PointF(0f, 0f), float.PositiveInfinity) });

        //Act
        PointF[] points = field.Trace(new PointF(100f, 0f), 2f, 320);

        //Assert
        points.Length.Should().Be(321);
        bool wentRound = false;
        foreach (PointF p in points)
        {
            (MathF.Sqrt((p.X * p.X) + (p.Y * p.Y)) - 100f).Should().BeInRange(-1f, 1f);
            if (p.X < -90f) { wentRound = true; }
        }
        wentRound.Should().BeTrue();
        field.Trace(new PointF(1f, 1f), 0f, 10).Length.Should().Be(1);
    }

    [Fact]
    public void Noise_fields_are_the_noise_exactly()
    {
        //Arrange
        var options = new NoiseFieldOptions { Turns = 0.5f, BaseAngle = 10f };
        var rect = new RectangleF(0f, 0f, 80f, 40f);

        //Act
        DirectionField field = DirectionField.FromNoise(new Size(8, 4), rect, DrawingNoiseKind.Gradient, 42, 0.05, options);
        DirectionField again = DirectionField.FromNoise(new Size(8, 4), rect, DrawingNoiseKind.Gradient, 42, 0.05, options);
        DirectionField evolving = DirectionField.FromNoise(new Size(8, 4), rect, DrawingNoiseKind.Value, 42, 0.05,
            new NoiseFieldOptions { Turns = 0.5f, BaseAngle = 10f, Z = 1.5, Octaves = 3 });
        double n = DrawingNoise.Fractal(DrawingNoiseKind.Gradient, 25.0 * 0.05, 15.0 * 0.05, 42, 1);

        //Assert
        SameDirection(field.AngleAt(25f, 15f), 10f + (0.5f * 180f * (float)n), 1e-3f).Should().BeTrue();
        field.StrengthAt(25f, 15f).Should().Be(1f);
        field.Equals(again).Should().BeTrue();
        field.Equals(evolving).Should().BeFalse();
        ((Action)(() => DirectionField.FromNoise(new Size(8, 4), Square(10f), DrawingNoiseKind.Value, 1, 0.0, options))).Should().Throw<ArgumentException>();
        ((Action)(() => DirectionField.FromNoise(new Size(8, 4), Square(10f), DrawingNoiseKind.Value, 1, 0.1, new NoiseFieldOptions { Octaves = 0 }))).Should().Throw<ArgumentException>();
    }

}
