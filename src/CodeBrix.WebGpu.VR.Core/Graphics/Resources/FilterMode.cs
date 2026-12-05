namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>How a texture is filtered when magnified or minified (WebGPU's filter modes; the values are WebGPU's).</summary>
public enum FilterMode : uint
{
    /// <summary>No value given.</summary>
    Undefined = 0,

    /// <summary>The nearest texel.</summary>
    Nearest = 1,

    /// <summary>Linear interpolation between texels.</summary>
    Linear = 2,
}
