using System;
using System.Collections.Generic;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// Plays a <see cref="Model"/>'s animation clips on one <see cref="ModelInstance"/> (<see cref="ModelInstance.Animation"/>).
/// The player RUNS NATIVELY: clips advance by the native clock every frame for every instance within the animation
/// distance (<see cref="RenderQuality.AnimationDistance"/>), with cross-fades, weighted and layered blends; this class
/// sends the commands and mirrors the states it made.
/// </summary>
/// <remarks>
/// <para>
/// <see cref="Play(int, AnimationLoopMode, float, float, int)"/> replaces what plays on a layer;
/// <see cref="CrossFade(int, float, AnimationLoopMode, float, float, int)"/> fades the layer's clips out while the new
/// one fades in; <see cref="Blend(int, float, AnimationLoopMode, float, float, int)"/> adds a clip with a weight. Each
/// returns its <see cref="AnimationState"/> at once. Clips played before the model is ready start in the frame it
/// becomes ready.
/// </para>
/// <para>
/// There is no <c>Update</c>, <c>Evaluate</c> or <c>UpdateAll</c> (source A's per-frame members): time is native. The
/// states' playheads and weights are read from the last published frame. <see cref="ClipFinished"/> is raised by
/// <see cref="VrSession.DispatchEvents"/> on the thread that calls it.
/// </para>
/// </remarks>
public sealed class AnimationPlayer
{
    /// <summary>The most clips one player plays at once by default (cross-fades included); see <see cref="SetMaxStates" />.</summary>
    public const int MaxStates = 8;

    private readonly ModelInstance instance;
    private readonly List<AnimationState> states = new List<AnimationState>();
    private uint nextId;
    private int stateLimit = MaxStates;
    private float speed = 1f;
    private bool paused;
    private NAnimState[] published = Array.Empty<NAnimState>();
    private ulong publishedFrame;
    private ulong readAtFrame = ulong.MaxValue;

    internal AnimationPlayer(ModelInstance instance)
    {
        this.instance = instance;
        instance.Session.RegisterPlayer(instance.Handle, this);
    }

    /// <summary>The instance it plays on.</summary>
    public ModelInstance Instance => instance;

    /// <summary>The instance's model.</summary>
    public Model Model => instance.Model;

    /// <summary>The most clips played at once (1 to 8).</summary>
    /// <returns>The limit.</returns>
    public int GetMaxStates() => stateLimit;

    /// <summary>Sets the most clips played at once, 1 to <see cref="MaxStates"/> (a command).</summary>
    /// <param name="limit">The limit.</param>
    public void SetMaxStates(int limit)
    {
        if (limit < 1 || limit > MaxStates)
        {
            throw new ArgumentOutOfRangeException(nameof(limit), "The limit must be 1 to " + MaxStates + ".");
        }

        SendPlayer(speed, paused, limit);
        stateLimit = limit;
    }

    /// <summary>Scales every clip's time and every fade (a command). Default 1.</summary>
    public float Speed
    {
        get => speed;
        set
        {
            SendPlayer(value, paused, stateLimit);
            speed = value;
        }
    }

    /// <summary>Freezes every clip (a command).</summary>
    public bool Paused
    {
        get => paused;
        set
        {
            SendPlayer(speed, value, stateLimit);
            paused = value;
        }
    }

    /// <summary>True while any state is active.</summary>
    public bool IsPlaying => StateCount > 0;

    /// <summary>The number of active states.</summary>
    public int StateCount => ActiveStates().Count;

    /// <summary>
    /// Called with a state that reached the end of a once-clip (or faded to zero with stop): raised by
    /// <see cref="VrSession.DispatchEvents"/> on the thread that calls it, never from a native thread.
    /// </summary>
    public Action<AnimationState> ClipFinished { get; set; }

    /// <summary>The active state at <paramref name="index"/> (0 to <see cref="StateCount"/> - 1).</summary>
    /// <param name="index">The index.</param>
    /// <returns>The state.</returns>
    public AnimationState GetState(int index) => ActiveStates()[index];

    /// <summary>The active state of a clip, or null.</summary>
    /// <param name="clip">The clip's index.</param>
    /// <returns>The state, or null.</returns>
    public AnimationState FindState(int clip)
    {
        foreach (AnimationState s in ActiveStates())
        {
            if (s.ClipIndex == clip)
            {
                return s;
            }
        }

        return null;
    }

    /// <summary>Plays a clip at weight 1, replacing every clip on its layer.</summary>
    /// <param name="clip">The clip's index.</param>
    /// <param name="loopMode">Loop, ping-pong or once.</param>
    /// <param name="speed">The clip's rate.</param>
    /// <param name="startTime">The starting playhead, seconds (a phase).</param>
    /// <param name="layer">The blend layer.</param>
    /// <returns>The state.</returns>
    public AnimationState Play(int clip, AnimationLoopMode loopMode = AnimationLoopMode.Loop, float speed = 1f, float startTime = 0f, int layer = 0)
    {
        StopLayerHere(layer);
        return Start(0, clip, loopMode, speed, startTime, layer, 0f, 1f);
    }

