using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Rules.Tests;

public class GameTests
{
    private const float Dt = Bot.Dt;

    private static FrameIn StandStill(Game game) => Bot.Standing(game, Vector3.Zero, 0f);

    private static (List<Animal> Animals, Vector3 Avian) Snapshot(Game game)
        => (game.Animals.Select(a => a.Clone()).ToList(), game.Avian.Position);

    private static bool SameAs(Game game, (List<Animal> Animals, Vector3 Avian) before)
        => game.Animals.SequenceEqual(before.Animals) && game.Avian.Position == before.Avian;

    [Fact]
    public void the_diagnostic_win_wins_in_the_forest_once_and_leads_to_the_transport()
    {
        //Arrange
        var game = new Game(new GameOptions(7, 10, Temple.T06, GameRules.Create(false)));
        var events = new List<GameEvent>();

        //Act
        game.DiagnosticWin();
        game.DiagnosticWin();
        for (int i = 0; i < (int)((Game.WinPause + 0.5f) / Dt); i++)
        {
            game.Step(StandStill(game));
            events.AddRange(game.TakeEvents());
        }

        //Assert
        game.Score.Should().Be(Game.WinScore);
        events.Count(e => e is GameEvent.Won).Should().Be(1);
        events.OfType<GameEvent.TransportStarted>().Single().Temple.Should().Be(Temple.T06);
        game.Phase.Kind.Should().Be(PhaseKind.Transport);
        game.DiagnosticWin();
        game.TakeEvents().Should().NotContain(e => e is GameEvent.Won, "only in the forest");
    }

    [Fact]
    public void a_whole_game_is_won_without_hand_positions()
    {
        //Act
        (Game game, List<GameEvent> events, float t, Bot _) = Bot.PlayToWin(1, false);

        //Assert
        game.Score.Should().BeGreaterThanOrEqualTo(Game.WinScore);
        uint handed = (uint)events.OfType<GameEvent.HandedOver>().Sum(e => e.Points);
        handed.Should().Be(game.Score);
        game.Stats.HandedOver.Should().Be(game.Stats.PickedUp);
        // Every hand-over followed a pick-up and the Avian's arrival.
        List<string> order = events.Select(e => e switch
        {
            GameEvent.PickedUp => "pick",
            GameEvent.AvianArrived => "arrive",
            GameEvent.HandedOver => "give",
            _ => null,
        }).Where(s => s != null).ToList();
        foreach (string[] w in order.Chunk(3))
        {
            w.Should().Equal(new[] { "pick", "arrive", "give" }, string.Join(",", order));
        }
        events.Any(e => e is GameEvent.Won).Should().BeTrue();
        events.Any(e => e is GameEvent.TransportStarted).Should().BeTrue();
        events.Any(e => e is GameEvent.Teleport tp && tp.Position == WorldConstants.TempleArrival).Should().BeTrue();
        events.Count(e => e is GameEvent.Call).Should().BeGreaterThan(100);
        TestContext.Current.TestOutputHelper?.WriteLine($"won after {Math.Round((double)t, MidpointRounding.ToEven):0} s with {game.Stats.HandedOver} animals");
        t.Should().BeLessThan(600f, "a game should take minutes");
    }

    /// <summary>
    /// The Rust game's own run of this playthrough (seed 1, no hand positions; its test prints
    /// the line) reports "won after 197 s with 11 animals": the port's simulation, step for step
    /// over some 17,700 frames, ends at the same second with the same animals.
    /// </summary>
    [Fact]
    public void the_playthrough_ends_where_the_rust_game_ends()
    {
        //Act
        (Game game, List<GameEvent> _, float t, Bot _) = Bot.PlayToWin(1, false);

        //Assert
        Math.Round((double)t, MidpointRounding.ToEven).Should().Be(197.0);
        game.Stats.HandedOver.Should().Be(11u);
    }

