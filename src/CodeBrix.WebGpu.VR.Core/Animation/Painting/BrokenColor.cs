namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// Broken colour for <see cref="ColorRules"/>: each stroke's colour shifted by a small amount of its
/// own - in Oklch hue and chroma, and Oklab lightness - by a 32-bit hash of the rules' seed and the
/// stroke's seed, so neighbouring strokes of one colour vibrate the way a painter's do. Every
/// amount is "up to, either way": each stroke draws three numbers in -1..1 from the hash.
/// </summary>
public sealed class BrokenColor
{
    /// <summary>Up to this many degrees of Oklch hue either way, 0..180 (12 by default).</summary>
    public float Hue { get; set; } = 12f;

    /// <summary>Up to this fraction of the chroma either way, 0..1 (0.1 by default).</summary>
    public float Chroma { get; set; } = 0.1f;

    /// <summary>Up to this much Oklab lightness either way, 0..1 (0, the default, keeps the value).</summary>
    public float Lightness { get; set; }

    /// <summary>The rules' own seed (0 by default).</summary>
    public uint Seed { get; set; }

    /// <summary>A copy.</summary>
    /// <returns>The copy.</returns>
    public BrokenColor Clone() => new BrokenColor { Hue = Hue, Chroma = Chroma, Lightness = Lightness, Seed = Seed };
}
