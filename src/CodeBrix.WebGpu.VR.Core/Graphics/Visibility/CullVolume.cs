using System;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A convex volume given by planes, and the test of a (transformed) box against it: the test the native renderer culls
/// instances with (<see cref="RenderQuality.FrustumCulling" />), for an application's own use. Each plane is <c>(normal, d)</c> in a <see cref="Vector4" />, normalised; a point
/// <c>p</c> is inside the plane when <c>Vector3.Dot(normal, p) + d &gt;= 0</c>, and inside the volume when it is inside
/// every plane.
/// </summary>
/// <remarks>
/// <para>
/// Made from any WebGPU view-projection matrix (<see cref="FromViewProjection" />: a perspective one gives a frustum, an orthographic one a
/// box - a light's shadow camera), or from planes (<see cref="FromPlanes" />). Immutable.
/// </para>
/// <para>
/// THE TEST IS CONSERVATIVE: <see cref="IntersectsTransformedBox" /> is false only when the box is certainly entirely
/// outside (wholly on the outer side of one plane). A box near a corner of the volume, outside two planes at once but
/// not wholly outside either, counts as inside - it is drawn, never wrongly left out.
/// </para>
/// </remarks>
public sealed class CullVolume
{
    private readonly Vector4[] planes;
    private int count;

    private CullVolume(Vector4[] planes, int count)
    {
        this.planes = planes;
        this.count = count;
    }

    /// <summary>The planes, normalised (left, right, bottom, top, near, far for a view-projection volume; invalid planes are left out).</summary>
    public ReadOnlySpan<Vector4> Planes => planes.AsSpan(0, count);

    /// <summary>
    /// A volume from planes <c>(normal, d)</c> (inside where <c>Vector3.Dot(normal, p) + d &gt;= 0</c>); each is
    /// normalised, and a plane without a finite, non-zero normal (or with a non-finite d) is left out. No planes: a
    /// volume that holds everything.
    /// </summary>
    /// <param name="planes">The planes.</param>
    /// <returns>The volume.</returns>
    public static CullVolume FromPlanes(params ReadOnlySpan<Vector4> planes)
    {
        Vector4[] kept = new Vector4[planes.Length];
        int keptCount = 0;
        foreach (Vector4 plane in planes)
        {
            if (TryNormalize(plane, out Vector4 normalized)) kept[keptCount++] = normalized;
        }

        return new CullVolume(kept, keptCount);
    }

    /// <summary>
    /// The volume a WebGPU view-projection matrix shows: the points whose clip coordinates satisfy <c>-w &lt;= x &lt;= w</c>,
    /// <c>-w &lt;= y &lt;= w</c> and <c>0 &lt;= z &lt;= w</c> (left, right, bottom, top, near, far, in that order). A
    /// perspective matrix gives a frustum, an orthographic one a box. The matrix is System.Numerics'
    /// (<c>world * view * projection</c>).
    /// </summary>
    /// <param name="viewProjection">The view-projection matrix.</param>
    /// <returns>The volume.</returns>
    public static CullVolume FromViewProjection(Matrix4x4 viewProjection)
    {
        CullVolume volume = new CullVolume(new Vector4[6], 0);
        volume.SetViewProjection(viewProjection);
        return volume;
    }

    /// <summary>True when the point is inside (or on) every plane.</summary>
    /// <param name="point">The point.</param>
    /// <returns>True when inside.</returns>
    public bool ContainsPoint(Vector3 point)
    {
        for (int index = 0; index < count; index++)
        {
            Vector4 plane = planes[index];
            if (!((plane.X * point.X) + (plane.Y * point.Y) + (plane.Z * point.Z) + plane.W >= 0f)) return false;
        }

        return true;
    }

    /// <summary>The test of an axis-aligned box: false only when it is certainly entirely outside.</summary>
    /// <param name="min">The minimum corner.</param>
    /// <param name="max">The maximum corner.</param>
    /// <returns>False when the box is certainly outside.</returns>
    public bool IntersectsBox(Vector3 min, Vector3 max) => IntersectsTransformedBox(min, max, Matrix4x4.Identity);

