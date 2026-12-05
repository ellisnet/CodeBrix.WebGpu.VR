using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using ForestGame.App;
using ForestGame.Rules.Present;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Tests;

/// <summary>The game's glue to the library: its menu, its walk area, its events.</summary>
public class ForestAppTests
{
    [Fact]
    public void MenuEntries_are_the_rust_games_in_its_order()
    {
        //Act
        MenuEntry[] entries = ForestApp.MenuEntries();

        //Assert
        entries.Select(e => e.Label).Should().Equal("RESUME", "REALIGN", "RECENTRE", "RESTART", "QUIT");
        entries.Take(3).All(e => e.IsBuiltIn).Should().BeTrue("RESUME, REALIGN and RECENTRE are the library's");
        entries.Select(e => ForestApp.ItemOf(e.Id)).Should().Equal(MenuItems.All.Cast<MenuItem?>());
        ForestApp.ItemOf(7).Should().BeNull();
    }

    [Fact]
    public void WalkAreaOf_hands_the_forests_colliders_to_the_library()
    {
        //Arrange
        var game = new Game(new GameOptions(3, 0, null, GameRules.Create(false)));

        //Act
        WalkArea forest = ForestApp.WalkAreaOf(game, null);

        //Assert
        forest.Colliders.Should().HaveCount(game.Forest.Colliders.Count);
        forest.Bounds.Kind.Should().Be(WalkBoundsKind.Square);
        forest.Bounds.Size.Should().Be(WorldConstants.ForestHalf - WorldConstants.EdgeMargin);
        forest.BodyRadius.Should().Be(WorldConstants.PlayerRadius);
        forest.Grid.Should().BeNull();
    }

    [Fact]
    public void the_library_walks_the_player_and_trunks_stop_them()
    {
        //Arrange
        using VrSession vr = TestGame.OpenLogic();
        using GameSession game = TestGame.Create(vr, seed: 1);
        var frame = new ScriptedFrame { HeadRoom = Pose.Identity };
        frame.Left = ScriptedHand.ReadyAt(new Pose(Quaternion.Identity, new Vector3(-0.2f, -0.5f, -0.3f)));
        frame.Right = ScriptedHand.ReadyAt(new Pose(Quaternion.Identity, new Vector3(0.2f, -0.5f, -0.3f)));
        for (int i = 0; i < 30; i++)
        {
            game.Update(vr.Step(frame));
        }
        frame.Left.Thumbstick = new Vector2(0f, 1f);

        //Act
        for (int i = 0; i < 90 * 20; i++)
        {
            game.Update(vr.Step(frame));
        }

        //Assert
        game.App.Walked.Should().BeGreaterThan(3f, "the stick walks");
        Vector3 head = game.App.Input.Head.Position;
        foreach (Collider c in game.App.Game.Forest.Colliders)
        {
            Vector2.Distance(new Vector2(head.X, head.Z), c.Center).Should().BeGreaterThan(c.Radius + WorldConstants.PlayerRadius - 0.02f, "never inside a trunk");
        }
    }

