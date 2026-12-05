namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// What a <see cref="PaintPalette"/> pulls a colour onto. The zero value,
/// <see cref="Nearest"/>, is the default.
/// </summary>
public enum PaletteMode
{
    /// <summary>The nearest pigment in Oklab (posterises).</summary>
    Nearest = 0,

    /// <summary>
    /// The nearest MIX OF TWO pigments: the closest point, in Oklab, on any straight segment between
    /// two pigments - how a limited palette is really used, keeping gradations (one pigment: that
    /// pigment).
    /// </summary>
    MixOfTwo = 1,
}
