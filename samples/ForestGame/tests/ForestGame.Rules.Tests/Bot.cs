using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Sim;

namespace ForestGame.Rules.Tests;

/// <summary>
/// The Rust game tests' scripted player at the simulation level: walks (at 1.4 m/s, sliding round
/// obstacles) to the nearest animal, leans down, pulls both triggers, stands up, turns to the
/// Avian and releases; repeats until the game is won.
/// </summary>
internal sealed class Bot
{
    public const float Dt = 1f / 90f;

    public Vector3 Position;
    public float Heading;
    public float Height = 1.6f;
    public float Pitch;
    public float Triggers;
    public readonly bool TrackedHands;
    public readonly List<string> Log = new List<string>();
    /// <summary>A way round an obstacle: direction and seconds left.</summary>
    public (Vector3 Dir, float Left)? Detour;
    public uint Detours;

    public Bot(bool trackedHands)
    {
        TrackedHands = trackedHands;
    }

    public Player MakePlayer(Game game)
    {
        var head = new Pose(Glam.FromEulerYxz(Heading, Pitch, 0f), Position + Vector3.UnitY * Height);
        var forward = new Vector3(-MathF.Sin(Heading), 0f, -MathF.Cos(Heading));
        var right = new Vector3(-forward.Z, 0f, forward.X);
        var hands = HandPair.Both(new HandState { Present = true, Position = null, Tracked = false, Trigger = Triggers });
        if (TrackedHands)
        {
            // Real hands: at the animal when lowered near it, at the animal when holding, pushed
            // out towards Her when giving.
            Vector3 hbase;
            if (game.Held != null && (game.CanGive || game.Avian.Ready))
            {
                hbase = head.Position + forward * 0.5f - Vector3.UnitY * 0.25f;
            }
            else if (game.Held != null)
            {
                hbase = head.Position + forward * 0.35f - Vector3.UnitY * 0.4f;
            }
            else if (game.Candidate is (uint id, Reach) && Height < 1.4f)
            {
                hbase = game.GetAnimal(id).BodyCenter;
            }
            else
            {
                hbase = head.Position + forward * 0.3f - Vector3.UnitY * 0.5f;
            }
            float[] sides = { -1f, 1f };
            for (int i = 0; i < 2; i++)
            {
                hands[i].Position = hbase + right * (0.15f * sides[i]);
                hands[i].Tracked = true;
            }
        }
        return new Player { Head = head, HeadTracked = true, EyeHeight = 1.6f, Hands = hands };
    }

    public FrameIn Input(Game game) => new FrameIn
    {
        Dt = Dt,
        Player = MakePlayer(game),
        OnHold = false,
    };

    private float TurnTowards(Vector3 target, float rate)
    {
        Vector3 d = target - Position;
        float want = MathF.Atan2(-d.X, -d.Z);
        float diff = Glam.WrapAngle(want - Heading);
        Heading = Glam.WrapAngle(Heading + Math.Clamp(diff, -rate * Dt, rate * Dt));
        return MathF.Abs(diff);
    }

    /// <summary>One frame of play.</summary>
    public void Act(Game game)
    {
        if (game.Held != null)
        {
            // Stand up, face Her, release when She can take it.
            Height = MathF.Min(Height + 0.8f * Dt, 1.6f);
            Pitch = 0f;
            if (game.Avian.Ready)
            {
                TurnTowards(game.Avian.Position, 2f);
                if (game.CanGive)
                {
                    Triggers = 0f;
                }
            }
        }
        else if (game.WonFor == null && game.Phase.Kind == PhaseKind.Forest)
        {
            Triggers = 0f;
            Animal nearest = null;
            float best = 0f;
            foreach (Animal a in game.Animals.Where(a => a.Present))
            {
                float d = Glam.Distance(a.Position, Position);
                if (nearest == null || d < best)
                {
                    nearest = a;
                    best = d;
                }
            }
            if (nearest == null)
            {
                return;
            }
            Vector3 target = nearest.Position;
            var to = new Vector3(target.X - Position.X, 0f, target.Z - Position.Z);
            float off = TurnTowards(target, 3f);
            if (Glam.Length(to) > 1f)
            {
                Height = MathF.Min(Height + 0.8f * Dt, 1.6f);
                Pitch = 0f;
                if (Detour is (Vector3 dir, float left))
                {
                    // Going round an obstacle.
                    Vector3 from = Position + Vector3.UnitY * Height;
                    Vector3 next = game.Constrain(from, from + dir * 1.4f * Dt);
                    Position += new Vector3(next.X - from.X, 0f, next.Z - from.Z);
                    Detour = left > Dt ? (dir, left - Dt) : null;
                }
                else if (off < 0.5f)
                {
                    Vector3 step = Glam.Normalize(to) * 1.4f * Dt;
                    Vector3 from = Position + Vector3.UnitY * Height;
                    Vector3 next = game.Constrain(from, from + step);
                    var moved = new Vector3(next.X - from.X, 0f, next.Z - from.Z);
                    if (Glam.Length(moved) < 0.3f * Glam.Length(step))
                    {
                        // Stuck: walk sideways (alternating sides) and a little back.
                        Detours++;
                        float side = Detours % 2 == 0 ? 1f : -1f;
                        Vector3 d = Glam.Normalize(to);
                        Vector3 sideways = Glam.Normalize(new Vector3(-d.Z, 0f, d.X) * side - d * 0.3f);
                        Detour = (sideways, 1f + 0.5f * (Detours % 3));
                    }
                    Position += moved;
                }
            }
            else
            {
                // Lean down and grab.
                Height = MathF.Max(Height - 0.6f * Dt, 1.2f);
                Pitch = -0.6f;
                if (Height < 1.25f)
                {
                    Triggers = 1f;
                }
            }
        }
    }

    public static GameOptions Options(ulong seed) => new GameOptions(seed, 0, null, GameRules.Create(false));

    public static (Game Game, List<GameEvent> Events, float T, Bot Bot) PlayToWin(ulong seed, bool trackedHands)
    {
        var game = new Game(Options(seed));
        var bot = new Bot(trackedHands);
        var events = new List<GameEvent>();
        float t = 0f;
        while (game.Phase.Kind != PhaseKind.Temple)
        {
            bot.Act(game);
            FrameIn input = bot.Input(game);
            game.Step(input);
            foreach (GameEvent e in game.TakeEvents())
            {
                if (e is not GameEvent.Call)
                {
                    bot.Log.Add($"{t,7:0.00} {e}");
                }
                events.Add(e);
            }
            t += Dt;
            if (t >= 900f)
            {
                throw new InvalidOperationException($"no win in 15 minutes; score {game.Score}; log:\n{string.Join("\n", bot.Log.TakeLast(25))}");
            }
        }
        return (game, events, t, bot);
    }

    /// <summary>A player standing at <paramref name="at"/> looking towards <paramref name="heading"/>.</summary>
    public static FrameIn Standing(Game game, Vector3 at, float heading)
    {
        var bot = new Bot(false) { Position = at, Heading = heading };
        return bot.Input(game);
    }
}
