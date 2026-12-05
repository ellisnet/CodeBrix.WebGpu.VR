using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Planes;

namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>
/// Rain on a <see cref="RippleField"/> as a FUNCTION OF TIME. THE RULE: session second <c>k</c> (the
/// window <c>k &lt;= t &lt; k + 1</c>, k a whole number, negative too) holds a Poisson(<see cref="Rate"/>)
/// number of drops, counted by Knuth's method on <c>DrawingRandom.ForKey(seed, k)</c>; then, from the
/// same sequence and per drop in this order, its time (uniform in the window), its x and y (uniform
/// in <see cref="Area"/>, or in the field's place when it is null), its strength and its size
/// (uniform in their ranges). A drop whose time is before <see cref="Start"/> or at or after
/// <see cref="End"/> is left out (the others keep their places). The drops alive at a time come
/// from the windows <c>floor(t - life) .. floor(t)</c> only, so seeking to any time shows exactly
/// the rain that playing to it shows. The defaults: rate 2, start 0, no end, strength 0.4..1, size
/// 0.7..1.3, the field's place, seed 0.
/// </summary>
public sealed class RippleRain
{
    /// <summary>The highest rate (drops per second) rain may have.</summary>
    public const float MaxRate = 200f;

    /// <summary>Rain with the defaults.</summary>
    public RippleRain()
    {
    }

    /// <summary>Rain of <paramref name="rate"/> drops per second from <paramref name="seed"/>, with the other defaults.</summary>
    /// <param name="rate">Drops per second on average, 0 to <see cref="MaxRate"/>.</param>
    /// <param name="seed">The seed.</param>
    public RippleRain(float rate, long seed)
    {
        Rate = rate;
        Seed = seed;
    }

    /// <summary>Drops per second on average, 0 to <see cref="MaxRate"/>. 2.</summary>
    public float Rate { get; set; } = 2f;

    /// <summary>Session seconds the rain starts. 0.</summary>
    public double Start { get; set; }

    /// <summary>Session seconds it stops (drops already fallen still spread and fade); <c>null</c> = never.</summary>
    public double? End { get; set; }

    /// <summary>The lowest strength a drop is drawn with (1 = the field's height). 0.4.</summary>
    public float MinStrength { get; set; } = 0.4f;

    /// <summary>The highest strength a drop is drawn with. 1.</summary>
    public float MaxStrength { get; set; } = 1f;

    /// <summary>The smallest size a drop is drawn with (it scales the wavelength). 0.7.</summary>
    public float MinSize { get; set; } = 0.7f;

    /// <summary>The largest size a drop is drawn with. 1.3.</summary>
    public float MaxSize { get; set; } = 1.3f;

    /// <summary>Where drops fall, calibrated units; <c>null</c> = the field's place.</summary>
    public RectangleF? Area { get; set; }

    /// <summary>The seed. 0.</summary>
    public long Seed { get; set; }

    /// <summary>A copy of this rain.</summary>
    /// <returns>The copy.</returns>
    public RippleRain Clone() => (RippleRain)MemberwiseClone();

    //Checks the rain; the message says what to change
    internal void Validate()
    {
        if (!(Rate >= 0f && Rate <= MaxRate))
        {
            throw new ArgumentException($"The rain's rate must be 0 to {MaxRate} drops per second (it is {Rate}).");
        }
        if (!Double.IsFinite(Start)) { throw new ArgumentException("The rain's start must be a finite number of seconds."); }
        if (End.HasValue && !(Double.IsFinite(End.Value) && End.Value >= Start))
        {
            throw new ArgumentException($"The rain's end must be a finite time at or after its start ({Start}); it is {End.Value}.");
        }
        if (!(Single.IsFinite(MinStrength) && Single.IsFinite(MaxStrength) && MinStrength >= 0f && MinStrength <= MaxStrength))
        {
            throw new ArgumentException($"The rain's strength range must be finite, at least 0 and low to high (it is {MinStrength} to {MaxStrength}).");
        }
        if (!(Single.IsFinite(MinSize) && Single.IsFinite(MaxSize) && MinSize > 0f && MinSize <= MaxSize))
        {
            throw new ArgumentException($"The rain's size range must be finite, above 0 and low to high (it is {MinSize} to {MaxSize}).");
        }
        if (Area.HasValue && !RippleField.IsUsablePlace(Area.Value))
        {
            throw new ArgumentException("The rain's area must be a finite rectangle with an area (or null for the field's place).");
        }
    }

    //The drops of window k (seconds k..k + 1), in the order they were drawn, start and end applied
    internal void Window(long k, RectangleF place, List<RippleDrop> output)
    {
        double windowStart = k;
        if (windowStart + 1.0 <= Start) { return; }
        if (End.HasValue && windowStart >= End.Value) { return; }
        DrawingRandom random = DrawingRandom.ForKey(Seed, k);
        int count = Poisson(random, Rate);
        RectangleF area = Area ?? place;
        for (int i = 0; i < count; i++)
        {
            double time = windowStart + random.NextDouble();
            double x = area.X + (area.Width * random.NextDouble());
            double y = area.Y + (area.Height * random.NextDouble());
            float strength = (float)random.Uniform(MinStrength, MaxStrength);
            float size = (float)random.Uniform(MinSize, MaxSize);
            if (time < Start || (End.HasValue && time >= End.Value)) { continue; }
            output.Add(new RippleDrop(new PointF((float)x, (float)y), time) { Strength = strength, Size = size });
        }
    }

    //Knuth's Poisson count: multiply uniform numbers until the product falls to e^-mean
    private static int Poisson(DrawingRandom random, double mean)
    {
        double limit = Math.Exp(-mean);
        double product = random.NextDouble();
        int count = 0;
        while (product > limit)
        {
            count++;
            product *= random.NextDouble();
        }
        return count;
    }
}
