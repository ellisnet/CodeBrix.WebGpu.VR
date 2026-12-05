namespace CodeBrix.WebGpu.VR.Graphics.Cbmd;

/// <summary>How a <see cref="ModelSamplerData" /> filters texels or mip levels.</summary>
internal enum SamplerFilter
{
    /// <summary>The nearest texel (or mip level).</summary>
    Nearest = 0,

    /// <summary>Linear interpolation between texels (or mip levels).</summary>
    Linear = 1,
}
