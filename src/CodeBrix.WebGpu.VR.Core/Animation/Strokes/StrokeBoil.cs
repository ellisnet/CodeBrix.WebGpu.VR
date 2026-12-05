using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Paths;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>
/// Boiling of a stroke set: <see cref="Rate"/> times a second (of the session time) every stroke is
/// drawn again moved, turned and resized by a little, each stroke differently (by its seed), the same
/// at the same time always - pausing freezes the boil, a seek shows the same jitter. The redraw
/// number is <see cref="GetEpoch"/> - the sketch helper's <see cref="SketchOptions.GetBoilStep"/>
/// rule; each stroke's jitter is four numbers in -1..1 from the reference renderer's 32-bit hash of
/// (boil seed; stroke seed, redraw number, k) for k = 0..3: the offset in x and y (times
/// <see cref="Offset"/>), the turn (times <see cref="Turn"/>), the size (1 + <see cref="Size"/> times
/// it, on the length and the width).
/// </summary>
public sealed class StrokeBoil
{
    /// <summary>Redraws per second (8 to 12 looks hand-drawn); 0 = never (no jitter at all). 10 by default.</summary>
    public float Rate { get; set; } = 10f;

    /// <summary>How far each stroke may move per redraw, set units, either way on each axis. 1 by default.</summary>
    public float Offset { get; set; } = 1f;

    /// <summary>How far each stroke may turn per redraw, degrees either way. 3 by default.</summary>
    public float Turn { get; set; } = 3f;

    /// <summary>How much each stroke's length and width may change per redraw, a fraction either way, below 1. 0.05 by default.</summary>
    public float Size { get; set; } = 0.05f;

    /// <summary>The boil's own seed (two shapes with different seeds boil differently). 0 by default.</summary>
    public uint Seed { get; set; }

    /// <summary>A copy.</summary>
    /// <returns>The copy.</returns>
    public StrokeBoil Clone() => new StrokeBoil { Rate = Rate, Offset = Offset, Turn = Turn, Size = Size, Seed = Seed };

    /// <summary>The redraw number at a time: <c>floor(seconds x rate)</c> - 0 when the rate is 0 or below or not finite, or the time not finite.</summary>
    /// <param name="seconds">The time.</param>
    /// <param name="rate">Redraws per second.</param>
    /// <returns>The redraw number.</returns>
    public static long GetEpoch(double seconds, float rate) => SketchOptions.GetBoilStep(seconds, rate);

    //The checks a shape makes: every value finite, rate, offset, turn and size not negative, size below 1
    internal void Validate()
    {
        static bool Ok(float v) => Single.IsFinite(v) && v >= 0f;
        if (!Ok(Rate) || !Ok(Offset) || !Ok(Turn) || !Ok(Size) || Size >= 1f)
        {
            throw new ArgumentException("A stroke boil's rate, offset, turn and size must be finite and not negative, and its size below 1.");
        }
    }
}
