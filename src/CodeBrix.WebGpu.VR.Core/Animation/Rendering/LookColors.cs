using System;
using System.Collections.Generic;
using System.Numerics;
using System.Runtime.CompilerServices;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Fills;
using CodeBrix.WebGpu.VR.Animation.Images;

namespace CodeBrix.WebGpu.VR.Animation.Rendering;

/// <summary>
/// The representative colours of the flat look (and the brush alphas of the line look): a
/// gradient's average over its length and a picture's average over its pixels, with the reference
/// renderer's rules (alpha-weighted colour, mean alpha; straight values 0..1). Shared managed
/// arithmetic in a fixed order, so both packages compute the same colours.
/// </summary>
internal static class LookColors
{
    //How many points of a gradient are averaged
    internal const int GradientSamples = 256;

    //At most this many picture averages are kept per picture
    private const int MaxAveragesPerPicture = 64;

    private static readonly ConditionalWeakTable<ImageSource, Dictionary<Rectangle, Vector4>> PictureAverages
        = new ConditionalWeakTable<ImageSource, Dictionary<Rectangle, Vector4>>();

    //A gradient's average over 0..1: the stops held at the ends, straight interpolation between
    //  them, sampled at the centres of 256 equal steps
    internal static Vector4 GradientAverage(IReadOnlyList<ColorStop> stops)
    {
        if (stops == null || stops.Count == 0) { return Vector4.Zero; }
        int n = stops.Count;
        var positions = new float[n];
        var colors = new Vector4[n];
        for (int i = 0; i < n; i++)
        {
            Rgba32 c = stops[i].Color.ToRgba32();
            positions[i] = stops[i].Position;
            colors[i] = new Vector4(c.R / 255f, c.G / 255f, c.B / 255f, c.A / 255f);
        }
        double sr = 0.0, sg = 0.0, sb = 0.0, sa = 0.0;
        for (int i = 0; i < GradientSamples; i++)
        {
            Vector4 c = At(positions, colors, (i + 0.5f) / GradientSamples);
            double a = c.W;
            sr += c.X * a;
            sg += c.Y * a;
            sb += c.Z * a;
            sa += a;
        }
        return Unpremultiply(sr, sg, sb, sa, GradientSamples);
    }

    private static Vector4 At(float[] positions, Vector4[] colors, float t)
    {
        if (t <= positions[0]) { return colors[0]; }
        for (int i = 0; i + 1 < positions.Length; i++)
        {
            float t0 = positions[i], t1 = positions[i + 1];
            if (t <= t1)
            {
                float f = t1 > t0 ? (t - t0) / (t1 - t0) : 1f;
                Vector4 c0 = colors[i], c1 = colors[i + 1];
                return new Vector4(c0.X + ((c1.X - c0.X) * f), c0.Y + ((c1.Y - c0.Y) * f),
                    c0.Z + ((c1.Z - c0.Z) * f), c0.W + ((c1.W - c0.W) * f));
            }
        }
        return colors[colors.Length - 1];
    }

    //Alpha-weighted sums of n samples -> straight colour and mean alpha (all zeros without alpha)
    private static Vector4 Unpremultiply(double r, double g, double b, double a, int n)
    {
        if (!(a > 0.0)) { return Vector4.Zero; }
        return new Vector4((float)(r / a), (float)(g / a), (float)(b / a), (float)(a / n));
    }

    //The average of straight RGBA bytes (count pixels): alpha-weighted colour, mean alpha
    internal static Vector4 PixelAverage(ReadOnlySpan<byte> rgba, int count)
    {
        if (count <= 0 || rgba.Length < count * 4) { return Vector4.Zero; }
        ulong r = 0, g = 0, b = 0, a = 0;
        for (int i = 0, o = 0; i < count; i++, o += 4)
        {
            ulong alpha = rgba[o + 3];
            r += rgba[o] * alpha;
            g += rgba[o + 1] * alpha;
            b += rgba[o + 2] * alpha;
            a += alpha;
        }
        const double scale = 255.0 * 255.0;
        return Unpremultiply(r / scale, g / scale, b / scale, a / 255.0, count);
    }

    //The average colour of a picture's part (the whole picture when part is null), computed once
    //  per picture and part and kept while the picture lives
    internal static Vector4 PictureAverage(ImageSource source, Rectangle? part)
    {
        if (source == null || source.IsDisposed) { return Vector4.Zero; }
        Rectangle r = part ?? new Rectangle(0, 0, source.Width, source.Height);
        Dictionary<Rectangle, Vector4> averages = PictureAverages.GetValue(source, _ => new Dictionary<Rectangle, Vector4>());
        lock (averages)
        {
            if (averages.TryGetValue(r, out Vector4 known)) { return known; }
        }
        byte[] all = source.ToRgba();
        int x0 = Math.Max(0, r.X), y0 = Math.Max(0, r.Y);
        int x1 = Math.Min(source.Width, r.Right), y1 = Math.Min(source.Height, r.Bottom);
        Vector4 average = Vector4.Zero;
        if (x1 > x0 && y1 > y0)
        {
            int w = x1 - x0, h = y1 - y0;
            var bytes = new byte[w * h * 4];
            for (int y = 0; y < h; y++)
            {
                Buffer.BlockCopy(all, (((y0 + y) * source.Width) + x0) * 4, bytes, y * w * 4, w * 4);
            }
            average = PixelAverage(bytes, w * h);
        }
        lock (averages)
        {
            if (averages.Count >= MaxAveragesPerPicture) { averages.Clear(); }
            averages[r] = average;
        }
        return average;
    }

    //The representative colour of a shape fill: a gradient's average; null for other fills
    internal static Vector4? Representative(ShapeFill fill)
        => fill is GradientFill gradient ? GradientAverage(gradient.GetStops()) : (Vector4?)null;

    //A colour from 0..1 components: each clamped, times 255, rounded half away from zero
    internal static Color ToColor(Vector4 c)
        => Color.FromRgba(ToByte(c.X), ToByte(c.Y), ToByte(c.Z), ToByte(c.W));

    private static byte ToByte(float v)
    {
        float clamped = v < 0f || float.IsNaN(v) ? 0f : (v > 1f ? 1f : v);
        return (byte)MathF.Round(clamped * 255f, MidpointRounding.AwayFromZero);
    }

    //The alpha (0..1) a brush carries as a whole: a solid colour's, or a gradient fill's mean
    internal static float BrushAlpha(Color color, ShapeFill fill)
    {
        Vector4? representative = Representative(fill);
        return representative.HasValue ? representative.Value.W : color.ToRgba32().A / 255f;
    }
}
