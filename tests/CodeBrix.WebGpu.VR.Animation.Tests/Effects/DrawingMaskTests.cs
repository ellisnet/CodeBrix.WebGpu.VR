using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Effects;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Effects;

public class DrawingMaskTests
{
    private static readonly Size Frame = new Size(200, 200);
    private static readonly PathGeometry LeftHalf = PathGeometry.Rectangle(new RectangleF(0, 0, 100, 200));

    private static DrawingSession CreateSession()
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = Frame, LayerOpacity = 255 });
        session.AddLayer("Content", Color.FromRgb(200, 30, 30));
        return session;
    }

    [Fact]
    public void Layer_mask_inside_a_path_shows_content_only_there_over_transparency()
    {
        //Arrange
        using DrawingSession session = CreateSession();
        session.DrawRectangle(20, 20, 160, 160, filled: true);
        session.Layers[0].Mask = DrawingMask.Inside(LeftHalf);

        //Act
        byte[] pixels = session.ExportPixels(Frame, includeBackground: false);

        //Assert
        TestAssets.PixelAt(pixels, 200, 50, 100).Should().Be(new Rgba32(200, 30, 30, 255));
        TestAssets.PixelAt(pixels, 200, 150, 100).A.Should().Be(0);
    }

    [Fact]
    public void Group_mask_outside_a_path_cuts_a_hole_that_moves_with_the_group()
    {
        //Arrange
        using DrawingSession session = CreateSession();
        var group = new DrawingGroup();
        group.Add(new RectangleShape(0, 0, 100, 100, 1, null, true));
        group.Mask = DrawingMask.Outside(PathGeometry.Circle(new PointF(50, 50), 25));
        group.Transform = DrawingTransform.Translate(50, 50);
        session.DrawShape(group);

        //Act
        byte[] pixels = session.ExportPixels(Frame, includeBackground: false);

        //Assert
        TestAssets.PixelAt(pixels, 200, 100, 100).A.Should().Be(0);
        TestAssets.PixelAt(pixels, 200, 60, 60).A.Should().Be(255);
        TestAssets.PixelAt(pixels, 200, 20, 20).A.Should().Be(0);
    }

    [Fact]
    public void Inverted_layer_matte_keeps_content_where_the_matte_is_not()
    {
        //Arrange
        using DrawingSession session = CreateSession();
        session.DrawRectangle(0, 0, 200, 200, filled: true);
        var matte = new DrawingLayer("Matte", Color.White);
        matte.AddShape(new CircleShape(100, 100, 40, 1, null, true));
        session.Layers[0].Mask = DrawingMask.FromLayer(matte, invert: true);

        //Act
        byte[] pixels = session.ExportPixels(Frame, includeBackground: false);

        //Assert
        TestAssets.PixelAt(pixels, 200, 100, 100).A.Should().Be(0);
        TestAssets.PixelAt(pixels, 200, 10, 10).A.Should().Be(255);
    }

}
