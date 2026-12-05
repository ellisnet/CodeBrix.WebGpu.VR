namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>How the colour values of an image are interpreted when it becomes a texture. The numeric values cross the
/// native interface (0 sRGB, 1 linear).</summary>
public enum TextureColorSpace
{
    /// <summary>
    /// The image holds colours (photographs, colour maps, base-colour and emissive textures): the texture is
    /// <see cref="TextureFormat.Rgba8UnormSrgb" />, so sampling returns LINEAR values and filtering and mipmaps happen in
    /// linear light.
    /// </summary>
    Srgb,

    /// <summary>
    /// The image holds data (normal maps, metallic-roughness, occlusion, masks, lookup tables), or colours to be sampled
    /// exactly as stored: the texture is <see cref="TextureFormat.Rgba8Unorm" />.
    /// </summary>
    Linear,
}
