using System;
using System.Collections.Generic;
using CodeBrix.WebGpu.VR.Graphics;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Animation;

/// <summary>
/// TEST-ONLY: the bookkeeping of source A's AnimationPlayer and AnimationState (CodeBrix.WebGpu.Graphics, pure C#):
/// playheads, loop counts, finish flags, weights and fades, the layer rules of Play / CrossFade / Blend / Stop and the
/// state limit - copied line for line, without the pose evaluation (which the native player does). The native player's
/// published Time and Weight are checked against it, driven with the same deltas.
/// </summary>
internal sealed class ReferencePlayer
{
    private readonly IReadOnlyList<ModelAnimation> clips;
    private readonly List<ReferenceState> active = new List<ReferenceState>();

    public ReferencePlayer(IReadOnlyList<ModelAnimation> clips) => this.clips = clips;

    public float Speed { get; set; } = 1f;

    public bool Paused { get; set; }

    public int StateLimit { get; set; } = 8;

    public IReadOnlyList<ReferenceState> States => active;

    public List<ReferenceState> Finished { get; } = new List<ReferenceState>();

    public ReferenceState Play(int clip, AnimationLoopMode loopMode = AnimationLoopMode.Loop, float speed = 1f, float startTime = 0f, int layer = 0)
    {
        Stop(layer);
        return Start(clips[clip], loopMode, speed, startTime, 1f, layer);
    }

    public ReferenceState CrossFade(int clip, float duration, AnimationLoopMode loopMode = AnimationLoopMode.Loop, float speed = 1f, float startTime = 0f, int layer = 0)
    {
        if (duration <= 0f) return Play(clip, loopMode, speed, startTime, layer);
        foreach (ReferenceState state in active.ToArray())
        {
            if (state.Layer == layer) state.FadeTo(0f, duration, true);
        }

        ReferenceState started = Start(clips[clip], loopMode, speed, startTime, 0f, layer);
        started.FadeTo(1f, duration);
        return started;
    }

    public ReferenceState Blend(int clip, float weight, AnimationLoopMode loopMode = AnimationLoopMode.Loop, float speed = 1f, float startTime = 0f, int layer = 0) =>
        Start(clips[clip], loopMode, speed, startTime, weight, layer);

    public void Stop() => active.Clear();

    public void Stop(int layer) => active.RemoveAll(s => s.Layer == layer);

    public void Stop(ReferenceState state) => active.Remove(state);

    public void Update(float deltaSeconds)
    {
        if (active.Count == 0) return;
        float seconds = Paused ? 0f : deltaSeconds * Speed;
        foreach (ReferenceState state in active)
        {
            state.ClearFlags();
            state.Advance(seconds * state.Speed);
        }

        for (int index = active.Count - 1; index >= 0; index--)
        {
            if (active[index].AdvanceFade(seconds)) active.RemoveAt(index);
        }

        foreach (ReferenceState state in active)
        {
            if (state.FinishedThisUpdate) Finished.Add(state);
        }
    }

    private ReferenceState Start(ModelAnimation clip, AnimationLoopMode loopMode, float speed, float startTime, float weight, int layer)
    {
        if (active.Count >= StateLimit)
        {
            int victim = -1;
            for (int index = 0; index < active.Count; index++)
            {
                if (active[index].StopsWhenFaded && (victim < 0 || active[index].Weight < active[victim].Weight)) victim = index;
            }

            if (victim < 0) throw new InvalidOperationException("limit");
            active.RemoveAt(victim);
        }

        ReferenceState state = new ReferenceState(this, clip, loopMode, speed, startTime, weight, layer);
        active.Add(state);
        return state;
    }
}

/// <summary>TEST-ONLY: source A's AnimationState bookkeeping (see <see cref="ReferencePlayer"/>).</summary>
internal sealed class ReferenceState
{
    private readonly ReferencePlayer player;
    private float phase;
    private float fadeRate;
    private float fadeTarget;

    public ReferenceState(ReferencePlayer player, ModelAnimation clip, AnimationLoopMode loopMode, float speed, float startTime, float weight, int layer)
    {
        this.player = player;
        Clip = clip;
        LoopMode = loopMode;
        Speed = speed;
        Layer = layer;
        Weight = Math.Max(0f, weight);
        Seek(startTime);
    }

    public ModelAnimation Clip { get; }

    public AnimationLoopMode LoopMode { get; }

    public float Speed { get; set; }

    public bool Paused { get; set; }

    public int Layer { get; }

    public float Weight { get; private set; }

    public float Time { get; private set; }

    public int LoopCount { get; private set; }

    public bool IsFinished { get; private set; }

    public bool FinishedThisUpdate { get; private set; }

    public bool StopsWhenFaded { get; private set; }

    public bool IsFading => fadeRate != 0f;

    private float Duration => Clip.Duration;

    public void FadeTo(float weight, float duration, bool stopWhenZero = false)
    {
        weight = Math.Max(0f, weight);
        if (duration <= 0f || weight == Weight)
        {
            Weight = weight;
            fadeRate = 0f;
            StopsWhenFaded = stopWhenZero && weight == 0f;
            if (StopsWhenFaded) player.Stop(this);
            return;
        }

        fadeTarget = weight;
        fadeRate = (weight - Weight) / duration;
        StopsWhenFaded = stopWhenZero;
    }

    public void ClearFlags() => FinishedThisUpdate = false;

    public void Advance(float seconds)
    {
        if (Paused || seconds == 0f || float.IsNaN(seconds)) return;
        float duration = Duration;
        switch (LoopMode)
        {
            case AnimationLoopMode.Once:
                if (IsFinished) return;
                phase += seconds;
                if (phase >= duration || (seconds < 0f && phase <= 0f))
                {
                    phase = phase >= duration ? duration : 0f;
                    IsFinished = true;
                    FinishedThisUpdate = true;
                }

                Time = phase;
                return;
            case AnimationLoopMode.PingPong:
            {
                float period = 2f * duration;
                phase += seconds;
                if (phase >= period || phase < 0f) LoopCount += Wrap(ref phase, period);
                Time = phase > duration ? period - phase : phase;
                return;
            }

            default:
                phase += seconds;
                if (phase >= duration || phase < 0f) LoopCount += Wrap(ref phase, duration);
                Time = phase;
                return;
        }
    }

    public bool AdvanceFade(float seconds)
    {
        if (fadeRate == 0f || seconds <= 0f) return false;
        float next = Weight + (fadeRate * seconds);
        if ((fadeRate > 0f && next >= fadeTarget) || (fadeRate < 0f && next <= fadeTarget))
        {
            Weight = fadeTarget;
            fadeRate = 0f;
            return StopsWhenFaded && fadeTarget == 0f;
        }

        Weight = next;
        return false;
    }

    private void Seek(float time)
    {
        float duration = Duration;
        switch (LoopMode)
        {
            case AnimationLoopMode.Once:
                phase = Math.Clamp(time, 0f, duration);
                IsFinished = time >= duration;
                Time = phase;
                return;
            case AnimationLoopMode.PingPong:
            {
                float period = 2f * duration;
                phase = time;
                if (phase >= period || phase < 0f) Wrap(ref phase, period);
                Time = phase > duration ? period - phase : phase;
                return;
            }

            default:
                phase = time;
                if (phase >= duration || phase < 0f) Wrap(ref phase, duration);
                Time = phase;
                return;
        }
    }

    private static int Wrap(ref float value, float period)
    {
        float cycles = MathF.Floor(value / period);
        value -= cycles * period;
        if (value >= period || value < 0f) value = 0f;
        return (int)Math.Min(Math.Abs(cycles), int.MaxValue);
    }
}
