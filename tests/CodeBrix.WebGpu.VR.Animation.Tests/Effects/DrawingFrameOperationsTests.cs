using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Effects;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Effects;

/// <summary>
/// A layer's frame operations: the planes' tone curve, gamma, vignette and the reference
/// renderer's bloom (one blur times a gain, added), applied to the layer's content after its
/// blur and before its glow and shadow, in exports and the live render alike.
/// </summary>
public class DrawingFrameOperationsTests
{
    private static readonly Size Frame = new Size(100, 80);

    private static Rgba32 At(byte[] rgba, int x, int y) => TestAssets.PixelAt(rgba, Frame.Width, x, y);

    [Fact]
    public void A_layer_has_no_frame_operations_by_default()
    {
        //Assert
        new DrawingLayer("Layer", Color.White).FrameOperations.Should().BeNull();
        DrawingFrameOperations.None.IsEmpty.Should().BeTrue();
        DrawingFrameOperations.None.WithGamma(2f).IsEmpty.Should().BeFalse();
        DrawingFrameOperations.None.WithGamma(2f).WithoutGamma().IsEmpty.Should().BeTrue();
    }


    [Fact]
    public void A_bloom_spreads_light_past_the_content_and_is_not_drawn_on_a_glowing_layer()
    {
        //Arrange
        using var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = Frame, LayerOpacity = 255 });
        session.AddLayer("Light", Color.White);
        session.DrawRectangle(45, 35, 10, 10, filled: true);
        session.Layers[0].FrameOperations = DrawingFrameOperations.None.WithBloom(3f, 2f);

        //Act
        byte[] bloomed = session.ExportPixels(Frame, false);
        session.Layers[0].Effects = DrawingEffects.Glow(0.5f, Color.FromRgba(0, 0, 0, 1), 0.01f);
        byte[] glowing = session.ExportPixels(Frame, false);

        //Assert
        At(bloomed, 58, 40).A.Should().BeGreaterThan(0);
        At(bloomed, 50, 40).R.Should().Be(255);
        At(glowing, 58, 40).A.Should().Be(0);
    }
}
