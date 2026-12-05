using System.Collections.Generic;
using System.Linq;
using CodeBrix.WebGpu.VR;
using ForestGame.App;
using ForestGame.Headless;
using ForestGame.Rules.Settings;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Tests;

/// <summary>
/// The Rust game's scripted sessions (its scripts.rs tests), played on a headless VR session
/// without a GPU: the library runs the controllers' activation, the menu and the walking, the game
/// runs as it does on the headset.
/// </summary>
public class ScriptedPlayerTests
{
    private static (ForestApp App, ScriptedPlayer Player, HeadlessReport Report) Run(Script script, uint startScore, Temple? temple)
    {
        using VrSession vr = TestGame.OpenLogic();
        using GameSession game = TestGame.Create(vr, 1, startScore, temple);
        var player = new ScriptedPlayer(script, TestGame.Assets);
        HeadlessReport report = HeadlessRun.Play(game, player);
        report.Failure.Should().BeNull(string.Join("\n", player.Log));
        return (game.App, player, report);
    }

    /// <summary>The hand-overs of the Rust game's scripted playthrough at seed 1 (its offscreen run): species and score after each.</summary>
    private static readonly (string Species, uint Score)[] RustHandOvers =
    {
        ("bunny", 5), ("raccoon", 17), ("bunny", 22), ("deer", 37), ("fox", 49), ("raccoon", 61), ("raccoon", 73), ("beaver", 81), ("bunny", 86), ("bunny", 91), ("fox", 103),
    };

    [Fact]
    public void a_scripted_session_plays_to_the_temple_restarts_and_quits()
    {
        //Act
        (ForestApp app, ScriptedPlayer player, HeadlessReport report) = Run(Script.Playthrough, 0, null);

        //Assert
        report.Quit.Should().BeTrue(string.Join("\n", player.Log));
        app.Log.Any(l => l.Event is GameEvent.Won).Should().BeTrue();
        app.Log.Any(l => l.Event is GameEvent.TempleArrived).Should().BeTrue();
        app.Log.Any(l => l.Event is GameEvent.Restarted).Should().BeTrue();
        app.SnapTurns.Should().BeGreaterThan(0, "snap turns used");
        app.Aligned.Should().Be(1, "the parked controller was aligned by one menu tap");
        foreach (string name in new[] { "00-parked-controller", "01-start-controls", "02-walking", "03-snap-turn", "05-lean-ready", "06-picked-up", "07-avian-descending", "08-avian-hovering", "10-points", "11-won", "13-temple-arrival", "15-hold-ring", "16-menu-open", "17-menu-restart", "18-restarted-from-temple", "19-menu-quit-pointed" })
        {
            player.Captured.Should().Contain(name, string.Join("\n", player.Log));
        }
        // The same animals in the same order as the Rust game's own run of this script.
        List<(string, uint)> handOvers = app.Log.Select(l => l.Event).OfType<GameEvent.HandedOver>().Select(h => (h.Species.Name(), h.Score)).ToList();
        handOvers.Should().Equal(RustHandOvers);
    }

    [Fact]
    public void the_quick_end_and_the_menu_session_work()
    {
        //Act
        (ForestApp quick, _, HeadlessReport quickReport) = Run(Script.Playthrough, 90, Temple.T05);
        (ForestApp app, ScriptedPlayer player, HeadlessReport report) = Run(Script.Menu, 0, null);

        //Assert
        quickReport.Quit.Should().BeTrue();
        quick.Log.Any(l => l.Event is GameEvent.TempleArrived { Temple: Temple.T05 }).Should().BeTrue();
        report.Quit.Should().BeTrue(string.Join("\n", player.Log));
        foreach (string name in new[] { "m00-volume", "m01-hold-ring", "m01b-ring-cancelled", "m02-menu-open", "m03-closed-by-tap", "m03b-menu-recentre", "m04-menu-restart", "m05-restarted-in-forest", "m06-menu-quit-pointed" })
        {
            player.Captured.Should().Contain(name, string.Join("\n", player.Log));
        }
        app.Game.Stats.Restarts.Should().Be(1u);
        app.Recentred.Should().Be(2, "one by both Windows buttons, one from the menu");
        app.Volume.Should().Be((byte)(GameSettings.DefaultVolume + 2));
    }

    /// <summary>
    /// The flying session (<see cref="Script.Fly"/>) through the library: every check of it passes - up to the
    /// ceiling, walking there, onto a treetop and resting, walking clear and down, drops onto a top and to the
    /// ground, blocked below a top and free above it, no pick-up in the air, the Avian at eye level and the hand-over
    /// in the air, the win arriving on the ground, a recentre in the air, RESTART from the air onto the ground.
    /// </summary>
    [Fact]
    public void the_flying_session_flies_lands_on_tops_hands_over_in_the_air_and_restarts_on_the_ground()
    {
        //Act
        (ForestApp app, ScriptedPlayer player, HeadlessReport report) = Run(Script.Fly, 95, Temple.T06);

        //Assert
        report.Quit.Should().BeTrue(string.Join("\n", player.Log));
        player.FlightChecks.Should().HaveCount(15, string.Join("\n", player.Log));
        player.HighestAltitude.Should().Be(GameRules.DefaultCeiling);
        player.HandOverAltitude.Should().BeGreaterThan(14f);
        app.Game.Flight.Drops.Should().Be(2);
        app.Recentred.Should().Be(1);
        app.Log.Any(l => l.Event is GameEvent.TempleArrived { Temple: Temple.T06 }).Should().BeTrue();
        app.Log.Count(l => l.Event is GameEvent.Flew { What: FlightEvent.LandedOnTop }).Should().Be(2);
        foreach (string name in new[] { "f01-rising", "f02-from-the-ceiling", "f03-on-a-treetop", "f04-down-after-walking-clear", "f05-dropped-onto-a-treetop", "f06-dropped-to-the-ground", "f07-over-the-tree", "f08-hovering-over-an-animal", "f09-avian-in-the-air", "13-temple-arrival", "f10-recentred-in-the-air", "16-menu-open", "m04-menu-restart", "f12-restarted-on-the-ground", "m06-menu-quit-pointed" })
        {
            player.Captured.Should().Contain(name, string.Join("\n", player.Log));
        }
    }

    [Fact]
    public void StandInPosition_keeps_each_hand_on_its_own_side_below_the_eyes()
    {
        //Arrange
        Pose head = Pose.Identity;
        System.Numerics.Quaternion down = System.Numerics.Quaternion.CreateFromYawPitchRoll(0f, -0.35f, 0f);

        //Act
        System.Numerics.Vector3 left = ScriptedPlayer.StandInPosition(-1f, head, down);
        System.Numerics.Vector3 right = ScriptedPlayer.StandInPosition(1f, head, down);

        //Assert
        (left.X < 0f && right.X > 0f).Should().BeTrue();
        (left.Y is < -0.18f and > -0.74f).Should().BeTrue($"{left}");
        (right.Z < 0f).Should().BeTrue("in front");
    }
}
