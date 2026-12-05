using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>Sun glints on a <see cref="WaterRefraction"/>'s water. The defaults: amount 0.8, sharpness 80, warm white (255, 245, 225).</summary>
public sealed class WaterGlints
{
    /// <summary>How bright, at least 0. 0.8.</summary>
    public float Amount { get; set; } = 0.8f;

    /// <summary>The highlight's exponent (higher: smaller, sharper glints), above 0. 80.</summary>
    public float Sharpness { get; set; } = 80f;

    /// <summary>Their colour (its alpha is not used). Warm white (255, 245, 225).</summary>
    public Color Color { get; set; } = Color.FromRgb(255, 245, 225);

    /// <summary>A copy of these glints.</summary>
    /// <returns>The copy.</returns>
    public WaterGlints Clone() => (WaterGlints)MemberwiseClone();
}
