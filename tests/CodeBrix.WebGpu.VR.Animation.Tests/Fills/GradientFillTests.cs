using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Fills;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Fills;

public class GradientFillTests
{
    private static readonly Size Square1000 = new Size(1000, 1000);

    private static void ShouldBeNear(Rgba32 actual, Rgba32 expected, int tolerance)
    {
        Math.Abs(actual.R - expected.R).Should().BeLessThanOrEqualTo(tolerance);
        Math.Abs(actual.G - expected.G).Should().BeLessThanOrEqualTo(tolerance);
        Math.Abs(actual.B - expected.B).Should().BeLessThanOrEqualTo(tolerance);
        Math.Abs(actual.A - expected.A).Should().BeLessThanOrEqualTo(tolerance);
    }

    [Fact]
    public void Constructors_validate_their_arguments()
    {
        //Arrange
        Action samePoints = () => _ = new LinearGradientFill(new PointF(5, 5), new PointF(5, 5), Color.Red, Color.Blue);
        Action zeroRadius = () => _ = new RadialGradientFill(new PointF(5, 5), 0, Color.Red, Color.Blue);
        Action oneStop = () => _ = new RadialGradientFill(new PointF(5, 5), 10, new[] { new ColorStop(0, Color.Red) });
        Action badSpread = () => _ = new LinearGradientFill(new PointF(0, 0), new PointF(1, 0),
            new[] { new ColorStop(0, Color.Red), new ColorStop(1, Color.Blue) }, (GradientSpread)9);
        Action nullFill = () => _ = new CircleShape(1, 1, 1, (ShapeFill)null);

        //Act + Assert
        samePoints.Should().Throw<ArgumentException>();
        zeroRadius.Should().Throw<ArgumentOutOfRangeException>();
        oneStop.Should().Throw<ArgumentException>();
        badSpread.Should().Throw<ArgumentOutOfRangeException>();
        nullFill.Should().Throw<ArgumentNullException>();
    }

    [Fact]
    public void GetStops_returns_a_copy_in_order()
    {
        //Arrange
        var fill = new RadialGradientFill(new PointF(0, 0), 10,
            new[] { new ColorStop(0f, Color.Red), new ColorStop(0.4f, Color.Green), new ColorStop(1f, Color.Blue) });

        //Act
        ColorStop[] stops = fill.GetStops();

        //Assert
        fill.StopCount.Should().Be(3);
        stops[1].Position.Should().Be(0.4f);
        fill.Spread.Should().Be(GradientSpread.Pad);
    }

    [Fact]
    public void Gradient_fills_mix_in_srgb_by_default_and_carry_their_interpolation()
    {
        //Arrange
        var linear = new LinearGradientFill(new PointF(0, 0), new PointF(1000, 0), Color.Blue, Color.Yellow);
        var radial = new RadialGradientFill(new PointF(500, 500), 400, Color.Blue, Color.Yellow);

        //Act
        LinearGradientFill oklab = linear.WithInterpolation(ColorInterpolation.Oklab);
        RadialGradientFill oklch = radial.WithInterpolation(ColorInterpolation.Oklch);

        //Assert
        linear.Interpolation.Should().Be(ColorInterpolation.Srgb);
        radial.Interpolation.Should().Be(ColorInterpolation.Srgb);
        oklab.Interpolation.Should().Be(ColorInterpolation.Oklab);
        oklch.Interpolation.Should().Be(ColorInterpolation.Oklch);
        oklab.Start.Should().Be(linear.Start);
        oklab.GetStops().Should().Equal(linear.GetStops());
        linear.GetPositions().Length.Should().Be(2);
        oklab.GetPositions().Length.Should().Be(GradientFill.SegmentPieces + 1);
    }

}
