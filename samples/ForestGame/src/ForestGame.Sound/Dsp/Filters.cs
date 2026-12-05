using System;

namespace ForestGame.Sound.Dsp;

/// <summary>One-pole low-pass filter: y += (x - y)(1 - a).</summary>
public struct OnePoleLp
{
    /// <summary>Feedback coefficient (0 = no filtering).</summary>
    public float A;

    private float _z;

    /// <summary>A filter with the given cutoff.</summary>
    /// <param name="cutoffHz">Corner frequency, hertz.</param>
    /// <returns>The filter.</returns>
    public static OnePoleLp Create(float cutoffHz) => new OnePoleLp { A = Coefficient(cutoffHz) };

    /// <summary>The feedback coefficient for a cutoff frequency: exp(-2 pi fc / 48000).</summary>
    /// <param name="cutoffHz">Corner frequency, hertz.</param>
    /// <returns>The coefficient.</returns>
    public static float Coefficient(float cutoffHz) => MathF.Exp(-MathF.Tau * Math.Clamp(cutoffHz, 1f, DspMath.SR * 0.49f) / DspMath.SR);

    /// <summary>Changes the cutoff.</summary>
    /// <param name="cutoffHz">Corner frequency, hertz.</param>
    public void SetCutoff(float cutoffHz) => A = Coefficient(cutoffHz);

    /// <summary>Filters one sample.</summary>
    /// <param name="x">The input.</param>
    /// <returns>The output.</returns>
    public float Process(float x)
    {
        x += DspMath.DenormalGuard;
        _z = x + A * (_z - x);
        return _z;
    }
}

/// <summary>The response of a <see cref="Biquad"/>.</summary>
public enum BiquadKind
{
    /// <summary>Peaking equaliser (gain in dB at the centre).</summary>
    Peak,
    /// <summary>High shelf (gain in dB above the corner; shelf slope 1).</summary>
    HighShelf,
}

/// <summary>
/// Second-order filter section, transposed direct form II, with Robert Bristow-Johnson's
/// cookbook coefficient formulas.
/// </summary>
public struct Biquad
{
    private float _b0, _b1, _b2, _a1, _a2, _z1, _z2;

    /// <summary>The filter that passes everything unchanged (b0 = 1).</summary>
    public static Biquad Identity => new Biquad { _b0 = 1f };

    /// <summary>The normalised coefficients (b0, b1, b2, a1, a2) of a response.</summary>
    /// <param name="kind">Peak or high shelf.</param>
    /// <param name="gainDb">The gain, dB.</param>
    /// <param name="freqHz">Centre or corner frequency, hertz.</param>
    /// <param name="q">Quality (peaks).</param>
    /// <returns>Five coefficients.</returns>
    public static Coefficients Design(BiquadKind kind, float gainDb, float freqHz, float q)
    {
        float f = Math.Clamp(freqHz, 10f, DspMath.SR * 0.45f);
        float w0 = MathF.Tau * f / DspMath.SR;
        float sn = MathF.Sin(w0);
        float cs = MathF.Cos(w0);
        q = MathF.Max(q, 0.05f);
        float alpha = sn / (2f * q);
        float b0, b1, b2, a0, a1, a2;
        float a = MathF.Pow(10f, gainDb / 40f);
        if (kind == BiquadKind.Peak)
        {
            b0 = 1f + alpha * a;
            b1 = -2f * cs;
            b2 = 1f - alpha * a;
            a0 = 1f + alpha / a;
            a1 = -2f * cs;
            a2 = 1f - alpha / a;
        }
        else
        {
            float shelfAlpha = sn / 2f * 1.41421356237309504880168872420969808f;
            float sq = 2f * MathF.Sqrt(a) * shelfAlpha;
            b0 = a * ((a + 1f) + (a - 1f) * cs + sq);
            b1 = -2f * a * ((a - 1f) + (a + 1f) * cs);
            b2 = a * ((a + 1f) + (a - 1f) * cs - sq);
            a0 = (a + 1f) - (a - 1f) * cs + sq;
            a1 = 2f * ((a - 1f) - (a + 1f) * cs);
            a2 = (a + 1f) - (a - 1f) * cs - sq;
        }
        float inv = 1f / a0;
        return new Coefficients(b0 * inv, b1 * inv, b2 * inv, a1 * inv, a2 * inv);
    }

    /// <summary>Sets the coefficients directly, keeping the state.</summary>
    /// <param name="c">The coefficients.</param>
    public void SetCoefficients(in Coefficients c)
    {
        _b0 = c.B0;
        _b1 = c.B1;
        _b2 = c.B2;
        _a1 = c.A1;
        _a2 = c.A2;
    }

    /// <summary>Filters one sample.</summary>
    /// <param name="x">The input.</param>
    /// <returns>The output.</returns>
    public float Process(float x)
    {
        x += DspMath.DenormalGuard;
        float y = _b0 * x + _z1;
        _z1 = _b1 * x - _a1 * y + _z2;
        _z2 = _b2 * x - _a2 * y;
        return y;
    }