    [Fact]
    public void a_whole_game_is_won_with_tracked_hands_too()
        => Bot.PlayToWin(2, true).Game.Score.Should().BeGreaterThanOrEqualTo(Game.WinScore);

    [Fact]
    public void flickering_hand_tracking_never_drops_or_jerks_the_animal()
    {
        //Arrange
        var game = new Game(Bot.Options(12));
        Vector3 bunny = game.Animals[0].Position;
        FrameIn input = Bot.Standing(game, bunny + new Vector3(0f, 0f, 0.7f), 0f);
        input.Player.Head.Position.Y = 1.2f;
        input.Dt = 0f;
        game.Step(input);
        input.Player.Hands[0].Trigger = 1f;
        input.Player.Hands[1].Trigger = 1f;
        game.Step(input);
        game.Held.Should().NotBeNull();
        input.Dt = Dt;
        input.Player.Head.Position.Y = 1.6f;
        game.Step(input);
        float largestStep = 0f;
        Vector3 previous = game.Animals[0].Position;

        //Act
        // Hands tracked in 0.05 to 0.5 s bursts, at chest height in front, at varying places;
        // stand-in between.
        for (int k = 0; k < 900; k++)
        {
            bool tracked = (k / 7) % 3 != 0;
            for (int i = 0; i < 2; i++)
            {
                input.Player.Hands[i].Tracked = tracked;
                input.Player.Hands[i].Position = new Vector3(i == 0 ? -0.15f : 0.15f, 1.15f, bunny.Z + 0.3f);
            }
            game.Step(input);
            game.Held.Should().NotBeNull($"still held at frame {k}");
            Vector3 p = game.Animals[0].Position;
            largestStep = MathF.Max(largestStep, Glam.Distance(p, previous));
            previous = p;
        }

        //Assert
        largestStep.Should().BeLessThan(0.05f, "smooth");
    }

    [Fact]
    public void games_are_deterministic()
    {
        //Act
        (Game a, List<GameEvent> ea, float ta, Bot _) = Bot.PlayToWin(3, false);
        (Game b, List<GameEvent> eb, float tb, Bot _) = Bot.PlayToWin(3, false);

        //Assert
        (a.Score, ta).Should().Be((b.Score, tb));
        ea.Should().Equal(eb);
    }

    [Fact]
    public void releasing_away_from_her_sets_the_animal_down_and_she_goes_back_up()
    {
        //Arrange
        var game = new Game(Bot.Options(5));
        // Walk up to the starter bunny (id 0), lean, grab.
        Vector3 bunny = game.Animals[0].Position;
        FrameIn input = Bot.Standing(game, bunny + new Vector3(0f, 0f, 0.7f), 0f);
        input.Player.Head.Position.Y = 1.2f;
        input.Player.Head.Orientation = Glam.FromEulerYxz(0f, -0.6f, 0f);
        // Freeze the animals' wandering by keeping dt zero for the grab.
        input.Dt = 0f;

        //Act & Assert
        game.Step(input);
        game.Candidate.Should().Be(((uint)0, Reach.Ready));
        input.Player.Hands[0].Trigger = 1f;
        input.Player.Hands[1].Trigger = 1f;
        game.Step(input);
        game.Held?.Id.Should().Be(0u);
        game.TakeEvents().Any(e => e is GameEvent.PickedUp { Id: 0, Species: Species.Bunny }).Should().BeTrue();
        // Stand up looking away from where She comes; wait until She hovers.
        input.Dt = Dt;
        input.Player.Head.Position.Y = 1.6f;
        for (int i = 0; i < (int)(8f / Dt); i++)
        {
            game.Step(input);
        }
        game.Avian.Ready.Should().BeTrue();
        // Turn the back to Her and let go: set down, no points.
        float away = Glam.WrapAngle(game.Avian.Heading);
        input.Player.Head.Orientation = Glam.FromRotationY(away);
        input.Player.Hands[0].Trigger = 0f;
        input.Player.Hands[1].Trigger = 0f;
        for (int i = 0; i < 30; i++)
        {
            game.Step(input);
        }
        game.Held.Should().BeNull();
        game.Score.Should().Be(0u);
        List<GameEvent> events = game.TakeEvents();
        events.Any(e => e is GameEvent.SetDown { Id: 0 }).Should().BeTrue();
        (game.Animals[0].Present && game.Animals[0].Position.Y < 0.3f).Should().BeTrue();
        game.Avian.Ready.Should().BeFalse();
    }

