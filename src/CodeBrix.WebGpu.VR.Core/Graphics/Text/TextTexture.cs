using System;
using System.Drawing;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>How <see cref="GraphicsContext.CreateTextTexture" /> and <see cref="GraphicsContext.CreateParagraphTexture" /> make their texture.</summary>
public sealed class TextTextureOptions
{
    /// <summary>The paragraph layout for <see cref="GraphicsContext.CreateTextTexture" /> (box width, alignment, limits, shaping), or null (the default): no wrapping, lines break at <c>\n</c>, left-aligned.</summary>
    public ParagraphOptions Paragraph { get; set; }

    /// <summary>The colour baked into the texels (default white). Its channels become the texels' bytes as they are (sRGB-encoded colour when the texture is <see cref="Srgb" />).</summary>
    public Color4 Color { get; set; } = Color4.White;

    /// <summary>
    /// False (the default): STRAIGHT alpha - the colour in every texel, the coverage (times the colour's alpha) as
    /// alpha, the form the scene's materials and panels take. True (premultiplied alpha) is not supported by this
    /// library: creating the texture throws <see cref="NotSupportedException" />.
    /// </summary>
    public bool Premultiplied { get; set; }

    /// <summary>Empty pixels kept round the text's box (default 1; at least 0).</summary>
    public int Padding { get; set; } = 1;

    /// <summary>True for a full mip chain (text on a mesh seen at a distance); default false.</summary>
    public bool Mipmaps { get; set; }

    /// <summary>True for an RGBA8UnormSrgb texture (the colour is then sRGB-encoded data that sampling turns linear); default false (RGBA8Unorm).</summary>
    public bool Srgb { get; set; }

    /// <summary>A label for the texture, or null.</summary>
    public string Label { get; set; }
}

/// <summary>
/// Text rendered into a texture (<see cref="GraphicsContext.CreateTextTexture" />) by the native text engine (the one
/// that measures): the texture, where the text's origin is in it, and the paragraph it shows. Use it as a material's
/// texture. Owns its texture: dispose it when done.
/// </summary>
public sealed class TextTexture : IDisposable
{
    internal TextTexture(GpuTexture texture, Vector2 origin, Paragraph paragraph)
    {
        Texture = texture;
        Origin = origin;
        Paragraph = paragraph;
    }

    /// <summary>The texture (RGBA8; white text unless <see cref="TextTextureOptions.Color" /> said otherwise; ready once the native side made it).</summary>
    public GpuTexture Texture { get; }

    /// <summary>Where the text's origin (the box's left edge on the first baseline) is in the texture, in texels from its top-left corner: the padding across, the padding plus the ascent down.</summary>
    public Vector2 Origin { get; }

    /// <summary>The paragraph the texture shows (its lines, sizes and missing characters).</summary>
    public Paragraph Paragraph { get; }

    /// <summary>The texture's width in texels.</summary>
    public int Width => Texture.Width;

    /// <summary>The texture's height in texels.</summary>
    public int Height => Texture.Height;

    /// <summary>The rectangle to draw the texture into so that the text's origin lands on <paramref name="position" /> at <paramref name="scale" /> (1 = crisp, texel for pixel).</summary>
    /// <param name="position">Where the text's origin goes, pixels.</param>
    /// <param name="scale">The scale (default 1).</param>
    /// <returns>The destination rectangle.</returns>
    public RectangleF DestinationAt(Vector2 position, float scale = 1f) =>
        new RectangleF(position.X - (Origin.X * scale), position.Y - (Origin.Y * scale), Width * scale, Height * scale);

    /// <summary>Disposes the texture.</summary>
    public void Dispose() => Texture.Dispose();
}