    /// <summary>A biquad's five normalised coefficients.</summary>
    /// <param name="B0">b0.</param>
    /// <param name="B1">b1.</param>
    /// <param name="B2">b2.</param>
    /// <param name="A1">a1.</param>
    /// <param name="A2">a2.</param>
    public readonly record struct Coefficients(float B0, float B1, float B2, float A1, float A2)
    {
        /// <summary>Each coefficient interpolated: from + (to - from) t.</summary>
        /// <param name="from">At t = 0.</param>
        /// <param name="to">At t = 1.</param>
        /// <param name="t">The position.</param>
        /// <returns>The interpolated coefficients.</returns>
        public static Coefficients Lerp(in Coefficients from, in Coefficients to, float t) => new Coefficients(
            from.B0 + (to.B0 - from.B0) * t,
            from.B1 + (to.B1 - from.B1) * t,
            from.B2 + (to.B2 - from.B2) * t,
            from.A1 + (to.A1 - from.A1) * t,
            from.A2 + (to.A2 - from.A2) * t);
    }
}

/// <summary>A first-order filter section y = b0 x + b1 x[-1] - a1 y[-1].</summary>
public struct FirstOrder
{
    /// <summary>Feed-forward coefficient of the current input.</summary>
    public float B0;
    /// <summary>Feed-forward coefficient of the previous input.</summary>
    public float B1;
    /// <summary>Feedback coefficient.</summary>
    public float A1;

    private float _x1;
    private float _y1;

    /// <summary>Filters one sample.</summary>
    /// <param name="x">The input.</param>
    /// <returns>The output.</returns>
    public float Process(float x)
    {
        x += DspMath.DenormalGuard;
        float y = B0 * x + B1 * _x1 - A1 * _y1;
        _x1 = x;
        _y1 = y;
        return y;
    }
}

/// <summary>Exponential smoothing of a control value towards a target.</summary>
public struct Smoothed
{
    /// <summary>Current value.</summary>
    public float Value;
    /// <summary>Target value.</summary>
    public float Target;

    private float _coef;

    /// <summary>Starts at <paramref name="value"/>; reaches 63 % of a step in <paramref name="timeS"/> seconds when advanced per sample.</summary>
    /// <param name="value">The start value (and target).</param>
    /// <param name="timeS">The time constant, seconds.</param>
    /// <returns>The smoother.</returns>
    public static Smoothed Create(float value, float timeS) => new Smoothed
    {
        Value = value,
        Target = value,
        _coef = 1f - MathF.Exp(-1f / (MathF.Max(timeS, 1e-5f) * DspMath.SR)),
    };

    /// <summary>Advances one sample.</summary>
    /// <returns>The new value.</returns>
    public float Next()
    {
        float d = Target - Value;
        Value = MathF.Abs(d) < 1e-9f ? Target : Value + d * _coef;
        return Value;
    }

    /// <summary>Advances <paramref name="n"/> samples at once (exactly).</summary>
    /// <param name="n">Samples.</param>
    /// <returns>The new value.</returns>
    public float Advance(int n)
    {
        float k = DspMath.PowI(1f - _coef, n);
        Value = Target + (Value - Target) * k;
        return Value;
    }
}

/// <summary>A delay line read at fractional positions with cubic (Catmull-Rom) interpolation.</summary>
public sealed class DelayLine
{
    private readonly float[] _buf;
    private readonly int _mask;
    private int _pos;

    /// <summary>A delay line holding at least <paramref name="capacity"/> samples (a power of two, at least 4).</summary>
    /// <param name="capacity">Samples.</param>
    public DelayLine(int capacity)
    {
        int n = Math.Max((int)System.Numerics.BitOperations.RoundUpToPowerOf2((uint)capacity), 4);
        _buf = new float[n];
        _mask = n - 1;
    }

    /// <summary>Writes the next sample.</summary>
    /// <param name="x">The sample.</param>
    public void Push(float x)
    {
        _pos = (_pos + 1) & _mask;
        _buf[_pos] = x;
    }

    /// <summary>The sample written <paramref name="delay"/> samples ago.</summary>
    /// <param name="delay">Samples (integer).</param>
    /// <returns>The sample.</returns>
    public float Tap(int delay) => _buf[(_pos - delay) & _mask];

    /// <summary>The signal <paramref name="delay"/> samples ago (fractional, at least 1), interpolated.</summary>
    /// <param name="delay">Samples.</param>
    /// <returns>The interpolated sample.</returns>
    public float Read(float delay)
    {
        float d = MathF.Max(delay, 1f);
        float fi = MathF.Floor(d);
        float t = d - fi;
        int i = (int)fi;
        float y0 = Tap(i - 1);
        float y1 = Tap(i);
        float y2 = Tap(i + 1);
        float y3 = Tap(i + 2);
        float c0 = y1;
        float c1 = 0.5f * (y2 - y0);
        float c2 = y0 - 2.5f * y1 + 2f * y2 - 0.5f * y3;
        float c3 = 0.5f * (y3 - y0) + 1.5f * (y1 - y2);
        return ((c3 * t + c2) * t + c1) * t + c0;
    }

    /// <summary>Clears the content.</summary>
    public void Clear() => Array.Clear(_buf);
}
