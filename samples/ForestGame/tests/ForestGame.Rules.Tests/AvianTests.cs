using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Rules.Tests;

public class AvianTests
{
    private const float Dt = 1f / 90f;

    private static void Run(Avian a, float seconds, Vector3 head, float gaze, List<AvianEvent> events)
    {
        int frames = (int)(seconds / Dt);
        for (int i = 0; i < frames; i++)
        {
            if (a.Update(Dt, head, gaze) is AvianEvent e)
            {
                events.Add(e);
            }
        }
    }

    [Fact]
    public void she_stays_in_the_sky_flapping_and_changes_patterns_smoothly()
    {
        //Arrange
        var a = new Avian(new Vector3(0f, 1.6f, 0f), new Rng(1));
        var head = new Vector3(0f, 1.6f, 0f);
        var patterns = new HashSet<PatternKind>();
        float maxSpeed = 0f;
        var phases = new List<float>();

        //Act
        int frames = (int)(180f / Dt);
        for (int i = 0; i < frames; i++)
        {
            a.Update(Dt, head, 0f);
            a.Position.Y.Should().BeGreaterThanOrEqualTo(Avian.RoamAltitudeLow - 1f, "in the sky");
            Glam.Length(new Vector3(a.Position.X, 0f, a.Position.Z)).Should().BeLessThan(45f);
            patterns.Add(a.Pattern.Kind);
            maxSpeed = MathF.Max(maxSpeed, Glam.Length(a.Velocity));
            phases.Add(a.WingPhase);
        }

        //Assert
        patterns.Count.Should().BeGreaterThanOrEqualTo(3, "varied patterns");
        maxSpeed.Should().BeLessThan(15f, "no jumps");
        int wraps = phases.Zip(phases.Skip(1)).Count(w => w.Second < w.First);
        wraps.Should().BeGreaterThan(100, "flapping");
    }

    [Fact]
    public void she_descends_hovers_takes_the_animal_away_and_comes_back()
    {
        //Arrange
        var head = new Vector3(5f, 1.6f, -3f);
        var a = new Avian(head, new Rng(2));
        var events = new List<AvianEvent>();

        //Act
        Run(a, 5f, head, 0.5f, events);
        a.Want(true);
        Run(a, 7f, head, 0.5f, events);

        //Assert
        events.Should().Equal(AvianEvent.Descending, AvianEvent.Arrived);
        a.Ready.Should().BeTrue();
        var toPlayer = new Vector3(head.X - a.Position.X, 0f, head.Z - a.Position.Z);
        MathF.Abs(Glam.WrapAngle(a.Heading - MathF.Atan2(-toPlayer.X, -toPlayer.Z))).Should().BeLessThan(0.2f, "She faces the player when She arrives");
        Vector3 inFront = head - Vector3.UnitY * Avian.HoverBelowEyes + new Vector3(-MathF.Sin(0.5f), 0f, -MathF.Cos(0.5f)) * Avian.HoverDistance;
        Glam.Length(a.Position - inFront).Should().BeLessThan(0.25f);
        MathF.Abs(a.Position.Y - (head.Y - Avian.HoverBelowEyes)).Should().BeLessThan(0.3f);
        a.Take(7);
        a.Carrying.Should().Be(7u);
        events.Clear();
        Run(a, Avian.CarryTime + 0.2f, head, 0.5f, events);
        events.Should().Equal(AvianEvent.OutOfSight);
        a.Visible.Should().BeFalse();
        Glam.Distance(a.Position, head).Should().BeGreaterThan(80f, "out of sight");
        events.Clear();
        Run(a, Avian.AwayTime + Avian.ReturnTime + 0.5f, head, 0.5f, events);
        events.Should().Equal(AvianEvent.Back);
        a.Carrying.Should().BeNull();
        a.State.Kind.Should().Be(AvianStateKind.Roaming);
    }

    [Fact]
    public void a_set_down_animal_sends_her_back_up_and_a_new_one_calls_her_while_away()
    {
        //Arrange
        var head = new Vector3(0f, 1.6f, 0f);
        var a = new Avian(head, new Rng(3));
        var events = new List<AvianEvent>();

        //Act
        a.Want(true);
        Run(a, 1f, head, 0f, events);
        a.Want(false);

        //Assert
        a.State.Kind.Should().Be(AvianStateKind.Returning);
        Run(a, Avian.ReturnTime + 0.5f, head, 0f, events);
        a.State.Kind.Should().Be(AvianStateKind.Roaming);
        // Handed one, then another picked up while She is away: She comes straight back.
        a.Want(true);
        Run(a, 7f, head, 0f, events);
        a.Take(1);
        Run(a, Avian.CarryTime + 1f, head, 0f, events);
        a.Want(true);
        events.Clear();
        Run(a, Avian.AwayTime + 6.5f, head, 0f, events);
        events.Should().Equal(AvianEvent.Descending, AvianEvent.Arrived);
        a.Ready.Should().BeTrue();
    }
}
