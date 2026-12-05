using System;
using System.Numerics;

namespace ForestGame.Rules.Maths;

/// <summary>
/// The vector and quaternion arithmetic of the Rust game, operation for operation: the Rust
/// game uses the glam crate (0.34, x86-64 with SSE2), whose results this class reproduces bit
/// for bit by doing the same single-precision operations in the same order. System.Numerics
/// types carry the values; the arithmetic whose rounding could differ (lengths, normalising,
/// division by a scalar, rotation of a vector by a quaternion, Euler angles) goes through here.
/// </summary>
/// <remarks>
/// Component-wise addition, subtraction and multiplication by a scalar give the same result in
/// System.Numerics as in glam, so they are used directly.
/// </remarks>
public static class Glam
{
    /// <summary>Single-precision machine epsilon (Rust's <c>f32::EPSILON</c>).</summary>
    public const float Epsilon = 1.1920929e-7f;

    /// <summary>The dot product, summed left to right as glam does.</summary>
    /// <param name="a">The first vector.</param>
    /// <param name="b">The second vector.</param>
    /// <returns>a.x b.x + a.y b.y.</returns>
    public static float Dot(Vector2 a, Vector2 b) => a.X * b.X + a.Y * b.Y;

    /// <summary>The dot product, summed left to right as glam does.</summary>
    /// <param name="a">The first vector.</param>
    /// <param name="b">The second vector.</param>
    /// <returns>(a.x b.x + a.y b.y) + a.z b.z.</returns>
    public static float Dot(Vector3 a, Vector3 b) => a.X * b.X + a.Y * b.Y + a.Z * b.Z;

    /// <summary>The length of a vector.</summary>
    /// <param name="v">The vector.</param>
    /// <returns>The square root of its dot product with itself.</returns>
    public static float Length(Vector2 v) => MathF.Sqrt(Dot(v, v));

    /// <summary>The length of a vector.</summary>
    /// <param name="v">The vector.</param>
    /// <returns>The square root of its dot product with itself.</returns>
    public static float Length(Vector3 v) => MathF.Sqrt(Dot(v, v));

    /// <summary>The squared length of a vector.</summary>
    /// <param name="v">The vector.</param>
    /// <returns>Its dot product with itself.</returns>
    public static float LengthSquared(Vector3 v) => Dot(v, v);

    /// <summary>The distance between two points.</summary>
    /// <param name="a">One point.</param>
    /// <param name="b">The other point.</param>
    /// <returns>The length of a - b.</returns>
    public static float Distance(Vector2 a, Vector2 b) => Length(a - b);

    /// <summary>The distance between two points.</summary>
    /// <param name="a">One point.</param>
    /// <param name="b">The other point.</param>
    /// <returns>The length of a - b.</returns>
    public static float Distance(Vector3 a, Vector3 b) => Length(a - b);

    /// <summary>The squared distance between two points.</summary>
    /// <param name="a">One point.</param>
    /// <param name="b">The other point.</param>
    /// <returns>The squared length of a - b.</returns>
    public static float DistanceSquared(Vector3 a, Vector3 b) => LengthSquared(a - b);

    /// <summary>Each component divided by a scalar (true division, as glam does).</summary>
    /// <param name="v">The vector.</param>
    /// <param name="s">The divisor.</param>
    /// <returns>(v.x / s, v.y / s).</returns>
    public static Vector2 Div(Vector2 v, float s) => new Vector2(v.X / s, v.Y / s);

    /// <summary>Each component divided by a scalar (true division, as glam does).</summary>
    /// <param name="v">The vector.</param>
    /// <param name="s">The divisor.</param>
    /// <returns>(v.x / s, v.y / s, v.z / s).</returns>
    public static Vector3 Div(Vector3 v, float s) => new Vector3(v.X / s, v.Y / s, v.Z / s);

    /// <summary>The vector scaled to length 1 (multiplied by the reciprocal of its length).</summary>
    /// <param name="v">The vector (not zero).</param>
    /// <returns>The unit vector.</returns>
    public static Vector2 Normalize(Vector2 v) => v * (1f / Length(v));

    /// <summary>The vector scaled to length 1 (multiplied by the reciprocal of its length).</summary>
    /// <param name="v">The vector (not zero).</param>
    /// <returns>The unit vector.</returns>
    public static Vector3 Normalize(Vector3 v) => v * (1f / Length(v));

    /// <summary>The vector scaled to length 1, or <paramref name="fallback"/> when that is not possible.</summary>
    /// <param name="v">The vector.</param>
    /// <param name="fallback">What to return for a zero, infinite or NaN vector.</param>
    /// <returns>The unit vector or the fallback.</returns>
    public static Vector2 NormalizeOr(Vector2 v, Vector2 fallback)
    {
        float rcp = 1f / Length(v);
        return float.IsFinite(rcp) && rcp > 0f ? v * rcp : fallback;
    }

