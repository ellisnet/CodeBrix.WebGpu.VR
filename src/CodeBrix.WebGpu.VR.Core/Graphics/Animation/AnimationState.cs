using System;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// One clip playing on an instance (returned by <see cref="AnimationPlayer.Play(int, AnimationLoopMode, float, float, int)"/>
/// and friends): the C# mirror of a native animation state, named by a state id the player allocates.
/// </summary>
/// <remarks>
/// The clip advances on the native side every frame (native time). Setters are commands; the playhead, weight, loop
/// count and finish flags are read from the last PUBLISHED frame (before the state's first published frame they are
/// its starting values).
/// </remarks>
public sealed class AnimationState
{
    private float speed;
    private bool paused;
    private readonly float startTime;
    private readonly float startWeight;

    internal AnimationState(AnimationPlayer player, uint id, ModelAnimation clip, AnimationLoopMode loopMode, float speed, float startTime, int layer, float startWeight, ulong createdAfterFrame)
    {
        Player = player;
        Id = id;
        Clip = clip;
        LoopMode = loopMode;
        this.speed = speed;
        this.startTime = startTime;
        Layer = layer;
        this.startWeight = startWeight;
        CreatedAfterFrame = createdAfterFrame;
    }

    /// <summary>The player it belongs to.</summary>
    public AnimationPlayer Player { get; }

    /// <summary>The clip.</summary>
    public ModelAnimation Clip { get; }

    /// <summary>The clip's index in the model's animations.</summary>
    public int ClipIndex => Clip?.Index ?? -1;

    /// <summary>The clip's name.</summary>
    public string Name => Clip?.Name;

    /// <summary>The clip's length in seconds.</summary>
    public float Duration => Clip?.Duration ?? 0f;

    /// <summary>Loop, ping-pong or once (fixed when played).</summary>
    public AnimationLoopMode LoopMode { get; }

    /// <summary>The blend layer.</summary>
    public int Layer { get; }

    /// <summary>The state's id (allocated by its player; it names the state in native commands and events).</summary>
    internal uint Id { get; }

    /// <summary>The newest published frame when the state was made (its first publication comes after it).</summary>
    internal ulong CreatedAfterFrame { get; }

    /// <summary>Whether a published frame has held the state.</summary>
    internal bool Seen { get; private set; }

    /// <summary>Set by the player when the application stopped it.</summary>
    internal bool StoppedHere { get; set; }

    /// <summary>The clip's own playback rate (a command). Default as played.</summary>
    public float Speed
    {
        get => speed;
        set
        {
            Player.SetState(this, 1, value, paused, 0f);
            speed = value;
        }
    }

    /// <summary>Whether this clip is paused (a command).</summary>
    public bool Paused
    {
        get => paused;
        set
        {
            Player.SetState(this, 2, speed, value, 0f);
            paused = value;
        }
    }

    /// <summary>The playhead in clip seconds (published); setting it seeks (a command).</summary>
    public float Time
    {
        get => Published(out NAnimState s) ? s.Time : startTime;
        set => Player.SetState(this, 4, speed, paused, value);
    }

    /// <summary>The playhead as a fraction of the duration (published); setting it seeks (a command).</summary>
    public float NormalizedTime
    {
        get => Published(out NAnimState s) ? s.NormalizedTime : (Duration > 0f ? startTime / Duration : 0f);
        set => Player.SetState(this, 8, speed, paused, value);
    }

    /// <summary>The blend weight now (published).</summary>
    public float Weight => Published(out NAnimState s) ? s.Weight : (IsActive ? startWeight : 0f);

    /// <summary>True while a fade runs (published).</summary>
    public bool IsFading => Published(out NAnimState s) && (s.Flags & 2) != 0;

    /// <summary>True while the state plays: until it is stopped, fades out with stop, or (published) leaves the native player.</summary>
    public bool IsActive
    {
        get
        {
            if (StoppedHere)
            {
                return false;
            }

            if (Published(out NAnimState s))
            {
                return (s.Flags & 1) != 0;
            }

            // Not in the published table: not applied yet (a model still loading) or gone (stopped natively, faded
            // out with stop, pushed out by the state limit) once it had been published.
            return !Seen;
        }
    }

    /// <summary>How often a looping clip has wrapped (published).</summary>
    public int LoopCount => Published(out NAnimState s) ? (int)s.LoopCount : 0;

    /// <summary>True once a once-clip reached its end (it holds its last frame; published).</summary>
    public bool IsFinished => Published(out NAnimState s) && (s.Flags & 4) != 0;

    /// <summary>True when the clip reached its end in the last published frame.</summary>
    public bool FinishedThisUpdate => Published(out NAnimState s) && (s.Flags & 8) != 0;

    /// <summary>True when a looping clip wrapped in the last published frame.</summary>
    public bool LoopedThisUpdate => Published(out NAnimState s) && (s.Flags & 16) != 0;

    /// <summary>Fades the weight to <paramref name="weight"/> over <paramref name="duration"/> seconds of player time (a command).</summary>
    /// <param name="weight">The target weight.</param>
    /// <param name="duration">Seconds.</param>
    /// <param name="stopWhenZero">Stop the state when it reaches 0.</param>
    public void FadeTo(float weight, float duration, bool stopWhenZero = false) => Player.FadeState(this, weight, duration, stopWhenZero);

    /// <summary>Stops this clip (a command).</summary>
    public void Stop() => Player.Stop(this);

    /// <summary>The clip's name, the playhead and the weight.</summary>
    /// <returns>For example <c>walk 0.25/0.50 s weight 1</c>.</returns>
    public override string ToString() => (Name ?? "clip " + ClipIndex) + " " + Time.ToString("0.00", System.Globalization.CultureInfo.InvariantCulture) + "/" + Duration.ToString("0.00", System.Globalization.CultureInfo.InvariantCulture) + " s weight " + Weight.ToString("0.##", System.Globalization.CultureInfo.InvariantCulture);

    private bool Published(out NAnimState state)
    {
        if (Player.TryGetPublished(Id, out state))
        {
            Seen = true;
            return true;
        }

        return false;
    }
}