    /// <summary>
    /// The VR library runs the menu; the game pauses from its opening to its closing (nothing
    /// moves, no walking), follows its highlight, and goes on when it closes.
    /// </summary>
    [Fact]
    public void the_menu_pauses_the_world_from_its_opening_to_its_closing()
    {
        //Arrange
        var game = new Game(Bot.Options(6));
        game.Step(StandStill(game));
        game.TakeEvents();

        //Act & Assert
        game.OpenMenu();
        (game.Paused && !game.MayMove && game.MenuSelected == MenuItem.Resume).Should().BeTrue();
        var before = Snapshot(game);
        for (int i = 0; i < 200; i++)
        {
            game.Step(StandStill(game));
        }
        SameAs(game, before).Should().BeTrue();
        game.MoveMenu(MenuItem.Realign);
        game.MoveMenu(MenuItem.Realign);
        game.MenuSelected.Should().Be(MenuItem.Realign);
        game.ChooseMenuItem(MenuItem.Resume);
        game.Paused.Should().BeTrue("RESUME closes through the menu's closing");
        game.CloseMenu();
        game.Paused.Should().BeFalse();
        game.TakeEvents().Where(e => e is not GameEvent.Call).Should().Equal(new GameEvent[] { new GameEvent.MenuOpened(), new GameEvent.MenuMoved(MenuItem.Realign), new GameEvent.MenuClosed() });
        for (int i = 0; i < 200; i++)
        {
            game.Step(StandStill(game));
        }
        SameAs(game, before).Should().BeFalse();
        // A choice or a closing without an open menu changes nothing.
        game.ChooseMenuItem(MenuItem.Quit);
        game.CloseMenu();
        game.TakeEvents().Where(e => e is not GameEvent.Call).Should().BeEmpty();
    }

    [Fact]
    public void recentre_in_the_menu_asks_for_a_recentre_and_closes_it()
    {
        //Arrange
        var game = new Game(Bot.Options(9));
        game.TakeEvents();
        game.OpenMenu();
        game.MoveMenu(MenuItem.Recentre);

        //Act
        game.ChooseMenuItem(MenuItem.Recentre);
        game.CloseMenu();

        //Assert
        game.Paused.Should().BeFalse();
        game.TakeEvents().Should().Equal(new GameEvent[] { new GameEvent.MenuOpened(), new GameEvent.MenuMoved(MenuItem.Recentre), new GameEvent.MenuClosed(), new GameEvent.RecentreRequested() });
    }

    /// <summary>
    /// REALIGN closes the menu and asks for it; while the application holds the game (the
    /// controllers being aligned again) nothing moves and the player cannot walk, but the menu
    /// still opens (for QUIT); released, the game goes on.
    /// </summary>
    [Fact]
    public void realign_in_the_menu_asks_for_it_and_the_game_waits_while_held()
    {
        //Arrange
        var game = new Game(Bot.Options(9));
        game.OpenMenu();

        //Act & Assert
        game.ChooseMenuItem(MenuItem.Realign);
        game.Paused.Should().BeFalse();
        game.TakeEvents().Should().Contain(new GameEvent.RealignRequested());
        FrameIn held = StandStill(game);
        held.OnHold = true;
        var before = Snapshot(game);
        for (int i = 0; i < 200; i++)
        {
            game.Step(held);
        }
        SameAs(game, before).Should().BeTrue();
        (game.OnHold && !game.MayMove && !game.Paused).Should().BeTrue();
        game.OpenMenu();
        game.Paused.Should().BeTrue();
        game.Step(held);
        game.CloseMenu();
        game.Paused.Should().BeFalse();
        for (int i = 0; i < 200; i++)
        {
            game.Step(StandStill(game));
        }
        (!game.OnHold && game.MayMove).Should().BeTrue();
        SameAs(game, before).Should().BeFalse();
    }

