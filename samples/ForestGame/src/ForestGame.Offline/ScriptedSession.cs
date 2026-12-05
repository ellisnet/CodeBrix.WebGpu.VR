using System;
using System.Collections.Generic;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Present;
using ForestGame.Rules.Sim;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Game;

namespace ForestGame.Offline;

/// <summary>Visuals that draw nothing (the VR library will draw; here only the rules and the sound run).</summary>
public sealed class NoVisuals : IVisuals
{
    /// <inheritdoc />
    public string Name => "none";

    /// <summary>Levels loaded so far.</summary>
    public List<Level> Loaded { get; } = new List<Level>();

    /// <inheritdoc />
    public void LoadLevel(Level level) => Loaded.Add(level);

    /// <inheritdoc />
    public void Spawn(uint id, ThingKind kind, uint variant, Placement placement)
    {
    }

    /// <inheritdoc />
    public void SetPlacement(uint id, Placement placement)
    {
    }

    /// <inheritdoc />
    public void SetAnimation(uint id, Animation animation)
    {
    }

    /// <inheritdoc />
    public void SetHighlight(uint id, Highlight highlight)
    {
    }

    /// <inheritdoc />
    public void SetVisible(uint id, bool visible)
    {
    }

    /// <inheritdoc />
    public void Remove(uint id)
    {
    }

    /// <inheritdoc />
    public void SetEnvironment(in SceneEnvironment environment)
    {
    }
}

/// <summary>
/// A scripted session of the game with its sound, at 90 frames per second: the player walks a few
/// metres (footsteps), rises with the left grip button while walking on (footsteps in the air),
/// comes down again with the right grip button, goes to the starter bunny, leans down and picks it
/// up, rises with it while the Avian comes, turns to Her in the air and lets go (95 + 5 points: the
/// game is won in the air), is carried to the temple - arriving on the ground - and stands there a
/// while. The rules, the presenter and the sounds run exactly as in the game; each frame's sound is
/// rendered offline into the session's buffer.
/// </summary>
public sealed class ScriptedSession
{
    /// <summary>Frames per second of the simulated headset.</summary>
    public const int FrameRate = 90;

    /// <summary>The game.</summary>
    public Game Game { get; }

    /// <summary>The sound engine.</summary>
    public ForestSoundEngine Engine { get; }

    /// <summary>The game's sounds over the engine.</summary>
    public GameSounds Sounds { get; }

    /// <summary>Every game event with the second it happened.</summary>
    public List<(float Time, GameEvent Event)> Log { get; } = new List<(float, GameEvent)>();

    /// <summary>The rendered sound (interleaved stereo, 48 kHz).</summary>
    public List<float> Audio { get; } = new List<float>();

    /// <summary>Footsteps played while the player walked in the air.</summary>
    public int FootstepsInTheAir { get; private set; }

    /// <summary>The altitude the bunny was handed over at, metres.</summary>
    public float HandOverAltitude { get; private set; }

    private readonly Presenter _presenter = new Presenter();
    private readonly NoVisuals _visuals = new NoVisuals();
    // (Seconds kept in double: a float sum of 1/90 s steps drifts by milliseconds over half a minute, while the
    //  sound rendered for the frames is counted exactly.)
    private double _time;
    private double _audioDue;

    /// <summary>A session over the sounds of <paramref name="engine"/>.</summary>
    /// <param name="engine">The sound engine (offline: nothing else renders it).</param>
    public ScriptedSession(ForestSoundEngine engine)
    {
        Engine = engine;
        Sounds = new GameSounds(engine);
        Game = new Game(new GameOptions(8, 95, Temple.T07, GameRules.Create(false)));
        Sounds.SetVolume(1f);
    }

    /// <summary>Seconds simulated.</summary>
    public float Time => (float)_time;

