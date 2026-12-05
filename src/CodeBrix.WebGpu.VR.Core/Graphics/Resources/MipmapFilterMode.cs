namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>How a texture is filtered between mip levels (WebGPU's mipmap filter modes; the values are WebGPU's).</summary>
public enum MipmapFilterMode : uint
{
    /// <summary>No value given.</summary>
    Undefined = 0,

    /// <summary>The nearest mip level.</summary>
    Nearest = 1,

    /// <summary>Linear interpolation between mip levels.</summary>
    Linear = 2,
}
