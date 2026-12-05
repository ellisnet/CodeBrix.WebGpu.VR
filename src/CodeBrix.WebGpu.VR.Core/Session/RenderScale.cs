using System;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// How the eye resolution is chosen: a fixed scale, or a dynamic one that holds a GPU time. The scale is the eye
/// texture's size relative to the panel half (1: the panel's own pixels; the lens centre needs about 1.7).
/// </summary>
public readonly struct RenderScale
{
    private RenderScale(bool dynamic, float scale, float min, float max, float targetMs)
    {
        IsDynamic = dynamic;
        Scale = scale;
        Min = min;
        Max = max;
        TargetMs = targetMs;
    }

    /// <summary>The library's default: dynamic, 0.7 to 1.4, starting at 1.0, holding 4.6 ms of GPU time.</summary>
    public static RenderScale Default => Dynamic(0.7f, 1.4f, 1.0f, 4.6f);

    /// <summary>Whether the scale follows the GPU time.</summary>
    public bool IsDynamic { get; }

    /// <summary>The fixed scale, or the dynamic one's start.</summary>
    public float Scale { get; }

    /// <summary>The dynamic scale's lowest (the fixed scale for a fixed one).</summary>
    public float Min { get; }

    /// <summary>The dynamic scale's highest (the eye textures are made this size).</summary>
    public float Max { get; }

    /// <summary>The GPU time of the eye rendering the dynamic scale holds, milliseconds (0 for a fixed one).</summary>
    public float TargetMs { get; }

    /// <summary>Always <paramref name="scale"/> (0.25 to 2).</summary>
    /// <param name="scale">The scale.</param>
    /// <returns>The render scale.</returns>
    public static RenderScale Fixed(float scale) => new RenderScale(false, scale, scale, scale, 0f);

    /// <summary>Following the GPU time between <paramref name="min"/> and <paramref name="max"/>.</summary>
    /// <param name="min">The lowest scale (0.25 or more).</param>
    /// <param name="max">The highest scale (2 or less).</param>
    /// <param name="start">The first frame's scale.</param>
    /// <param name="targetMs">The GPU time to hold, milliseconds.</param>
    /// <returns>The render scale.</returns>
    public static RenderScale Dynamic(float min, float max, float start, float targetMs)
    {
        if (!(min <= start && start <= max))
        {
            throw new ArgumentOutOfRangeException(nameof(start), "min <= start <= max is required.");
        }

        return new RenderScale(true, start, min, max, targetMs);
    }

    /// <inheritdoc/>
    public override string ToString()
        => IsDynamic ? "dynamic " + Min + ".." + Max + " (start " + Scale + ", " + TargetMs + " ms)" : "fixed " + Scale;
}
