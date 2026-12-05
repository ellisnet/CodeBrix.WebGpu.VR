using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests;

/// <summary>
/// SessionWipe (ported from the reference crate's wipe tests): a wipe between two renders - two
/// sessions or one session in two looks - at any angle or as an iris, hard or with a soft band.
/// </summary>
public class SessionWipeTests
{

    private static Rgba32 At(byte[] rgba, int x, int y) => TestAssets.PixelAt(rgba, 100, x, y);

    [Fact]
    public void A_new_wipe_goes_left_to_right_from_progress_0_with_a_48_pixel_band()
    {
        //Arrange
        var wipe = new SessionWipe();

        //Assert
        wipe.Progress.Should().Be(0f);
        wipe.Softness.Should().Be(48f);
        wipe.Edge.Should().Be(WipeEdge.Line(0f));
    }

    [Fact]
    public void Invalid_values_are_rejected()
    {
        //Act
        Action progress = () => new SessionWipe().Progress = float.NaN;
        Action softness = () => new SessionWipe().Softness = -1f;
        Action angle = () => WipeEdge.Line(float.PositiveInfinity);
        Action center = () => WipeEdge.Circle(new PointF(float.NaN, 0f));

        //Assert
        progress.Should().Throw<ArgumentOutOfRangeException>();
        softness.Should().Throw<ArgumentOutOfRangeException>();
        angle.Should().Throw<ArgumentOutOfRangeException>();
        center.Should().Throw<ArgumentOutOfRangeException>();
    }

}
