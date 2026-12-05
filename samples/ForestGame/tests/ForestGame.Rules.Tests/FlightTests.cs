using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Rules.Tests;

/// <summary>
/// Flying with the grip buttons: the altitude's easing, ceiling, ground and drops (<see cref="Flight"/>), what
/// blocks at an altitude (<see cref="Blocking"/>), coming down onto tops, picking up only on the ground, the
/// Avian at eye level in the air, and the win, restart and menu in the air (<see cref="Game"/>).
/// </summary>
public class FlightTests
{
    private const float Dt = Bot.Dt;

    private static readonly GameRules Rules = GameRules.Create(false);

    private static float Accel(bool drop) => drop ? Rules.DropSpeed / Flight.DropEaseSeconds : MathF.Max(Rules.RiseSpeed, Rules.DescendSpeed) / Flight.EaseSeconds;

    /// <summary>A player standing at <paramref name="at"/> (x, z) at the game's altitude, the grip buttons as given.</summary>
    private static FrameIn At(Game game, Vector3 at, bool left = false, bool right = false, float heading = 0f)
    {
        FrameIn input = Bot.Standing(game, at, heading);
        input.Player.Altitude = game.Flight.Altitude;
        input.Player.Head.Position = new Vector3(at.X, game.Flight.Altitude + 1.6f, at.Z);
        input.Player.Hands[0].Grip = left;
        input.Player.Hands[1].Grip = right;
        return input;
    }

    /// <summary>A tree below the ceiling, well inside the forest, with nothing else within 6 m of its trunk.</summary>
    private static Tree LoneTree(Game game)
        => game.Forest.Trees.First(t => t.Height < Rules.Ceiling - 6f && t.Height > 12f && MathF.Abs(t.Position.X) < 45f && MathF.Abs(t.Position.Z) < 45f
            && game.Forest.Colliders.All(c => c.Center == new Vector2(t.Position.X, t.Position.Z) || Vector2.Distance(c.Center, new Vector2(t.Position.X, t.Position.Z)) > 6f + c.Radius));

    [Fact]
    public void rising_is_eased_in_and_out_and_stops_exactly_at_the_ceiling()
    {
        //Arrange
        var flight = new Flight();
        var events = new List<FlightEvent>();
        float last = 0f;

        //Act & Assert
        for (int i = 0; i < 25 * 90; i++)
        {
            if (flight.Step(Dt, true, false, 0f, Rules) is FlightEvent e)
            {
                events.Add(e);
            }
            flight.Speed.Should().BeLessThanOrEqualTo(Rules.RiseSpeed + 1e-5f);
            MathF.Abs(flight.Speed - last).Should().BeLessThanOrEqualTo(Accel(false) * Dt * 1.5f, "eased: no jolt (the braking curve's discrete steps a little over)");
            last = flight.Speed;
        }
        flight.Altitude.Should().Be(Rules.Ceiling);
        flight.State.Should().Be(FlightState.Hovering);
        events.Should().Equal(FlightEvent.TookOff, FlightEvent.ReachedCeiling);
        flight.Highest.Should().Be(Rules.Ceiling);
        flight.AirSeconds.Should().BeGreaterThan(20f);
    }

    [Fact]
    public void the_right_grip_button_comes_down_eased_and_never_below_the_ground()
    {
        //Arrange
        var flight = new Flight();
        for (int i = 0; i < 6 * 90; i++)
        {
            flight.Step(Dt, true, false, 0f, Rules);
        }
        float last = flight.Speed;
        var events = new List<FlightEvent>();

        //Act
        for (int i = 0; i < 20 * 90; i++)
        {
            if (flight.Step(Dt, false, true, 0f, Rules) is FlightEvent e)
            {
                events.Add(e);
            }
            MathF.Abs(flight.Speed - last).Should().BeLessThanOrEqualTo(Accel(false) * Dt * 1.5f);
            flight.Speed.Should().BeGreaterThanOrEqualTo(-Rules.DescendSpeed - 1e-5f);
            flight.Altitude.Should().BeGreaterThanOrEqualTo(0f);
            last = flight.Speed;
        }

        //Assert
        flight.Altitude.Should().Be(0f);
        flight.State.Should().Be(FlightState.Grounded);
        events.Should().Equal(FlightEvent.LandedOnGround);
    }

