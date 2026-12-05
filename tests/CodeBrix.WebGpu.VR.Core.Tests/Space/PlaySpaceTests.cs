using System;
using System.Numerics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Space;

// The C# copy of the runtime's play-space maths (playspace.rs), checked as its own tests check it.
public class PlaySpaceTests
{
    [Fact]
    public void Room_points_map_to_the_world_and_back()
    {
        //Arrange
        var space = new PlaySpace(0.7f, new Vector3(3f, 1.6f, -2f));
        var p = new Vector3(0.2f, -0.3f, 0.5f);

        //Assert
        (space.PointToRoom(space.PointToWorld(p)) - p).Length().Should().BeLessThan(1e-5f);
        space.PointToWorld(Vector3.Zero).Should().Be(space.Offset);
        space.EyeHeight.Should().Be(1.6f);
    }

    [Fact]
    public void Altitude_lifts_every_room_point_and_round_trips()
    {
        //Arrange
        var ground = new PlaySpace(0.7f, new Vector3(3f, 1.6f, -2f));
        var air = new PlaySpace(0.7f, new Vector3(3f, 1.6f, -2f), 12.5f);
        var p = new Vector3(0.2f, -0.3f, 0.5f);

        //Assert
        (air.PointToWorld(p) - ground.PointToWorld(p) - new Vector3(0f, 12.5f, 0f)).Length().Should().BeLessThan(1e-5f);
        (air.PointToRoom(air.PointToWorld(p)) - p).Length().Should().BeLessThan(1e-5f);
        air.Origin.Should().Be(new Vector3(3f, 14.1f, -2f));
        air.EyeHeight.Should().Be(1.6f, "the eye height is above the play space's own floor");
        air.Should().NotBe(ground);
        ground.Altitude.Should().Be(0f);
        air.ToString().Should().Contain("altitude 12.5");
    }

    [Fact]
    public void Headings_are_positive_to_the_left_and_zero_ahead()
    {
        //Assert
        PlaySpace.HeadingOf(Quaternion.Identity).Should().Be(0f);
        Math.Abs(PlaySpace.HeadingOf(Quaternion.CreateFromAxisAngle(Vector3.UnitY, 0.5f)) - 0.5f).Should().BeLessThan(1e-5f);
        Math.Abs(PlaySpace.HeadingOf(Quaternion.CreateFromYawPitchRoll(1f, -0.3f, 0f)) - 1f).Should().BeLessThan(1e-5f);
        (PlaySpace.HeadingForward(MathF.PI / 2f) - -Vector3.UnitX).Length().Should().BeLessThan(1e-5f, "90 degrees left faces west (-X)");
        Math.Abs(PlaySpace.WrapAngle(2.5f * MathF.PI) - 0.5f * MathF.PI).Should().BeLessThan(1e-4f);
        Math.Abs(PlaySpace.WrapAngle(-0.5f) + 0.5f).Should().BeLessThan(1e-6f);
    }

    [Fact]
    public void Poses_compose_and_invert()
    {
        //Arrange
        var a = new Pose(Quaternion.CreateFromAxisAngle(Vector3.UnitY, 0.4f), new Vector3(1f, 2f, 3f));
        var b = new Pose(Quaternion.CreateFromAxisAngle(Vector3.UnitX, -0.2f), new Vector3(0f, 0f, -1f));

        //Act
        Pose round = a.Mul(b).Mul(b.Inverse());

        //Assert
        (round.Position - a.Position).Length().Should().BeLessThan(1e-5f);
        (Pose.Identity.Forward - -Vector3.UnitZ).Length().Should().BeLessThan(1e-6f);
        (a.TransformPoint(Vector3.Zero) - a.Position).Length().Should().BeLessThan(1e-6f);
    }

    [Fact]
    public void FrameInput_play_space_matches_the_native_one()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var space = new PlaySpace(-0.8f, new Vector3(2f, 1.4f, 5f));
        vr.PlaySpace.Set(space);
        var head = new Pose(Quaternion.CreateFromAxisAngle(Vector3.UnitY, 0.3f), new Vector3(0.1f, 0.05f, -0.2f));

        //Act
        FrameInput frame = vr.Step(new ScriptedFrame { HeadRoom = head });

        //Assert
        Math.Abs(frame.PlaySpace.Yaw - space.Yaw).Should().BeLessThan(1e-6f, "wrapped natively into -pi..pi");
        frame.PlaySpace.Offset.Should().Be(space.Offset);
        Pose expected = space.PoseToWorld(head);
        (frame.Head.Position - expected.Position).Length().Should().BeLessThan(1e-5f);
        Math.Abs(Quaternion.Dot(frame.Head.Orientation, expected.Orientation)).Should().BeGreaterThan(0.99999f);
        vr.PlaySpace.Current.Offset.Should().Be(space.Offset);
    }
}
