using System;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// An RGBA8 picture: sRGB colour, rows top first, tightly packed (4 x <see cref="Width"/> bytes a row).
/// </summary>
public sealed class RgbaImage
{
    /// <summary>
    /// Wraps pixels.
    /// </summary>
    /// <param name="width">Width, pixels.</param>
    /// <param name="height">Height, pixels.</param>
    /// <param name="pixels">4 x width x height bytes.</param>
    public RgbaImage(int width, int height, byte[] pixels)
    {
        ArgumentNullException.ThrowIfNull(pixels);
        if (width < 0 || height < 0 || pixels.Length != width * height * 4)
        {
            throw new ArgumentException("The pixels must be 4 x width x height bytes.", nameof(pixels));
        }

        Width = width;
        Height = height;
        Pixels = pixels;
    }

    /// <summary>Width, pixels.</summary>
    public int Width { get; }

    /// <summary>Height, pixels.</summary>
    public int Height { get; }

    /// <summary>The pixels: R, G, B, A per pixel, rows top first.</summary>
    public byte[] Pixels { get; }
}
