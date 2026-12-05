using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;

namespace CodeBrix.WebGpu.VR.Animation.Fills;

/// <summary>
/// Mixing two colors in a chosen <see cref="ColorInterpolation"/> space - what a perceptual
/// <see cref="CodeBrix.WebGpu.VR.Animation.Animation.ColorRamp"/>, a gradient with an interpolation, or
/// a color bound as a function of time (<c>DrawingAnimations.Bind</c> with a
/// <c>Func&lt;double, Color&gt;</c>) uses. Computed in shared managed code in single precision, so
/// both packages give the same colors.
/// <para>
/// THE ARITHMETIC: <see cref="ColorInterpolation.Srgb"/> is the library's channel rule exactly
/// (each 8-bit channel <c>a + (b - a) x t</c> in double, rounded half away from zero). The other
/// spaces work on 0..1 channels in single precision: the sRGB transfer curve (and back), Björn
/// Ottosson's Oklab matrices with a cube root between them, Oklch as Oklab's lightness, chroma
/// (the length of a, b) and hue (degrees 0..360); the two colors are premultiplied by alpha (in
/// Oklch the lightness and chroma, not the hue), mixed component by component as
/// <c>a + t x (b - a)</c> (Oklch's hue first moved by whole turns onto the shorter arc), divided
/// back by the mixed alpha, converted back to sRGB, clamped to 0..1 and rounded to 8 bits half away
/// from zero. The ends are exact: t at or below 0 gives the first color, at or above 1 the second,
/// and two equal colors give that color.
/// </para>
/// </summary>
public static class ColorMix
{
    //Below this Oklch chroma a color is grey and its hue means nothing (CSS Color 4: powerless)
    private const float PowerlessChroma = 1.0e-4f;

    private static readonly float[,] SrgbToLms =
    {
        { 0.41222146f, 0.53633255f, 0.051445995f },
        { 0.2119035f, 0.6806995f, 0.10739696f },
        { 0.08830246f, 0.28171885f, 0.6299787f },
    };

    private static readonly float[,] LmsToLab =
    {
        { 0.21045426f, 0.7936178f, -0.004072047f },
        { 1.9779985f, -2.4285922f, 0.4505937f },
        { 0.025904037f, 0.78277177f, -0.80867577f },
    };

    private static readonly float[,] LabToLms =
    {
        { 1.0f, 0.39633778f, 0.21580376f },
        { 1.0f, -0.105561346f, -0.06385417f },
        { 1.0f, -0.08948418f, -1.2914855f },
    };

    private static readonly float[,] LmsToSrgb =
    {
        { 4.0767417f, -3.3077116f, 0.23096994f },
        { -1.268438f, 2.6097574f, -0.34131938f },
        { -0.0041960863f, -0.7034186f, 1.7076147f },
    };

    /// <summary>
    /// The color <paramref name="t"/> of the way from <paramref name="a"/> to <paramref name="b"/>
    /// in a space (see the class remarks for the exact arithmetic).
    /// </summary>
    /// <param name="a">The color at t = 0.</param>
    /// <param name="b">The color at t = 1.</param>
    /// <param name="t">How far, 0..1 (clamped; NaN counts as 0).</param>
    /// <param name="space">The space to mix in.</param>
    /// <returns>The mixed color, 8 bits per channel.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="space"/> is not defined.</exception>
    public static Color Mix(Color a, Color b, float t, ColorInterpolation space)
    {
        if (!Enum.IsDefined(space)) { throw new ArgumentOutOfRangeException(nameof(space)); }
        t = Single.IsNaN(t) ? 0f : Math.Clamp(t, 0f, 1f);
        Rgba32 pa = a.ToPixel<Rgba32>();
        Rgba32 pb = b.ToPixel<Rgba32>();
        Rgba32 mixed = MixPixel(pa, pb, t, space);
        return Color.FromRgba(mixed.R, mixed.G, mixed.B, mixed.A);
    }

    //Two 8-bit colors mixed (t already clamped)
    internal static Rgba32 MixPixel(Rgba32 a, Rgba32 b, float t, ColorInterpolation space)
    {
        if (space == ColorInterpolation.Srgb)
        {
            double u = t;
            return new Rgba32(Channel(a.R, b.R, u), Channel(a.G, b.G, u), Channel(a.B, b.B, u), Channel(a.A, b.A, u));
        }
        float[] mixed = MixFloat(ToFloat(a), ToFloat(b), t, space);
        return new Rgba32(ToByte(mixed[0]), ToByte(mixed[1]), ToByte(mixed[2]), ToByte(mixed[3]));
    }

