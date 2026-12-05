using System;
using System.Linq;
using System.Numerics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Panels;

public class PanelTests
{
    private static byte[] Pixels(int width, int height, byte value)
        => Enumerable.Repeat(value, width * height * 4).ToArray();

    public static TheoryData<PanelAnchor> Anchors => new TheoryData<PanelAnchor>
    {
        PanelAnchor.World, PanelAnchor.Head, PanelAnchor.LeftHand, PanelAnchor.RightHand, PanelAnchor.FollowGaze,
    };

    [Theory]
    [MemberData(nameof(Anchors))]
    public void Create_with_each_anchor_takes_pixels_and_becomes_ready(PanelAnchor anchor)
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame { Left = Headless.ReadyPointingDown(Hand.Left), Right = Headless.ReadyPointingDown(Hand.Right) };
        var placement = new PanelPlacement(anchor, new Pose(Quaternion.Identity, new Vector3(0f, 0.1f, -0.3f)), new Vector2(0.2f, 0.1f));

        //Act
        using Panel panel = vr.Panels.Create(placement);
        bool readyBefore = panel.IsReady;
        panel.SetPixels(Pixels(16, 8, 200), 16, 8);
        vr.Step(script);

        //Assert
        readyBefore.Should().BeFalse("no content yet");
        panel.IsReady.Should().BeTrue();
        (panel.Handle >> 56).Should().Be(1UL, "a panel handle");
        vr.DrainEvents().Where(e => e.Kind == VrEventKind.ResourceReady).Select(e => e.Handle).Should().Contain(panel.Handle);
        vr.Statistics.Panels.Should().Be(1u);
        vr.Statistics.PanelTextureBytes.Should().Be(16UL * 8 * 4);
    }

    [Fact]
    public void Placement_helpers_place_and_face_as_documented()
    {
        //Act
        PanelPlacement world = PanelPlacement.WorldFacing(new Vector3(3f, 1.5f, 0f), Vector3.Zero, Vector2.One);
        PanelPlacement head = PanelPlacement.Head(1.5f, 0.2f, new Vector2(0.4f, 0.2f));
        PanelPlacement follow = PanelPlacement.FollowGaze(2.2f, 0.05f, new Vector2(0.85f, 0.85f));

        //Assert
        Vector3 normal = Vector3.Transform(Vector3.UnitZ, world.Pose.Orientation);
        (normal - -Vector3.UnitX).Length().Should().BeLessThan(1e-5f, "it faces the origin");
        world.Layer.Should().Be(PanelLayer.Scene);
        head.Anchor.Should().Be(PanelAnchor.Head);
        head.Pose.Position.Should().Be(new Vector3(0f, -0.2f, -1.5f));
        head.Layer.Should().Be(PanelLayer.Overlay);
        follow.Anchor.Should().Be(PanelAnchor.FollowGaze);
        follow.FollowSlack.Should().Be(PanelPlacement.DefaultFollowSlack);
        world.Overlay().Layer.Should().Be(PanelLayer.Overlay);
    }

    [Fact]
    public void SetPixels_updates_a_dirty_rectangle_with_a_stride()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        using Panel panel = vr.Panels.Create(PanelPlacement.Head(1.5f, 0f, new Vector2(0.4f, 0.2f)));
        panel.SetPixels(Pixels(8, 4, 0), 8, 4);

        //Act
        // Two rows of three pixels, each row padded to 16 bytes.
        byte[] rect = Pixels(4, 2, 255);
        panel.SetPixels(rect, 8, 4, new PixelRect(2, 1, 3, 2), 16);
        panel.Placement = PanelPlacement.Head(1.2f, 0.1f, new Vector2(0.4f, 0.2f));
        panel.Visible = false;
        vr.Step(new ScriptedFrame());

        //Assert
        panel.IsReady.Should().BeTrue();
        panel.Visible.Should().BeFalse();
        panel.Placement.Pose.Position.Z.Should().Be(-1.2f);
    }

    [Theory]
    [InlineData(8, 4, 10)]
    [InlineData(0, 4, 128)]
    [InlineData(9000, 1, 36000)]
    public void SetPixels_refuses_buffers_that_do_not_fit(int width, int height, int bytes)
    {
        //Arrange
        using VrSession vr = Headless.Open();
        using Panel panel = vr.Panels.Create(PanelPlacement.Head(1.5f, 0f, Vector2.One));
        Action act = () => panel.SetPixels(new byte[bytes], width, height);

        //Assert
        act.Should().Throw<VrException>().Where(e => e.Status == VrStatus.InvalidArgument);
    }

    [Fact]
    public void SetPixels_refuses_a_dirty_rectangle_outside_the_picture()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        using Panel panel = vr.Panels.Create(PanelPlacement.Head(1.5f, 0f, Vector2.One));
        Action act = () => panel.SetPixels(new byte[64], 8, 4, new PixelRect(6, 0, 4, 1));

        //Assert
        act.Should().Throw<VrException>().Where(e => e.Status == VrStatus.InvalidArgument);
    }

    [Fact]
    public void Create_refuses_a_panel_of_no_size()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        Action act = () => vr.Panels.Create(PanelPlacement.Head(1.5f, 0f, Vector2.Zero));

        //Assert
        act.Should().Throw<VrException>().Where(e => e.Status == VrStatus.InvalidArgument);
    }
}
