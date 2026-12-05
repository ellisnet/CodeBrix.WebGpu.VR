using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Space;

// The play space's altitude (ABI 1.8) through the C# contract, on headless sessions.
public class AltitudeTests
{
    private static ScriptedFrame Walker()
        => new ScriptedFrame { Left = Headless.ReadyPointingDown(Hand.Left), Right = Headless.ReadyPointingDown(Hand.Right) };

    private static List<FrameInput> Walk(Func<int, float> altitude, int frames)
    {
        using VrSession vr = Headless.Open();
        vr.Locomotion.Enabled = true;
        ScriptedFrame script = Walker();
        script.Left.Thumbstick = new Vector2(0f, 1f);
        var result = new List<FrameInput>();
        for (int k = 0; k < frames; k++)
        {
            if (altitude != null)
            {
                vr.PlaySpace.Altitude = altitude(k);
            }

            result.Add(vr.Step(script));
        }

        return result;
    }

    [Fact]
    public void Altitude_lifts_the_head_and_the_hands_and_the_frame_reports_it()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        ScriptedFrame script = Walker();
        FrameInput ground = vr.Step(script);

        //Act
        vr.PlaySpace.Altitude = 30f;
        FrameInput air = vr.Step(script);

        //Assert
        vr.PlaySpace.Altitude.Should().Be(30f, "reading back returns what was set");
        air.PlaySpace.Altitude.Should().Be(30f);
        vr.PlaySpace.Current.Altitude.Should().Be(30f);
        Math.Abs(air.Head.Position.Y - ground.Head.Position.Y - 30f).Should().BeLessThan(1e-4f);
        Math.Abs(air.Hand(Hand.Left).Pose.Position.Y - ground.Hand(Hand.Left).Pose.Position.Y - 30f).Should().BeLessThan(1e-4f, "the controllers come along");
        air.PlaySpace.EyeHeight.Should().Be(ground.PlaySpace.EyeHeight);
        (air.PlaySpace.PoseToWorld(air.HeadRoom).Position - air.Head.Position).Length().Should().BeLessThan(1e-4f, "the C# maths matches the native");
    }

    [Fact]
    public void Walking_while_the_altitude_changes_every_frame_loses_no_step()
    {
        //Act
        List<FrameInput> ground = Walk(null, 180);
        List<FrameInput> rising = Walk(k => k * 2f / 90f, 180);

        //Assert
        for (int k = 0; k < 180; k++)
        {
            rising[k].Head.Position.X.Should().Be(ground[k].Head.Position.X);
            rising[k].Head.Position.Z.Should().Be(ground[k].Head.Position.Z, "frame " + k + ": the same walking step");
            rising[k].PlaySpace.Altitude.Should().Be(k * 2f / 90f);
        }

        rising.Last().Head.Position.Z.Should().BeLessThan(-2.5f, "it walked about 2.8 m");
    }

    [Fact]
    public void A_recentre_in_the_air_keeps_the_altitude()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        ScriptedFrame script = Walker();
        vr.Step(script);
        vr.PlaySpace.Altitude = 18f;
        script.HeadRoom = new Pose(Quaternion.CreateFromAxisAngle(Vector3.UnitY, 0.6f), new Vector3(0.2f, -0.25f, 0.1f));
        FrameInput before = vr.Step(script);
        vr.DrainEvents();

        //Act (the command reaches the next frame; the recentre is done before the one after it, when the tracker
        //puts the head back at the room origin)
        vr.PlaySpace.Recentre();
        vr.Step(script);
        script.HeadRoom = Pose.Identity;
        FrameInput after = vr.Step(script);

        //Assert
        Headless.Kinds(vr.DrainEvents()).Should().Contain(VrEventKind.Recentred);
        after.PlaySpace.Altitude.Should().Be(18f);
        Math.Abs(after.Head.Position.Y - (18f + 1.6f)).Should().BeLessThan(1e-4f, "the eye height re-calibrated above the raised floor");
        Math.Abs(after.Head.Position.X - before.Head.Position.X).Should().BeLessThan(1e-4f);
        Math.Abs(after.Head.Position.Z - before.Head.Position.Z).Should().BeLessThan(1e-4f);
    }

    [Fact]
    public void PlaceHead_keeps_the_altitude_and_Set_carries_its_own()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        ScriptedFrame script = Walker();
        vr.Step(script);
        vr.PlaySpace.Altitude = 9f;

        //Act
        vr.PlaySpace.PlaceHead(new Vector3(4f, 0f, -6f), 0.5f);
        FrameInput placed = vr.Step(script);
        vr.PlaySpace.Set(placed.PlaySpace);
        FrameInput same = vr.Step(script);
        vr.PlaySpace.Set(PlaySpace.AtOrigin(1.6f));
        FrameInput reset = vr.Step(script);

        //Assert
        placed.PlaySpace.Altitude.Should().Be(9f);
        Math.Abs(placed.Head.Position.X - 4f).Should().BeLessThan(1e-4f);
        Math.Abs(placed.Head.Position.Y - 10.6f).Should().BeLessThan(1e-4f);
        same.PlaySpace.Should().Be(placed.PlaySpace, "a play space read from a frame round-trips through Set");
        reset.PlaySpace.Altitude.Should().Be(0f, "a play space made on the ground puts the wearer on the ground");
        vr.PlaySpace.Altitude.Should().Be(0f);
        Math.Abs(reset.Head.Position.Y - 1.6f).Should().BeLessThan(1e-4f);
    }

    [Theory]
    [InlineData(float.NaN)]
    [InlineData(float.PositiveInfinity)]
    [InlineData(10_001f)]
    [InlineData(-10_001f)]
    public void Altitude_outside_its_range_is_refused(float altitude)
    {
        //Arrange
        using VrSession vr = Headless.Open();
        vr.PlaySpace.Altitude = 3f;

        //Act
        Action act = () => vr.PlaySpace.Altitude = altitude;

        //Assert
        act.Should().Throw<VrException>().Which.Status.Should().Be(VrStatus.InvalidArgument);
        vr.PlaySpace.Altitude.Should().Be(3f, "a refused value is not kept");
    }
}
