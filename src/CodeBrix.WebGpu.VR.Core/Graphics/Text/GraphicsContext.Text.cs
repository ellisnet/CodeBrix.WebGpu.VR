using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics.Text;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

public sealed partial class GraphicsContext
{
    /// <summary>
    /// Lays out <paramref name="text" /> in <paramref name="font" /> at an em size in pixels (one line per <c>\n</c>, or
    /// a wrapped paragraph with <see cref="TextTextureOptions.Paragraph" />) and renders it into a texture, natively
    /// and with the same layout <see cref="Font.LayoutParagraph" /> gives: a label, a sign on a mesh. Fonts come from
    /// bytes (<see cref="Font.FromBytes(byte[])" />); a character the font lacks is drawn as its <c>.notdef</c> glyph and
    /// reported in <see cref="Paragraph.Missing" /> of the result. The texture is ready once the native side has made it
    /// (<see cref="GpuTexture" />).
    /// </summary>
    /// <param name="font">The font (not the built-in dot font).</param>
    /// <param name="text">The text.</param>
    /// <param name="size">The em size in pixels.</param>
    /// <param name="options">The layout and texture options, or null for the defaults (white, straight alpha, no wrapping).</param>
    /// <returns>The texture and where the text's origin is in it (the caller owns it).</returns>
    /// <exception cref="ArgumentNullException"><paramref name="font" /> is null.</exception>
    /// <exception cref="ArgumentOutOfRangeException">The size is not a positive number, or above 10000.</exception>
    /// <exception cref="NotSupportedException">The built-in dot font, or premultiplied alpha.</exception>
    /// <exception cref="VrException">The native library refused it (a texture larger than 16384 on a side, a closed session).</exception>
    public TextTexture CreateTextTexture(Font font, string text, float size, TextTextureOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(font);
        if (!Font.ValidSize(size)) throw new ArgumentOutOfRangeException(nameof(size), size, "Pass an em size in pixels above 0 and at most 10000.");
        Paragraph paragraph = font.LayoutParagraph(text ?? string.Empty, size, options?.Paragraph);
        return CreateParagraphTexture(font, paragraph, options);
    }

    /// <summary>
    /// Renders a laid-out paragraph (<see cref="Font.LayoutParagraph" />, <see cref="Font.FitParagraph" />) into a
    /// texture covering the paragraph's box (its content width unless the box has a width) plus the padding. The
    /// native side lays the paragraph's text out again with the same font, size and options (the same engine: the same
    /// result). See <see cref="CreateTextTexture" />.
    /// </summary>
    /// <param name="font">The font the paragraph was laid out in.</param>
    /// <param name="paragraph">The paragraph (made by <paramref name="font" />).</param>
    /// <param name="options">The texture options (its Paragraph is ignored), or null for the defaults.</param>
    /// <returns>The texture and where the text's origin is in it (the caller owns it).</returns>
    /// <exception cref="ArgumentNullException"><paramref name="font" /> or <paramref name="paragraph" /> is null.</exception>
    /// <exception cref="ArgumentException">The paragraph is empty (laid out at a size that is not a positive number) or was not laid out by a font.</exception>
    /// <exception cref="NotSupportedException">The built-in dot font, or premultiplied alpha.</exception>
    public unsafe TextTexture CreateParagraphTexture(Font font, Paragraph paragraph, TextTextureOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(font);
        ArgumentNullException.ThrowIfNull(paragraph);
        font.RequireOutlines();
        ThrowIfClosed();
        options ??= new TextTextureOptions();
        if (options.Premultiplied) throw new NotSupportedException("Premultiplied text textures are not supported: the scene's materials and panels take straight alpha.");
        if (paragraph.Size <= 0f || paragraph.SourceText == null)
        {
            throw new ArgumentException("The paragraph is empty (it was laid out at a size that is not a positive number), or it was not laid out by Font.LayoutParagraph.", nameof(paragraph));
        }

        Utf8Text utf8 = Utf8Text.Of(paragraph.SourceText);
        NParagraphOptions layout = Font.ToNative(paragraph.SourceOptions);
        Color4 c = options.Color;
        NTextTextureOptions n = new NTextTextureOptions
        {
            Size = (uint)sizeof(NTextTextureOptions),
            Color = new NVec4 { X = c.R, Y = c.G, Z = c.B, W = c.A },
            Padding = (uint)Math.Max(options.Padding, 0),
            Mipmaps = Interop.Native.Flag(options.Mipmaps),
            Srgb = Interop.Native.Flag(options.Srgb),
        };
        NTextTextureInfo info = new NTextTextureInfo { Size = (uint)sizeof(NTextTextureInfo) };
        ulong handle = 0;
        fixed (byte* p = utf8.Bytes)
        {
            NativeCall.Check(NativeMethods.cbhmd_text_texture_create(Session.Native, font.Handle, p, (uint)utf8.Bytes.Length, paragraph.Size, &layout, &n, &handle, &info), "Making a text texture");
        }

        GC.KeepAlive(font);
        int mips = options.Mipmaps ? 1 + (int)Math.Floor(Math.Log2(Math.Max(info.Width, info.Height))) : 1;
        GpuTexture texture = new GpuTexture(
            Session,
            handle,
            (int)info.Width,
            (int)info.Height,
            options.Srgb ? TextureFormat.Rgba8UnormSrgb : TextureFormat.Rgba8Unorm,
            mips,
            options.Srgb ? TextureColorSpace.Srgb : TextureColorSpace.Linear,
            options.Label ?? "text");
        return new TextTexture(texture, new Vector2(info.Origin.X, info.Origin.Y), paragraph);
    }
}
