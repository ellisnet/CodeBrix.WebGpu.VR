using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Effects;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.SafeAreas;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests;

/// <summary>DrawingLayer.StartTime / EndTime: outside its window a layer is skipped everywhere, as a hidden layer is.</summary>
public class DrawingLayerTimeWindowTests
{
    private static readonly Size Frame = new Size(100, 100);

    [Fact]
    public void A_layer_has_no_time_window_by_default()
    {
        //Arrange
        var layer = new DrawingLayer("Layer", Color.White);

        //Assert
        layer.StartTime.Should().BeNull();
        layer.EndTime.Should().BeNull();
        layer.IsVisibleAt(-1e9).Should().BeTrue();
        layer.IsVisibleAt(0).Should().BeTrue();
        layer.IsVisibleAt(1e9).Should().BeTrue();
    }

    [Fact]
    public void IsVisibleAt_takes_the_start_and_not_the_end_and_needs_IsVisible()
    {
        //Arrange
        var layer = new DrawingLayer("Layer", Color.White) { StartTime = 1, EndTime = 2 };

        //Assert
        layer.IsVisibleAt(0.999).Should().BeFalse();
        layer.IsVisibleAt(1).Should().BeTrue();
        layer.IsVisibleAt(1.999).Should().BeTrue();
        layer.IsVisibleAt(2).Should().BeFalse();
        layer.IsVisible = false;
        layer.IsVisibleAt(1.5).Should().BeFalse();
    }

    [Fact]
    public void A_time_window_rejects_NaN()
    {
        //Arrange
        var layer = new DrawingLayer("Layer", Color.White);

        //Act
        Action start = () => layer.StartTime = Double.NaN;
        Action end = () => layer.EndTime = Double.NaN;

        //Assert
        start.Should().Throw<ArgumentOutOfRangeException>();
        end.Should().Throw<ArgumentOutOfRangeException>();
    }


    [Fact]
    public void A_matte_layer_ignores_its_own_window()
    {
        //Arrange - content kept only where the matte layer's disc is, the matte outside its window
        using var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = Frame, LayerOpacity = 255, BackgroundFillColor = Color.Black });
        DrawingLayer content = session.AddLayer("Content", Color.Red);
        session.DrawRectangle(0, 0, 100, 100, filled: true);
        DrawingLayer matte = session.AddLayer("Matte", Color.White);
        session.ActiveLayer = matte;
        session.DrawCircle(50, 50, 20, filled: true);
        content.Mask = DrawingMask.FromLayer(matte);
        matte.StartTime = 10;

        //Act
        byte[] frame = session.ExportPixels(Frame);

        //Assert - red inside the disc, black outside, no white disc drawn
        TestAssets.PixelAt(frame, 100, 50, 50).R.Should().Be(255);
        TestAssets.PixelAt(frame, 100, 50, 50).G.Should().Be(0);
        TestAssets.PixelAt(frame, 100, 5, 5).R.Should().Be(0);
    }
}