    [Fact]
    public void both_grip_buttons_start_a_fast_drop_that_goes_on_by_itself_onto_the_support()
    {
        //Arrange
        var flight = new Flight();
        while (flight.Altitude < 30f)
        {
            flight.Step(Dt, true, false, 0f, Rules);
        }
        for (int i = 0; i < 90; i++)
        {
            flight.Step(Dt, false, false, 0f, Rules);
        }
        float start = flight.Altitude;
        var events = new List<FlightEvent>();
        float fastest = 0f;

        //Act: both pressed for two frames, then nothing held.
        for (int i = 0; i < 5 * 90; i++)
        {
            bool both = i < 2;
            if (flight.Step(Dt, both, both, 12f, Rules) is FlightEvent e)
            {
                events.Add(e);
            }
            fastest = MathF.Min(fastest, flight.Speed);
            flight.Altitude.Should().BeGreaterThanOrEqualTo(12f);
        }

        //Assert
        start.Should().BeGreaterThan(30f);
        events.Should().Equal(FlightEvent.DropStarted, FlightEvent.LandedOnTop);
        fastest.Should().Be(-Rules.DropSpeed, "a drop reaches its full speed");
        flight.Altitude.Should().Be(12f, "exactly on the top");
        flight.State.Should().Be(FlightState.Resting);
        flight.Drops.Should().Be(1);
        // On the ground (or a top) both grip buttons start nothing.
        flight.Step(Dt, true, true, 12f, Rules).Should().BeNull();
        flight.Drops.Should().Be(1);
    }

    [Fact]
    public void obstacles_block_below_their_tops_and_let_go_only_a_little_above_them()
    {
        //Arrange
        var colliders = new List<Collider> { new Collider(Vector2.Zero, 0.5f, 5f), new Collider(new Vector2(3f, 0f), 0.5f, 10f) };
        var blocking = new Blocking();

        //Act & Assert
        blocking.Update(0f, colliders, null).Should().BeTrue();
        blocking.Count.Should().Be(2);
        int added = blocking.AddedVersion;
        blocking.Update(5f, colliders, null).Should().BeFalse("at the top it still blocks (hysteresis)");
        blocking.Update(5f + Blocking.Release, colliders, null).Should().BeTrue();
        blocking.Colliders.Should().Equal(colliders[1]);
        blocking.AddedVersion.Should().Be(added, "letting go adds nothing");
        blocking.Update(5f, colliders, null).Should().BeFalse("standing on its top: not below it");
        blocking.Update(4.99f, colliders, null).Should().BeTrue("below its top again");
        blocking.AddedVersion.Should().Be(blocking.Version);
        blocking.Update(12f, colliders, null).Should().BeTrue();
        blocking.Count.Should().Be(0);
        // Wall cells the same way, with their tops.
        var walls = new Walls(Vector2.Zero, 1f, 4, 1);
        walls.Block(new Vector2(0.5f, 0.5f), 3f);
        walls.Block(new Vector2(2.5f, 0.5f), 8f);
        blocking.Update(4f, Array.Empty<Collider>(), walls).Should().BeTrue();
        blocking.Count.Should().Be(1);
        blocking.Walls.IsBlocked(0, 0).Should().BeFalse();
        blocking.Walls.IsBlocked(2, 0).Should().BeTrue();
        blocking.Walls.TopOf(2, 0).Should().Be(8f);
    }

    [Fact]
    public void the_support_is_the_tallest_top_beneath_the_player_never_one_above_their_feet()
    {
        //Arrange
        var game = new Game(Bot.Options(3));
        Tree tree = LoneTree(game);
        var trunk = new Vector2(tree.Position.X, tree.Position.Z);
        var walls = new Walls(Vector2.Zero, 1f, 3, 3);
        walls.Block(new Vector2(1.5f, 1.5f), 6f);
        walls.Block(new Vector2(1.5f, 1.5f), 4f);
        walls.Block(new Vector2(2.5f, 1.5f));

        //Assert
        game.Forest.SupportAt(trunk, tree.Height + 3f).Should().Be(tree.Height);
        game.Forest.SupportAt(trunk + new Vector2(tree.TrunkRadius + WorldConstants.PlayerRadius - 0.01f, 0f), 100f).Should().Be(tree.Height, "the body's radius counts");
        game.Forest.SupportAt(trunk + new Vector2(tree.TrunkRadius + WorldConstants.PlayerRadius + 0.01f, 0f), 100f).Should().Be(0f);
        game.Forest.SupportAt(trunk, tree.Height - 1f).Should().Be(0f, "a top above the feet is not beneath them");
        walls.TopOf(1, 1).Should().Be(6f, "a cell keeps the highest top given");
        walls.TopOf(2, 1).Should().Be(float.PositiveInfinity, "blocked at every height");
        walls.SupportAt(new Vector2(1.5f, 1.5f), 0.25f, 10f).Should().Be(6f);
        walls.SupportAt(new Vector2(0.5f, 0.5f), 0.25f, 10f).Should().Be(0f);
        walls.Keeping(i => i != 4).IsBlocked(1, 1).Should().BeFalse();
        walls.Equals(walls.Keeping(_ => true)).Should().BeTrue();
    }

