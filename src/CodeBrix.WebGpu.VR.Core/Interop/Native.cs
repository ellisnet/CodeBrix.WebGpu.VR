using System.Numerics;

namespace CodeBrix.WebGpu.VR.Interop;

/// <summary>
/// Conversions between the native structs and the managed types.
/// </summary>
internal static class Native
{
    internal static Pose ToPose(in NPose p)
        => new Pose(new Quaternion(p.Orientation.X, p.Orientation.Y, p.Orientation.Z, p.Orientation.W), ToVector3(p.Position));

    internal static NPose FromPose(Pose p)
        => new NPose
        {
            Orientation = new NVec4 { X = p.Orientation.X, Y = p.Orientation.Y, Z = p.Orientation.Z, W = p.Orientation.W },
            Position = FromVector3(p.Position),
        };

    internal static Vector3 ToVector3(in NVec3 v) => new Vector3(v.X, v.Y, v.Z);

    internal static NVec3 FromVector3(Vector3 v) => new NVec3 { X = v.X, Y = v.Y, Z = v.Z };

    internal static NVec2 FromVector2(Vector2 v) => new NVec2 { X = v.X, Y = v.Y };

    internal static byte Flag(bool b) => b ? (byte)1 : (byte)0;
}
