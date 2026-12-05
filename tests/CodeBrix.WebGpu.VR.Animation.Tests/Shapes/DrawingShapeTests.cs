using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Shapes;

public class DrawingShapeTests
{
    private static readonly DrawingSizeI Square1000 = new DrawingSizeI(1000, 1000);

    [Fact]
    public void Polyline_requires_at_least_two_points()
    {
        //Arrange
        Action act = () => _ = new PolylineShape(new[] { new PointF(1, 1) });

        //Act + Assert
        act.Should().Throw<ArgumentException>();
    }

    [Theory]
    [InlineData(0f)]
    [InlineData(-3f)]
    public void Shapes_reject_non_positive_thickness(float thickness)
    {
        //Arrange
        Action act = () => _ = new LineShape(0, 0, 10, 10, thickness);

        //Act + Assert
        act.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void Circle_rejects_non_positive_radius()
    {
        //Arrange
        Action act = () => _ = new CircleShape(10, 10, 0);

        //Act + Assert
        act.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void Shape_color_exposes_both_imaging_and_skia_forms()
    {
        //Arrange - constructed with a CodeBrix.Imaging color
        var circle = new CircleShape(500, 500, 400, color: Color.Blue);

        //Act + Assert - readable as either type
        circle.Color.Should().Be(Color.Blue);
        circle.GetColorAsDrawing().Should().Be(DrawingColors.Blue);
    }

    [Fact]
    public void Shape_without_color_reports_null_in_both_forms()
    {
        //Arrange
        var circle = new CircleShape(500, 500, 400);

        //Act + Assert
        circle.Color.Should().BeNull();
        circle.GetColorAsDrawing().Should().BeNull();
    }

    [Fact]
    public void Polyline_points_round_trip_through_both_getters()
    {
        //Arrange
        var polyline = new PolylineShape(new[] { new PointF(10, 20), new PointF(30, 40) });

        //Act
        PointF[] imaging = polyline.GetPoints();
        DrawingPoint[] skia = polyline.GetPointsAsDrawing();

        //Assert
        imaging[0].Should().Be(new PointF(10, 20));
        imaging[1].Should().Be(new PointF(30, 40));
        skia[0].Should().Be(new DrawingPoint(10, 20));
        skia[1].Should().Be(new DrawingPoint(30, 40));
    }
}
