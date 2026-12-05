using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>
/// The caustic light a <see cref="WaterRefraction"/> throws on what is seen through it: the caustics
/// noise pattern (<c>DrawingNoiseKind.Caustics</c> - the same function, drawn per pixel) moving with
/// the time and gathered by the water's curvature. The defaults: strength 0.5, frequency 0.02, speed
/// 0.25, focus 0.5, seed 0, pale (235, 248, 255).
/// </summary>
public sealed class CausticLight
{
    /// <summary>How strongly it lights the content's colour, at least 0. 0.5.</summary>
    public float Strength { get; set; } = 0.5f;

    /// <summary>Pattern cells per water unit, above 0. 0.02 (one cell per 50 units).</summary>
    public float Frequency { get; set; } = 0.02f;

    /// <summary>How fast the net drifts (its z is the session time times this). 0.25.</summary>
    public float Speed { get; set; } = 0.25f;

    /// <summary>How much the water's curvature gathers the light under crests (0: the plain pattern), at least 0. 0.5.</summary>
    public float Focus { get; set; } = 0.5f;

    /// <summary>The pattern's seed (its low 32 bits are used, as for the caustics noise). 0.</summary>
    public long Seed { get; set; }

    /// <summary>The light's colour (its alpha is not used). Pale (235, 248, 255).</summary>
    public Color Color { get; set; } = Color.FromRgb(235, 248, 255);

    /// <summary>A copy of this light.</summary>
    /// <returns>The copy.</returns>
    public CausticLight Clone() => (CausticLight)MemberwiseClone();
}
