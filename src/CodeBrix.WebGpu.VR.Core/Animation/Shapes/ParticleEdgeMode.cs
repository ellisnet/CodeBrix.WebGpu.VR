namespace CodeBrix.WebGpu.VR.Animation.Shapes;

/// <summary>
/// How a <see cref="ParticlesShape"/> draws the soft edge of each dot.
/// </summary>
public enum ParticleEdgeMode
{
    /// <summary>
    /// A radial gradient from the dot's colour to the same colour at alpha 0, held to
    /// <c>1 - softness</c> of the radius, filled as an anti-aliased circle by the canvas (the
    /// default, and the original drawing).
    /// </summary>
    Gradient = 0,

    /// <summary>
    /// The reference renderer's dot, computed per output pixel: with d the distance from the centre
    /// in radii, the alpha is held to <c>1 - softness</c>, fades linearly to 0 at the edge
    /// (<c>clamp(1 - (d - (1 - softness)) / softness, 0, 1)</c>; 1 for softness 0), and is
    /// multiplied by a rim anti-aliased over one output pixel centred on the radius
    /// (<c>clamp((1 - d) / w + 0.5, 0, 1)</c>, w the change of d across a pixel). The dots are
    /// composited over each other in order and the result drawn 1:1.
    /// </summary>
    Falloff = 1,
}
