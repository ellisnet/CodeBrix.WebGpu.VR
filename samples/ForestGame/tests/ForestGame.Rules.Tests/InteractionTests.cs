using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Rules.Tests;

public class InteractionTests
{
    private static Player MakePlayer(Vector3 head, float yaw, float pitch, bool tracked) => new Player
    {
        Head = new Pose(Glam.FromEulerYxz(yaw, pitch, 0f), head),
        HeadTracked = tracked,
        EyeHeight = 1.6f,
        Hands = HandPair.Both(new HandState { Present = true, Position = null, Tracked = false, Trigger = 0f }),
    };

    private static Animal AnimalAt(Vector3 p)
    {
        Forest forest = Forest.Generate(1);
        Animal a = Animal.Populate(forest, 1)[1];
        a.Position = p;
        return a;
    }

    [Fact]
    public void picking_up_without_hand_positions_needs_reach_and_a_lean()
    {
        //Arrange
        GameRules rules = GameRules.Create(false);
        Animal raccoon = AnimalAt(new Vector3(0f, 0f, -0.8f));
        GameRules seated = GameRules.Create(true);
        Player p = MakePlayer(new Vector3(0f, 1.03f, 0f), 0f, -0.5f, true);
        p.EyeHeight = 1.2f;

        //Assert
        // Standing straight, looking ahead: near, not ready.
        Interaction.ReachOf(MakePlayer(new Vector3(0f, 1.6f, 0f), 0f, 0f, true), raccoon, rules).Should().Be(Reach.Near);
        // Head 35 cm lower: ready.
        Interaction.ReachOf(MakePlayer(new Vector3(0f, 1.25f, 0f), 0f, -0.6f, true), raccoon, rules).Should().Be(Reach.Ready);
        // Too far away.
        Interaction.ReachOf(MakePlayer(new Vector3(0f, 1.25f, 2f), 0f, -0.6f, true), raccoon, rules).Should().Be(Reach.Far);
        // Behind the player.
        Interaction.ReachOf(MakePlayer(new Vector3(0f, 1.25f, 0f), 3.1f, -0.6f, true), raccoon, rules).Should().Be(Reach.Far);
        // Head position not tracked: looking down far enough counts as leaning.
        Interaction.ReachOf(MakePlayer(new Vector3(0f, 1.6f, 0f), 0f, -0.7f, false), raccoon, rules).Should().Be(Reach.Ready);
        Interaction.ReachOf(MakePlayer(new Vector3(0f, 1.6f, 0f), 0f, -0.3f, false), raccoon, rules).Should().Be(Reach.Near);
        // ... but not while it is tracked: then the head must really come down.
        Interaction.ReachOf(MakePlayer(new Vector3(0f, 1.6f, 0f), 0f, -0.7f, true), raccoon, rules).Should().Be(Reach.Near);
        // Seated: a smaller lean.
        Interaction.ReachOf(p, raccoon, seated).Should().Be(Reach.Ready);
    }

    [Fact]
    public void picking_up_with_tracked_hands_needs_both_hands_at_the_animal()
    {
        //Arrange
        GameRules rules = GameRules.Create(false);
        Animal raccoon = AnimalAt(new Vector3(0f, 0f, -0.8f));
        Vector3 body = raccoon.BodyCenter;
        Player p = MakePlayer(new Vector3(0f, 1.6f, 0f), 0f, 0f, true);
        p.Hands = HandPair.Both(new HandState { Present = true, Position = new Vector3(-0.2f, 1f, -0.4f), Tracked = true, Trigger = 1f });

        //Act & Assert
        Interaction.ReachOf(p, raccoon, rules).Should().Be(Reach.Near);
        p.Hands[0].Position = body + new Vector3(-0.25f, 0.05f, 0f);
        p.Hands[1].Position = body + new Vector3(0.25f, 0.05f, 0f);
        Interaction.ReachOf(p, raccoon, rules).Should().Be(Reach.Ready);
        p.Hands[1].Position = body + new Vector3(0.9f, 0.05f, 0f);
        Interaction.ReachOf(p, raccoon, rules).Should().Be(Reach.Near);
    }

    [Fact]
    public void giving_needs_facing_her_within_reach_or_hands_extended()
    {
        //Arrange
        GameRules rules = GameRules.Create(false);
        var her = new Vector3(0f, 1.5f, -1.3f);
        Player p = MakePlayer(new Vector3(0f, 1.6f, 0f), 0f, 0f, true);
        Player t = MakePlayer(new Vector3(0f, 1.6f, 0f), 1.2f, 0f, true);
        t.Hands = HandPair.Both(new HandState { Present = true, Position = new Vector3(0f, 1.2f, -0.15f), Tracked = true, Trigger = 1f });

        //Act & Assert
        Interaction.CanGive(p, Interaction.HeldPosition(p), her, rules).Should().BeTrue();
        Interaction.CanGive(MakePlayer(new Vector3(0f, 1.6f, 0f), 1.2f, 0f, true), Interaction.HeldPosition(p), her, rules).Should().BeFalse("looking away");
        Interaction.CanGive(MakePlayer(new Vector3(0f, 1.6f, 3f), 0f, 0f, true), Interaction.HeldPosition(p), her, rules).Should().BeFalse("too far");
        // Tracked hands: close to Her, or pushed forward towards Her.
        Interaction.CanGive(t, t.HandsMiddle().Value, her, rules).Should().BeFalse();
        t.Hands[0].Position = new Vector3(-0.1f, 1.3f, -0.45f);
        t.Hands[1].Position = new Vector3(0.1f, 1.3f, -0.45f);
        Interaction.CanGive(t, t.HandsMiddle().Value, her, rules).Should().BeTrue("arms out towards Her");
        Glam.Distance(Interaction.HeldPosition(t), new Vector3(0f, 1.3f, -0.45f)).Should().BeLessThan(1e-5f);
    }
}
