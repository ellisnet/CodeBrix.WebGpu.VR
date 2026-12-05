using System;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Visibility;

/// <summary>
/// A plain look-at camera for the maths tests (the view-projection matrix a desktop camera gives: System.Numerics,
/// right-handed, depth 0..1), standing in for source A's camera, which has no place in a headset.
/// </summary>
internal sealed class TestCamera
{
    public Vector3 Position { get; set; } = new Vector3(0, 0, 5);

    public Vector3 Target { get; set; } = Vector3.Zero;

    public Vector3 Up { get; set; } = Vector3.UnitY;

    public bool Orthographic { get; set; }

    public float FieldOfView { get; set; } = MathF.PI / 3f;

    public float OrthographicHeight { get; set; } = 10f;

    public float NearPlane { get; set; } = 0.1f;

    public float FarPlane { get; set; } = 1000f;

    public Matrix4x4 GetViewProjectionMatrix(float aspectRatio)
    {
        float aspect = aspectRatio > 0f ? aspectRatio : 1f;
        Matrix4x4 projection = Orthographic
            ? Matrix4x4.CreateOrthographic(OrthographicHeight * aspect, OrthographicHeight, NearPlane, FarPlane)
            : Matrix4x4.CreatePerspectiveFieldOfView(FieldOfView, aspect, NearPlane, FarPlane);
        return Matrix4x4.CreateLookAt(Position, Target, Up) * projection;
    }
}