    private void Frame(FrameIn input, float walkingSpeed, bool render = true)
    {
        // The head and the frame's altitude where the flight has put the play space (the headset would report so).
        input.Player.Altitude = Game.Flight.Altitude;
        input.Player.Head.Position.Y += Game.Flight.Altitude;
        int steps = Engine.StepsPlayed;
        Game.Step(input);
        List<GameEvent> events = Game.TakeEvents();
        foreach (GameEvent e in events)
        {
            Log.Add(((float)_time, e));
        }
        Pose head = input.Player.Head;
        _presenter.Sync(Game, events, _visuals, Sounds, head.Position, input.Dt);
        Sounds.SetListener(head);
        Sounds.Footsteps(walkingSpeed);
        Sounds.Update(input.Dt);
        _time += input.Dt;
        if (render)
        {
            _audioDue += input.Dt * DspMath.SR;
            int frames = (int)_audioDue;
            _audioDue -= frames;
            Audio.AddRange(Engine.RenderFrames(frames));
        }
        // (The footsteps sound as the frame's sound is rendered.)
        if (input.Player.Altitude > Game.Options.Rules.GroundTolerance)
        {
            FootstepsInTheAir += Engine.StepsPlayed - steps;
        }
    }

    private static FrameIn Standing(Vector3 at, float heading, float headHeight)
    {
        var input = new FrameIn
        {
            Dt = 1f / FrameRate,
            Player = new Player
            {
                Head = new Pose(Glam.FromRotationY(heading), new Vector3(at.X, headHeight, at.Z)),
                HeadTracked = true,
                EyeHeight = 1.6f,
                Hands = HandPair.Both(new HandState { Present = true, Position = null, Tracked = false, Trigger = 0f }),
            },
        };
        return input;
    }

    /// <summary>Runs the whole session.</summary>
    /// <param name="templeSeconds">How long to stay in the temple, seconds.</param>
    /// <returns>True when the session reached the temple.</returns>
    public bool Run(float templeSeconds = 8f)
    {
        // Walk 3 s north at 1.4 m/s; then on north for 4 s holding the left grip button (rising), and back
        // down with the right grip button, standing.
        var at = Vector3.Zero;
        for (int i = 0; i < 7 * FrameRate; i++)
        {
            at += new Vector3(0f, 0f, -1.4f / FrameRate);
            FrameIn walking = Standing(at, 0f, 1.6f);
            walking.Player.Hands[0].Grip = i >= 3 * FrameRate;
            Frame(walking, 1.4f);
        }
        for (int i = 0; i < 20 * FrameRate && Game.Flight.Altitude > 0f; i++)
        {
            FrameIn down = Standing(at, 0f, 1.6f);
            down.Player.Hands[1].Grip = true;
            Frame(down, 0f);
        }
        // To the starter bunny; lean and grab (the grab frames take no time, as in the rules' tests).
        Vector3 bunny = Game.Animals[0].Position;
        FrameIn input = Standing(bunny + new Vector3(0f, 0f, 0.7f), 0f, 1.2f);
        input.Dt = 0f;
        Frame(input, 0f);
        input.Player.Hands[0].Trigger = 1f;
        input.Player.Hands[1].Trigger = 1f;
        Frame(input, 0f);
        if (Game.Held == null)
        {
            return false;
        }
        // Stand up, rise with the bunny (the left grip button) while She comes, and wait for Her up there.
        input.Dt = 1f / FrameRate;
        input.Player.Head.Position.Y = 1.6f;
        for (int i = 0; i < 12 * FrameRate && !(Game.Avian.Ready && Game.Flight.State == FlightState.Hovering); i++)
        {
            FrameIn rising = input;
            rising.Player.Hands[0].Grip = Game.Flight.Altitude < 8f;
            Frame(rising, 0f);
        }
        HandOverAltitude = Game.Flight.Altitude;
        // Face Her and let go.
        Vector3 to = Game.Avian.Position - (input.Player.Head.Position + Vector3.UnitY * Game.Flight.Altitude);
        input.Player.Head.Orientation = Glam.FromRotationY(MathF.Atan2(-to.X, -to.Z));
        input.Player.Hands[0].Trigger = 0f;
        input.Player.Hands[1].Trigger = 0f;
        for (int i = 0; i < 20 * FrameRate && Game.Phase.Kind != PhaseKind.Temple; i++)
        {
            Frame(input, 0f);
            if (Log.Count > 0 && Log[^1].Event is GameEvent.Teleport tp)
            {
                input.Player.Head.Position = new Vector3(tp.Position.X, 1.6f, tp.Position.Z);
                input.Player.Head.Orientation = Glam.FromRotationY(tp.Heading);
            }
        }
        if (Game.Phase.Kind != PhaseKind.Temple)
        {
            return false;
        }
        for (int i = 0; i < (int)(templeSeconds * FrameRate); i++)
        {
            Frame(input, 0f);
        }
        return true;
    }
}
