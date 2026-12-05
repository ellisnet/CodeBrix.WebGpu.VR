using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using ForestGame.Rules.Maths;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Manifest;
using ForestGame.Sound.Mixing;

namespace ForestGame.Sound.Voices;

/// <summary>One of the Avian's wing-beat loops: whole beats at a beat rate, starting at wing phase 0.</summary>
/// <param name="Clip">The loop's samples.</param>
/// <param name="Beats">Whole wing beats in the loop.</param>
/// <param name="BeatsPerSecond">The beat rate it was rendered at.</param>
public sealed record WingLoop(SoundClip Clip, int Beats, float BeatsPerSecond)
{
    /// <summary>Frames per wing beat.</summary>
    public double FramesPerBeat => (double)Clip.Frames / Beats;

    /// <summary>Whether this is the hover loop (the presence of Her hovering in front of the player).</summary>
    public bool IsHover => Clip.Entry.Id.EndsWith("-hover", StringComparison.Ordinal);

    /// <summary>The Avian's loops, read from the manifest's avian-wings group (beats and rate from each loop's content).</summary>
    /// <param name="bank">The sounds.</param>
    /// <returns>The loops.</returns>
    /// <exception cref="InvalidDataException">A loop does not state its beats.</exception>
    public static IReadOnlyList<WingLoop> From(SoundBank bank)
        => bank.GroupClips("avian-wings").Select(c =>
        {
            Match m = Regex.Match(c.Entry.Loop?.Content ?? "", @"([0-9]+) whole wing beats at ([0-9.]+) beats per second");
            if (!m.Success)
            {
                throw new InvalidDataException($"sounds.json: {c.Entry.Id} does not state its wing beats");
            }
            return new WingLoop(c, int.Parse(m.Groups[1].Value, CultureInfo.InvariantCulture), float.Parse(m.Groups[2].Value, CultureInfo.InvariantCulture));
        }).ToList();
}

/// <summary>
/// The Avian's wing beats from the recorded loops, locked to Her animation: the wing phase runs on
/// by itself between the game's updates and is pulled smoothly towards each new value (the Rust
/// engine's phase-locked loop, pull 6 per second); the loop of the beat rate the game gives is
/// played with its read position at (whole beats + phase) times the loop's frames per beat, so
/// the whooshes stay on the wing strokes; a change of loop waits for the top of the stroke (phase
/// 0) and cross-fades (0.4 s into the hover loop, as the engine's presence change takes, else
/// 0.2 s: both from the manifest).
/// </summary>
public sealed class AvianWingsVoice : EmitterSource
{
    private const float DefaultRate = 2.2f;
    private const float Pull = 6f;

    private readonly IReadOnlyList<WingLoop> _loops;
    private readonly ScheduleRules _rules;
    private float _phase;
    private float _targetPhase;
    private float _rate = DefaultRate;
    private long _beat;
    private WingLoop _current;
    private WingLoop _previous;
    private float _fade = 1f;
    private float _fadeStep;

    /// <summary>A voice flapping at the default 2.2 beats per second.</summary>
    /// <param name="bank">The sounds.</param>
    public AvianWingsVoice(SoundBank bank)
    {
        _loops = WingLoop.From(bank);
        _rules = bank.Rules;
        _current = Nearest(_rate);
    }

    /// <summary>The loop playing now.</summary>
    public WingLoop Current => _current;

    /// <summary>The internal wing phase.</summary>
    public float Phase => _phase;

    private WingLoop Nearest(float rate)
        => _loops.OrderBy(l => MathF.Abs(MathF.Log(MathF.Max(rate, 0.01f) / l.BeatsPerSecond))).First();

    /// <inheritdoc />
    public override void SetWing(float phase, float beatsPerSecond)
    {
        _targetPhase = phase;
        _rate = beatsPerSecond;
    }

    private static float Read(WingLoop loop, long beat, float phase)
    {
        double pos = ((beat % loop.Beats) + phase) * loop.FramesPerBeat;
        float[] s = loop.Clip.Samples;
        int n = s.Length;
        int i = (int)Math.Floor(pos);
        float t = (float)(pos - i);
        float a = s[((i % n) + n) % n];
        float b = s[(i + 1) % n];
        return a + (b - a) * t;
    }

    /// <inheritdoc />
    public override void Render(Span<float> output)
    {
        for (int k = 0; k < output.Length; k++)
        {
            // Phase-locked loop: the game's phase (extrapolated) and ours run at the game's rate;
            // ours is pulled towards it.
            _targetPhase = Glam.Fract(_targetPhase + _rate / DspMath.SR);
            float err = _targetPhase - _phase;
            if (err > 0.5f)
            {
                err -= 1f;
            }
            else if (err < -0.5f)
            {
                err += 1f;
            }
            float before = _phase;
            _phase = Glam.RemEuclid(_phase + (_rate + Pull * err) / DspMath.SR, 1f);
            if (_phase < before - 0.5f)
            {
                _beat++;
                WingLoop want = Nearest(_rate);
                if (want != _current)
                {
                    _previous = _current;
                    _current = want;
                    float seconds = want.IsHover ? _rules.WingCrossfadeHover : _rules.WingCrossfade;
                    _fade = 0f;
                    _fadeStep = 1f / (seconds * DspMath.SR);
                }
            }
            else if (_phase > before + 0.5f && _beat > 0)
            {
                _beat--;
            }
            float y = Read(_current, _beat, _phase);
            if (_fade < 1f && _previous != null)
            {
                _fade = MathF.Min(_fade + _fadeStep, 1f);
                float fin = MathF.Sin(_fade * MathF.PI / 2f);
                float fout = MathF.Cos(_fade * MathF.PI / 2f);
                y = y * fin + Read(_previous, _beat, _phase) * fout;
            }
            output[k] = y;
        }
    }
}
