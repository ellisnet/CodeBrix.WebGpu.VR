using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Fills;
using CodeBrix.WebGpu.VR.Animation.Planes;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// What happens to a colour a stroke picks up before it is painted: a limited
/// <see cref="Palette"/> it is pulled onto, then <see cref="Broken"/> colour (a small seeded shift of
/// hue, chroma and lightness per stroke) - worked out in Oklab. Both are off by default
/// (<c>null</c>): the colour is left as it is. The same rules run in a stroke set's colour pickup
/// (<see cref="Strokes.StrokePickup.Rules"/>), there in the stroke rasteriser's own single-precision
/// form, agreeing within float rounding.
/// <para>
/// THE ARITHMETIC (single precision, the same bits in both packages): the colour's encoded sRGB
/// channels go to Oklab (<see cref="ColorMix"/>'s conversion); with a palette, the target is the
/// nearest pigment by squared Oklab distance (ties to the earlier one) or, with
/// <see cref="PaletteMode.MixOfTwo"/>, also the nearest point on any segment between two pigments
/// (ties to the earlier pair), and the colour moves <c>snap</c> of the way to it; broken colour then
/// takes three numbers in -1..1 from the reference renderer's 32-bit hash of (rules seed, stroke
/// seed, k, 0) for k = 0 (hue), 1 (chroma), 2 (lightness), each <c>h / 4294967295 x 2 - 1</c>, turns
/// the Oklch hue by <c>Hue x u</c> degrees, scales the chroma by <c>max(1 + Chroma x u, 0)</c> and
/// moves the lightness by <c>Lightness x u</c> (clamped to 0..1); back to sRGB, every channel clamped
/// to 0..1. Math-library calls: MathF.Pow and MathF.Cbrt (the conversions), MathF.Atan2,
/// MathF.Cos, MathF.Sin and float.Hypot (broken colour).
/// </para>
/// </summary>
public sealed class ColorRules
{
    /// <summary>The most pigments a <see cref="PaintPalette"/> may have.</summary>
    public const int MaxPigments = 32;

    /// <summary>A limited palette the colour is pulled towards; or <c>null</c> (the default) for none.</summary>
    public PaintPalette Palette { get; set; }

    /// <summary>A seeded per-stroke shift of hue, chroma and lightness; or <c>null</c> (the default) for none.</summary>
    public BrokenColor Broken { get; set; }

    /// <summary>A copy (the palette and broken colour copied too).</summary>
    /// <returns>The copy.</returns>
    public ColorRules Clone() => new ColorRules { Palette = Palette?.Clone(), Broken = Broken?.Clone() };

    /// <summary>
    /// Checks the rules. <see cref="Apply"/> never throws: it reads unusable values as their nearest
    /// usable ones (the palette's first 32 pigments, an empty palette as none, the snap clamped to
    /// 0..1 with NaN as 0, an amount that is not finite as 0).
    /// </summary>
    /// <exception cref="ArgumentException">Thrown with a message that says what to change: a palette without 1 to 32 pigments, a snap outside 0..1, a hue outside 0..180, a chroma or lightness outside 0..1.</exception>
    public void Validate()
    {
        PaintPalette p = Palette;
        if (p != null)
        {
            int count = p.Pigments?.Count ?? 0;
            if (count == 0 || count > MaxPigments)
            {
                throw new ArgumentException($"A paint palette needs 1 to {MaxPigments} pigments; it has {count}.");
            }
            if (!(p.Snap >= 0f && p.Snap <= 1f))
            {
                throw new ArgumentException("A paint palette's snap must be a fraction, 0..1 (0 = untouched, 1 = fully on the palette).");
            }
            if (!Enum.IsDefined(p.Mode)) { throw new ArgumentException("A paint palette's mode must be Nearest or MixOfTwo."); }
        }
        BrokenColor b = Broken;
        if (b != null)
        {
            if (!(b.Hue >= 0f && b.Hue <= 180f)) { throw new ArgumentException("Broken colour's hue must be 0 to 180 degrees."); }
            if (!(b.Chroma >= 0f && b.Chroma <= 1f)) { throw new ArgumentException("Broken colour's chroma must be a fraction, 0..1."); }
            if (!(b.Lightness >= 0f && b.Lightness <= 1f))
            {
                throw new ArgumentException("Broken colour's lightness must be 0..1 (Oklab lightness; 0 keeps the value).");
            }
        }
    }

    /// <summary>
    /// The rules applied to one colour for a stroke's seed: the palette first, then broken colour;
    /// alpha unchanged; the result rounded to 8 bits (half away from zero).
    /// </summary>
    /// <param name="color">The colour.</param>
    /// <param name="strokeSeed">The stroke's own seed (broken colour's variation).</param>
    /// <returns>The colour after the rules.</returns>
    public Color Apply(Color color, uint strokeSeed)
    {
        Rgba32 c = color.ToRgba32();
        Vector4 r = ApplyFloat(new Vector4(c.R / 255f, c.G / 255f, c.B / 255f, 1f), strokeSeed);
        return Color.FromRgba(ColorMix.ToByte(r.X), ColorMix.ToByte(r.Y), ColorMix.ToByte(r.Z), c.A);
    }

