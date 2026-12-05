using System;
using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A half-line in world space: every point <c>Origin + distance * Direction</c> with <c>distance &gt;= 0</c> - where a
/// controller points (<c>new Ray(pose.Position, pose.Forward)</c>) - and its tests against boxes, for picking among
/// instances by their bounds.
/// </summary>
/// <remarks>
/// <para>
/// The constructor makes <see cref="Direction" /> a unit vector, so every distance a
/// test returns is in WORLD UNITS from the origin.
/// </para>
/// <para>
/// THE BOXES are given as their minimum and maximum corners - the form of <see cref="MeshData.GetBounds" /> and of a
/// model's <see cref="Model.BoundsMin" /> / <see cref="Model.BoundsMax" /> (or, for an animated model,
/// <see cref="Model.CullingBoundsMin" /> / <see cref="Model.CullingBoundsMax" />, which hold every pose of its clips) -
/// and, for a box under a transform, the transform that places it (an instance's world matrix). To pick among instances,
/// test each instance's box under its world matrix and keep the nearest hit: <see cref="NearestBoxHit(ReadOnlySpan{ValueTuple{Vector3, Vector3, Matrix4x4}})" />.
/// It tests BOXES, not triangles.
/// </para>
/// </remarks>
public readonly struct Ray : IEquatable<Ray>
{
    /// <summary>The single-precision machine epsilon (2^-23), Rust's <c>f32::EPSILON</c>.</summary>
    private const float SingleEpsilon = 1.1920929E-07f;

    /// <summary>A ray from <paramref name="origin" /> in <paramref name="direction" />, which is normalised (a zero direction stays zero: such a ray hits nothing).</summary>
    /// <param name="origin">Where the ray starts.</param>
    /// <param name="direction">Which way it goes.</param>
    public Ray(Vector3 origin, Vector3 direction)
    {
        Origin = origin;
        float reciprocal = 1f / direction.Length();
        Direction = float.IsFinite(reciprocal) && reciprocal > 0f ? direction * reciprocal : Vector3.Zero;
    }

    /// <summary>Where the ray starts.</summary>
    public Vector3 Origin { get; }

    /// <summary>Which way it goes (a unit vector, or zero).</summary>
    public Vector3 Direction { get; }

    /// <summary>The point <paramref name="distance" /> along the ray: <c>Origin + distance * Direction</c>.</summary>
    /// <param name="distance">The distance.</param>
    /// <returns>The point.</returns>
    public Vector3 At(float distance) => Origin + (Direction * distance);

    /// <summary>
    /// Where the ray first meets the surface of the axis-aligned box from <paramref name="min" /> to <paramref name="max" />,
    /// as a distance along the ray: where it ENTERS the box, or - when the ray starts inside the box - where it LEAVES it
    /// (the far side is the surface seen from inside, so a large box around the camera does not hide the boxes inside
    /// it). Null when the ray misses the box, when the box lies behind the origin, when a corner is not finite or the
    /// minimum exceeds the maximum on an axis (an empty box), and for a ray with a zero direction. A flat box (minimum
    /// equal to maximum on an axis, such as the bounds of a plane) can be hit; a ray that grazes an edge or a face counts
    /// as a hit.
    /// </summary>
    /// <param name="min">The minimum corner.</param>
    /// <param name="max">The maximum corner.</param>
    /// <returns>The distance, or null.</returns>
    public float? IntersectBox(Vector3 min, Vector3 max) => SlabTest(Origin, Direction, min, max);

    /// <summary>
    /// Where the ray first meets the surface of the box from <paramref name="min" /> to <paramref name="max" /> placed by
    /// <paramref name="transform" /> (for an instance: the model's bounds and the instance's world matrix), as a distance
    /// along THIS ray in world space - the rule of <see cref="IntersectBox" />, with the box rotated, scaled (also unevenly
    /// or mirrored), sheared and moved by the transform. The ray is taken into the box's own space by the inverse
    /// transform, so the box is tested exactly, not through a world-aligned box around it. The transform must be affine
    /// (any world matrix is); null also when it cannot be inverted (a scale of 0) or is not finite.
    /// </summary>
    /// <param name="min">The box's minimum corner in its own space.</param>
    /// <param name="max">The box's maximum corner in its own space.</param>
    /// <param name="transform">The affine transform that places it.</param>
    /// <returns>The distance, or null.</returns>
    public float? IntersectTransformedBox(Vector3 min, Vector3 max, Matrix4x4 transform)
    {
        float determinant = transform.GetDeterminant();
        if (determinant == 0f || !float.IsFinite(determinant)) return null;
        if (!Matrix4x4.Invert(transform, out Matrix4x4 inverse)) return null;

        // The local direction is NOT normalised: a distance along it is then the same number as along the world ray.
        Vector3 origin = Vector3.Transform(Origin, inverse);
        Vector3 direction = Vector3.TransformNormal(Direction, inverse);
        if (!IsFinite(origin) || !IsFinite(direction)) return null;
        return SlabTest(origin, direction, min, max);
    }

    /// <summary>
    /// Picks among boxes: tests the ray against each (minimum, maximum, transform) with
    /// <see cref="IntersectTransformedBox" /> and returns the index (in the order given) and the distance of the NEAREST
    /// hit, or null when it hits none. When two hits are at the same distance the first one given wins. Pass
    /// <see cref="Matrix4x4.Identity" /> for a box already in world space.
    /// </summary>
    /// <param name="boxes">The boxes.</param>
    /// <returns>The nearest hit, or null.</returns>
    public (int Index, float Distance)? NearestBoxHit(ReadOnlySpan<(Vector3 Min, Vector3 Max, Matrix4x4 Transform)> boxes)
    {
        (int Index, float Distance)? nearest = null;
        for (int index = 0; index < boxes.Length; index++) Consider(ref nearest, index, boxes[index]);
        return nearest;
    }

    /// <summary>The same as <see cref="NearestBoxHit(ReadOnlySpan{ValueTuple{Vector3, Vector3, Matrix4x4}})" /> for any sequence of boxes (for example one per instance).</summary>
    /// <param name="boxes">The boxes.</param>
    /// <returns>The nearest hit, or null.</returns>
    public (int Index, float Distance)? NearestBoxHit(IEnumerable<(Vector3 Min, Vector3 Max, Matrix4x4 Transform)> boxes)
    {
        ArgumentNullException.ThrowIfNull(boxes);
        (int Index, float Distance)? nearest = null;
        int index = 0;
        foreach ((Vector3 Min, Vector3 Max, Matrix4x4 Transform) box in boxes) Consider(ref nearest, index++, box);
        return nearest;
    }

    /// <inheritdoc />
    public bool Equals(Ray other) => Origin == other.Origin && Direction == other.Direction;

    /// <inheritdoc />
    public override bool Equals(object obj) => obj is Ray other && Equals(other);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(Origin, Direction);

    /// <summary>Describes the ray.</summary>
    /// <returns>For example <c>Ray from &lt;0, 0, 5&gt; towards &lt;0, 0, -1&gt;</c>.</returns>
    public override string ToString() => "Ray from " + Origin + " towards " + Direction;

    /// <summary>True when two rays have the same origin and direction.</summary>
    /// <param name="left">The first ray.</param>
    /// <param name="right">The second ray.</param>
    /// <returns>True when equal.</returns>
    public static bool operator ==(Ray left, Ray right) => left.Equals(right);

    /// <summary>True when two rays differ.</summary>
    /// <param name="left">The first ray.</param>
    /// <param name="right">The second ray.</param>
    /// <returns>True when they differ.</returns>
    public static bool operator !=(Ray left, Ray right) => !left.Equals(right);

    private void Consider(ref (int Index, float Distance)? nearest, int index, (Vector3 Min, Vector3 Max, Matrix4x4 Transform) box)
    {
        float? distance = IntersectTransformedBox(box.Min, box.Max, box.Transform);
        if (distance.HasValue && (!nearest.HasValue || distance.Value < nearest.Value.Distance)) nearest = (index, distance.Value);
    }

    private static bool IsFinite(Vector3 value) => float.IsFinite(value.X) && float.IsFinite(value.Y) && float.IsFinite(value.Z);

    /// <summary>The slab test of a ray (any direction length) against an axis-aligned box: the first surface crossing at a distance of 0 or more, in multiples of the direction.</summary>
    private static float? SlabTest(Vector3 origin, Vector3 direction, Vector3 min, Vector3 max)
    {
        if (!IsFinite(min) || !IsFinite(max) || min.X > max.X || min.Y > max.Y || min.Z > max.Z || direction == Vector3.Zero) return null;
        float enter = float.NegativeInfinity;
        float leave = float.PositiveInfinity;
        for (int axis = 0; axis < 3; axis++)
        {
            float o = origin[axis];
            float d = direction[axis];
            float lo = min[axis];
            float hi = max[axis];
            if (MathF.Abs(d) <= SingleEpsilon * SingleEpsilon)
            {
                // Parallel to this axis's faces: inside the slab or never.
                if (o < lo || o > hi) return null;
                continue;
            }

            float near = (lo - o) / d;
            float far = (hi - o) / d;
            if (near > far) (near, far) = (far, near);
            enter = MathF.Max(enter, near);
            leave = MathF.Min(leave, far);
            if (enter > leave) return null;
        }

        if (leave < 0f) return null;
        return enter >= 0f ? enter : leave;
    }
}
