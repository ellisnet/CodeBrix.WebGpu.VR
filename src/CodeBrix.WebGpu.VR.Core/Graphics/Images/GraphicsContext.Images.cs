using System;
using System.IO;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Graphics.Loading;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

public sealed partial class GraphicsContext
{
    /// <summary>
    /// A texture from RGBA8 pixels: sRGB-encoded colour or linear data as <paramref name="colorSpace"/> says, STRAIGHT
    /// alpha, rows top first, <paramref name="stride"/> bytes a row (0: tightly packed). The pixels are copied before
    /// this returns; the native side builds the mip chain and the texture is <see cref="GpuTexture.IsReady"/> from the
    /// frame it is applied in.
    /// </summary>
    /// <param name="rgba">The pixels.</param>
    /// <param name="width">The width, 1 to 16384.</param>
    /// <param name="height">The height, 1 to 16384.</param>
    /// <param name="colorSpace">How the values are interpreted.</param>
    /// <param name="mipmaps">Make a mip chain.</param>
    /// <param name="label">A label, or null.</param>
    /// <param name="stride">Bytes a row (0: 4 x width).</param>
    /// <returns>The texture.</returns>
    /// <exception cref="VrException">A size is out of range or the pixels are too few.</exception>
    public unsafe GpuTexture CreateTextureFromRgba(ReadOnlySpan<byte> rgba, int width, int height, TextureColorSpace colorSpace = TextureColorSpace.Srgb, bool mipmaps = true, string label = null, int stride = 0)
    {
        ThrowIfClosed();
        if (width <= 0 || height <= 0 || stride < 0)
        {
            throw new VrException(VrStatus.InvalidArgument, "A texture's width and height must be above 0 and its stride 0 or more.");
        }

        NImageDesc d = new NImageDesc
        {
            Size = (uint)sizeof(NImageDesc),
            Width = (uint)width,
            Height = (uint)height,
            Stride = (uint)stride,
            Format = 0,
            ColorSpace = colorSpace == TextureColorSpace.Srgb ? 0u : 1u,
            Mipmaps = Interop.Native.Flag(mipmaps),
        };
        byte[] labelBytes = label != null ? System.Text.Encoding.UTF8.GetBytes(label) : Array.Empty<byte>();
        ulong handle;
        fixed (byte* p = rgba)
        fixed (byte* l = labelBytes)
        {
            NativeCall.Check(NativeMethods.cbhmd_texture_create(Session.Native, &d, p, (ulong)rgba.Length, l, (uint)labelBytes.Length, out handle), "Creating a texture");
        }

        int mips = mipmaps ? 1 + (int)Math.Floor(Math.Log2(Math.Max(width, height))) : 1;
        TextureFormat format = colorSpace == TextureColorSpace.Srgb ? TextureFormat.Rgba8UnormSrgb : TextureFormat.Rgba8Unorm;
        return new GpuTexture(Session, handle, width, height, format, mips, colorSpace, label);
    }

    /// <summary>Decodes an image file (PNG, JPEG, ... through CodeBrix.Imaging) into a texture.</summary>
    /// <param name="path">The file.</param>
    /// <param name="options">The options (null: mipmapped sRGB colour).</param>
    /// <returns>The texture.</returns>
    /// <exception cref="InvalidDataException">The file is not an image CodeBrix.Imaging can decode.</exception>
    public GpuTexture CreateTextureFromFile(string path, TextureLoadOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(path);
        return CreateTextureFromEncoded(File.ReadAllBytes(path), WithLabel(options, Path.GetFileName(path)));
    }

    /// <summary>Decodes an image from a stream into a texture.</summary>
    /// <param name="stream">The encoded image.</param>
    /// <param name="options">The options (null: mipmapped sRGB colour).</param>
    /// <returns>The texture.</returns>
    /// <exception cref="InvalidDataException">The bytes are not an image CodeBrix.Imaging can decode.</exception>
    public GpuTexture CreateTextureFromStream(Stream stream, TextureLoadOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(stream);
        using MemoryStream copy = new MemoryStream();
        stream.CopyTo(copy);
        return CreateTextureFromEncoded(copy.ToArray(), options);
    }

    /// <summary>Decodes an encoded image (the bytes of a PNG, JPEG, ... file) into a texture.</summary>
    /// <param name="encoded">The encoded image.</param>
    /// <param name="options">The options (null: mipmapped sRGB colour).</param>
    /// <returns>The texture.</returns>
    /// <exception cref="InvalidDataException">The bytes are not an image CodeBrix.Imaging can decode.</exception>
    public GpuTexture CreateTextureFromEncoded(ReadOnlySpan<byte> encoded, TextureLoadOptions options = null)
    {
        options ??= new TextureLoadOptions();
        byte[] pixels = TextureDecoder.Decode(encoded.ToArray(), options.Label ?? "texture", Math.Max(options.MaxSize, 0), out int width, out int height);
        return FromOptions(pixels, width, height, options);
    }

    /// <summary>A texture from a CodeBrix.Imaging image (converted to RGBA8).</summary>
    /// <param name="image">The image.</param>
    /// <param name="options">The options (null: mipmapped sRGB colour).</param>
    /// <returns>The texture.</returns>
    public GpuTexture CreateTextureFromImage(Image image, TextureLoadOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(image);
        options ??= new TextureLoadOptions();
        using Image<Rgba32> rgba = image.CloneAs<Rgba32>();
        byte[] pixels = new byte[checked(rgba.Width * rgba.Height * 4)];
        rgba.CopyPixelDataTo(pixels);
        return FromOptions(pixels, rgba.Width, rgba.Height, options);
    }

    private GpuTexture FromOptions(byte[] pixels, int width, int height, TextureLoadOptions options)
    {
        if (options.PremultiplyAlpha)
        {
            throw new VrException(VrStatus.Unsupported, "Premultiplied textures are not supported: the scene's materials take straight alpha.");
        }

        return CreateTextureFromRgba(pixels, width, height, options.ColorSpace, options.Mipmaps, options.Label);
    }

    private static TextureLoadOptions WithLabel(TextureLoadOptions options, string label)
    {
        options ??= new TextureLoadOptions();
        if (options.Label != null)
        {
            return options;
        }

        return new TextureLoadOptions { Mipmaps = options.Mipmaps, ColorSpace = options.ColorSpace, PremultiplyAlpha = options.PremultiplyAlpha, MaxSize = options.MaxSize, Label = label };
    }
}
