namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// The settings of bloom (<c>Scene.Bloom</c>; null = off), with defaults that leave ordinary lit surfaces alone and make
/// emissive surfaces, glows, the sun and strong highlights bloom: what is brighter than <see cref="Threshold" /> spreads
/// a soft halo around itself, on the native HDR path. Bloom makes bright things LOOK bright; it lights no surface.
/// </summary>
public sealed class BloomSettings
{
    /// <summary>
    /// The brightness (the largest of red, green and blue, linear, as the scene target holds it) above which a pixel
    /// blooms. Default 1.5 - above a white surface lit by the default key light (about 1).
    /// </summary>
    public float Threshold { get; set; } = 1.5f;

    /// <summary>
    /// How softly bloom starts, 0 (a hard edge at the threshold) to 1 (eased in from 0 up to twice the threshold), as a
    /// fraction of the threshold. Default 0.25 (eased in from 1.125 to 1.875 with the default threshold).
    /// </summary>
    public float SoftKnee { get; set; } = 0.25f;

    /// <summary>How strongly the halo is added back; 1 adds the bright part's light once more, spread out. 0 switches bloom off (nothing is drawn). Default 0.8.</summary>
    public float Intensity { get; set; } = 0.8f;

    /// <summary>
    /// The RADIUS as the number of levels of the chain of progressively smaller copies (1 to 8): each level doubles the
    /// reach of the halo. Default 6. A small target gets fewer levels (none smaller than 2 x 2).
    /// </summary>
    public int Radius { get; set; } = 6;
}
