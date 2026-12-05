using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using CodeBrix.WebGpu.VR.Animation.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Paths;

/// <summary>
/// PathStrokeStyle.WidthMode: a stroke that scales with its element (the default), one fixed in
/// the drawing's calibrated units (under the camera, not the element's, groups' or layer's
/// transforms), and one in output pixels - measured as the ink across a horizontal line.
/// </summary>
public class StrokeWidthModeTests
{
    private static readonly Size Calibration = new Size(100, 100);

    private static DrawingSession CreateSession()
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = Calibration, LayerOpacity = 255 });
        session.AddLayer("Ink", Color.White);
        return session;
    }

    //A horizontal line through (50, 50), scaled about that point
    private static PathShape AddLine(DrawingSession session, StrokeWidthMode mode, float scaleX, float scaleY, IReadOnlyList<float> dashes = null,
        PathStrokeCap cap = PathStrokeCap.Round)
    {
        var style = new PathStrokeStyle(2f, cap, PathStrokeJoin.Round, 4f, dashes, 0f, mode);
        var shape = new PathShape(PathGeometry.Line(new PointF(30, 50), new PointF(70, 50)), style);
        shape.Transform = new DrawingTransform(new PointF(0, 0), 0f, scaleX, scaleY, new PointF(50, 50));
        session.DrawShape(shape);
        return shape;
    }

    //The ink across column x: the sum of alpha / 255 down the column, in pixels
    private static double InkAcross(byte[] rgba, int width, int height, int x)
    {
        double sum = 0;
        for (int y = 0; y < height; y++) { sum += TestAssets.PixelAt(rgba, width, x, y).A / 255.0; }
        return sum;
    }

    //How many separate inked runs row y holds
    private static int RunsAlong(byte[] rgba, int width, int y)
    {
        int runs = 0;
        bool inside = false;
        for (int x = 0; x < width; x++)
        {
            bool inked = TestAssets.PixelAt(rgba, width, x, y).A > 127;
            if (inked && !inside) { runs++; }
            inside = inked;
        }
        return runs;
    }

    [Fact]
    public void A_stroke_style_scales_with_the_element_by_default_and_keeps_its_mode_through_its_copies()
    {
        //Arrange
        var plain = new PathStrokeStyle(3f);
        var fixedStyle = new PathStrokeStyle(3f, PathStrokeCap.Butt, PathStrokeJoin.Miter, 4f, new[] { 4f, 2f }, 1f, StrokeWidthMode.Fixed);

        //Assert
        plain.WidthMode.Should().Be(StrokeWidthMode.ScalesWithElement);
        plain.IsFixedWidth.Should().BeFalse();
        fixedStyle.IsFixedWidth.Should().BeTrue();
        fixedStyle.WithWidth(5f).WidthMode.Should().Be(StrokeWidthMode.Fixed);
        fixedStyle.WithDashOffset(2f).WidthMode.Should().Be(StrokeWidthMode.Fixed);
        plain.WithWidthMode(StrokeWidthMode.OutputPixels).WidthMode.Should().Be(StrokeWidthMode.OutputPixels);
        plain.WithWidthMode(StrokeWidthMode.OutputPixels).Width.Should().Be(3f);
        Action wrong = () => plain.WithWidthMode((StrokeWidthMode)7);
        wrong.Should().Throw<ArgumentOutOfRangeException>();
    }


    [Theory]
    [InlineData(StrokeWidthMode.ScalesWithElement, 2.0 * 3.0 * 2.0 * 1.5)]
    [InlineData(StrokeWidthMode.Fixed, 2.0 * 1.5)]
    [InlineData(StrokeWidthMode.OutputPixels, 2.0)]
    public void A_fixed_stroke_ignores_the_layer_transform_but_follows_the_camera(StrokeWidthMode mode, double expected)
    {
        //Arrange - the layer scaled 2 across the line, the element 3, the camera zoomed 1.5
        using DrawingSession session = CreateSession();
        AddLine(session, mode, 1f, 3f);
        session.ActiveLayer.Transform = new DrawingTransform(new PointF(0, 0), 0f, 1f, 2f, new PointF(50, 50));
        session.Camera = new DrawingCamera { Zoom = 1.5f };

        //Act
        byte[] frame = session.ExportPixels(Calibration, false);

        //Assert
        InkAcross(frame, 100, 100, 50).Should().BeApproximately(expected, 0.4);
    }

    [Fact]
    public void A_fixed_stroke_without_any_scaling_draws_like_a_scaling_one()
    {
        //Arrange
        using DrawingSession scaling = CreateSession();
        AddLine(scaling, StrokeWidthMode.ScalesWithElement, 1f, 1f);
        using DrawingSession fixedWidth = CreateSession();
        AddLine(fixedWidth, StrokeWidthMode.Fixed, 1f, 1f);

        //Act
        byte[] a = scaling.ExportPixels(Calibration, false);
        byte[] b = fixedWidth.ExportPixels(Calibration, false);

        //Assert
        InkAcross(b, 100, 100, 50).Should().BeApproximately(InkAcross(a, 100, 100, 50), 0.05);
        TestAssets.CountInked(b).Should().Be(TestAssets.CountInked(a));
    }

    [Fact]
    public void An_element_scaled_to_nothing_draws_no_fixed_stroke()
    {
        //Arrange
        using DrawingSession session = CreateSession();
        AddLine(session, StrokeWidthMode.Fixed, 1f, 0f);

        //Act
        byte[] frame = session.ExportPixels(Calibration, false);

        //Assert
        TestAssets.CountInked(frame).Should().Be(0);
    }

    [Fact]
    public void An_outlined_text_block_keeps_a_fixed_outline_under_an_uneven_scale()
    {
        //Arrange - an "I" outlined 2 units wide, stretched 4 times vertically
        var fonts = new FontRegistry();
        fonts.RegisterFont(TestAssets.OpenSansPath);
        TextLayoutResult layout = TextLayoutEngine.Layout(fonts, "I", 30f);
        double Width(StrokeWidthMode mode)
        {
            using DrawingSession session = CreateSession();
            var style = new PathStrokeStyle(2f, PathStrokeCap.Round, PathStrokeJoin.Round, 4f, null, 0f, mode);
            var block = new TextBlockShape(layout, 40, 5, style, Color.White);
            block.Transform = new DrawingTransform(new PointF(0, 0), 0f, 4f, 1f, new PointF(50, 20));
            session.DrawShape(block);
            byte[] frame = session.ExportPixels(Calibration, false);
            int y = 20;
            double sum = 0;
            for (int x = 0; x < 100; x++) { sum += TestAssets.PixelAt(frame, 100, x, y).A / 255.0; }
            return sum;
        }

        //Act
        double scaled = Width(StrokeWidthMode.ScalesWithElement);
        double fixedWidth = Width(StrokeWidthMode.Fixed);

        //Assert - the stem's two outline edges: 2 x 8 units scaled, 2 x 2 fixed (plus the stem's own width is not filled)
        scaled.Should().BeApproximately(16.0, 1.5);
        fixedWidth.Should().BeApproximately(4.0, 1.0);
    }

    [Theory]
    [InlineData(StrokeWidthMode.ScalesWithElement, 4)]
    [InlineData(StrokeWidthMode.Fixed, 8)]
    public void The_dashes_of_a_fixed_stroke_follow_the_width_not_the_element(StrokeWidthMode mode, int dashes)
    {
        //Arrange - the 40-unit line stretched to 80 along x, dashed 5 on, 5 off
        using DrawingSession session = CreateSession();
        AddLine(session, mode, 2f, 1f, new[] { 5f, 5f }, PathStrokeCap.Butt);

        //Act
        byte[] frame = session.ExportPixels(Calibration, false);

        //Assert - scaled: dashes 10 on 10 off along 80; fixed: 5 on 5 off along 80
        RunsAlong(frame, 100, 50).Should().Be(dashes);
    }

    [Theory]
    [InlineData(StrokeWidthMode.ScalesWithElement, 8.0)]
    [InlineData(StrokeWidthMode.Fixed, 4.0)]
    [InlineData(StrokeWidthMode.OutputPixels, 2.0)]
    public void The_output_size_scales_a_fixed_stroke_but_not_one_in_output_pixels(StrokeWidthMode mode, double expected)
    {
        //Arrange - the output twice the calibration, the element scaled 2 across the line
        using DrawingSession session = CreateSession();
        AddLine(session, mode, 1f, 2f);
        var output = new Size(200, 200);

        //Act
        byte[] frame = session.ExportPixels(output, false);

        //Assert
        InkAcross(frame, 200, 200, 100).Should().BeApproximately(expected, 0.4);
    }

    [Theory]
    [InlineData(StrokeWidthMode.ScalesWithElement, 10.0)]
    [InlineData(StrokeWidthMode.Fixed, 2.0)]
    [InlineData(StrokeWidthMode.OutputPixels, 2.0)]
    public void Under_an_uneven_element_scale_only_the_scaling_stroke_grows(StrokeWidthMode mode, double expected)
    {
        //Arrange
        using DrawingSession session = CreateSession();
        AddLine(session, mode, 1f, 5f);

        //Act
        byte[] frame = session.ExportPixels(Calibration, false);

        //Assert
        InkAcross(frame, 100, 100, 50).Should().BeApproximately(expected, 0.3);
    }
}
