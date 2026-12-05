using System;
using System.Numerics;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Room to world: where the tracked room sits in the application's world (a turn about the vertical, then a
/// translation, then the altitude). A copy of the native runtime's maths (<c>codebrix-hmd-runtime</c>'s
/// <c>playspace.rs</c>): <c>world = rotate(Yaw) * room + Offset + (0, Altitude, 0)</c>.
/// </summary>
/// <remarks>
/// ROOM coordinates: the tracking origin is where the head was at the last recentre, its height included (the eyes
/// are at about y = 0 there), +Y up, -Z the heading straight ahead at the recentre. The WORLD has its floor at
/// y = 0. The play space has a floor of its own, <see cref="Altitude"/> metres above the world floor (0: on the
/// ground); <see cref="Offset"/>.Y is the calibrated eye height above THAT floor. Headings are positive to the LEFT
/// (counter-clockwise seen from above), 0 = -Z; radians.
/// </remarks>
public readonly struct PlaySpace : IEquatable<PlaySpace>
{
    /// <summary>
    /// Creates a play space.
    /// </summary>
    /// <param name="yaw">The room's turn about the world's vertical, radians (positive left).</param>
    /// <param name="offset">Where the room origin is in the world, metres (its Y is the eye height).</param>
    public PlaySpace(float yaw, Vector3 offset)
        : this(yaw, offset, 0f)
    {
    }

    /// <summary>
    /// Creates a play space whose floor is <paramref name="altitude"/> metres above the world floor.
    /// </summary>
    /// <param name="yaw">The room's turn about the world's vertical, radians (positive left).</param>
    /// <param name="offset">Where the room origin is above the play space's floor, metres (its Y is the eye
    /// height).</param>
    /// <param name="altitude">The play space's floor above the world floor, metres (0: on the ground).</param>
    public PlaySpace(float yaw, Vector3 offset, float altitude)
    {
        Yaw = yaw;
        Offset = offset;
        Altitude = altitude;
    }

    /// <summary>
    /// The room at the world origin, not turned, the eyes <paramref name="eyeHeight"/> metres above the floor.
    /// </summary>
    /// <param name="eyeHeight">The calibrated eye height, metres.</param>
    /// <returns>The play space.</returns>
    public static PlaySpace AtOrigin(float eyeHeight) => new PlaySpace(0f, new Vector3(0f, eyeHeight, 0f));

    /// <summary>The room's turn about the world's vertical axis, radians (positive left).</summary>
    public float Yaw { get; }

    /// <summary>
    /// Where the room origin is, metres: X and Z in the world, Y the calibrated eye height above the play space's
    /// floor (the whole height in the world is <see cref="Origin"/>.Y).
    /// </summary>
    public Vector3 Offset { get; }

    /// <summary>
    /// How far the play space's floor is above the world floor (y = 0), metres: 0 on the ground, positive in the
    /// air (flying, a lift, a balcony), negative below it. Only the application changes it
    /// (<see cref="SessionPlaySpace.Altitude"/>); walking, turning, placing the head and recentring keep it.
    /// </summary>
    public float Altitude { get; }

    /// <summary>Where the room origin is in the world, metres: <see cref="Offset"/> lifted by <see cref="Altitude"/>.</summary>
    public Vector3 Origin => Offset + new Vector3(0f, Altitude, 0f);

    /// <summary>
    /// The calibrated eye height above the play space's floor, metres (<see cref="Offset"/>.Y; above the world
    /// floor when <see cref="Altitude"/> is 0).
    /// </summary>
    public float EyeHeight => Offset.Y;

    /// <summary>The room's turn as a rotation.</summary>
    public Quaternion Rotation => Quaternion.CreateFromAxisAngle(Vector3.UnitY, Yaw);

    /// <summary>A room point in the world.</summary>
    /// <param name="point">The room point.</param>
    /// <returns>The world point.</returns>
    public Vector3 PointToWorld(Vector3 point) => Vector3.Transform(point, Rotation) + Origin;

    /// <summary>A room direction in the world.</summary>
    /// <param name="direction">The room direction.</param>
    /// <returns>The world direction.</returns>
    public Vector3 DirectionToWorld(Vector3 direction) => Vector3.Transform(direction, Rotation);

    /// <summary>A world point in the room.</summary>
    /// <param name="point">The world point.</param>
    /// <returns>The room point.</returns>
    public Vector3 PointToRoom(Vector3 point) => Vector3.Transform(point - Origin, Quaternion.Conjugate(Rotation));

    /// <summary>A room pose in the world.</summary>
    /// <param name="pose">The room pose.</param>
    /// <returns>The world pose.</returns>
    public Pose PoseToWorld(Pose pose)
        => new Pose(Quaternion.Normalize(Rotation * pose.Orientation), PointToWorld(pose.Position));

    /// <summary>
    /// The heading of an orientation: its turn about +Y, radians, positive to the left (the yaw of a Y-X-Z Euler
    /// decomposition).
    /// </summary>
    /// <param name="orientation">The orientation.</param>
    /// <returns>The heading.</returns>
    public static float HeadingOf(Quaternion orientation)
    {
        Vector3 z = Vector3.Transform(Vector3.UnitZ, orientation);
        return MathF.Atan2(z.X, z.Z);
    }

    /// <summary>
    /// The horizontal unit vector for a heading: where -Z points after turning by <paramref name="yaw"/>.
    /// </summary>
    /// <param name="yaw">The heading, radians (positive left).</param>
    /// <returns>The direction.</returns>
    public static Vector3 HeadingForward(float yaw) => new Vector3(-MathF.Sin(yaw), 0f, -MathF.Cos(yaw));

    /// <summary>
    /// An angle wrapped into -pi..pi.
    /// </summary>
    /// <param name="angle">The angle, radians.</param>
    /// <returns>The wrapped angle.</returns>
    public static float WrapAngle(float angle)
    {
        float tau = MathF.PI * 2f;
        float r = (angle + MathF.PI) % tau;
        if (r < 0f)
        {
            r += tau;
        }

        return r - MathF.PI;
    }

    /// <inheritdoc/>
    public bool Equals(PlaySpace other) => Yaw.Equals(other.Yaw) && Offset.Equals(other.Offset) && Altitude.Equals(other.Altitude);

    /// <inheritdoc/>
    public override bool Equals(object obj) => obj is PlaySpace other && Equals(other);

    /// <inheritdoc/>
    public override int GetHashCode() => HashCode.Combine(Yaw, Offset, Altitude);

    /// <inheritdoc/>
    public override string ToString() => "PlaySpace(yaw " + Yaw + ", offset " + Offset + ", altitude " + Altitude + ")";

    /// <summary>Whether two play spaces are equal.</summary>
    /// <param name="left">The first.</param>
    /// <param name="right">The second.</param>
    /// <returns>True when equal.</returns>
    public static bool operator ==(PlaySpace left, PlaySpace right) => left.Equals(right);

    /// <summary>Whether two play spaces differ.</summary>
    /// <param name="left">The first.</param>
    /// <param name="right">The second.</param>
    /// <returns>True when they differ.</returns>
    public static bool operator !=(PlaySpace left, PlaySpace right) => !left.Equals(right);
}
