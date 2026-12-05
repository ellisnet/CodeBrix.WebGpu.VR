namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>What a <see cref="WaterSource"/> takes its water from.</summary>
public enum WaterSourceKind
{
    /// <summary>A <see cref="RippleField"/>: rings and swell from a formula, exact in time.</summary>
    Ripples = 0,

    /// <summary>A height picture: heights from a picture's red channel, stretched over a place.</summary>
    Picture = 1,
}
