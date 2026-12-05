using System;

namespace ForestGame.Sound.Dsp;

/// <summary>The audio engine's small numeric helpers, computed as the Rust engine computes them.</summary>
public static class DspMath
{
    /// <summary>The sample rate of everything rendered, frames per second.</summary>
    public const int SampleRate = 48_000;

    /// <summary>The sample rate as a float.</summary>
    public const float SR = SampleRate;

    /// <summary>
    /// A tiny constant (-400 dB) added to the input of every recursive filter, so that their
    /// states never decay into subnormal numbers.
    /// </summary>
    public const float DenormalGuard = 1e-20f;

    /// <summary>Decibels to a linear gain factor.</summary>
    /// <param name="db">Decibels.</param>
    /// <returns>10^(db/20).</returns>
    public static float DbToGain(float db) => MathF.Pow(10f, db / 20f);

    /// <summary>A linear gain factor to decibels (-200 dB for silence).</summary>
    /// <param name="gain">The gain.</param>
    /// <returns>Decibels.</returns>
    public static float GainToDb(float gain) => gain <= 1e-10f ? -200f : 20f * MathF.Log10(gain);

    /// <summary>The frequency ratio of a pitch change in semitones.</summary>
    /// <param name="st">Semitones.</param>
    /// <returns>2^(st/12).</returns>
    public static float Semitones(float st) => MathF.Pow(2f, st / 12f);

    /// <summary>
    /// An integer power by repeated squaring, as Rust's <c>f32::powi</c> computes it (the
    /// compiler runtime's <c>__powisf2</c>), so that results agree to the bit.
    /// </summary>
    /// <param name="a">The base.</param>
    /// <param name="b">The exponent.</param>
    /// <returns>a^b.</returns>
    public static float PowI(float a, int b)
    {
        bool recip = b < 0;
        uint pow = (uint)Math.Abs((long)b);
        float mul = 1f;
        while (true)
        {
            if ((pow & 1) != 0)
            {
                mul *= a;
            }
            pow >>= 1;
            if (pow == 0)
            {
                break;
            }
            a *= a;
        }
        return recip ? 1f / mul : mul;
    }
}