    /// <summary>
    /// The grip buttons through the library: the left one lifts the play space (the session's frames report the
    /// game's altitude one frame later, the head that much higher); walking up there sounds footsteps and is the
    /// library's walking, unblocked by the trunks below; the log's lines name the altitude and the flight.
    /// </summary>
    [Fact]
    public void the_grip_buttons_lift_the_play_space_and_footsteps_sound_in_the_air()
    {
        //Arrange
        var sounds = new SilentSounds();
        var lines = new List<string>();
        using VrSession vr = TestGame.OpenLogic();
        using GameSession game = TestGame.Create(vr, seed: 1, sounds: sounds, lines: lines);
        var frame = new ScriptedFrame { HeadRoom = Pose.Identity };
        frame.Left = ScriptedHand.ReadyAt(new Pose(Quaternion.Identity, new Vector3(-0.2f, -0.5f, -0.3f)));
        frame.Right = ScriptedHand.ReadyAt(new Pose(Quaternion.Identity, new Vector3(0.2f, -0.5f, -0.3f)));
        for (int i = 0; i < 30; i++)
        {
            game.Update(vr.Step(frame));
        }
        float eye = vr.PlaySpace.Current.EyeHeight;

        //Act: the left grip button for 3 s.
        frame.Left.Buttons = ControllerButtons.Grip;
        float sent = game.App.Game.Flight.Altitude;
        for (int i = 0; i < 90 * 3; i++)
        {
            FrameInput input = vr.Step(frame);
            input.PlaySpace.Altitude.Should().Be(sent, "the frame shows the altitude the game sent before it");
            game.Update(input);
            sent = game.App.Game.Flight.Altitude;
        }
        frame.Left.Buttons = ControllerButtons.None;
        for (int i = 0; i < 90; i++)
        {
            game.Update(vr.Step(frame));
        }
        float altitude = game.App.Input.PlaySpace.Altitude;
        ulong walkingBefore = sounds.Counts.WalkingUpdates;
        float walkedBefore = game.App.Walked;
        frame.Left.Thumbstick = new Vector2(0f, 1f);
        for (int i = 0; i < 90 * 2; i++)
        {
            game.Update(vr.Step(frame));
        }

        //Assert
        altitude.Should().BeInRange(4.5f, 6.5f, "2 m/s for 3 s, eased");
        game.App.Input.Head.Position.Y.Should().BeApproximately(altitude + eye, 1e-3f);
        game.App.Input.PlaySpace.Altitude.Should().Be(altitude, "walking keeps the altitude");
        (game.App.Walked - walkedBefore).Should().BeGreaterThan(2.5f, "the stick walks up there too");
        (sounds.Counts.WalkingUpdates - walkingBefore).Should().BeGreaterThan(150ul, "footsteps in the air");
        game.App.WalkAreasSent.Should().BeGreaterThanOrEqualTo(1);
        game.App.Game.Blocking.Count.Should().BeLessThan(game.App.Game.Blocking.Total, "low boulders and logs no longer block 5 m up");
        string.Join("\n", game.StatusLines(game.App.Input)).Should().Contain("altitude " + altitude.ToString("0.00", System.Globalization.CultureInfo.InvariantCulture) + " m");
        game.SummaryLines().Should().Contain(l => l.StartsWith("flight: highest altitude"));
        lines.Should().Contain(l => l.Contains("took off"));
    }

    [Fact]
    public void VignetteOf_darkens_a_fast_drop_and_with_the_comfort_setting_any_flight()
    {
        //Arrange
        GameRules rules = GameRules.Create(false);
        var rising = new Flight();
        for (int i = 0; i < 90; i++)
        {
            rising.Step(1f / 90f, true, false, 0f, rules);
        }
        var dropping = new Flight();
        while (dropping.Altitude < 20f)
        {
            dropping.Step(1f / 90f, true, false, 0f, rules);
        }
        dropping.Step(1f / 90f, true, true, 0f, rules);
        for (int i = 0; i < 30; i++)
        {
            dropping.Step(1f / 90f, false, false, 0f, rules);
        }

        //Assert
        ForestApp.VignetteOf(new Flight(), rules, true).Should().Be(0f);
        ForestApp.VignetteOf(rising, rules, false).Should().Be(0f, "rising is not darkened by default");
        ForestApp.VignetteOf(rising, rules, true).Should().Be(1f, "with the comfort vignette on: full at full speed");
        dropping.Dropping.Should().BeTrue();
        ForestApp.VignetteOf(dropping, rules, false).Should().Be(1f, "a fast drop is darkened");
    }

    [Fact]
    public void Signed_prints_a_rounded_zero_without_a_stray_minus()
    {
        //Assert
        ForestApp.Signed(-0f).Should().Be("+0.0");
        ForestApp.Signed(-0.04f).Should().Be("+0.0");
        ForestApp.Signed(-1.26f).Should().Be("-1.3");
        ForestApp.Signed(2f).Should().Be("+2.0");
    }
}
