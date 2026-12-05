using System.Numerics;

namespace ForestGame.Rules.Maths;

/// <summary>
/// A rigid transform: a rotation and a translation (the Rust game's <c>hmd_core::Pose</c>). World
/// axes: +X east, +Y up, -Z north (forward), metres.
/// </summary>
public struct Pose
{
    /// <summary>Rotation part (unit quaternion).</summary>
    public Quaternion Orientation;

    /// <summary>Translation part, metres.</summary>
    public Vector3 Position;

    /// <summary>A pose from its parts.</summary>
    /// <param name="orientation">The rotation.</param>
    /// <param name="position">The translation.</param>
    public Pose(Quaternion orientation, Vector3 position)
    {
        Orientation = orientation;
        Position = position;
    }

    /// <summary>The transform that changes nothing.</summary>
    public static Pose Identity => new Pose(Quaternion.Identity, Vector3.Zero);

    /// <summary>Transforms a point.</summary>
    /// <param name="point">The point.</param>
    /// <returns>Orientation * point + Position.</returns>
    public readonly Vector3 TransformPoint(Vector3 point) => Glam.Rotate(Orientation, point) + Position;
}
