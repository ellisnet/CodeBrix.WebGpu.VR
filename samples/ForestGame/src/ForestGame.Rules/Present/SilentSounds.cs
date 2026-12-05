using System;
using System.Collections.Generic;
using System.Globalization;
using System.Numerics;
using ForestGame.Rules.Maths;

namespace ForestGame.Rules.Present;

/// <summary>Counts of what a <see cref="SilentSounds"/> was asked to play.</summary>
public sealed class SoundCounts
{
    /// <summary>Emitters alive now.</summary>
    public int Emitters { get; internal set; }

    /// <summary>Calls made.</summary>
    public ulong Calls { get; internal set; }

    /// <summary>Cues played.</summary>
    public List<Cue> Cues { get; } = new List<Cue>();

    /// <summary>Wing-beat updates.</summary>
    public ulong WingUpdates { get; internal set; }

    /// <summary>The newest ambience.</summary>
    public Ambience? Ambience { get; internal set; }

    /// <summary>Whether paused.</summary>
    public bool Paused { get; internal set; }

    /// <summary>Held-voice changes.</summary>
    public ulong HeldChanges { get; internal set; }

    /// <summary>The newest master volume.</summary>
    public float? Volume { get; internal set; }

    /// <summary>Updates that asked for footsteps (a walking speed above 0.05 m/s).</summary>
    public ulong WalkingUpdates { get; internal set; }
}

/// <summary>No sound; counts everything (for tests and runs without audio).</summary>
public sealed class SilentSounds : ISounds
{
    private readonly Dictionary<uint, (Voice, Vector3)> _emitters = new Dictionary<uint, (Voice, Vector3)>();

    /// <summary>What was asked for.</summary>
    public SoundCounts Counts { get; } = new SoundCounts();

    /// <inheritdoc />
    public string Name => "silent";

    /// <inheritdoc />
    public void SetListener(in Pose head)
    {
    }

    /// <inheritdoc />
    public void SetEmitter(uint id, Voice voice, Vector3 position)
    {
        _emitters[id] = (voice, position);
        Counts.Emitters = _emitters.Count;
    }

    /// <inheritdoc />
    public void RemoveEmitter(uint id)
    {
        _emitters.Remove(id);
        Counts.Emitters = _emitters.Count;
    }

    /// <inheritdoc />
    public void Call(uint id) => Counts.Calls++;

    /// <inheritdoc />
    public void SetHeld(uint id, bool held) => Counts.HeldChanges++;

    /// <inheritdoc />
    public void Wings(Vector3 position, float phase, float beatsPerSecond, float presence) => Counts.WingUpdates++;

    /// <inheritdoc />
    public void PlayCue(Cue cue, Vector3? position) => Counts.Cues.Add(cue);

    /// <inheritdoc />
    public void Footsteps(float speed)
    {
        if (speed > 0.05f)
        {
            Counts.WalkingUpdates++;
        }
    }

    /// <inheritdoc />
    public void SetAmbience(Ambience ambience) => Counts.Ambience = ambience;

    /// <inheritdoc />
    public void SetPaused(bool paused) => Counts.Paused = paused;

    /// <inheritdoc />
    public void SetVolume(float gain) => Counts.Volume = gain;

    /// <inheritdoc />
    public void Update(float dt)
    {
    }
}

/// <summary>
/// Prints the cues and the nearby animals' calls (at most one line per 2 s, within 25 m), with
/// their direction from the listener, to a writer (the terminal by default).
/// </summary>
public sealed class LogSounds : ISounds
{
    private readonly Action<string> _write;
    private Pose _listener = Pose.Identity;
    private readonly Dictionary<uint, (Voice Voice, Vector3 Position)> _emitters = new Dictionary<uint, (Voice, Vector3)>();
    private float _time;
    private float _lastCallLine;
    private bool _paused;

    /// <summary>Logs to the console.</summary>
    public LogSounds() : this(Console.WriteLine)
    {
    }

    /// <summary>Logs through <paramref name="write"/>.</summary>
    /// <param name="write">Receives each line.</param>
    public LogSounds(Action<string> write)
    {
        _write = write;
    }

    /// <summary>Where <paramref name="position"/> is from a listener at <paramref name="head"/>, in words ("5 m ahead-left").</summary>
    /// <param name="head">The listener's head.</param>
    /// <param name="position">The place.</param>
    /// <returns>Distance and direction.</returns>
    public static string DirectionWords(in Pose head, Vector3 position)
    {
        Vector3 d = position - head.Position;
        float distance = Glam.Length(new Vector3(d.X, 0f, d.Z));
        float bearing = Glam.ToDegrees(Glam.WrapAngle(MathF.Atan2(-d.X, -d.Z) - Glam.HeadingOf(head.Orientation)));
        string side = MathF.Abs(bearing) <= 22.5f ? "ahead"
            : MathF.Abs(bearing) >= 157.5f ? "behind"
            : bearing > 112.5f ? "behind-left"
            : bearing > 67.5f ? "left"
            : bearing > 0f ? "ahead-left"
            : bearing < -112.5f ? "behind-right"
            : bearing < -67.5f ? "right"
            : "ahead-right";
        return $"{FormatWhole(distance)} m {side}";
    }

    // Rust's "{:.0}": rounds half to even on the exact binary value.
    private static string FormatWhole(float v) => Math.Round((double)v, MidpointRounding.ToEven).ToString("0", CultureInfo.InvariantCulture);

    /// <inheritdoc />
    public string Name => "terminal log (no audio device)";

    /// <inheritdoc />
    public void SetListener(in Pose head) => _listener = head;

    /// <inheritdoc />
    public void SetEmitter(uint id, Voice voice, Vector3 position) => _emitters[id] = (voice, position);

    /// <inheritdoc />
    public void RemoveEmitter(uint id) => _emitters.Remove(id);

    /// <inheritdoc />
    public void Call(uint id)
    {
        if (_paused || _time - _lastCallLine < 2f)
        {
            return;
        }
        if (_emitters.TryGetValue(id, out (Voice Voice, Vector3 Position) e) && !e.Voice.IsWings
            && Glam.Distance(e.Position, _listener.Position) < 25f)
        {
            _lastCallLine = _time;
            _write($"sound: a {Sim.SpeciesInfo.Name(e.Voice.Species)} calls, {DirectionWords(_listener, e.Position)}");
        }
    }

    /// <inheritdoc />
    public void SetHeld(uint id, bool held)
    {
    }

    /// <inheritdoc />
    public void Wings(Vector3 position, float phase, float beatsPerSecond, float presence)
    {
    }

    /// <inheritdoc />
    public void PlayCue(Cue cue, Vector3? position)
        => _write(cue.Kind == CueKind.Points ? $"sound: Points({cue.Points})" : $"sound: {cue.Kind}");

    /// <inheritdoc />
    public void Footsteps(float speed)
    {
    }

    /// <inheritdoc />
    public void SetAmbience(Ambience ambience)
        => _write(ambience.IsTemple ? $"sound: ambience Temple({ambience.Temple})" : "sound: ambience Forest");

    /// <inheritdoc />
    public void SetPaused(bool paused) => _paused = paused;

    /// <inheritdoc />
    public void SetVolume(float gain) => _write($"sound: volume {gain.ToString("0.0", CultureInfo.InvariantCulture)}");

    /// <inheritdoc />
    public void Update(float dt) => _time += dt;
}
