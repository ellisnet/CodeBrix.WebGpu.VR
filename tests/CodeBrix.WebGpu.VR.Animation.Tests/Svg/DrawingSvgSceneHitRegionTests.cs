using System.Linq;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Svg;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Svg;

/// <summary>
/// Covers the scene's hit-test rules for clips, masks and pointer-events over node trees built directly (the shape of
/// what the native element tree reports): a clip or a mask keeps a point from the node and everything under it; both are
/// in the node's own coordinates; the mask's content counts where it paints; pointer-events pick the parts that are hit.
/// The cases follow CodeBrix.SkiaSvg's hit tests for clips and masks (its HitTestTests).
/// </summary>
public class DrawingSvgSceneHitRegionTests
{
    private static DrawingSvgNode Root(float size) => new DrawingSvgNode(DrawingSvgNodeKind.Fragment, null, "svg", null, null, null,
        DrawingRect.Create(0, 0, size, size), DrawingRect.Create(0, 0, size, size), Matrix3x2.Identity, Matrix3x2.Identity, true, true);

    private static DrawingSvgNode Rect(string id, float x, float y, float w, float h, Matrix3x2 total, SvgHitClip[] clips = null, SvgHitMask mask = null,
        SvgPointerEvents events = SvgPointerEvents.VisiblePainted, bool fill = true, bool stroke = false, float strokeWidth = 1f, bool visible = true)
    {
        var geometry = DrawingRect.Create(x, y, w, h);
        Vector2 a = Vector2.Transform(new Vector2(x, y), total), b = Vector2.Transform(new Vector2(x + w, y + h), total);
        return new DrawingSvgNode(DrawingSvgNodeKind.Shape, id, "rect", null, null, null, geometry,
            DrawingRect.Create(System.MathF.Min(a.X, b.X), System.MathF.Min(a.Y, b.Y), System.MathF.Abs(b.X - a.X), System.MathF.Abs(b.Y - a.Y)),
            total, total, visible, visible)
        {
            HitsFill = fill,
            HitsStroke = stroke,
            StrokeWidth = strokeWidth,
            Outline = PathGeometry.Rectangle(new RectangleF(x, y, w, h)),
            Clips = clips ?? new SvgHitClip[0],
            Mask = mask,
            PointerEvents = events,
        };
    }

    private static SvgHitClip Disc(float cx, float cy, float r) => new SvgHitClip(new[] { new SvgHitClipShape(PathGeometry.Circle(new PointF(cx, cy), r), null) });

    private static string[] Hits(DrawingSvgNode root, float x, float y) => new DrawingSvgScene(root).HitTest(new DrawingPoint(x, y)).Select(n => n.Id).Where(i => i != null).ToArray();

    [Fact]
    public void A_clip_keeps_points_outside_it_from_the_clipped_node()
    {
        //Arrange
        DrawingSvgNode root = Root(120);
        root.AddChild(Rect("back", 0, 0, 120, 120, Matrix3x2.Identity));
        root.AddChild(Rect("front", 0, 0, 120, 120, Matrix3x2.Identity, new[] { Disc(60, 60, 25) }));

        //Act
        string[] inside = Hits(root, 60, 60);
        string[] outside = Hits(root, 12, 12);

        //Assert
        inside.Should().Equal("back", "front");
        outside.Should().Equal("back");
        new DrawingSvgScene(root).HitTestTopmost(new DrawingPoint(12, 12)).Id.Should().Be("back");
    }

    [Fact]
    public void An_empty_clip_hides_everything_and_every_clip_of_a_list_must_hold()
    {
        //Arrange
        DrawingSvgNode root = Root(120);
        root.AddChild(Rect("nothing", 0, 0, 120, 120, Matrix3x2.Identity, new[] { new SvgHitClip(new SvgHitClipShape[0]) }));
        var left = new SvgHitClip(new[] { new SvgHitClipShape(PathGeometry.Rectangle(new RectangleF(0, 0, 60, 120)), null) });
        root.AddChild(Rect("both", 0, 0, 120, 120, Matrix3x2.Identity, new[] { left, Disc(60, 60, 25) }));

        //Act + Assert
        Hits(root, 50, 60).Should().Equal("both");
        Hits(root, 70, 60).Should().BeEmpty();
    }

    [Fact]
    public void A_clip_on_a_group_keeps_the_point_from_its_children_in_the_groups_own_coordinates()
    {
        //Arrange - the group is moved by (100, 0) and scaled by 2; its clip is the left half of its own box
        DrawingSvgNode root = Root(300);
        Matrix3x2 total = Matrix3x2.CreateScale(2) * Matrix3x2.CreateTranslation(100, 0);
        var group = new DrawingSvgNode(DrawingSvgNodeKind.Group, "g", "g", null, null, null, DrawingRect.Create(0, 0, 40, 40), DrawingRect.Create(100, 0, 80, 80),
            total, total, true, true)
        {
            Clips = new[] { new SvgHitClip(new[] { new SvgHitClipShape(PathGeometry.Rectangle(new RectangleF(0, 0, 20, 40)), null) }) },
        };
        root.AddChild(group);
        group.AddChild(Rect("a", 0, 0, 40, 40, total));

        //Act + Assert
        Hits(root, 120, 40).Should().Equal("a");
        Hits(root, 160, 40).Should().BeEmpty();
    }

    [Fact]
    public void A_mask_hides_what_its_content_does_not_paint()
    {
        //Arrange - the mask's rectangle is the whole target; its content paints the left half (fill) and a stroked line
        DrawingSvgNode root = Root(40);
        var mask = new SvgHitMask(new RectangleF(0, 0, 40, 40), new[]
        {
            new SvgHitShape(PathGeometry.Rectangle(new RectangleF(0, 0, 20, 40)), true, false, 0f),
            new SvgHitShape(PathGeometry.Rectangle(new RectangleF(30, 0, 0.001f, 40)), false, true, 4f),
        });
        root.AddChild(Rect("target", 0, 0, 40, 40, Matrix3x2.Identity, mask: mask));

        //Act + Assert
        Hits(root, 10, 20).Should().Equal("target");
        Hits(root, 25, 20).Should().BeEmpty();
        Hits(root, 31, 20).Should().Equal("target");
        new SvgHitMask(null, mask.Shapes).Contains(new PointF(10, 20)).Should().BeFalse();
    }

    [Fact]
    public void Pointer_events_pick_the_parts_that_are_hit()
    {
        //Arrange
        DrawingSvgNode root = Root(200);
        root.AddChild(Rect("none", 0, 0, 40, 40, Matrix3x2.Identity, events: SvgPointerEvents.None));
        root.AddChild(Rect("hollow", 50, 0, 40, 40, Matrix3x2.Identity, fill: false, stroke: true, strokeWidth: 4f));
        root.AddChild(Rect("hollow-fill", 100, 0, 40, 40, Matrix3x2.Identity, events: SvgPointerEvents.Fill, fill: false));
        root.AddChild(Rect("stroke-only", 150, 0, 40, 40, Matrix3x2.Identity, events: SvgPointerEvents.VisibleStroke, stroke: true, strokeWidth: 4f));

        //Act + Assert
        Hits(root, 20, 20).Should().BeEmpty();
        Hits(root, 70, 20).Should().BeEmpty();
        Hits(root, 51, 20).Should().Equal("hollow");
        Hits(root, 120, 20).Should().Equal("hollow-fill");
        Hits(root, 170, 20).Should().BeEmpty();
        Hits(root, 151, 20).Should().Equal("stroke-only");
    }
}
