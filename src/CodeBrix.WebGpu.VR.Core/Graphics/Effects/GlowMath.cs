using System;
using System.Numerics;
using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Graphics.Effects;

/// <summary>One instance record of the glow shader (48 bytes; the particle step writes the same layout).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct GlowInstance : IEquatable<GlowInstance>
{
    /// <summary>The bytes of one record.</summary>
    public const int Size = 48;

    /// <summary>xyz: the centre in scene units; w: the size (the quad's width) in scene units.</summary>
    public Vector4 PositionSize;

    /// <summary>rgb: linear colour; a: opacity 0..1.</summary>
    public Vector4 Color;

    /// <summary>x: intensity; y: pulse rate (cycles per second); z: pulse depth 0..1; w: pulse phase (cycles). For particles yzw are the velocity.</summary>
    public Vector4 Pulse;

    /// <summary>A record.</summary>
    /// <param name="positionSize">The centre and size.</param>
    /// <param name="color">The colour and opacity.</param>
    /// <param name="pulse">The intensity and pulse (or velocity).</param>
    public GlowInstance(Vector4 positionSize, Vector4 color, Vector4 pulse)
    {
        PositionSize = positionSize;
        Color = color;
        Pulse = pulse;
    }

    /// <inheritdoc />
    public readonly bool Equals(GlowInstance other) => PositionSize == other.PositionSize && Color == other.Color && Pulse == other.Pulse;

    /// <inheritdoc />
    public override readonly bool Equals(object obj) => obj is GlowInstance other && Equals(other);

    /// <inheritdoc />
    public override readonly int GetHashCode() => HashCode.Combine(PositionSize, Color, Pulse);
}

/// <summary>The second instance stream of an oriented glow (24 bytes, read by <c>vs_oriented</c>): the axes the quad's corners are offset along, each times half the glow's size.</summary>
[StructLayout(LayoutKind.Sequential)]
internal readonly record struct GlowAxes(Vector3 Right, Vector3 Up)
{
    /// <summary>The bytes of one record.</summary>
    public const int Size = 24;
}

/// <summary>The glow shader's curves on the CPU (the native glow renderer draws with the same formulas).</summary>
internal static class GlowMath
{
    /// <summary>The glow shader's round falloff on the CPU (for tests): <c>(1 - r^2)^3</c> of the distance r from the centre in half-sizes, 0 from r = 1 on.</summary>
    /// <param name="r">The distance in half-sizes.</param>
    /// <returns>The falloff.</returns>
    internal static float Falloff(float r)
    {
        float f = MathF.Max(1f - (r * r), 0f);
        return f * f * f;
    }

    /// <summary>The glow shader's pulse on the CPU: 1 at the peak, <c>1 - depth</c> at the trough.</summary>
    /// <param name="rate">Cycles per second.</param>
    /// <param name="depth">The depth.</param>
    /// <param name="phase">The phase in cycles.</param>
    /// <param name="time">The time in seconds.</param>
    /// <returns>The factor.</returns>
    internal static float PulseFactor(float rate, float depth, float phase, float time)
    {
        float wave = 0.5f - (0.5f * MathF.Cos(MathF.Tau * ((rate * time) + phase)));
        return 1f - (Math.Clamp(depth, 0f, 1f) * wave);
    }

    /// <summary>The glow shader's near fade on the CPU: 0 up to <paramref name="start" /> glow sizes from the centre, 1 from <paramref name="end" /> on, a smooth step between.</summary>
    /// <param name="sizes">The distance in sizes.</param>
    /// <param name="start">The start.</param>
    /// <param name="end">The end.</param>
    /// <returns>The fade.</returns>
    internal static float NearFade(float sizes, float start, float end)
    {
        float t = Math.Clamp((sizes - start) / (end - start), 0f, 1f);
        return t * t * (3f - (2f * t));
    }
}