    [Fact]
    public void every_obstacle_knows_its_top_as_drawn()
    {
        //Arrange
        var game = new Game(Bot.Options(11));
        Forest forest = game.Forest;

        //Assert
        foreach (Tree t in forest.Trees)
        {
            forest.Colliders.Should().Contain(new Collider(new Vector2(t.Position.X, t.Position.Z), t.TrunkRadius, t.Height));
        }
        foreach (Detail d in forest.Details.Where(d => d.Kind == DetailKind.Boulder))
        {
            (float extent, float top) = WorldConstants.DetailModels.First(m => m.Kind == DetailKind.Boulder).Models[(int)(d.Variant % 3)];
            float expected = top * WorldConstants.DetailScale(DetailKind.Boulder, d.Size, extent);
            forest.Colliders.Should().Contain(new Collider(new Vector2(d.Position.X, d.Position.Z), d.Size, expected));
            expected.Should().BeInRange(0.3f, 3.1f);
        }
        forest.Colliders.All(c => c.Top > 0f).Should().BeTrue();
        WorldConstants.DetailTop(DetailKind.Fern, 0.5f, 1).Should().Be(0f);
    }

    [Fact]
    public void coming_down_over_a_tree_rests_on_its_top_until_walking_clear_then_goes_on_down()
    {
        //Arrange
        var game = new Game(Bot.Options(3));
        Tree tree = LoneTree(game);
        var events = new List<GameEvent>();

        //Act: up over the trunk, then the right grip button held there.
        while (game.Flight.Altitude < tree.Height + 2f)
        {
            game.Step(At(game, tree.Position, left: true));
        }
        for (int i = 0; i < 20 * 90; i++)
        {
            game.Step(At(game, tree.Position, right: true));
            game.Flight.Altitude.Should().BeGreaterThanOrEqualTo(tree.Height);
        }
        events.AddRange(game.TakeEvents());

        //Assert: resting exactly on the top; the tree does not block a player standing on it.
        game.Flight.Altitude.Should().Be(tree.Height);
        game.Flight.State.Should().Be(FlightState.Resting);
        events.OfType<GameEvent.Flew>().Last().What.Should().Be(FlightEvent.LandedOnTop);
        Vector3 head = At(game, tree.Position).Player.Head.Position;
        Vector3 walked = game.Constrain(head, head + new Vector3(0f, 0f, -0.5f));
        walked.Z.Should().BeApproximately(head.Z - 0.5f, 1e-4f, "the tree below does not hold the player");
        // Walked clear (2 m north) with nothing held: they stay at that height.
        Vector3 clear = tree.Position + new Vector3(0f, 0f, -2f);
        for (int i = 0; i < 90; i++)
        {
            game.Step(At(game, clear));
        }
        game.Flight.Altitude.Should().Be(tree.Height);
        game.Flight.State.Should().Be(FlightState.Hovering);
        // And then the right grip button goes on down to the ground.
        for (int i = 0; i < 25 * 90; i++)
        {
            game.Step(At(game, clear, right: true));
        }
        game.Flight.Altitude.Should().Be(0f);
        game.Flight.State.Should().Be(FlightState.Grounded);
    }

    [Fact]
    public void a_drop_onto_a_tree_stops_on_its_top_and_a_drop_beside_it_reaches_the_ground()
    {
        //Arrange
        var game = new Game(Bot.Options(3));
        Tree tree = LoneTree(game);
        while (game.Flight.Altitude < tree.Height + 6f)
        {
            game.Step(At(game, tree.Position, left: true));
        }

        //Act
        game.Step(At(game, tree.Position, true, true));
        for (int i = 0; i < 5 * 90; i++)
        {
            game.Step(At(game, tree.Position));
        }
        float onTree = game.Flight.Altitude;
        Vector3 beside = tree.Position + new Vector3(3f, 0f, 0f);
        game.Step(At(game, beside, true, true));
        for (int i = 0; i < 5 * 90; i++)
        {
            game.Step(At(game, beside));
        }

        //Assert
        onTree.Should().Be(tree.Height);
        game.Flight.Altitude.Should().Be(0f);
        game.Flight.Drops.Should().Be(2);
        game.TakeEvents().OfType<GameEvent.Flew>().Select(f => f.What).Should().Contain(new[] { FlightEvent.DropStarted, FlightEvent.LandedOnTop, FlightEvent.LandedOnGround });
    }

