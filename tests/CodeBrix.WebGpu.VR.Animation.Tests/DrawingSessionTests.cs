using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Models;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests;

public class DrawingSessionTests
{

    [Fact]
    public void AddLayer_makes_first_layer_active()
    {
        //Arrange
        using var session = new DrawingSession();

        //Act
        DrawingLayer pain = session.AddLayer("Pain", DrawingColors.Red);
        session.AddLayer("Numbness", DrawingColors.Blue);

        //Assert
        session.ActiveLayer.Should().Be(pain);
        session.Layers.Should().HaveCount(2);
    }

    [Fact]
    public void AddLayer_rejects_duplicate_name()
    {
        //Arrange
        using var session = new DrawingSession();
        session.AddLayer("Pain", DrawingColors.Red);
        Action act = () => session.AddLayer("Pain", DrawingColors.Blue);

        //Act + Assert
        act.Should().Throw<ArgumentException>();
    }

    [Fact]
    public void GetLayer_finds_layer_by_name()
    {
        //Arrange
        using var session = new DrawingSession();
        DrawingLayer numbness = session.AddLayer("Numbness", DrawingColors.Blue);

        //Act + Assert
        session.GetLayer("Numbness").Should().Be(numbness);
        session.GetLayer("Missing").Should().BeNull();
    }

    [Fact]
    public void RemoveLayer_reassigns_active_layer()
    {
        //Arrange
        using var session = new DrawingSession();
        DrawingLayer pain = session.AddLayer("Pain", DrawingColors.Red);
        DrawingLayer numbness = session.AddLayer("Numbness", DrawingColors.Blue);

        //Act
        bool removed = session.RemoveLayer(pain);

        //Assert
        removed.Should().BeTrue();
        session.ActiveLayer.Should().Be(numbness);
        session.Layers.Should().HaveCount(1);
    }

    [Fact]
    public void SetBackgroundImage_rejects_undecodable_bytes()
    {
        //Arrange
        using var session = new DrawingSession();
        Action act = () => session.SetBackgroundImage(new byte[] { 1, 2, 3, 4 });

        //Act + Assert
        act.Should().Throw<ArgumentException>();
    }

    [Fact]
    public void Options_are_applied_at_construction()
    {
        //Arrange + Act
        using var session = new DrawingSession(new DrawingSessionOptions
        {
            CalibrationSize = new Size(2000, 1000),
            LayerOpacity = 128,
            ActiveStrokeOpacity = 255,
            BackgroundFillColor = Color.White,
            SurfaceClearColor = Color.Black,
            StrokeWidth = 42f,
        });

        //Assert
        session.CalibrationSize.Should().Be(new Size(2000, 1000));
        session.LayerOpacity.Should().Be((byte)128);
        session.ActiveStrokeOpacity.Should().Be((byte)255);
        session.BackgroundFillColor.Should().Be(Color.White);
        session.SurfaceClearColor.Should().Be(Color.Black);
        session.StrokeWidth.Should().Be(42f);
    }

    [Fact]
    public void Options_accept_skia_values_via_fluent_setters()
    {
        //Arrange + Act - a caller working in SkiaSharp types
        using var session = new DrawingSession(new DrawingSessionOptions()
            .SetCalibrationSize(new DrawingSizeI(1600, 900))
            .SetBackgroundFillColor(DrawingColors.White)
            .SetSurfaceClearColor(DrawingColors.Black));

        //Assert - readable back as SkiaSharp values, too
        session.GetCalibrationSizeAsDrawing().Should().Be(new DrawingSizeI(1600, 900));
        session.GetBackgroundFillColorAsDrawing().Should().Be(DrawingColors.White);
        session.GetSurfaceClearColorAsDrawing().Should().Be(DrawingColors.Black);
    }

    [Fact]
    public void Disposed_session_throws_on_use()
    {
        //Arrange
        var session = new DrawingSession();
        session.Dispose();
        Action act = () => session.AddLayer("Pain", DrawingColors.Red);

        //Act + Assert
        session.IsDisposed.Should().BeTrue();
        act.Should().Throw<ObjectDisposedException>();
    }
}
