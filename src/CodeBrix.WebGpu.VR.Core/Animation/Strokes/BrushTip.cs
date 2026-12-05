using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Images;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>
/// One brush mark - YOUR picture (the library ships none): how much paint it lays (and, for a
/// surface finish, how thick), measured ALONG the stroke (x: from the first tip to the last) and
/// ACROSS it (y: from the left of the direction of travel to its right), stretched over the stroke's
/// whole length and width (it does not repeat). Values are 0..1. Put tips together in a
/// <see cref="BrushTips"/>.
/// </summary>
public sealed class BrushTip
{
    /// <summary>A tip from values: the coverage and, optionally, the height, each <paramref name="size"/>'s width times its height values, row by row (any size: both are resampled to the tips' size by <see cref="BrushTips"/>).</summary>
    /// <param name="size">The values' width (along the stroke) and height (across it), 1 or more each.</param>
    /// <param name="coverage">How much paint, 0..1 (multiplies the stroke's alpha).</param>
    /// <param name="height">How thick the paint lies, 0..1; or <c>null</c> for flat (as thick as it covers, stored as 1).</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="coverage"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when a size is less than 1 or an array does not hold width x height values.</exception>
    public BrushTip(Size size, float[] coverage, float[] height = null)
    {
        if (coverage == null) { throw new ArgumentNullException(nameof(coverage)); }
        if (size.Width < 1 || size.Height < 1) { throw new ArgumentException($"A brush tip needs a size of at least 1 x 1 ({size.Width} x {size.Height} was given).", nameof(size)); }
        int count = size.Width * size.Height;
        if (coverage.Length != count) { throw new ArgumentException($"The coverage holds {coverage.Length} values; a {size.Width} x {size.Height} tip needs {count}.", nameof(coverage)); }
        if (height != null && height.Length != count) { throw new ArgumentException($"The height holds {height.Length} values; a {size.Width} x {size.Height} tip needs {count}.", nameof(height)); }
        Size = size;
        Coverage = (float[])coverage.Clone();
        Height = (float[])height?.Clone();
    }

    /// <summary>The size of <see cref="Coverage"/> and <see cref="Height"/>: width along the stroke, height across it.</summary>
    public Size Size { get; }

    /// <summary>How much paint, 0..1 (multiplies the stroke's alpha), row by row.</summary>
    public float[] Coverage { get; }

    /// <summary>How thick the paint lies, 0..1 (read by a surface finish), row by row; <c>null</c> for flat.</summary>
    public float[] Height { get; }

    /// <summary>
    /// A tip from a picture: the coverage is the picture's ALPHA (byte / 255), and with
    /// <paramref name="heightFromLuminance"/> the height is its luminance (Rec. 709 weights of the
    /// sRGB-encoded channels, divided by 255; dark = thin), otherwise flat. The picture's rows run along
    /// the stroke left to right, its columns across it top (left of travel) to bottom.
    /// </summary>
    /// <param name="picture">The picture.</param>
    /// <param name="heightFromLuminance">True to take the height from the luminance.</param>
    /// <returns>The tip.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="picture"/> is null.</exception>
    public static BrushTip FromImage(ImageSource picture, bool heightFromLuminance)
    {
        if (picture == null) { throw new ArgumentNullException(nameof(picture)); }
        int w = picture.Width, h = picture.Height;
        byte[] rgba = picture.ToRgba();
        var coverage = new float[w * h];
        float[] height = heightFromLuminance ? new float[w * h] : null;
        for (int i = 0, o = 0; i < coverage.Length; i++, o += 4)
        {
            coverage[i] = rgba[o + 3] / 255f;
            if (height != null) { height[i] = ((0.2126f * rgba[o]) + (0.7152f * rgba[o + 1]) + (0.0722f * rgba[o + 2])) / 255f; }
        }
        return new BrushTip(new Size(w, h), coverage, height);
    }
}