    //One 8-bit channel interpolated and rounded half away from zero - the ramp's and track's rule
    internal static byte Channel(byte from, byte to, double u)
        => (byte)Math.Clamp(Math.Round(from + ((to - from) * u), MidpointRounding.AwayFromZero), 0, 255);

    //Two straight-alpha colors of 0..1 sRGB-encoded channels mixed t of the way in a space: the
    //  ends (and a segment between equal colors) exact, Srgb straight and unrounded, the others
    //  premultiplied; every channel of the result clamped to 0..1 (NaN counts as 0)
    internal static float[] MixFloat(float[] a, float[] b, float t, ColorInterpolation space)
    {
        float[] mixed;
        if (Same(a, b) || t <= 0f)
        {
            mixed = (float[])a.Clone();
        }
        else if (t >= 1f)
        {
            mixed = (float[])b.Clone();
        }
        else
        {
            switch (space)
            {
                case ColorInterpolation.LinearRgb:
                    mixed = MixRectangular(SrgbToLinear(a), SrgbToLinear(b), t);
                    mixed = LinearToSrgb(mixed);
                    break;
                case ColorInterpolation.Oklab:
                    mixed = MixRectangular(SrgbToOklab(a), SrgbToOklab(b), t);
                    mixed = OklabToSrgb(mixed);
                    break;
                case ColorInterpolation.Oklch:
                    mixed = MixOklch(a, b, t);
                    break;
                default:
                    mixed = new[] { a[0] + ((b[0] - a[0]) * t), a[1] + ((b[1] - a[1]) * t), a[2] + ((b[2] - a[2]) * t), a[3] + ((b[3] - a[3]) * t) };
                    break;
            }
        }
        for (int i = 0; i < 4; i++) { mixed[i] = Single.IsNaN(mixed[i]) ? 0f : Math.Clamp(mixed[i], 0f, 1f); }
        return mixed;
    }

    //A 0..1 value as an 8-bit channel: clamped, rounded half away from zero (NaN counts as 0)
    internal static byte ToByte(float v)
    {
        if (Single.IsNaN(v)) { return 0; }
        return (byte)MathF.Round(Math.Clamp(v, 0f, 1f) * 255f, MidpointRounding.AwayFromZero);
    }

    internal static float[] ToFloat(Rgba32 c) => new[] { c.R / 255f, c.G / 255f, c.B / 255f, c.A / 255f };

    //Encoded sRGB [r, g, b] (0..1) to Oklab [L, a, b] - the conversion the mixing uses
    internal static float[] SrgbToOklab(float[] rgb)
    {
        float[] linear = { SrgbToLinear(rgb[0]), SrgbToLinear(rgb[1]), SrgbToLinear(rgb[2]) };
        float[] lms = Multiply(SrgbToLms, linear);
        for (int i = 0; i < 3; i++) { lms[i] = MathF.Cbrt(lms[i]); }
        float[] lab = Multiply(LmsToLab, lms);
        return rgb.Length > 3 ? new[] { lab[0], lab[1], lab[2], rgb[3] } : lab;
    }

    //Oklab [L, a, b] to encoded sRGB (0..1, NOT clamped: an out-of-gamut color comes back outside 0..1)
    internal static float[] OklabToSrgb(float[] lab)
    {
        float[] lms = Multiply(LabToLms, lab);
        for (int i = 0; i < 3; i++) { lms[i] = lms[i] * lms[i] * lms[i]; }
        float[] linear = Multiply(LmsToSrgb, lms);
        float[] rgb = { LinearToSrgb(linear[0]), LinearToSrgb(linear[1]), LinearToSrgb(linear[2]) };
        return lab.Length > 3 ? new[] { rgb[0], rgb[1], rgb[2], lab[3] } : rgb;
    }

    //The sRGB transfer curve: an encoded channel to linear light (sign-preserving beyond 0..1)
    internal static float SrgbToLinear(float x)
    {
        if (MathF.Abs(x) <= 0.04045f) { return x * (1f / 12.92f); }
        return MathF.CopySign(MathF.Pow((MathF.Abs(x) + 0.055f) * (1f / 1.055f), 2.4f), x);
    }

