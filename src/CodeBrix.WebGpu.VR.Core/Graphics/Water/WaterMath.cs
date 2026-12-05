using System;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics.Water;

/// <summary>The water shader's arithmetic that a water surface's CPU answers use (the native water renderer has the same formulas).</summary>
internal static class WaterMath
{
    /// <summary>The water's opacity from a mask's coverage: null (nothing drawn) at or below the threshold, else a smooth step from the threshold to full coverage.</summary>
    /// <param name="coverage">The coverage 0..1.</param>
    /// <param name="threshold">The threshold as the shader uses it.</param>
    /// <returns>The opacity, or null.</returns>
    public static float? MaskOpacity(float coverage, float threshold)
    {
        if (float.IsNaN(coverage) || coverage <= threshold) return null;
        float x = Math.Clamp((coverage - threshold) / MathF.Max(1f - threshold, 1e-6f), 0f, 1f);
        return x * x * (3f - (2f * x));
    }

    /// <summary>Rotates a vector about +Y by <paramref name="angle" /> radians (a surface's rotation).</summary>
    /// <param name="v">The vector.</param>
    /// <param name="angle">The angle in radians.</param>
    /// <returns>The rotated vector.</returns>
    public static Vector3 RotateY(Vector3 v, float angle)
    {
        (float s, float c) = MathF.SinCos(angle);
        return new Vector3((c * v.X) + (s * v.Z), v.Y, (-s * v.X) + (c * v.Z));
    }
}
