using System;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>
/// One slot of a <see cref="BrushStrokeMorph"/>: the stroke of the first set (its index) and its
/// partner in the second. A stroke without a partner has <c>null</c> on the other side: it paints
/// itself off (only in the first set) or on (only in the second).
/// </summary>
public readonly struct StrokePair : IEquatable<StrokePair>
{
    /// <summary>A slot.</summary>
    /// <param name="from">The index of the first set's stroke; or <c>null</c>.</param>
    /// <param name="to">The index of the second set's stroke; or <c>null</c>.</param>
    public StrokePair(int? from, int? to)
    {
        From = from;
        To = to;
    }

    /// <summary>The stroke of the first set, by index; <c>null</c> for a stroke that only arrives.</summary>
    public int? From { get; }

    /// <summary>The stroke of the second set, by index; <c>null</c> for a stroke that only leaves.</summary>
    public int? To { get; }

    //What the slot does over the transition
    internal StrokePairKind Kind => From.HasValue ? (To.HasValue ? StrokePairKind.Paired : StrokePairKind.Leaves) : StrokePairKind.Arrives;

    /// <inheritdoc />
    public bool Equals(StrokePair other) => From == other.From && To == other.To;

    /// <inheritdoc />
    public override bool Equals(object obj) => obj is StrokePair other && Equals(other);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(From, To);

    /// <summary>True when the two slots hold the same strokes.</summary>
    /// <param name="left">The first slot.</param>
    /// <param name="right">The second slot.</param>
    /// <returns>Whether they are equal.</returns>
    public static bool operator ==(StrokePair left, StrokePair right) => left.Equals(right);

    /// <summary>True when the two slots hold different strokes.</summary>
    /// <param name="left">The first slot.</param>
    /// <param name="right">The second slot.</param>
    /// <returns>Whether they differ.</returns>
    public static bool operator !=(StrokePair left, StrokePair right) => !left.Equals(right);

    /// <inheritdoc />
    public override string ToString() => $"({(From.HasValue ? From.Value.ToString() : "none")} -> {(To.HasValue ? To.Value.ToString() : "none")})";
}