    [Fact]
    public void restart_and_quit_are_the_games_own_entries()
    {
        //Arrange
        var game = new Game(Bot.Options(7));
        game.Score = 40;
        game.TakeEvents();

        //Act & Assert
        game.OpenMenu();
        game.MoveMenu(MenuItem.Restart);
        game.ChooseMenuItem(MenuItem.Restart);
        game.CloseMenu();
        game.Score.Should().Be(0u);
        game.Paused.Should().BeFalse();
        game.Options.Seed.Should().NotBe(7ul);
        List<GameEvent> events = game.TakeEvents();
        events.Any(e => e is GameEvent.Restarted).Should().BeTrue();
        events.Any(e => e is GameEvent.Teleport tp && tp.Position == Vector3.Zero).Should().BeTrue();
        events.Any(e => e is GameEvent.MenuClosed).Should().BeFalse("a restart closes the menu without the closing sound");
        game.Stats.Restarts.Should().Be(1u);
        game.OpenMenu();
        game.ChooseMenuItem(MenuItem.Quit);
        game.CloseMenu();
        events = game.TakeEvents();
        events.Should().Contain(new GameEvent.Quit());
        events.Any(e => e is GameEvent.MenuClosed).Should().BeFalse();
    }

    [Fact]
    public void start_score_and_a_chosen_temple_make_the_end_quick_and_restart_works_from_the_temple()
    {
        //Arrange
        var game = new Game(new GameOptions(8, 95, Temple.T07, GameRules.Create(false)));
        // Hand over the starter bunny (5 points).
        Vector3 bunny = game.Animals[0].Position;
        FrameIn input = Bot.Standing(game, bunny + new Vector3(0f, 0f, 0.7f), 0f);
        input.Player.Head.Position.Y = 1.2f;
        input.Dt = 0f;

        //Act & Assert
        game.Step(input);
        input.Player.Hands[0].Trigger = 1f;
        input.Player.Hands[1].Trigger = 1f;
        game.Step(input);
        game.Held.Should().NotBeNull();
        input.Dt = Dt;
        input.Player.Head.Position.Y = 1.6f;
        float t = 0f;
        while (!game.Avian.Ready)
        {
            game.Step(input);
            t += Dt;
            t.Should().BeLessThan(10f);
        }
        // Face Her and let go.
        Vector3 to = game.Avian.Position - input.Player.Head.Position;
        input.Player.Head.Orientation = Glam.FromRotationY(MathF.Atan2(-to.X, -to.Z));
        input.Player.Hands[0].Trigger = 0f;
        input.Player.Hands[1].Trigger = 0f;
        for (int i = 0; i < (int)((Game.WinPause + Game.TransportTime + 1f) / Dt); i++)
        {
            game.Step(input);
        }
        game.Score.Should().Be(100u);
        (game.Phase.Kind == PhaseKind.Temple && game.Phase.Temple == Temple.T07).Should().BeTrue();
        game.Constrain(Vector3.Zero, new Vector3(0f, 1.6f, 200f)).Z.Should().BeLessThanOrEqualTo(WorldConstants.TempleBounds + 1e-3f);
        // Restart from the temple through the menu.
        game.OpenMenu();
        game.MoveMenu(MenuItem.Restart);
        game.ChooseMenuItem(MenuItem.Restart);
        game.CloseMenu();
        game.Step(StandStill(game));
        game.Phase.Should().Be(Phase.Forest);
        game.Score.Should().Be(0u);
    }
}
