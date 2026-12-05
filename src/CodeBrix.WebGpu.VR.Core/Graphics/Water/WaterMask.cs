using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// Where a <see cref="WaterSurface" /> is water (<see cref="WaterSurface.Mask" />): a coverage picture made from a
/// <see cref="WaterCoverage" /> (<c>GraphicsContext.CreateWaterMask</c>) and kept natively, laid over the surface's
/// rectangle as a <see cref="WaterField" /> is - cell column 0, row 0 at the corner of least local X and Z, columns along
/// local X, rows along local Z, stretched to the size - and read with a linear filter. Where the coverage is at or below
/// <see cref="Threshold" /> nothing is drawn (no colour, no depth); above it the water fades in smoothly over the scene
/// behind it (as the soft shore does), reaching its full look at coverage 1. The depth, refraction and reflection work as
/// without a mask; the wave field and the open-water waves run under the whole rectangle.
/// </summary>
public sealed partial class WaterMask
{
    /// <summary>At or below this coverage nothing is drawn; kept to 0..0.99 when drawn. Default 0. Sent with the surface's <see cref="WaterSurface.Commit" />.</summary>
    public float Threshold { get; set; }

    /// <summary>
    /// The coverage the mask was made from (the C#-side copy), for the surface's CPU answers
    /// (<see cref="WaterSurface.OpacityAt" />, <see cref="WaterSurface.FieldPoint" />); null counts the whole rectangle as
    /// water there.
    /// </summary>
    public WaterCoverage Coverage { get; internal set; }

    /// <summary>The threshold as the shader uses it.</summary>
    internal float ShaderThreshold => WaterCoverage.ShaderThreshold(Threshold);

    /// <summary>The water's opacity at the mask point <paramref name="uv" /> (0..1 over the rectangle) from the CPU coverage.</summary>
    /// <param name="uv">The mask point.</param>
    /// <returns>The opacity.</returns>
    internal float OpacityAt(Vector2 uv) => WaterCoverage.CoverageOpacity(Coverage, Threshold, uv);
}
