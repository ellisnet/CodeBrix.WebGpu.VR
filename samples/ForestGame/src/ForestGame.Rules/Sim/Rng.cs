using System;

namespace ForestGame.Rules.Sim;

/// <summary>
/// A tiny deterministic random number generator (SplitMix64): the same seed gives the same
/// forest and the same animal behaviour on every run, and the same numbers as the Rust game.
/// </summary>
public sealed class Rng : IEquatable<Rng>
{
    private ulong _state;

    private Rng(ulong state, bool raw)
    {
        _state = raw ? state : state ^ 0x6a09_e667_f3bc_c909UL;
    }

    /// <summary>A generator seeded with <paramref name="seed"/>.</summary>
    /// <param name="seed">The seed.</param>
    public Rng(ulong seed) : this(seed, false)
    {
    }

    /// <summary>The next 64 random bits.</summary>
    /// <returns>A uniformly distributed 64-bit number.</returns>
    public ulong NextU64()
    {
        unchecked
        {
            _state += 0x9e37_79b9_7f4a_7c15UL;
            ulong z = _state;
            z = (z ^ (z >> 30)) * 0xbf58_476d_1ce4_e5b9UL;
            z = (z ^ (z >> 27)) * 0x94d0_49bb_1331_11ebUL;
            return z ^ (z >> 31);
        }
    }

    /// <summary>A number in 0..1.</summary>
    /// <returns>A uniform number, 0 included, 1 excluded.</returns>
    public float Unit() => (float)(NextU64() >> 40) / (float)(1UL << 24);

    /// <summary>A number in <paramref name="lo"/>..<paramref name="hi"/>.</summary>
    /// <param name="lo">Lowest value (included).</param>
    /// <param name="hi">Highest value (excluded).</param>
    /// <returns>A uniform number in the range.</returns>
    public float Range(float lo, float hi) => lo + (hi - lo) * Unit();

    /// <summary>A whole number in 0..<paramref name="n"/> (<paramref name="n"/> above 0).</summary>
    /// <param name="n">How many values are possible.</param>
    /// <returns>A number from 0 to n - 1.</returns>
    public int Below(int n) => (int)(NextU64() % (ulong)n);

    /// <summary>True with probability <paramref name="p"/>.</summary>
    /// <param name="p">The probability, 0 to 1.</param>
    /// <returns>Whether the event happens.</returns>
    public bool Chance(float p) => Unit() < p;

    /// <summary>An independent generator derived from this one (for a sub-system).</summary>
    /// <returns>A new generator whose state is this one's next number.</returns>
    public Rng Fork() => new Rng(NextU64(), true);

    /// <summary>A copy in the same state.</summary>
    /// <returns>A generator that will give the same numbers as this one.</returns>
    public Rng Clone() => new Rng(_state, true);

    /// <inheritdoc />
    public bool Equals(Rng other) => other != null && other._state == _state;

    /// <inheritdoc />
    public override bool Equals(object obj) => obj is Rng other && Equals(other);

    /// <inheritdoc />
    public override int GetHashCode() => _state.GetHashCode();
}
