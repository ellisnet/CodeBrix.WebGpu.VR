using System;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>
/// Flow of a stroke set: every stroke is turned about its centre by <see cref="Turn"/> degrees times
/// one octave of the reference renderer's 3D gradient noise (-1..1; the pattern a
/// <c>NoiseShape</c> shows, NOT <c>DrawingNoise</c>'s) at the stroke's centre (set units times
/// <see cref="Frequency"/>) and z = time x <see cref="Speed"/> - so neighbouring strokes turn
/// together and the pattern drifts with the time. An exact function of the session time.
/// </summary>
public sealed class StrokeFlow
{
    /// <summary>The noise's seed. 0 by default.</summary>
    public uint Seed { get; set; }

    /// <summary>The noise's frequency per set unit (larger = smaller swirls), 0 or more. 0.01 by default.</summary>
    public float Frequency { get; set; } = 0.01f;

    /// <summary>How fast the pattern changes: noise z per second. 0.2 by default.</summary>
    public float Speed { get; set; } = 0.2f;

    /// <summary>The turn at noise +-1, degrees. 30 by default.</summary>
    public float Turn { get; set; } = 30f;

    /// <summary>A copy.</summary>
    /// <returns>The copy.</returns>
    public StrokeFlow Clone() => new StrokeFlow { Seed = Seed, Frequency = Frequency, Speed = Speed, Turn = Turn };

    //The checks a shape makes: frequency, speed and turn finite, frequency not negative
    internal void Validate()
    {
        if (!Single.IsFinite(Frequency) || Frequency < 0f || !Single.IsFinite(Speed) || !Single.IsFinite(Turn))
        {
            throw new ArgumentException("A stroke flow's frequency must be finite and not negative, and its speed and turn finite.");
        }
    }
}
