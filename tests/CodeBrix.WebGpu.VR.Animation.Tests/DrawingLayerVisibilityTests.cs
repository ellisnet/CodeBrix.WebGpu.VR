using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Effects;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.SafeAreas;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests;

/// <summary>DrawingLayer.IsVisible: a hidden layer is skipped everywhere, as if it were not in the session.</summary>
public class DrawingLayerVisibilityTests
{
    private static readonly Size Frame = new Size(100, 100);

    [Fact]
    public void A_layer_is_visible_by_default()
    {
        //Assert
        new DrawingLayer("Layer", Color.White).IsVisible.Should().BeTrue();
    }

    [Fact]
    public void Visibility_binds_only_to_IsVisible()
    {
        //Arrange
        var animations = new DrawingAnimations();
        var layer = new DrawingLayer("Layer", Color.White);

        //Act
        Action wrong = () => animations.Bind(layer, AnimatedProperty.Opacity, new BoolTrack { { 0, true } });

        //Assert
        wrong.Should().Throw<ArgumentException>();
    }


    [Fact]
    public void A_hidden_layer_still_serves_as_a_matte()
    {
        //Arrange - content kept only where the hidden matte layer's disc is
        using var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = Frame, LayerOpacity = 255, BackgroundFillColor = Color.Black });
        DrawingLayer content = session.AddLayer("Content", Color.Red);
        session.DrawRectangle(0, 0, 100, 100, filled: true);
        DrawingLayer matte = session.AddLayer("Matte", Color.White);
        session.ActiveLayer = matte;
        session.DrawCircle(50, 50, 20, filled: true);
        content.Mask = DrawingMask.FromLayer(matte);
        matte.IsVisible = false;

        //Act
        byte[] frame = session.ExportPixels(Frame);

        //Assert - red inside the disc, black (background) outside, no white disc drawn
        TestSupport.TestAssets.PixelAt(frame, 100, 50, 50).R.Should().Be(255);
        TestSupport.TestAssets.PixelAt(frame, 100, 50, 50).G.Should().Be(0);
        TestSupport.TestAssets.PixelAt(frame, 100, 5, 5).R.Should().Be(0);
    }
}