    [Fact]
    public void a_tree_blocks_walking_below_its_top_and_not_above_it()
    {
        //Arrange
        var game = new Game(Bot.Options(3));
        Tree tree = LoneTree(game);
        Vector3 east = tree.Position + new Vector3(2.5f, 1.6f, 0f);

        //Act
        Vector3 onGround = east;
        for (int i = 0; i < 400; i++)
        {
            onGround = game.Constrain(onGround, onGround + new Vector3(-0.02f, 0f, 0f));
        }
        while (game.Flight.Altitude < tree.Height - 1f)
        {
            game.Step(At(game, tree.Position + new Vector3(2.5f, 0f, 0f), left: true));
        }
        Vector3 justBelow = east;
        for (int i = 0; i < 400; i++)
        {
            justBelow = game.Constrain(justBelow, justBelow + new Vector3(-0.02f, 0f, 0f));
        }
        while (game.Flight.Altitude < tree.Height + Blocking.Release + 0.2f)
        {
            game.Step(At(game, tree.Position + new Vector3(2.5f, 0f, 0f), left: true));
        }
        Vector3 above = game.Constrain(new Vector3(tree.Position.X + 0.3f, 0f, tree.Position.Z), new Vector3(tree.Position.X - 0.3f, 0f, tree.Position.Z));

        //Assert
        onGround.X.Should().BeGreaterThanOrEqualTo(tree.Position.X + tree.TrunkRadius + WorldConstants.PlayerRadius - 1e-3f, "on the ground the trunk blocks");
        Vector2.Distance(new Vector2(justBelow.X, justBelow.Z), new Vector2(tree.Position.X, tree.Position.Z)).Should().BeGreaterThanOrEqualTo(tree.TrunkRadius + WorldConstants.PlayerRadius - 1e-3f, "just below its top it still blocks");
        above.X.Should().BeApproximately(tree.Position.X - 0.3f, 1e-4f, "above its top the player walks over it");
        // The forest's edge holds at any altitude.
        game.Constrain(Vector3.Zero, new Vector3(500f, 0f, 0f)).X.Should().BeLessThanOrEqualTo(WorldConstants.ForestHalf - WorldConstants.EdgeMargin + 1e-4f);
    }

    [Fact]
    public void animals_are_picked_up_only_at_ground_level_and_the_game_says_to_land()
    {
        //Arrange
        var game = new Game(Bot.Options(5));
        Vector3 bunny = game.Animals[0].Position;
        FrameIn Leaning(float altitude)
        {
            FrameIn input = Bot.Standing(game, bunny + new Vector3(0f, 0f, 0.7f), 0f);
            input.Player.Altitude = altitude;
            input.Player.Head.Position.Y = altitude + 1.2f;
            input.Player.Head.Orientation = Glam.FromEulerYxz(0f, -0.6f, 0f);
            input.Player.Hands[0].Trigger = 1f;
            input.Player.Hands[1].Trigger = 1f;
            input.Dt = 0f;
            return input;
        }

        //Act & Assert: half a metre up, leaning down with both triggers: nothing.
        game.Step(Leaning(0.5f));
        game.Step(Leaning(0.5f));
        game.Held.Should().BeNull();
        game.Candidate.Should().BeNull();
        game.AnimalBelow.Should().Be(0u);
        // Within the ground tolerance it counts as the ground (the lean measured from the play space's floor).
        game.Step(Leaning(0.15f));
        game.Held?.Id.Should().Be(0u);
        game.AnimalBelow.Should().BeNull();
    }

