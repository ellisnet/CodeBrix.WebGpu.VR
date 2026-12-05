using System;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// The shape of a <see cref="SessionWipe"/>'s edge: a straight line at any angle, or a circle
/// growing from a point (an iris).
/// </summary>
public readonly struct WipeEdge : IEquatable<WipeEdge>
{
    private WipeEdge(WipeEdgeKind kind, float angleDegrees, PointF center)
    {
        Kind = kind;
        AngleDegrees = angleDegrees;
        Center = center;
    }

    /// <summary>
    /// A straight edge travelling across the area in the direction <paramref name="angleDegrees"/>
    /// (0 = left to right, 90 = top to bottom - canvas y points down - 180 = right to left, 270 =
    /// bottom to top; any angle). The second render is shown where the edge has passed.
    /// </summary>
    /// <param name="angleDegrees">The direction the edge travels, degrees.</param>
    /// <returns>The edge.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the angle is not finite.</exception>
    public static WipeEdge Line(float angleDegrees)
    {
        if (!float.IsFinite(angleDegrees)) { throw new ArgumentOutOfRangeException(nameof(angleDegrees)); }
        return new WipeEdge(WipeEdgeKind.Line, angleDegrees, default);
    }

    /// <summary>
    /// A circle growing from <paramref name="center"/> (canvas pixels; it may lie outside the area)
    /// until it covers the whole area: the second render inside it (an iris opening). For an iris
    /// closing, swap the two renders and run the progress from 1 to 0.
    /// </summary>
    /// <param name="center">The circle's centre, canvas pixels.</param>
    /// <returns>The edge.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the centre is not finite.</exception>
    public static WipeEdge Circle(PointF center)
    {
        if (!float.IsFinite(center.X) || !float.IsFinite(center.Y)) { throw new ArgumentOutOfRangeException(nameof(center)); }
        return new WipeEdge(WipeEdgeKind.Circle, 0f, center);
    }

    /// <summary>The shape of the edge.</summary>
    public WipeEdgeKind Kind { get; }

    /// <summary>The direction a line travels, degrees (0 for a circle).</summary>
    public float AngleDegrees { get; }

    /// <summary>A circle's centre, canvas pixels ((0, 0) for a line).</summary>
    public PointF Center { get; }

    /// <inheritdoc />
    public bool Equals(WipeEdge other) => Kind == other.Kind && AngleDegrees.Equals(other.AngleDegrees) && Center.Equals(other.Center);

    /// <inheritdoc />
    public override bool Equals(object obj) => obj is WipeEdge other && Equals(other);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(Kind, AngleDegrees, Center);

    /// <summary>Compares two edges for equality.</summary>
    /// <param name="left">The first edge.</param>
    /// <param name="right">The second edge.</param>
    /// <returns><c>true</c> when they are equal.</returns>
    public static bool operator ==(WipeEdge left, WipeEdge right) => left.Equals(right);

    /// <summary>Compares two edges for inequality.</summary>
    /// <param name="left">The first edge.</param>
    /// <param name="right">The second edge.</param>
    /// <returns><c>true</c> when they differ.</returns>
    public static bool operator !=(WipeEdge left, WipeEdge right) => !left.Equals(right);

    /// <inheritdoc />
    public override string ToString() => Kind == WipeEdgeKind.Line ? $"Line {AngleDegrees} degrees" : $"Circle at {Center}";
}
