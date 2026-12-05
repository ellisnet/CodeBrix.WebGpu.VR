using System;
using System.Collections.Generic;
using ForestGame.Rules.Sim;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Manifest;
using ForestGame.Sound.Mixing;

namespace ForestGame.Sound.Voices;

/// <summary>
/// One animal's voice from the recorded calls: the Rust engine's call timing, with the call
/// files chosen by the manifest's weights. Its first call comes after U(0.2, 1.6) s (drawn exactly
/// as the Rust engine draws it, from the same seed); each call is a file of the species' calling
/// (or, while carried, held) group, chosen with the game's odds, transposed by the individual's
/// pitch plus a per-call wobble (as a playback rate), at the individual's level times the
/// loudness rule; the next call starts the call's length plus a pause later (the pause rule:
/// the species' mean pause times a random factor, longer while held, divided by the tempo and the
/// intensity term). All numbers come from the manifest (<see cref="ScheduleRules"/>).
/// </summary>
public sealed class AnimalVoice : EmitterSource
{
    private readonly Species _species;
    private readonly Variation _variation;
    private readonly IReadOnlyList<SoundClip> _calls;
    private readonly IReadOnlyList<SoundClip> _heldCalls;
    private readonly ScheduleRules _rules;
    private readonly float _meanPause;
    private readonly float _pitch;
    private readonly float _level;
    private readonly List<SamplePlayer> _sounding = new List<SamplePlayer>();
    private AudioRng _rng;
    private int _countdown;
    private bool _held;
    private float _intensity = 0.3f;

    /// <summary>A voice for one individual.</summary>
    /// <param name="bank">The sounds.</param>
    /// <param name="species">The species.</param>
    /// <param name="held">Whether it starts carried.</param>
    /// <param name="variation">The individual's variation.</param>
    public AnimalVoice(SoundBank bank, Species species, bool held, Variation variation)
    {
        _species = species;
        _variation = variation;
        _held = held;
        _rules = bank.Rules;
        SpeciesCalls calls = bank.Rules.Species[species];
        _calls = bank.GroupClips(calls.CallGroup);
        _heldCalls = bank.GroupClips(calls.HeldGroup);
        _meanPause = calls.MeanPause;
        _rng = new AudioRng(unchecked(variation.Seed * 31UL + (ulong)EngineSpeciesIndex(species)));
        float first = _rng.Range(_rules.FirstCall.Lo, _rules.FirstCall.Hi);
        _countdown = (int)(first * DspMath.SR);
        _pitch = DspMath.Semitones(variation.PitchSemitones);
        _level = DspMath.DbToGain(variation.LevelDb);
    }

    /// <summary>The species' number in the Rust audio engine's own order (raccoon, bunny, fox, deer, beaver), which seeds the voice.</summary>
    /// <param name="s">The species.</param>
    /// <returns>0 to 4.</returns>
    public static int EngineSpeciesIndex(Species s) => s switch
    {
        Species.Raccoon => 0,
        Species.Bunny => 1,
        Species.Fox => 2,
        Species.Deer => 3,
        _ => 4,
    };

    /// <summary>Whether it is carried (its calmer calls).</summary>
    public bool Held => _held;

    /// <summary>Samples until the next call starts.</summary>
    public int Countdown => _countdown;

    /// <summary>The calls started so far: file id, playback rate, gain and the frame each started at.</summary>
    public List<(string Id, float Rate, float Gain, long Frame)> CallLog { get; } = new List<(string, float, float, long)>();

    private long _frame;

    /// <inheritdoc />
    public override void SetHeld(bool held)
    {
        if (held != _held)
        {
            _held = held;
            // React soon to the change, but not abruptly.
            _countdown = Math.Min(_countdown, (int)(_rng.Range(_rules.HeldSwitch.Lo, _rules.HeldSwitch.Hi) * DspMath.SR));
        }
    }

    /// <inheritdoc />
    public override void SetIntensity(float value) => _intensity = value;

    private static SoundClip Choose(IReadOnlyList<SoundClip> clips, float u)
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

    private void NextCall()
    {
        SoundClip clip = Choose(_held ? _heldCalls : _calls, _rng.Unit());
        float ratio = _pitch * DspMath.Semitones(_rng.Range(_rules.CallTranspose.Lo, _rules.CallTranspose.Hi));
        float loud = _held ? _rules.HeldLoud : _rules.LoudBase + _rules.LoudSlope * _intensity;
        var player = new SamplePlayer(clip.Samples, ratio, _level * loud);
        _sounding.Add(player);
        CallLog.Add((clip.Entry.Id, ratio, _level * loud, _frame));
        float length = player.Seconds;
        float pause = _meanPause * _rng.Range(_rules.PauseFactor.Lo, _rules.PauseFactor.Hi);
        if (_held)
        {
            pause *= _rules.HeldPauseFactor;
        }
        pause /= Math.Clamp(_variation.Tempo, _rules.TempoClamp.Lo, _rules.TempoClamp.Hi) * (_rules.IntensityBase + _rules.IntensitySlope * _intensity);
        _countdown = (int)((length + pause) * DspMath.SR);
    }

    /// <inheritdoc />
    public override void Render(Span<float> output)
    {
        output.Clear();
        int done = 0;
        while (done < output.Length)
        {
            if (_countdown == 0)
            {
                NextCall();
            }
            int n = Math.Min(output.Length - done, _countdown);
            Span<float> part = output.Slice(done, n);
            foreach (SamplePlayer p in _sounding)
            {
                p.RenderAdd(part);
            }
            _sounding.RemoveAll(p => !p.Busy);
            _countdown -= n;
            done += n;
            _frame += n;
        }
    }
}
