using System;
using System.Numerics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Space;

public class LocomotionTests
{
    private static ScriptedFrame Walker()
        => new ScriptedFrame { Left = Headless.ReadyPointingDown(Hand.Left), Right = Headless.ReadyPointingDown(Hand.Right) };

    [Fact]
    public void Locomotion_is_off_until_enabled()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        ScriptedFrame script = Walker();
        script.Left.Thumbstick = new Vector2(0f, 1f);

        //Act
        FrameInput frame = Headless.Run(vr, script, 0.5);

        //Assert
        frame.Head.Position.Z.Should().Be(0f);
        vr.Locomotion.Enabled.Should().BeFalse();
    }

    [Fact]
    public void The_move_stick_walks_where_the_head_looks()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        vr.Locomotion.Enabled = true;
        ScriptedFrame script = Walker();
        vr.Step(script);
        script.Left.Thumbstick = new Vector2(0f, 1f);

        //Act
        FrameInput frame = Headless.Run(vr, script, 1.0);

        //Assert
        Math.Abs(frame.Head.Position.Z + 1.4f).Should().BeLessThan(0.05f, "1.4 m/s towards -Z for a second");
        Math.Abs(frame.Head.Position.X).Should().BeLessThan(1e-4f);
        frame.Locomotion.SpeedFraction.Should().Be(1f);
        frame.Locomotion.Moved.Length().Should().BeGreaterThan(0f);
    }

    [Fact]
    public void A_collider_stops_the_walk_and_the_head_slides_round_it()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var area = new WalkArea { Bounds = WalkBounds.Square(57f), BodyRadius = 0.25f };
        area.Colliders.Add(new WalkCollider(new Vector2(0.05f, -1.5f), 0.4f));
        vr.Locomotion.WalkArea = area;
        vr.Locomotion.Enabled = true;
        ScriptedFrame script = Walker();
        vr.Step(script);
        script.Left.Thumbstick = new Vector2(0f, 1f);

        //Act
        float nearest = float.MaxValue;
        FrameInput frame = null;
        for (int i = 0; i < 270; i++)
        {
            frame = vr.Step(script);
            Vector2 p = new Vector2(frame.Head.Position.X, frame.Head.Position.Z);
            nearest = MathF.Min(nearest, Vector2.Distance(p, new Vector2(0.05f, -1.5f)));
        }

        //Assert
        nearest.Should().BeGreaterThanOrEqualTo(0.4f + 0.25f - 0.02f, "never inside trunk plus body");
        frame.Head.Position.Z.Should().BeLessThan(-2f, "it slid round the trunk and walked on");
    }

    [Fact]
    public void A_grid_wall_blocks_and_the_head_slides_along_it()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var grid = new WalkGrid(new Vector2(-10f, -10f), 0.25f, 80, 80);
        for (int k = 0; k <= 40; k++)
        {
            grid.Block(new Vector2(1.1f, -5f + k * 0.25f));
        }

        vr.Locomotion.WalkArea = new WalkArea { Bounds = WalkBounds.Circle(30f), Grid = grid, BodyRadius = 0.25f };
        vr.Locomotion.Enabled = true;
        vr.PlaySpace.Set(new PlaySpace(0f, new Vector3(0.6f, 1.6f, 0f)));
        // Looking north-east (45 degrees to the right).
        var script = Walker();
        script.HeadRoom = new Pose(Quaternion.CreateFromAxisAngle(Vector3.UnitY, -MathF.PI / 4f), Vector3.Zero);
        vr.Step(script);
        script.Left.Thumbstick = new Vector2(0f, 1f);

        //Act
        FrameInput frame = Headless.Run(vr, script, 1.0);

        //Assert
        frame.Head.Position.X.Should().BeLessThan(0.76f, "the wall at x = 1 holds the body");
        frame.Head.Position.Z.Should().BeLessThan(-0.8f, "it slid north along the wall");
    }

    [Fact]
    public void Locomotion_pauses_while_the_menu_is_open()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        vr.Locomotion.Enabled = true;
        ScriptedFrame script = Walker();
        Headless.HoldMenu(vr, script, Hand.Right);
        FrameInput before = vr.LatestFrame;

        //Act
        script.Left.Thumbstick = new Vector2(0f, 1f);
        FrameInput after = Headless.Run(vr, script, 0.5);

        //Assert
        before.MenuOpen.Should().BeTrue();
        after.Head.Position.Should().Be(before.Head.Position);
        after.Locomotion.Moved.Should().Be(Vector3.Zero);
    }

    [Fact]
    public void PlaceHead_teleports_the_head_and_keeps_its_height()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame { HeadRoom = new Pose(Quaternion.Identity, new Vector3(0.3f, -0.1f, 0.2f)) };
        vr.Step(script);

        //Act
        vr.PlaySpace.PlaceHead(new Vector3(10f, 99f, -4f), 1f);
        FrameInput frame = vr.Step(script);

        //Assert
        (frame.Head.Position - new Vector3(10f, 1.5f, -4f)).Length().Should().BeLessThan(1e-4f);
        Math.Abs(PlaySpace.HeadingOf(frame.Head.Orientation) - 1f).Should().BeLessThan(1e-4f);
    }
}