    [Fact]
    public void the_avian_comes_to_eye_level_in_the_air_takes_the_animal_there_and_the_win_lands_on_the_ground()
    {
        //Arrange: the starter bunny picked up on the ground (95 + 5 points wins).
        var game = new Game(new GameOptions(8, 95, Temple.T07, GameRules.Create(false)));
        Vector3 bunny = game.Animals[0].Position;
        Vector3 at = bunny + new Vector3(0f, 0f, 0.7f);
        FrameIn input = At(game, at);
        input.Player.Head.Position.Y = 1.2f;
        input.Dt = 0f;
        game.Step(input);
        input.Player.Hands[0].Trigger = 1f;
        input.Player.Hands[1].Trigger = 1f;
        game.Step(input);
        game.Held.Should().NotBeNull();

        //Act: up to 20 m holding it while She comes.
        FrameIn Holding(bool left)
        {
            FrameIn f = At(game, at, left: left);
            f.Player.Hands[0].Trigger = 1f;
            f.Player.Hands[1].Trigger = 1f;
            return f;
        }
        for (int i = 0; i < 20 * 90 && !(game.Avian.Ready && game.Flight.Altitude >= 20f); i++)
        {
            game.Step(Holding(game.Flight.Altitude < 20f));
        }
        for (int i = 0; i < 90; i++)
        {
            game.Step(Holding(false));
        }
        float eyes = game.Flight.Altitude + 1.6f;
        float hovering = game.Avian.Position.Y;
        // Rising a little more while She hovers: She comes along at once.
        for (int i = 0; i < 45; i++)
        {
            game.Step(Holding(true));
        }
        float rose = game.Flight.Altitude + 1.6f - eyes;
        float followed = game.Avian.Position.Y - hovering;
        FrameIn give = Holding(false);
        Vector3 to = game.Avian.Position - give.Player.Head.Position;
        give.Player.Head.Orientation = Glam.FromRotationY(MathF.Atan2(-to.X, -to.Z));
        give.Player.Hands[0].Trigger = 0f;
        give.Player.Hands[1].Trigger = 0f;
        var events = new List<GameEvent>();
        float handedAt = -1f;
        float altitudeAtTeleport = -1f;
        for (int i = 0; i < (int)((Game.WinPause + Game.TransportTime + 1f) / Dt); i++)
        {
            float before = game.Flight.Altitude;
            game.Step(give);
            foreach (GameEvent e in game.TakeEvents())
            {
                events.Add(e);
                if (e is GameEvent.HandedOver)
                {
                    handedAt = before;
                }
                if (e is GameEvent.Teleport)
                {
                    altitudeAtTeleport = game.Flight.Altitude;
                    before.Should().BeGreaterThan(19f, "the fade happens where the player is");
                }
            }
        }

        //Assert
        MathF.Abs(hovering - (eyes - Avian.HoverBelowEyes)).Should().BeLessThan(0.2f, "She hovers at the player's eye level, 20 m up");
        MathF.Abs(followed - rose).Should().BeLessThan(0.15f, "She rises with the player");
        handedAt.Should().BeGreaterThan(19f);
        events.Should().Contain(e => e is GameEvent.Won);
        altitudeAtTeleport.Should().Be(0f, "the temple is entered on the ground");
        game.Phase.Kind.Should().Be(PhaseKind.Temple);
        game.Flight.Altitude.Should().Be(0f);
    }

    [Fact]
    public void restart_in_the_air_puts_the_player_on_the_ground_and_keeps_the_flight_counters()
    {
        //Arrange
        var game = new Game(Bot.Options(4));
        while (game.Flight.Altitude < 6f)
        {
            game.Step(At(game, Vector3.Zero, left: true));
        }

        //Act
        game.OpenMenu();
        game.ChooseMenuItem(MenuItem.Restart);
        game.Step(At(game, Vector3.Zero));

        //Assert
        game.Flight.Altitude.Should().Be(0f);
        game.Flight.Highest.Should().BeGreaterThanOrEqualTo(6f);
        game.TakeEvents().Should().Contain(e => e is GameEvent.Teleport);
    }

    [Fact]
    public void the_menu_eases_a_flight_to_a_stop_and_the_grip_buttons_wait_while_it_is_open()
    {
        //Arrange
        var game = new Game(Bot.Options(4));
        for (int i = 0; i < 3 * 90; i++)
        {
            game.Step(At(game, Vector3.Zero, left: true));
        }
        float speed = game.Flight.Speed;

        //Act
        game.OpenMenu();
        float last = speed;
        for (int i = 0; i < 90; i++)
        {
            game.Step(At(game, Vector3.Zero, left: true));
            MathF.Abs(game.Flight.Speed - last).Should().BeLessThanOrEqualTo(Accel(false) * Dt * 1.5f, "no dead stop");
            last = game.Flight.Speed;
        }
        float stopped = game.Flight.Altitude;
        game.Step(At(game, Vector3.Zero, left: true));

        //Assert
        speed.Should().Be(Rules.RiseSpeed);
        game.Flight.Speed.Should().Be(0f);
        game.Flight.Altitude.Should().Be(stopped, "the grip buttons wait while the menu is open");
        game.CloseMenu();
        game.Step(At(game, Vector3.Zero, left: true));
        game.Flight.Speed.Should().BeGreaterThan(0f);
    }
}