    /// <summary>The vector scaled to length 1, or <paramref name="fallback"/> when that is not possible.</summary>
    /// <param name="v">The vector.</param>
    /// <param name="fallback">What to return for a zero, infinite or NaN vector.</param>
    /// <returns>The unit vector or the fallback.</returns>
    public static Vector3 NormalizeOr(Vector3 v, Vector3 fallback)
    {
        float rcp = 1f / Length(v);
        return float.IsFinite(rcp) && rcp > 0f ? v * rcp : fallback;
    }

    /// <summary>Linear interpolation as glam computes it: a (1 - s) + b s.</summary>
    /// <param name="a">From.</param>
    /// <param name="b">To.</param>
    /// <param name="s">0 gives a, 1 gives b.</param>
    /// <returns>The interpolated point.</returns>
    public static Vector2 Lerp(Vector2 a, Vector2 b, float s) => a * (1f - s) + b * s;

    /// <summary>Linear interpolation as glam computes it: a (1 - s) + b s.</summary>
    /// <param name="a">From.</param>
    /// <param name="b">To.</param>
    /// <param name="s">0 gives a, 1 gives b.</param>
    /// <returns>The interpolated point.</returns>
    public static Vector3 Lerp(Vector3 a, Vector3 b, float s) => a * (1f - s) + b * s;

    /// <summary>The vector shortened to at most <paramref name="max"/> long.</summary>
    /// <param name="v">The vector.</param>
    /// <param name="max">The longest length allowed (not negative).</param>
    /// <returns>The vector, shortened if needed.</returns>
    public static Vector3 ClampLengthMax(Vector3 v, float max)
    {
        float lengthSquared = LengthSquared(v);
        return lengthSquared > max * max ? Div(v, MathF.Sqrt(lengthSquared)) * max : v;
    }

    /// <summary>Each component clamped between the matching components of two bounds.</summary>
    /// <param name="v">The vector.</param>
    /// <param name="min">Lower bounds.</param>
    /// <param name="max">Upper bounds.</param>
    /// <returns>The clamped vector.</returns>
    public static Vector2 Clamp(Vector2 v, Vector2 min, Vector2 max)
        => new Vector2(MathF.Min(MathF.Max(v.X, min.X), max.X), MathF.Min(MathF.Max(v.Y, min.Y), max.Y));

    /// <summary>Each component rounded down.</summary>
    /// <param name="v">The vector.</param>
    /// <returns>The vector with whole-number components.</returns>
    public static Vector2 Floor(Vector2 v) => new Vector2(MathF.Floor(v.X), MathF.Floor(v.Y));

    /// <summary>A rotation about +Y (glam's <c>Quat::from_rotation_y</c>).</summary>
    /// <param name="angle">Radians, positive turning left (counter-clockwise seen from above).</param>
    /// <returns>The unit quaternion.</returns>
    public static Quaternion FromRotationY(float angle)
    {
        float half = angle * 0.5f;
        return new Quaternion(0f, MathF.Sin(half), 0f, MathF.Cos(half));
    }

    /// <summary>
    /// A rotation from yaw (about Y), then pitch (about X), then roll (about Z): glam's
    /// <c>Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll)</c>.
    /// </summary>
    /// <param name="yaw">Radians about +Y.</param>
    /// <param name="pitch">Radians about +X (negative looks down).</param>
    /// <param name="roll">Radians about +Z.</param>
    /// <returns>The unit quaternion.</returns>
    public static Quaternion FromEulerYxz(float yaw, float pitch, float roll)
    {
        float ti = yaw * 0.5f;
        float tj = pitch * 0.5f;
        float th = roll * 0.5f;
        float si = MathF.Sin(ti), ci = MathF.Cos(ti);
        float sj = MathF.Sin(tj), cj = MathF.Cos(tj);
        float sh = MathF.Sin(th), ch = MathF.Cos(th);
        float cc = ci * ch;
        float cs = ci * sh;
        float sc = si * ch;
        float ss = si * sh;
        const float parity = 1f;
        float x = (cj * ss + sj * cc) * parity;
        float y = cj * sc - sj * cs;
        float z = cj * cs - sj * sc;
        float w = cj * cc + sj * ss;
        return new Quaternion(x, y, z, w);
    }

    /// <summary>
    /// The yaw of a rotation as <see cref="FromEulerYxz"/> would decompose it (glam's
    /// <c>Quat::to_euler(EulerRot::YXZ).0</c>, through the rotation matrix as glam does).
    /// </summary>
    /// <param name="q">A unit quaternion.</param>
    /// <returns>The yaw in radians.</returns>
    public static float YawOf(Quaternion q)
    {
        float x2 = q.X + q.X;
        float y2 = q.Y + q.Y;
        float z2 = q.Z + q.Z;
        float xx = q.X * x2;
        float xy = q.X * y2;
        float xz = q.X * z2;
        float yy = q.Y * y2;
        float yz = q.Y * z2;
        float zz = q.Z * z2;
        float wx = q.W * x2;
        float wy = q.W * y2;
        float wz = q.W * z2;
        // Columns of the matrix (glam's Mat3::from_quat).
        float c0x = 1f - (yy + zz), c0y = xy + wz, c0z = xz - wy;
        float c1y = 1f - (xx + zz);
        float c2x = xz + wy, c2z = 1f - (xx + yy);
        // Mat3::to_euler_angles(YXZ): i = Y, j = X, k = Z.
        float cy = MathF.Sqrt(c1y * c1y + c0y * c0y);
        return cy > 16f * Epsilon ? MathF.Atan2(c2x, c2z) : MathF.Atan2(-c0z, c0x);
    }

