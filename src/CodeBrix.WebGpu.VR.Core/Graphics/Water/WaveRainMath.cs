using System;
using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics.Water;

/// <summary>
/// The CPU arithmetic that turns <see cref="WaveRain" /> into drops (the WebPlatform graphics crate's wave_rain.rs): an
/// integer PCG hash of (seed, drop number, dimension), so the same seed and the same sequence of deltas give the same rain
/// on every machine. The open-water waves' wind sea draws its numbers from the same hash.
/// </summary>
internal static class WaveRainMath
{
    /// <summary>The PCG hash (a permuted congruential step of one 32-bit word; the particle system's).</summary>
    /// <param name="value">The word.</param>
    /// <returns>The hash.</returns>
    public static uint Pcg(uint value)
    {
        unchecked
        {
            uint state = (value * 747_796_405u) + 2_891_336_453u;
            uint word = ((state >> (int)((state >> 28) + 4)) ^ state) * 277_803_737u;
            return (word >> 22) ^ word;
        }
    }

    /// <summary>The random number in 0..1 of drop <paramref name="number" /> for draw <paramref name="dimension" /> under <paramref name="seed" />.</summary>
    /// <param name="seed">The seed.</param>
    /// <param name="number">The drop's number.</param>
    /// <param name="dimension">The draw.</param>
    /// <returns>The number.</returns>
    public static float Random(uint seed, uint number, uint dimension)
    {
        unchecked
        {
            uint h = Pcg(Pcg(number ^ Pcg(seed)) ^ (dimension * 0x9E3779B9u));
            return (h >> 8) * (1f / 16_777_216f);
        }
    }

    /// <summary>Drop <paramref name="number" /> of <paramref name="rain" /> on a field of <paramref name="size" />.</summary>
    /// <param name="rain">The rain.</param>
    /// <param name="number">The drop's number.</param>
    /// <param name="size">The field's size.</param>
    /// <returns>The drop.</returns>
    public static WaveDrop RainDrop(in WaveRain rain, uint number, Vector2 size)
    {
        (Vector2 low, Vector2 high) = rain.Area ?? (Vector2.Zero, size);
        uint seed = rain.Seed;
        float R(uint dimension) => Random(seed, number, dimension);
        static float Between((float Min, float Max) range, float t) => range.Min + ((range.Max - range.Min) * t);
        return new WaveDrop(low + ((high - low) * new Vector2(R(0), R(1))), MathF.Max(Between(rain.Radius, R(2)), 0f), Between(rain.Depth, R(3)));
    }
}

/// <summary>How far the rain has got: the next drop's number and the fraction of a drop carried over.</summary>
internal sealed class RainState
{
    private uint number;
    private double carried;

    /// <summary>
    /// The drops of <paramref name="seconds" /> of simulated time (the rate's share plus the carried fraction; at most one
    /// second's worth).
    /// </summary>
    /// <param name="rain">The rain.</param>
    /// <param name="seconds">The simulated seconds.</param>
    /// <param name="size">The field's size.</param>
    /// <returns>The drops.</returns>
    public List<WaveDrop> Take(in WaveRain rain, double seconds, Vector2 size)
    {
        double rate = Math.Max(rain.Rate, 0f);
        double total = carried + (rate * Math.Max(seconds, 0.0));
        double whole = Math.Floor(total);
        carried = total - whole;
        uint count = (uint)Math.Min(whole, Math.Max(Math.Ceiling(rate), 1.0));
        List<WaveDrop> drops = new List<WaveDrop>((int)count);
        for (uint index = 0; index < count; index++) drops.Add(WaveRainMath.RainDrop(rain, unchecked(number + index), size));
        number = unchecked(number + count);
        return drops;
    }
}
