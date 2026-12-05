using System.IO;
using System.Linq;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Svg;
using CodeBrix.WebGpu.VR.Animation.Tests.Cbds;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.NativeLinked;

/// <summary>
/// Covers separate SVG documents named by <c>&lt;image&gt;</c> through the native library: the documents read when the
/// page is loaded from its file cross with it - to the synchronous parse (the scene and the warnings) and to a drawing
/// (an uploaded SVG document set) - and are drawn as nested pictures in their elements' boxes, the raster files they
/// name drawn from the pixels decoded at the load (an image, an feImage, an image of a separate document); what was not supplied,
/// and the reference back to the page, are reported by their hrefs. The page is the repository's own test document
/// (tests/assets/svg-renderer/external-documents/page.svg).
/// </summary>
public class SvgExternalDocumentsNativeTests
{
    private static string Page => Path.Combine(CbdsRendererDrawings.AssetsFolder, "svg-renderer", "external-documents", "page.svg");

    [Fact]
    public void The_separate_documents_are_parsed_natively_with_the_page_and_what_is_missing_is_named()
    {
        //Arrange
        using var svg = new DrawingSvg();
        svg.Load(Page).Should().BeTrue();

        //Act
        DrawingSvgWarning[] warnings = svg.Warnings.ToArray();
        svg.Scene.TryGetNodeById("badge-meet", out DrawingSvgNode badge).Should().BeTrue();
        svg.Scene.TryGetNodeById("star", out DrawingSvgNode star).Should().BeTrue();
        svg.Scene.TryGetNodeById("missing", out DrawingSvgNode missing).Should().BeTrue();

        //Assert - the mirrored library's boxes: the 100 x 60 badge met into its 200 x 100 box (166.7 x 100, centred), the
        //  star (no size of its own) in its whole box; the missing file and the frame's reference back to the page reported
        badge.IsRenderable.Should().BeTrue();
        badge.GeometryBounds.Left.Should().BeApproximately(36.6667f, 0.001f);
        badge.GeometryBounds.Top.Should().Be(20f);
        badge.GeometryBounds.Right.Should().BeApproximately(203.3333f, 0.001f);
        badge.GeometryBounds.Bottom.Should().Be(120f);
        star.IsRenderable.Should().BeTrue();
        star.GeometryBounds.Should().Be(DrawingRect.Create(250, 150, 100, 100));
        missing.IsRenderable.Should().BeFalse();
        //  (the badge's embedded picture is reported by every parse: its pixels are supplied to a drawing)
        warnings.Where(w => w.Kind == DrawingSvgWarningKind.ImageNeedsPixels && w.Message.Contains(".svg'")).Select(w => w.Message).Should().ContainSingle()
            .Which.Should().Contain("'parts/missing.svg'");
        warnings.Where(w => w.Kind == DrawingSvgWarningKind.NestedSvgImageNotDrawn).Select(w => w.Message).Should().ContainSingle()
            .Which.Should().Contain("'../page.svg'");
    }

    [Fact]
    public void The_same_page_from_markup_has_no_location_and_reports_each_separate_document_as_not_supplied()
    {
        //Arrange
        using var svg = new DrawingSvg();
        svg.FromSvg(File.ReadAllText(Page)).Should().BeTrue();

        //Act
        string[] missing = svg.Warnings.Where(w => w.Kind == DrawingSvgWarningKind.ImageNeedsPixels).Select(w => w.Message).ToArray();

        //Assert
        missing.Should().Contain(m => m.Contains("'parts/badge.svg'") && m.Contains("not supplied"));
        missing.Should().Contain(m => m.Contains("'parts/frame.svg'"));
        svg.Scene.TryGetNodeById("badge-meet", out DrawingSvgNode badge).Should().BeTrue();
        badge.IsRenderable.Should().BeFalse();
    }

    [Fact]
    public void A_drawing_of_the_page_draws_the_separate_documents_from_the_uploaded_set()
    {
        //Arrange - the page at 1:1 (480 x 270)
        using var svg = new DrawingSvg();
        svg.Load(Page).Should().BeTrue();
        using var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(480, 270), LayerOpacity = 255, BackgroundFillColor = Color.Black });
        session.AddLayer("svg", Color.White);
        session.DrawSvg(svg, new RectangleF(0, 0, 480, 270));

        //Act
        byte[] frame = session.ExportPixels(new Size(480, 270));

        //Assert - the badge's teal disc (#2a9d8f, radius 12 at (25, 30) of its 100 x 60 box), met into the 200 x 100
        //  element at (20, 20) (scale 5/3, centred from x 36.7: the disc's centre near (78, 70), radius 20); the frame's
        //  own badge inside it (the frame's 110 x 80 box at (10, 10) of the 200 x 100 frame at (20, 150): the badge meets
        //  it as 110 x 66 from y 17, its disc at (10 + 27.5, 17 + 33) of the frame); the star's yellow centre; nothing
        //  but the page's background where the missing document would be
        Rgba32 disc = TestAssets.PixelAt(frame, 480, 70, 70);
        ((int)disc.R).Should().BeInRange(30, 54);
        ((int)disc.G).Should().BeInRange(145, 169);
        ((int)disc.B).Should().BeInRange(131, 155);
        Rgba32 inner = TestAssets.PixelAt(frame, 480, 20 + 37, 150 + 50);
        ((int)inner.G).Should().BeGreaterThan(120);
        ((int)inner.R).Should().BeLessThan(80);
        Rgba32 star = TestAssets.PixelAt(frame, 480, 300, 200);
        ((int)star.R).Should().BeGreaterThan(200);
        ((int)star.G).Should().BeGreaterThan(150);
        Rgba32 empty = TestAssets.PixelAt(frame, 480, 415, 200);
        empty.Should().Be(new Rgba32(0x1d, 0x24, 0x33, 255));
        //  the tile file's top-left quarter (#e76f51) - as an image at (370, 205), through an feImage on the rect at
        //  (420, 205), and inside the frame (its 30 x 30 image at (145, 35) of the frame)
        foreach ((int x, int y) in new[] { (377, 212), (427, 212), (20 + 150, 150 + 40) })
        {
            Rgba32 tile = TestAssets.PixelAt(frame, 480, x, y);
            ((int)tile.R).Should().BeInRange(215, 245);
            ((int)tile.G).Should().BeInRange(95, 125);
            ((int)tile.B).Should().BeInRange(65, 95);
        }
    }
}