    /// <summary>Plays a clip by name (see <see cref="Play(int, AnimationLoopMode, float, float, int)"/>).</summary>
    /// <param name="clip">The clip's name.</param>
    /// <param name="loopMode">Loop, ping-pong or once.</param>
    /// <param name="speed">The clip's rate.</param>
    /// <param name="startTime">The starting playhead, seconds.</param>
    /// <param name="layer">The blend layer.</param>
    /// <returns>The state.</returns>
    public AnimationState Play(string clip, AnimationLoopMode loopMode = AnimationLoopMode.Loop, float speed = 1f, float startTime = 0f, int layer = 0) =>
        Play(ClipIndex(clip), loopMode, speed, startTime, layer);

    /// <summary>Fades a clip in over <paramref name="duration"/> seconds while every other clip on its layer fades out.</summary>
    /// <param name="clip">The clip's index.</param>
    /// <param name="duration">Seconds of player time (0 or less: <see cref="Play(int, AnimationLoopMode, float, float, int)"/>).</param>
    /// <param name="loopMode">Loop, ping-pong or once.</param>
    /// <param name="speed">The clip's rate.</param>
    /// <param name="startTime">The starting playhead, seconds.</param>
    /// <param name="layer">The blend layer.</param>
    /// <returns>The state.</returns>
    public AnimationState CrossFade(int clip, float duration, AnimationLoopMode loopMode = AnimationLoopMode.Loop, float speed = 1f, float startTime = 0f, int layer = 0)
    {
        if (duration <= 0f)
        {
            return Play(clip, loopMode, speed, startTime, layer);
        }

        return Start(1, clip, loopMode, speed, startTime, layer, duration, 0f);
    }

    /// <summary>Cross-fades to a clip by name.</summary>
    /// <param name="clip">The clip's name.</param>
    /// <param name="duration">Seconds of player time.</param>
    /// <param name="loopMode">Loop, ping-pong or once.</param>
    /// <param name="speed">The clip's rate.</param>
    /// <param name="startTime">The starting playhead, seconds.</param>
    /// <param name="layer">The blend layer.</param>
    /// <returns>The state.</returns>
    public AnimationState CrossFade(string clip, float duration, AnimationLoopMode loopMode = AnimationLoopMode.Loop, float speed = 1f, float startTime = 0f, int layer = 0) =>
        CrossFade(ClipIndex(clip), duration, loopMode, speed, startTime, layer);

    /// <summary>Adds a clip at <paramref name="weight"/> beside the others on its layer.</summary>
    /// <param name="clip">The clip's index.</param>
    /// <param name="weight">Its weight.</param>
    /// <param name="loopMode">Loop, ping-pong or once.</param>
    /// <param name="speed">The clip's rate.</param>
    /// <param name="startTime">The starting playhead, seconds.</param>
    /// <param name="layer">The blend layer.</param>
    /// <returns>The state.</returns>
    public AnimationState Blend(int clip, float weight, AnimationLoopMode loopMode = AnimationLoopMode.Loop, float speed = 1f, float startTime = 0f, int layer = 0) =>
        Start(2, clip, loopMode, speed, startTime, layer, weight, weight);

    /// <summary>Adds a clip by name at a weight.</summary>
    /// <param name="clip">The clip's name.</param>
    /// <param name="weight">Its weight.</param>
    /// <param name="loopMode">Loop, ping-pong or once.</param>
    /// <param name="speed">The clip's rate.</param>
    /// <param name="startTime">The starting playhead, seconds.</param>
    /// <param name="layer">The blend layer.</param>
    /// <returns>The state.</returns>
    public AnimationState Blend(string clip, float weight, AnimationLoopMode loopMode = AnimationLoopMode.Loop, float speed = 1f, float startTime = 0f, int layer = 0) =>
        Blend(ClipIndex(clip), weight, loopMode, speed, startTime, layer);

    /// <summary>Stops every clip (a command).</summary>
    public void Stop()
    {
        Send(new NAnimCommand { Op = 3 });
        lock (states)
        {
            foreach (AnimationState s in states)
            {
                s.StoppedHere = true;
            }

            states.Clear();
        }
    }

    /// <summary>Stops the clips of a layer (a command).</summary>
    /// <param name="layer">The layer.</param>
    public void Stop(int layer)
    {
        Send(new NAnimCommand { Op = 4, Layer = layer });
        StopLayerHere(layer);
    }

