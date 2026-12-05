namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A texture of the native scene: made from RGBA pixels decoded on the managed side
/// (<see cref="GraphicsContext.CreateTextureFromRgba"/> and the other <c>CreateTexture*</c> methods), or one of a
/// model's textures (inside the model; <see cref="GraphicsResource.Handle"/> 0).
/// </summary>
/// <remarks>
/// The pixels are copied when it is made; the native side builds the mip chain and uploads it, and the texture is
/// <see cref="IsReady"/> from then on. Use it as a material's or a ground's texture.
/// </remarks>
public sealed partial class GpuTexture : GraphicsResource
{
    internal GpuTexture(VrSession session, ulong handle, int width, int height, TextureFormat format, int mipLevelCount, TextureColorSpace colorSpace, string label)
        : base(session, handle, label)
    {
        Width = width;
        Height = height;
        Format = format;
        MipLevelCount = mipLevelCount;
        ColorSpace = colorSpace;
    }

    /// <summary>The width in pixels.</summary>
    public int Width { get; }

    /// <summary>The height in pixels.</summary>
    public int Height { get; }

    /// <summary>The format (8-bit RGBA, sRGB or linear).</summary>
    public TextureFormat Format { get; }

    /// <summary>The number of mip levels (1: no mipmaps).</summary>
    public int MipLevelCount { get; }

    /// <summary>How the colour values are interpreted.</summary>
    public TextureColorSpace ColorSpace { get; }

    /// <summary>True for one of a model's textures: it lives inside its model and has no handle of its own.</summary>
    public bool IsModelTexture => Handle == 0;
}
