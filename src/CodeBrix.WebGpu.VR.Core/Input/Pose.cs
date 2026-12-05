using System;
using System.Numerics;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// An orientation and a position: where something is and which way it faces.
/// </summary>
/// <remarks>
/// Axes as everywhere in this library: right-handed, +X right (east), +Y up, -Z forward (north); metres. A pose of
/// a head or a controller looks along its <see cref="Forward"/> (its -Z).
/// </remarks>
public readonly struct Pose : IEquatable<Pose>
{
    /// <summary>
    /// Creates a pose.
    /// </summary>
    /// <param name="orientation">The orientation (a unit quaternion).</param>
    /// <param name="position">The position, metres.</param>
    public Pose(Quaternion orientation, Vector3 position)
    {
        Orientation = orientation;
        Position = position;
    }

    /// <summary>
    /// No turn, at the origin.
    /// </summary>
    public static Pose Identity => new Pose(Quaternion.Identity, Vector3.Zero);

    /// <summary>
    /// The orientation (a unit quaternion).
    /// </summary>
    public Quaternion Orientation { get; }

    /// <summary>
    /// The position, metres.
    /// </summary>
    public Vector3 Position { get; }

    /// <summary>
    /// The direction it faces: its orientation applied to -Z.
    /// </summary>
    public Vector3 Forward => Vector3.Transform(-Vector3.UnitZ, Orientation);

    /// <summary>
    /// This pose followed by <paramref name="other"/> given relative to it (<c>this * other</c>): for example a
    /// head's world pose times an eye's pose in the head is the eye's world pose.
    /// </summary>
    /// <param name="other">A pose relative to this one.</param>
    /// <returns>The combined pose.</returns>
    public Pose Mul(Pose other)
        => new Pose(Quaternion.Normalize(Orientation * other.Orientation), TransformPoint(other.Position));

    /// <summary>
    /// The inverse pose (so that <c>p.Mul(p.Inverse())</c> is the identity).
    /// </summary>
    /// <returns>The inverse.</returns>
    public Pose Inverse()
    {
        Quaternion inverse = Quaternion.Conjugate(Orientation);
        return new Pose(inverse, Vector3.Transform(-Position, inverse));
    }

    /// <summary>
    /// A point given relative to this pose, in the pose's frame of reference.
    /// </summary>
    /// <param name="point">The point relative to the pose.</param>
    /// <returns>The point.</returns>
    public Vector3 TransformPoint(Vector3 point) => Vector3.Transform(point, Orientation) + Position;

    /// <inheritdoc/>
    public bool Equals(Pose other) => Orientation.Equals(other.Orientation) && Position.Equals(other.Position);

    /// <inheritdoc/>
    public override bool Equals(object obj) => obj is Pose other && Equals(other);

    /// <inheritdoc/>
    public override int GetHashCode() => HashCode.Combine(Orientation, Position);

    /// <inheritdoc/>
    public override string ToString() => "Pose(" + Orientation + ", " + Position + ")";

    /// <summary>Whether two poses are equal.</summary>
    /// <param name="left">The first pose.</param>
    /// <param name="right">The second pose.</param>
    /// <returns>True when both parts are equal.</returns>
    public static bool operator ==(Pose left, Pose right) => left.Equals(right);

    /// <summary>Whether two poses differ.</summary>
    /// <param name="left">The first pose.</param>
    /// <param name="right">The second pose.</param>
    /// <returns>True when a part differs.</returns>
    public static bool operator !=(Pose left, Pose right) => !left.Equals(right);
}