    //Linear light to an encoded sRGB channel (sign-preserving beyond 0..1)
    internal static float LinearToSrgb(float x)
    {
        if (MathF.Abs(x) <= 0.0031308f) { return x * 12.92f; }
        return MathF.CopySign((1.055f * MathF.Pow(MathF.Abs(x), 1f / 2.4f)) - 0.055f, x);
    }

    private static float[] SrgbToLinear(float[] c) => new[] { SrgbToLinear(c[0]), SrgbToLinear(c[1]), SrgbToLinear(c[2]), c[3] };

    private static float[] LinearToSrgb(float[] c) => new[] { LinearToSrgb(c[0]), LinearToSrgb(c[1]), LinearToSrgb(c[2]), c[3] };

    //Two colors of a rectangular space (three components and alpha) premultiplied, mixed and
    //  divided back by the mixed alpha
    private static float[] MixRectangular(float[] a, float[] b, float t)
    {
        float[] pa = { a[0] * a[3], a[1] * a[3], a[2] * a[3], a[3] };
        float[] pb = { b[0] * b[3], b[1] * b[3], b[2] * b[3], b[3] };
        float[] m = Lerp(pa, pb, t);
        float scale = m[3] == 0f ? 1f : 1f / m[3];
        return new[] { m[0] * scale, m[1] * scale, m[2] * scale, m[3] };
    }

    //Oklch: lightness and chroma premultiplied (not the hue), a grey end taking the other end's
    //  hue, the second hue moved onto the shorter arc, mixed, divided back, converted to sRGB
    private static float[] MixOklch(float[] a, float[] b, float t)
    {
        float[] ca = LabToLch(SrgbToOklab(a));
        float[] cb = LabToLch(SrgbToOklab(b));
        if (ca[1] < PowerlessChroma) { ca[2] = cb[2]; }
        if (cb[1] < PowerlessChroma) { cb[2] = ca[2]; }
        float[] pa = { ca[0] * ca[3], ca[1] * ca[3], ca[2], ca[3] };
        float[] pb = { cb[0] * cb[3], cb[1] * cb[3], cb[2], cb[3] };
        float dh = (pb[2] - pa[2]) * (1f / 360f);
        pb[2] -= 360f * MathF.CopySign(MathF.Ceiling((MathF.Abs(dh) - 0.25f) - 0.25f), dh);
        float[] m = Lerp(pa, pb, t);
        float scale = m[3] == 0f ? 1f : 1f / m[3];
        float[] lch = { m[0] * scale, m[1] * scale, m[2], m[3] };
        return OklabToSrgb(LchToLab(lch));
    }

    //Oklab [L, a, b, alpha] to Oklch [L, C, h (degrees 0..360), alpha]
    private static float[] LabToLch(float[] lab)
    {
        float h = MathF.Atan2(lab[2], lab[1]) * (180f / MathF.PI);
        if (h < 0f) { h += 360f; }
        float c = (float)Math.Sqrt(((double)lab[1] * lab[1]) + ((double)lab[2] * lab[2]));
        return new[] { lab[0], c, h, lab[3] };
    }

    //Oklch [L, C, h, alpha] to Oklab [L, a, b, alpha]
    private static float[] LchToLab(float[] lch)
    {
        float radians = lch[2] * (MathF.PI / 180f);
        return new[] { lch[0], lch[1] * MathF.Cos(radians), lch[1] * MathF.Sin(radians), lch[3] };
    }

    private static float[] Lerp(float[] a, float[] b, float t)
        => new[] { a[0] + (t * (b[0] - a[0])), a[1] + (t * (b[1] - a[1])), a[2] + (t * (b[2] - a[2])), a[3] + (t * (b[3] - a[3])) };

    private static float[] Multiply(float[,] m, float[] v)
        => new[]
        {
            (m[0, 0] * v[0]) + (m[0, 1] * v[1]) + (m[0, 2] * v[2]),
            (m[1, 0] * v[0]) + (m[1, 1] * v[1]) + (m[1, 2] * v[2]),
            (m[2, 0] * v[0]) + (m[2, 1] * v[1]) + (m[2, 2] * v[2]),
        };

    private static bool Same(float[] a, float[] b) => a[0] == b[0] && a[1] == b[1] && a[2] == b[2] && a[3] == b[3];
}
