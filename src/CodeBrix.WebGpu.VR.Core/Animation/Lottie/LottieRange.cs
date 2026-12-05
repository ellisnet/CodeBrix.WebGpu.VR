using System;
using System.Globalization;

namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>
/// Which frames of a Lottie document play: the whole document (<see cref="Whole"/>), a span of
/// frames (<see cref="Frames"/>, the end exclusive like Lottie's out point; clamped to the document's
/// in and out points), or the span of a named marker (<see cref="Marker"/>: its frame to its frame plus
/// its duration; a marker without a duration plays to the document's out point). Immutable.
/// </summary>
public sealed class LottieRange : IEquatable<LottieRange>
{
    private LottieRange(LottieRangeKind kind, double start, double end, string markerName)
    {
        Kind = kind;
        Start = start;
        End = end;
        MarkerName = markerName;
    }

    /// <summary>The whole document (the default range).</summary>
    public static LottieRange Whole { get; } = new LottieRange(LottieRangeKind.Whole, 0d, 0d, null);

    /// <summary>A span of frames.</summary>
    /// <param name="start">The first frame.</param>
    /// <param name="end">The frame playback stops before.</param>
    /// <returns>The range.</returns>
    public static LottieRange Frames(double start, double end) => new LottieRange(LottieRangeKind.Frames, start, end, null);

    /// <summary>The span of a named marker (<see cref="DrawingLottie.Markers"/>).</summary>
    /// <param name="name">The marker's name, as written in the document.</param>
    /// <returns>The range.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="name"/> is null.</exception>
    public static LottieRange Marker(string name) => new LottieRange(LottieRangeKind.Marker, 0d, 0d, name ?? throw new ArgumentNullException(nameof(name)));

    /// <summary>Which kind of span this is.</summary>
    public LottieRangeKind Kind { get; }

    /// <summary>The first frame (<see cref="LottieRangeKind.Frames"/> only).</summary>
    public double Start { get; }

    /// <summary>The frame playback stops before (<see cref="LottieRangeKind.Frames"/> only).</summary>
    public double End { get; }

    /// <summary>The marker's name (<see cref="LottieRangeKind.Marker"/> only).</summary>
    public string MarkerName { get; }

    /// <summary>Whether another range names the same span.</summary>
    /// <param name="other">The other range.</param>
    /// <returns><c>true</c> when they are equal.</returns>
    public bool Equals(LottieRange other) => other != null && Kind == other.Kind && Start.Equals(other.Start) && End.Equals(other.End)
        && string.Equals(MarkerName, other.MarkerName, StringComparison.Ordinal);

    /// <inheritdoc />
    public override bool Equals(object obj) => Equals(obj as LottieRange);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(Kind, Start, End, MarkerName);

    /// <inheritdoc />
    public override string ToString() => Kind switch
    {
        LottieRangeKind.Frames => string.Format(CultureInfo.InvariantCulture, "Frames {0} to {1}", Start, End),
        LottieRangeKind.Marker => "Marker '" + MarkerName + "'",
        _ => "Whole",
    };
}