    /// <summary>
    /// The test of a box <paramref name="min" />..<paramref name="max" /> in its own space, placed by
    /// <paramref name="transform" /> (a model's bounds and an instance's world matrix): false only when the placed box is
    /// certainly entirely outside the volume - wholly on the outer side of one plane. Exact per plane for any affine
    /// transform (rotated, scaled unevenly, mirrored). A box whose minimum is above its maximum on an axis is empty: always
    /// false. A transform that is not finite: always true (never culled).
    /// </summary>
    /// <param name="min">The box's minimum corner in its own space.</param>
    /// <param name="max">The box's maximum corner in its own space.</param>
    /// <param name="transform">The affine transform that places the box.</param>
    /// <returns>False when the placed box is certainly outside.</returns>
    public bool IntersectsTransformedBox(Vector3 min, Vector3 max, Matrix4x4 transform)
    {
        if (!(min.X <= max.X && min.Y <= max.Y && min.Z <= max.Z)) return false;
        Vector3 half = (max - min) * 0.5f;
        Vector3 center = Vector3.Transform((min + max) * 0.5f, transform);
        Vector3 axisX = new Vector3(transform.M11, transform.M12, transform.M13) * half.X;
        Vector3 axisY = new Vector3(transform.M21, transform.M22, transform.M23) * half.Y;
        Vector3 axisZ = new Vector3(transform.M31, transform.M32, transform.M33) * half.Z;
        for (int index = 0; index < count; index++)
        {
            Vector4 plane = planes[index];
            Vector3 normal = new Vector3(plane.X, plane.Y, plane.Z);
            float distance = Vector3.Dot(normal, center) + plane.W;
            float reach = MathF.Abs(Vector3.Dot(axisX, normal)) + MathF.Abs(Vector3.Dot(axisY, normal)) + MathF.Abs(Vector3.Dot(axisZ, normal));

            // NaN compares false: a box with a non-finite place is never culled.
            if (distance + reach < 0f) return false;
        }

        return true;
    }

    /// <summary>True when a sphere is not entirely outside the volume (outside one plane) - a local light's reach.</summary>
    /// <param name="center">The centre.</param>
    /// <param name="radius">The radius (infinity: never outside).</param>
    /// <returns>True unless the sphere is certainly outside.</returns>
    internal bool IntersectsSphere(Vector3 center, float radius)
    {
        for (int index = 0; index < count; index++)
        {
            Vector4 plane = planes[index];
            if (!((plane.X * center.X) + (plane.Y * center.Y) + (plane.Z * center.Z) + plane.W >= -radius)) return false;
        }

        return true;
    }

    /// <summary>Makes this volume (one made by <see cref="FromViewProjection" />) the volume of another matrix, in place - a volume reset every frame without allocating.</summary>
    /// <param name="viewProjection">The view-projection matrix.</param>
    internal void SetViewProjection(in Matrix4x4 viewProjection)
    {
        // The rows of the column-vector matrix are the columns of System.Numerics' row-vector one.
        Vector4 x = new Vector4(viewProjection.M11, viewProjection.M21, viewProjection.M31, viewProjection.M41);
        Vector4 y = new Vector4(viewProjection.M12, viewProjection.M22, viewProjection.M32, viewProjection.M42);
        Vector4 z = new Vector4(viewProjection.M13, viewProjection.M23, viewProjection.M33, viewProjection.M43);
        Vector4 w = new Vector4(viewProjection.M14, viewProjection.M24, viewProjection.M34, viewProjection.M44);
        count = 0;
        Add(w + x);
        Add(w - x);
        Add(w + y);
        Add(w - y);
        Add(z);
        Add(w - z);
    }

    private void Add(Vector4 plane)
    {
        if (TryNormalize(plane, out Vector4 normalized)) planes[count++] = normalized;
    }

    private static bool TryNormalize(Vector4 plane, out Vector4 normalized)
    {
        float length = new Vector3(plane.X, plane.Y, plane.Z).Length();
        if (float.IsFinite(length) && length > 0f && float.IsFinite(plane.W))
        {
            normalized = plane / length;
            return true;
        }

        normalized = default;
        return false;
    }
}
