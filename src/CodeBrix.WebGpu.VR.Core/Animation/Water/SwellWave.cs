namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>
/// One travelling wave of a <see cref="RippleSwell"/>: <c>height sin(k (d . p) - k speed t + phase)</c>
/// with <c>k = 2 pi / wavelength</c> and <c>d</c> the direction it travels. The defaults: angle 0,
/// wavelength 160, height 0.5, speed 40, phase 0.
/// </summary>
public sealed class SwellWave
{
    /// <summary>Where it travels, in degrees clockwise from +x (y points down, so 90 travels down the screen). 0.</summary>
    public float Angle { get; set; }

    /// <summary>Crest to crest, calibrated units; above 0. 160.</summary>
    public float Wavelength { get; set; } = 160f;

    /// <summary>The crest height, calibrated units. 0.5.</summary>
    public float Height { get; set; } = 0.5f;

    /// <summary>Calibrated units per second the crests travel (0 = a standing pattern that does not move). 40.</summary>
    public float Speed { get; set; } = 40f;

    /// <summary>The phase at session time 0, radians. 0.</summary>
    public float Phase { get; set; }

    /// <summary>A copy of this wave.</summary>
    /// <returns>The copy.</returns>
    public SwellWave Clone() => (SwellWave)MemberwiseClone();
}