    /// <summary>A vector rotated by a unit quaternion (glam's SSE2 <c>Quat * Vec3</c>).</summary>
    /// <param name="q">The rotation.</param>
    /// <param name="v">The vector.</param>
    /// <returns>The rotated vector.</returns>
    public static Vector3 Rotate(Quaternion q, Vector3 v)
    {
        float w = q.W;
        float bx = q.X, by = q.Y, bz = q.Z;
        float b2 = bx * bx + by * by + bz * bz;
        float vb = v.X * bx + v.Y * by + v.Z * bz;
        float ww = w * w - b2;
        float vb2 = vb * 2f;
        float w2 = w * 2f;
        float cx = by * v.Z - bz * v.Y;
        float cy = bz * v.X - bx * v.Z;
        float cz = bx * v.Y - by * v.X;
        return new Vector3(
            v.X * ww + bx * vb2 + cx * w2,
            v.Y * ww + by * vb2 + cy * w2,
            v.Z * ww + bz * vb2 + cz * w2);
    }

    /// <summary>A quaternion scaled to length 1 (glam's SSE2 <c>Quat::normalize</c>: divided by its length).</summary>
    /// <param name="q">The quaternion.</param>
    /// <returns>The unit quaternion.</returns>
    public static Quaternion Normalize(Quaternion q)
    {
        float dot = (q.X * q.X + q.Z * q.Z) + (q.Y * q.Y + q.W * q.W);
        float length = MathF.Sqrt(dot);
        return new Quaternion(q.X / length, q.Y / length, q.Z / length, q.W / length);
    }

    /// <summary>The inverse of a unit quaternion (its conjugate).</summary>
    /// <param name="q">A unit quaternion.</param>
    /// <returns>The inverse rotation.</returns>
    public static Quaternion Inverse(Quaternion q) => new Quaternion(-q.X, -q.Y, -q.Z, q.W);

    /// <summary>Rust's <c>f32::fract</c>: the value minus its integer part (keeps the sign).</summary>
    /// <param name="x">The value.</param>
    /// <returns>x - trunc(x).</returns>
    public static float Fract(float x) => x - MathF.Truncate(x);

    /// <summary>Rust's <c>f32::rem_euclid</c>: the remainder, never negative.</summary>
    /// <param name="x">The dividend.</param>
    /// <param name="m">The divisor.</param>
    /// <returns>x mod m in 0..|m|.</returns>
    public static float RemEuclid(float x, float m)
    {
        float r = x % m;
        return r < 0f ? r + MathF.Abs(m) : r;
    }

    /// <summary>Rust's <c>f32::signum</c>: 1 for positive (and +0), -1 for negative (and -0), NaN for NaN.</summary>
    /// <param name="x">The value.</param>
    /// <returns>The sign as a float.</returns>
    public static float Signum(float x) => float.IsNaN(x) ? float.NaN : (float.IsNegative(x) ? -1f : 1f);

    /// <summary>An angle wrapped into -pi..pi (the Rust game's <c>wrap</c> and <c>wrap_angle</c>).</summary>
    /// <param name="angle">Radians.</param>
    /// <returns>The same direction in -pi..pi.</returns>
    public static float WrapAngle(float angle) => RemEuclid(angle + MathF.PI, MathF.Tau) - MathF.PI;

    /// <summary>The heading of a rotation: where it turns -Z, horizontally (radians, positive left).</summary>
    /// <param name="q">A unit quaternion.</param>
    /// <returns>Its yaw.</returns>
    public static float HeadingOf(Quaternion q) => YawOf(q);

    /// <summary>A horizontal unit vector for a heading: where -Z points after turning by <paramref name="yaw"/>.</summary>
    /// <param name="yaw">Radians, positive left.</param>
    /// <returns>(-sin yaw, 0, -cos yaw).</returns>
    public static Vector3 HeadingForward(float yaw) => new Vector3(-MathF.Sin(yaw), 0f, -MathF.Cos(yaw));

    /// <summary>Degrees to radians as Rust's <c>f32::to_radians</c> computes it.</summary>
    /// <param name="degrees">Degrees.</param>
    /// <returns>Radians.</returns>
    public static float ToRadians(float degrees) => degrees * (MathF.PI / 180f);

    /// <summary>Radians to degrees as Rust's <c>f32::to_degrees</c> computes it.</summary>
    /// <param name="radians">Radians.</param>
    /// <returns>Degrees.</returns>
    public static float ToDegrees(float radians) => radians * 57.2957795130823208767981548141051703f;
}
