using System;
using ForestGame.Sound.Dsp;

namespace ForestGame.Sound.Mixing;

/// <summary>Reverberation settings.</summary>
/// <param name="Rt60">Decay time to -60 dB at low frequencies, seconds.</param>
/// <param name="DampingHz">Corner of the damping low-pass in each line, hertz.</param>
/// <param name="Wet">Output level.</param>
public readonly record struct ReverbSettings(float Rt60, float DampingHz, float Wet);

/// <summary>
/// A feedback delay network reverberator (the Rust engine's, operation for operation): eight
/// delay lines (1031 to 2953 samples) mixed by a Hadamard matrix scaled by 1/sqrt(8), each with
/// a per-line gain for the decay time and a one-pole damping low-pass; a 9 kHz input low-pass and
/// a 12.5 ms pre-delay; even lines feed the left output, odd lines the right. Settings glide with
/// a one-second time constant (per-line gains recomputed every 64 samples).
/// </summary>
public sealed class Reverb
{
    private const int Lines = 8;
    private static readonly int[] Lengths = { 1031, 1327, 1523, 1801, 2053, 2311, 2633, 2953 };

    private readonly DelayLine[] _lines = new DelayLine[Lines];
    private readonly OnePoleLp[] _damp = new OnePoleLp[Lines];
    private Smoothed _rt60;
    private Smoothed _damping;
    private Smoothed _wet;
    private readonly DelayLine _predelay = new DelayLine(2048);
    private OnePoleLp _inputLp = OnePoleLp.Create(9_000f);
    private readonly float[] _gains = new float[Lines];
    private readonly float[] _v = new float[Lines];
    private int _counter;

    /// <summary>A reverberator starting at <paramref name="s"/> (all delay memory allocated here).</summary>
    /// <param name="s">The settings.</param>
    public Reverb(ReverbSettings s)
    {
        for (int k = 0; k < Lines; k++)
        {
            _lines[k] = new DelayLine(Lengths[k] + 2);
            _damp[k] = OnePoleLp.Create(s.DampingHz);
        }
        _rt60 = Smoothed.Create(s.Rt60, 1f);
        _damping = Smoothed.Create(s.DampingHz, 1f);
        _wet = Smoothed.Create(s.Wet, 1f);
        UpdateGains();
    }

    /// <summary>Glides to new settings (over about a second).</summary>
    /// <param name="s">The settings.</param>
    public void Set(ReverbSettings s)
    {
        _rt60.Target = s.Rt60;
        _damping.Target = s.DampingHz;
        _wet.Target = s.Wet;
    }

    private void UpdateGains()
    {
        float rt = MathF.Max(_rt60.Value, 0.05f);
        for (int k = 0; k < Lines; k++)
        {
            _gains[k] = MathF.Pow(10f, -3f * Lengths[k] / (rt * DspMath.SR));
        }
        float d = _damping.Value;
        for (int k = 0; k < Lines; k++)
        {
            _damp[k].SetCutoff(d);
        }
    }

    /// <summary>Processes a block: mono <paramref name="input"/>, added to the outputs.</summary>
    /// <param name="input">The send signal.</param>
    /// <param name="outL">Left output (added to).</param>
    /// <param name="outR">Right output (added to).</param>
    public void Process(ReadOnlySpan<float> input, Span<float> outL, Span<float> outR)
    {
        float scale = 1f / MathF.Sqrt(Lines);
        float[] v = _v;
        for (int i = 0; i < input.Length; i++)
        {
            if (_counter == 0)
            {
                _rt60.Advance(64);
                _damping.Advance(64);
                UpdateGains();
            }
            _counter = (_counter + 1) % 64;
            float wet = _wet.Next();
            _predelay.Push(_inputLp.Process(input[i]));
            float x = _predelay.Tap(600);
            for (int k = 0; k < Lines; k++)
            {
                v[k] = _damp[k].Process(_lines[k].Tap(Lengths[k]) * _gains[k]);
            }
            // Fast Hadamard transform (orthogonal after scaling by 1/sqrt(8)).
            for (int h = 1; h < Lines; h *= 2)
            {
                for (int j = 0; j < Lines; j += h * 2)
                {
                    for (int k = j; k < j + h; k++)
                    {
                        float a = v[k], b = v[k + h];
                        v[k] = a + b;
                        v[k + h] = a - b;
                    }
                }
            }
            float l = 0f;
            float r = 0f;
            for (int k = 0; k < Lines; k++)
            {
                float y = v[k] * scale;
                _lines[k].Push(y + x);
                if (k % 2 == 0)
                {
                    l += y;
                }
                else
                {
                    r += y;
                }
            }
            outL[i] += l * wet * 0.5f;
            outR[i] += r * wet * 0.5f;
        }
    }
}
