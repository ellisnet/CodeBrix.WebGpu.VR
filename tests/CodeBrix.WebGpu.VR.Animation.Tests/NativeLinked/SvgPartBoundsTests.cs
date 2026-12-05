using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Svg;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.NativeLinked;

/// <summary>
/// Covers <see cref="DrawingSvgShape.GetPartBounds"/> answered by the native library: where a part of an SVG
/// document is drawn now, through its own and its parents' overrides and the shape's fit (calibrated units).
/// </summary>
public class SvgPartBoundsTests
{
    private static readonly Size Frame = new Size(400, 200);

    //Document units are half the calibrated units when fitted into the whole 400 x 200 frame
    private const string Markup =
@"<svg xmlns=""http://www.w3.org/2000/svg"" width=""200"" height=""100"" viewBox=""0 0 200 100"">
  <rect id=""back"" x=""0"" y=""0"" width=""200"" height=""100"" fill=""#202030""/>
  <g id=""left"">
    <rect id=""arm"" x=""40"" y=""45"" width=""40"" height=""10"" fill=""#ff0000""/>
  </g>
  <rect id=""right"" x=""140"" y=""30"" width=""20"" height=""40"" fill=""#00ff00""/>
  <g id=""nothing""/>
</svg>";

    private static DrawingSvg Load()
    {
        var svg = new DrawingSvg();
        svg.FromSvg(Markup).Should().BeTrue();
        return svg;
    }

    private static DrawingSession CreateSession()
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = Frame, LayerOpacity = 255 });
        session.AddLayer("Svg", Color.White);
        return session;
    }

    [Fact]
    public void A_part_bounds_follow_the_fit_and_its_own_turn()
    {
        //Arrange
        using DrawingSvg svg = Load();
        using DrawingSession session = CreateSession();
        DrawingSvgShape shape = session.DrawSvg(svg, new RectangleF(0, 0, 400, 200));

        //Act
        RectangleF still = shape.GetPartBounds("arm").Value;
        shape.GetPart("arm").Rotation = 90;
        RectangleF turned = shape.GetPartBounds("arm").Value;

        //Assert
        still.X.Should().BeApproximately(80f, 0.01f);
        still.Y.Should().BeApproximately(90f, 0.01f);
        still.Width.Should().BeApproximately(80f, 0.01f);
        still.Height.Should().BeApproximately(20f, 0.01f);
        turned.X.Should().BeApproximately(110f, 0.01f);
        turned.Y.Should().BeApproximately(60f, 0.01f);
        turned.Width.Should().BeApproximately(20f, 0.01f);
        turned.Height.Should().BeApproximately(80f, 0.01f);
    }

    [Fact]
    public void A_child_override_rides_inside_its_parents()
    {
        //Arrange
        using DrawingSvg svg = Load();
        using DrawingSession session = CreateSession();
        DrawingSvgShape shape = session.DrawSvg(svg, new RectangleF(0, 0, 400, 200));

        //Act - the arm moves down 30, then its group turns half round about (100, 50)
        shape.GetPart("arm").Translation = new PointF(0, 30);
        DrawingSvgPart left = shape.GetPart("left");
        left.Pivot = new PointF(100, 50);
        left.Rotation = 180;

        //Assert
        shape.GetPartBounds("arm").Value.X.Should().BeApproximately(240f, 0.01f);
    }

    [Fact]
    public void An_unknown_id_or_a_part_that_draws_nothing_has_no_bounds()
    {
        //Arrange
        using DrawingSvg svg = Load();
        using DrawingSession session = CreateSession();
        DrawingSvgShape shape = session.DrawSvg(svg, new RectangleF(0, 0, 400, 200));

        //Act / Assert
        shape.GetPartBounds("absent").Should().BeNull();
        shape.GetPartBounds("nothing").Should().BeNull();
    }
}