    /// <summary>
    /// The rules applied to a straight-alpha float colour of 0..1 sRGB-encoded channels (X = R,
    /// Y = G, Z = B, W = A - the form <c>DrawingOwnershipMap.GetMeanColors</c>
    /// gives). Alpha is passed through; the channels come back clamped to 0..1 (NaN as 0).
    /// </summary>
    /// <param name="color">The colour.</param>
    /// <param name="strokeSeed">The stroke's own seed.</param>
    /// <returns>The colour after the rules.</returns>
    public Vector4 ApplyFloat(Vector4 color, uint strokeSeed)
    {
        float[] lab = ColorMix.SrgbToOklab(new[] { color.X, color.Y, color.Z });
        PaintPalette p = Palette;
        if (p != null && TryPaletteTarget(p, lab, out float[] target))
        {
            float snap = Single.IsNaN(p.Snap) ? 0f : Math.Clamp(p.Snap, 0f, 1f);
            lab = new[] { lab[0] + ((target[0] - lab[0]) * snap), lab[1] + ((target[1] - lab[1]) * snap), lab[2] + ((target[2] - lab[2]) * snap) };
        }
        if (Broken != null) { lab = ApplyBroken(Broken, lab, strokeSeed); }
        float[] rgb = ColorMix.OklabToSrgb(lab);
        return new Vector4(Unit(rgb[0]), Unit(rgb[1]), Unit(rgb[2]), color.W);
    }

    //True when the rules change a colour at all (a palette with pigments, or broken colour)
    internal bool IsActive => (Palette != null && (Palette.Pigments?.Count ?? 0) > 0) || Broken != null;

    private static float Unit(float v) => Single.IsNaN(v) ? 0f : Math.Clamp(v, 0f, 1f);

    private static float FiniteOrZero(float v) => Single.IsFinite(v) ? v : 0f;

    private static float DistanceSquared(float[] a, float[] b)
    {
        float d0 = a[0] - b[0], d1 = a[1] - b[1], d2 = a[2] - b[2];
        return (d0 * d0) + (d1 * d1) + (d2 * d2);
    }

    //The point of the palette a colour (Oklab) is pulled onto; false for an empty palette. Ties go
    //  to the earlier pigment (or pair)
    private static bool TryPaletteTarget(PaintPalette palette, float[] lab, out float[] best)
    {
        best = null;
        IReadOnlyList<Color> source = palette.Pigments;
        int count = Math.Min(source?.Count ?? 0, MaxPigments);
        if (count == 0) { return false; }
        var pigments = new float[count][];
        for (int i = 0; i < count; i++) { pigments[i] = PigmentOklab(source[i]); }
        best = pigments[0];
        float bestDistance = DistanceSquared(lab, best);
        for (int i = 1; i < count; i++)
        {
            float d = DistanceSquared(lab, pigments[i]);
            if (d < bestDistance)
            {
                best = pigments[i];
                bestDistance = d;
            }
        }
        if (palette.Mode == PaletteMode.MixOfTwo)
        {
            for (int i = 0; i < count; i++)
            {
                for (int j = i + 1; j < count; j++)
                {
                    float[] q = NearestOnSegment(lab, pigments[i], pigments[j]);
                    float d = DistanceSquared(lab, q);
                    if (d < bestDistance)
                    {
                        best = q;
                        bestDistance = d;
                    }
                }
            }
        }
        return true;
    }

    //A colour's Oklab [L, a, b] (its alpha not used)
    internal static float[] PigmentOklab(Color color)
    {
        Rgba32 c = color.ToRgba32();
        return ColorMix.SrgbToOklab(new[] { c.R / 255f, c.G / 255f, c.B / 255f });
    }

    //The closest point to p on the segment from a to b
    private static float[] NearestOnSegment(float[] p, float[] a, float[] b)
    {
        float[] ab = { b[0] - a[0], b[1] - a[1], b[2] - a[2] };
        float lengthSquared = (ab[0] * ab[0]) + (ab[1] * ab[1]) + (ab[2] * ab[2]);
        if (!(lengthSquared > 0f)) { return a; }
        float t = Math.Clamp(((((p[0] - a[0]) * ab[0]) + ((p[1] - a[1]) * ab[1])) + ((p[2] - a[2]) * ab[2])) / lengthSquared, 0f, 1f);
        return new[] { a[0] + (ab[0] * t), a[1] + (ab[1] * t), a[2] + (ab[2] * t) };
    }

    //Broken colour on an Oklab colour: the three numbers, then the hue turned (Oklch), the chroma
    //  scaled, the lightness moved (clamped to 0..1)
    private static float[] ApplyBroken(BrokenColor b, float[] lab, uint strokeSeed)
    {
        BrokenJitter(b.Seed, strokeSeed, out float uHue, out float uChroma, out float uLightness);
        float chroma = Single.Hypot(lab[1], lab[2]) * MathF.Max(1f + (FiniteOrZero(b.Chroma) * uChroma), 0f);
        float hue = MathF.Atan2(lab[2], lab[1]) + ((FiniteOrZero(b.Hue) * uHue) * (MathF.PI / 180f));
        float lightness = Math.Clamp(lab[0] + (FiniteOrZero(b.Lightness) * uLightness), 0f, 1f);
        return new[] { lightness, chroma * MathF.Cos(hue), chroma * MathF.Sin(hue) };
    }

    //The three numbers in -1..1 broken colour draws for a stroke: hash(rules seed, stroke seed as a
    //  signed integer, k, 0) for k = 0, 1, 2, each as h / 4294967295 x 2 - 1 (the stroke shader's too)
    internal static void BrokenJitter(uint rulesSeed, uint strokeSeed, out float hue, out float chroma, out float lightness)
    {
        int seed = unchecked((int)strokeSeed);
        hue = HashUnit(ShaderNoise.Hash(rulesSeed, seed, 0, 0));
        chroma = HashUnit(ShaderNoise.Hash(rulesSeed, seed, 1, 0));
        lightness = HashUnit(ShaderNoise.Hash(rulesSeed, seed, 2, 0));
    }

    //A 32-bit hash as a value in -1..1 (the stroke shader's hash_unit)
    internal static float HashUnit(uint h) => ((h / 4294967295f) * 2f) - 1f;
}
