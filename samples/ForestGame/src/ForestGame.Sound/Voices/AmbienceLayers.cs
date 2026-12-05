using System;
using System.Collections.Generic;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Manifest;
using ForestGame.Sound.Mixing;

namespace ForestGame.Sound.Voices;

/// <summary>Plays a stereo clip as a seamless loop.</summary>
internal sealed class StereoLoop
{
    private readonly float[] _samples;
    private readonly int _frames;
    private int _position;

    public StereoLoop(SoundClip clip)
    {
        _samples = clip.Samples;
        _frames = clip.Frames;
    }

    public (float Left, float Right) Next()
    {
        float l = _samples[2 * _position];
        float r = _samples[2 * _position + 1];
        _position = (_position + 1) % _frames;
        return (l, r);
    }
}

/// <summary>Picks a clip of a group with the manifest's weights.</summary>
internal static class Weighted
{
    public static SoundClip Choose(IReadOnlyList<SoundClip> clips, float u)
    {
        double acc = 0;
        foreach (SoundClip c in clips)
        {
            acc += c.Entry.Variant?.Weight ?? 1.0 / clips.Count;
            if (u < acc)
            {
                return c;
            }
        }
        return clips[clips.Count - 1];
    }
}

/// <summary>
/// The forest's background: the forest bed (a seamless stereo loop of wind and leaves, left to
/// the left ear, right to the right) and faint distant birds: a phrase (one of the manifest's
/// variants, by weight) at the manifest's first time and then at its random intervals, panned
/// at random with equal-power panning times the manifest's gain, and sent to the reverberation.
/// </summary>
public sealed class ForestLayer : AmbienceLayer
{
    private readonly StereoLoop _bed;
    private readonly IReadOnlyList<SoundClip> _birds;
    private readonly ScheduleRules _rules;
    private readonly bool _withBirds;
    private SamplePlayer _bird;
    private float _birdPan;
    private int _birdCount;
    private AudioRng _rng = new AudioRng(0xF0_5E57);

    /// <summary>The forest's layer.</summary>
    /// <param name="bank">The sounds.</param>
    /// <param name="birds">Whether the faint distant birds sound (the game's default: yes).</param>
    public ForestLayer(SoundBank bank, bool birds = true)
    {
        _bed = new StereoLoop(bank.Clip("forest-bed"));
        _birds = bank.GroupClips("ambience-forest-birds");
        _rules = bank.Rules;
        _withBirds = birds;
        _birdCount = (int)(_rules.BirdFirst * DspMath.SR);
    }

    /// <summary>Bird phrases started so far (file id, pan).</summary>
    public List<(string Id, float Pan)> BirdLog { get; } = new List<(string, float)>();

    /// <inheritdoc />
    public override void Render(float gain, Span<float> left, Span<float> right, Span<float> send)
    {
        int n = left.Length;
        for (int i = 0; i < n; i++)
        {
            (float l, float r) = _bed.Next();
            left[i] += l * gain;
            right[i] += r * gain;
        }
        if (!_withBirds)
        {
            return;
        }
        if (_birdCount <= n)
        {
            SoundClip clip = Weighted.Choose(_birds, _rng.Unit());
            _bird = new SamplePlayer(clip.Samples);
            _birdPan = _rng.Range(_rules.BirdPan.Lo, _rules.BirdPan.Hi);
            _birdCount = (int)(_rng.Range(_rules.BirdEvery.Lo, _rules.BirdEvery.Hi) * DspMath.SR);
            BirdLog.Add((clip.Entry.Id, _birdPan));
        }
        else
        {
            _birdCount -= n;
        }
        if (_bird != null && _bird.Busy)
        {
            Span<float> mono = stackalloc float[n];
            _bird.RenderAdd(mono);
            float a = (_birdPan + 1f) * (MathF.PI / 4f);
            float gr = MathF.Sin(a), gl = MathF.Cos(a);
            for (int i = 0; i < n; i++)
            {
                float x = mono[i] * gain;
                left[i] += x * gl * _rules.BirdGain;
                right[i] += x * gr * _rules.BirdGain;
                send[i] += x * _rules.BirdSend;
            }
        }
    }
}

/// <summary>
/// The temple's background: the drone (a seamless stereo loop; left plus right sent to the
/// reverberation at the manifest's level) and soft bells (one of four notes, by weight) at the
/// manifest's first time and random intervals, panned at random, sent to the reverberation.
/// </summary>
public sealed class TempleLayer : AmbienceLayer
{
    private readonly StereoLoop _drone;
    private readonly IReadOnlyList<SoundClip> _bells;
    private readonly ScheduleRules _rules;
    private SamplePlayer _bell;
    private float _bellPan;
    private int _bellCount;
    private AudioRng _rng = new AudioRng(0x7E_3B1E);

    /// <summary>The temple's layer.</summary>
    /// <param name="bank">The sounds.</param>
    public TempleLayer(SoundBank bank)
    {
        _drone = new StereoLoop(bank.Clip("temple-drone"));
        _bells = bank.GroupClips("ambience-temple-bells");
        _rules = bank.Rules;
        _bellCount = (int)(_rules.BellFirst * DspMath.SR);
    }

    /// <summary>Bells rung so far (file id, pan).</summary>
    public List<(string Id, float Pan)> BellLog { get; } = new List<(string, float)>();

    /// <inheritdoc />
    public override void Render(float gain, Span<float> left, Span<float> right, Span<float> send)
    {
        int n = left.Length;
        for (int i = 0; i < n; i++)
        {
            (float l, float r) = _drone.Next();
            left[i] += l * gain;
            right[i] += r * gain;
            send[i] += (l + r) * gain * _rules.DroneSend;
        }
        if (_bellCount <= n)
        {
            SoundClip clip = Weighted.Choose(_bells, _rng.Unit());
            _bell = new SamplePlayer(clip.Samples);
            _bellPan = _rng.Range(_rules.BellPan.Lo, _rules.BellPan.Hi);
            _bellCount = (int)(_rng.Range(_rules.BellEvery.Lo, _rules.BellEvery.Hi) * DspMath.SR);
            BellLog.Add((clip.Entry.Id, _bellPan));
        }
        else
        {
            _bellCount -= n;
        }
        if (_bell != null && _bell.Busy)
        {
            Span<float> mono = stackalloc float[n];
            _bell.RenderAdd(mono);
            float a = (_bellPan + 1f) * (MathF.PI / 4f);
            float gr = MathF.Sin(a), gl = MathF.Cos(a);
            for (int i = 0; i < n; i++)
            {
                float x = mono[i] * gain;
                left[i] += x * gl;
                right[i] += x * gr;
                send[i] += x * _rules.BellSend;
            }
        }
    }
}
