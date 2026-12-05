using System.Linq;
using CodeBrix.WebGpu.VR.Animation.Svg;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.NativeLinked;

/// <summary>
/// Covers clips, masks and pointer-events in hit tests through the native element tree (documents parsed natively,
/// the node records read by the managed scene): the cases of the clip and mask hit tests of
/// CodeBrix.SkiaSvg (HitTestTests) on this repository's own small documents, plus a moved and scaled group.
/// </summary>
public class SvgHitRegionNativeTests
{
    private static string[] Hits(string markup, float x, float y)
    {
        using var svg = new DrawingSvg();
        svg.FromSvg(markup).Should().BeTrue();
        return svg.Scene.HitTest(new DrawingPoint(x, y)).Select(n => n.Id).Where(i => i != null).ToArray();
    }

    [Fact]
    public void A_clip_path_keeps_points_outside_it_from_the_clipped_element()
    {
        //Arrange
        const string markup = @"<svg xmlns=""http://www.w3.org/2000/svg"" width=""120"" height=""120"">
  <defs><clipPath id=""c""><circle cx=""60"" cy=""60"" r=""25""/></clipPath></defs>
  <rect id=""back"" width=""120"" height=""120"" fill=""#262""/>
  <rect id=""front"" width=""120"" height=""120"" fill=""#c22"" clip-path=""url(#c)""/>
</svg>";

        //Act + Assert
        Hits(markup, 60, 60).Should().Equal("back", "front");
        Hits(markup, 12, 12).Should().Equal("back");
    }

    [Fact]
    public void A_clip_paths_own_clip_path_is_honoured()
    {
        //Arrange
        const string markup = @"<svg xmlns=""http://www.w3.org/2000/svg"" width=""120"" height=""120"">
  <defs><clipPath id=""base""><circle cx=""60"" cy=""60"" r=""25""/></clipPath><clipPath id=""ref"" clip-path=""url(#base)""/></defs>
  <rect id=""back"" width=""120"" height=""120""/><rect id=""front"" width=""120"" height=""120"" clip-path=""url(#ref)""/>
</svg>";

        //Act + Assert
        Hits(markup, 60, 60).Should().Contain("front");
        Hits(markup, 12, 12).Should().Equal("back");
    }

    [Theory]
    [InlineData("")]
    [InlineData(@" pointer-events=""none""")]
    public void A_mask_hides_what_its_content_does_not_paint_whatever_the_contents_pointer_events(string pointerEvents)
    {
        //Arrange
        string markup = @"<svg xmlns=""http://www.w3.org/2000/svg"" width=""40"" height=""40"">
  <defs><mask id=""m"" maskUnits=""userSpaceOnUse"" x=""0"" y=""0"" width=""40"" height=""40""><rect width=""20"" height=""40"" fill=""white""" + pointerEvents + @"/></mask></defs>
  <rect id=""target"" width=""40"" height=""40"" fill=""red"" mask=""url(#m)""/>
</svg>";

        //Act + Assert
        Hits(markup, 10, 20).Should().Equal("target");
        Hits(markup, 30, 20).Should().BeEmpty();
    }

    [Fact]
    public void Clips_and_masks_follow_the_elements_transform_and_its_bounding_box()
    {
        //Arrange
        const string markup = @"<svg xmlns=""http://www.w3.org/2000/svg"" width=""300"" height=""200"">
  <defs>
    <clipPath id=""half"" clipPathUnits=""objectBoundingBox""><rect width=""0.5"" height=""1""/></clipPath>
    <mask id=""top"" maskContentUnits=""objectBoundingBox""><rect width=""1"" height=""0.5"" fill=""white""/></mask>
  </defs>
  <g id=""clipped"" transform=""translate(100 0) scale(2)"" clip-path=""url(#half)""><rect id=""a"" width=""40"" height=""40""/></g>
  <g id=""masked"" transform=""translate(100 100)"" mask=""url(#top)""><rect id=""b"" width=""80"" height=""80""/></g>
</svg>";

        //Act + Assert
        Hits(markup, 120, 40).Should().Equal("a");
        Hits(markup, 160, 40).Should().BeEmpty();
        Hits(markup, 140, 120).Should().Equal("b");
        Hits(markup, 140, 170).Should().BeEmpty();
    }

    [Fact]
    public void Pointer_events_none_keeps_an_element_from_being_hit()
    {
        //Arrange
        const string markup = @"<svg xmlns=""http://www.w3.org/2000/svg"" width=""100"" height=""50"">
  <rect id=""back"" width=""100"" height=""50""/><rect id=""ghost"" width=""40"" height=""40"" pointer-events=""none""/>
</svg>";

        //Act + Assert
        Hits(markup, 20, 20).Should().Equal("back");
    }
}
