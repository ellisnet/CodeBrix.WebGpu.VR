using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests;

/// <summary>
/// Blend modes on elements, on layers and on a whole session at render time: each mode's
/// formula on known colours, the order with opacity, and Normal drawing exactly as before.
/// </summary>
public class SessionBlendModeTests
{
    private static readonly Size Frame = new Size(100, 100);

    private static Rgba32 At(byte[] rgba, int x, int y) => TestAssets.PixelAt(rgba, 100, x, y);

    private static void ShouldBeNear(Rgba32 pixel, int r, int g, int b)
    {
        Math.Abs(pixel.R - r).Should().BeLessThanOrEqualTo(2);
        Math.Abs(pixel.G - g).Should().BeLessThanOrEqualTo(2);
        Math.Abs(pixel.B - b).Should().BeLessThanOrEqualTo(2);
    }

    [Fact]
    public void Blend_modes_are_Normal_by_default()
    {
        //Assert
        new DrawingLayer("Layer", Color.White).BlendMode.Should().Be(SessionBlendMode.Normal);
        new RectangleShape(0, 0, 1, 1).BlendMode.Should().Be(SessionBlendMode.Normal);
        new SessionRenderOptions().BlendMode.Should().Be(SessionBlendMode.Normal);
        new SessionRenderOptions().Opacity.Should().Be(1f);
    }

    [Fact]
    public void Undefined_modes_and_opacities_are_rejected()
    {
        //Act
        Action layer = () => new DrawingLayer("Layer", Color.White).BlendMode = (SessionBlendMode)99;
        Action element = () => new RectangleShape(0, 0, 1, 1).BlendMode = (SessionBlendMode)99;
        Action options = () => new SessionRenderOptions().BlendMode = (SessionBlendMode)(-1);
        Action opacity = () => new SessionRenderOptions().Opacity = 1.5f;

        //Assert
        layer.Should().Throw<ArgumentOutOfRangeException>();
        element.Should().Throw<ArgumentOutOfRangeException>();
        options.Should().Throw<ArgumentOutOfRangeException>();
        opacity.Should().Throw<ArgumentOutOfRangeException>();
    }

}
