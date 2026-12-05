namespace ForestGame.Sound.Dsp;

/// <summary>
/// The audio engine's SplitMix64 random numbers (the Rust engine's <c>dsp::Rng</c>, which differs
/// from the game's generator in its seed mixing): the same seed gives the same numbers as the
/// Rust engine.
/// </summary>
public struct AudioRng
{
    private ulong _state;

    /// <summary>A generator from a seed.</summary>
    /// <param name="seed">The seed.</param>
    public AudioRng(ulong seed)
    {
        _state = seed ^ 0x9E37_79B9_7F4A_7C15UL;
    }

    /// <summary>The next 64 random bits.</summary>
    /// <returns>A uniformly distributed 64-bit number.</returns>
    public ulong NextU64()
    {
        unchecked
        {
            _state += 0x9E37_79B9_7F4A_7C15UL;
            ulong z = _state;
            z = (z ^ (z >> 30)) * 0xBF58_476D_1CE4_E5B9UL;
            z = (z ^ (z >> 27)) * 0x94D0_49BB_1331_11EBUL;
            return z ^ (z >> 31);
        }
    }

    /// <summary>Uniform in [0, 1).</summary>
    /// <returns>The number.</returns>
    public float Unit() => (NextU64() >> 40) * (1f / (1UL << 24));

    /// <summary>Uniform in [-1, 1).</summary>
    /// <returns>The number.</returns>
    public float Bipolar() => Unit() * 2f - 1f;

    /// <summary>Uniform in [lo, hi).</summary>
    /// <param name="lo">Lowest value.</param>
    /// <param name="hi">Highest value (excluded).</param>
    /// <returns>The number.</returns>
    public float Range(float lo, float hi) => lo + (hi - lo) * Unit();

    /// <summary>True with probability <paramref name="p"/>.</summary>
    /// <param name="p">0 to 1.</param>
    /// <returns>Whether it happens.</returns>
    public bool Chance(float p) => Unit() < p;

    /// <summary>An integer in lo..=hi.</summary>
    /// <param name="lo">Lowest value.</param>
    /// <param name="hi">Highest value (included).</param>
    /// <returns>The number.</returns>
    public uint Int(uint lo, uint hi) => lo + (uint)(NextU64() % ((ulong)(hi - lo) + 1UL));
}
