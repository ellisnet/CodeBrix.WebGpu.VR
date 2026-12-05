namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>How an image becomes a texture (<see cref="GraphicsContext.CreateTextureFromFile"/> and friends).</summary>
public sealed class TextureLoadOptions
{
    /// <summary>The defaults: mipmapped sRGB colour.</summary>
    public static TextureLoadOptions Default => new TextureLoadOptions();

    /// <summary>Mipmapped linear data (normal maps, masks, metallic-roughness).</summary>
    public static TextureLoadOptions Data => new TextureLoadOptions { ColorSpace = TextureColorSpace.Linear };

    /// <summary>Make a mip chain (the native side builds it in linear light). Default true.</summary>
    public bool Mipmaps { get; set; } = true;

    /// <summary>How the colour values are interpreted. Default <see cref="TextureColorSpace.Srgb"/>.</summary>
    public TextureColorSpace ColorSpace { get; set; } = TextureColorSpace.Srgb;

    /// <summary>
    /// Premultiply the colour by alpha. The scene's materials take STRAIGHT alpha, so a premultiplied texture is refused
    /// (<see cref="VrStatus.Unsupported"/>); kept so that ported code compiles. Default false.
    /// </summary>
    public bool PremultiplyAlpha { get; set; }

    /// <summary>
    /// The largest side, pixels: an encoded image larger than this is halved until it fits, as
    /// <see cref="ModelLoadOptions.MaxTextureSize"/> does for a model's textures. 0 (the default) keeps
    /// the image's size. Applies to encoded images (files, streams, bytes).
    /// </summary>
    public int MaxSize { get; set; }

    /// <summary>A label, or null.</summary>
    public string Label { get; set; }
}
