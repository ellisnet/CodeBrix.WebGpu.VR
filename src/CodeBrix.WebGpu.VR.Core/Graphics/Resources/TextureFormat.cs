namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// The formats a texture handle can have (the few of WebGPU's that cross to the native library; the member names are
/// those of CodeBrix.WebGpu.Native's <c>TextureFormat</c>, the numbers are not).
/// </summary>
public enum TextureFormat
{
    /// <summary>8-bit RGBA, sampled as stored (data, normal maps).</summary>
    Rgba8Unorm,

    /// <summary>8-bit RGBA with sRGB-encoded colour, sampled as linear light.</summary>
    Rgba8UnormSrgb,

    /// <summary>8-bit single channel.</summary>
    R8Unorm,

    /// <summary>32-bit float RGBA (linear light; environment panoramas).</summary>
    Rgba32Float,
}