    /// <summary>Stops one state (a command).</summary>
    /// <param name="state">The state.</param>
    public void Stop(AnimationState state)
    {
        ArgumentNullException.ThrowIfNull(state);
        Send(new NAnimCommand { Op = 5, StateId = state.Id });
        state.StoppedHere = true;
        lock (states)
        {
            states.Remove(state);
        }
    }

    /// <summary>The newest frame whose states were read.</summary>
    internal ulong LastPublishedFrame
    {
        get
        {
            Refresh();
            return publishedFrame;
        }
    }

    internal void SetState(AnimationState state, uint mask, float speed, bool paused, float time) =>
        Send(new NAnimCommand { Op = 6, StateId = state.Id, SetMask = mask, Speed = speed, Paused = Interop.Native.Flag(paused), Time = time });

    internal void FadeState(AnimationState state, float weight, float duration, bool stopWhenZero) =>
        Send(new NAnimCommand { Op = 7, StateId = state.Id, Weight = weight, FadeDuration = duration, StopWhenZero = Interop.Native.Flag(stopWhenZero) });

    /// <summary>The published values of a state, from the last frame (read once per frame).</summary>
    internal bool TryGetPublished(uint id, out NAnimState state)
    {
        Refresh();
        foreach (NAnimState s in published)
        {
            if (s.StateId == id)
            {
                state = s;
                return true;
            }
        }

        state = default;
        return false;
    }

    /// <summary>A state by id, for the event pump (null when it is not one of this player's).</summary>
    internal AnimationState StateById(uint id)
    {
        lock (states)
        {
            foreach (AnimationState s in states)
            {
                if (s.Id == id)
                {
                    return s;
                }
            }
        }

        return null;
    }

    private unsafe void Refresh()
    {
        if (instance.IsDisposed)
        {
            return;
        }

        FrameInput latest = instance.Session.LatestFrame;
        ulong now = latest?.Frame ?? 0;
        if (readAtFrame == now && now != 0)
        {
            return;
        }

        NAnimState[] buffer = new NAnimState[MaxStates * 2];
        uint count;
        ulong frame;
        fixed (NAnimState* p = buffer)
        {
            NativeCall.Check(NativeMethods.cbhmd_anim_states_read(instance.Session.Native, instance.Handle, p, (uint)buffer.Length, &count, &frame), "Reading animation states");
        }

        published = buffer.AsSpan(0, (int)count).ToArray();
        publishedFrame = frame;
        readAtFrame = now;
    }

    private List<AnimationState> ActiveStates()
    {
        List<AnimationState> active = new List<AnimationState>();
        lock (states)
        {
            states.RemoveAll(s => !s.IsActive);
            active.AddRange(states);
        }

        return active;
    }

    private void StopLayerHere(int layer)
    {
        lock (states)
        {
            foreach (AnimationState s in states)
            {
                if (s.Layer == layer)
                {
                    s.StoppedHere = true;
                }
            }

            states.RemoveAll(s => s.Layer == layer);
        }
    }

    private AnimationState Start(uint op, int clip, AnimationLoopMode loopMode, float speed, float startTime, int layer, float fadeOrWeight, float startWeight)
    {
        if ((uint)clip >= (uint)Model.Animations.Count)
        {
            throw new ArgumentOutOfRangeException(nameof(clip), "The model has " + Model.Animations.Count + " clips.");
        }

        uint id = ++nextId;
        Send(new NAnimCommand
        {
            Op = op,
            StateId = id,
            Clip = clip,
            LoopMode = (uint)loopMode,
            Speed = speed,
            StartTime = startTime,
            Layer = layer,
            FadeDuration = op == 1 ? fadeOrWeight : 0f,
            Weight = op == 2 ? fadeOrWeight : 1f,
        });
        FrameInput latest = instance.Session.LatestFrame;
        AnimationState state = new AnimationState(this, id, Model.Animations[clip], loopMode, speed, startTime, layer, startWeight, latest?.Frame ?? 0);
        lock (states)
        {
            states.Add(state);
        }

        readAtFrame = ulong.MaxValue;
        return state;
    }

    private int ClipIndex(string clip)
    {
        ArgumentNullException.ThrowIfNull(clip);
        int index = Model.FindAnimation(clip);
        if (index < 0)
        {
            throw new ArgumentException("The model has no clip called '" + clip + "'.", nameof(clip));
        }

        return index;
    }

    private unsafe void Send(NAnimCommand command)
    {
        instance.ThrowIfDisposed();
        command.Size = (uint)sizeof(NAnimCommand);
        NativeCall.Check(NativeMethods.cbhmd_anim_command(instance.Session.Native, instance.Handle, &command), "Sending an animation command");
    }

    private void SendPlayer(float speed, bool paused, int maxStates)
    {
        instance.ThrowIfDisposed();
        NativeCall.Check(NativeMethods.cbhmd_anim_player_set(instance.Session.Native, instance.Handle, speed, Interop.Native.Flag(paused), (uint)maxStates), "Setting the animation player");
    }
}
