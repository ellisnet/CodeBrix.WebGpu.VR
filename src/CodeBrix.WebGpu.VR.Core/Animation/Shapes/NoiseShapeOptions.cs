using System;
using CodeBrix.WebGpu.VR.Animation.Animation;

namespace CodeBrix.WebGpu.VR.Animation.Shapes;

/// <summary>
/// The options of a <see cref="NoiseShape"/>: the planes' fill options (a z for evolving noise -
/// often the time times a speed - octaves, lacunarity, gain, offsets in calibrated units) and the
/// colour ramp the noise value is mapped through. The defaults are those of
/// <c>DrawingNoise.Fill</c>: plain 2D noise, one octave, lacunarity 2, gain 0.5, no offset, black to
/// white. The shape copies the options when it is made.
/// </summary>
public sealed class NoiseShapeOptions
{
    private int _octaves = 1;
    private double _lacunarity = 2.0;
    private double _gain = 0.5;

    /// <summary>
    /// The third coordinate for evolving noise (often the time times a speed), or <c>null</c> (the
    /// default) for 2D noise. The caustics kind takes it as its time.
    /// </summary>
    public double? Z { get; set; }

    /// <summary>The number of fractal octaves, 1 to 30 (1, the default, is plain noise).</summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set outside 1..30.</exception>
    public int Octaves
    {
        get => _octaves;
        set
        {
            if (value < 1 || value > 30) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _octaves = value;
        }
    }

    /// <summary>The frequency multiplier from one octave to the next (2 by default).</summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to a value that is not finite.</exception>
    public double Lacunarity
    {
        get => _lacunarity;
        set
        {
            if (!double.IsFinite(value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _lacunarity = value;
        }
    }

    /// <summary>The amplitude multiplier from one octave to the next (0.5 by default).</summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to a value that is not finite.</exception>
    public double Gain
    {
        get => _gain;
        set
        {
            if (!double.IsFinite(value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _gain = value;
        }
    }

    /// <summary>Shifts the pattern horizontally, calibrated units (scrolling).</summary>
    public double OffsetX { get; set; }

    /// <summary>Shifts the pattern vertically, calibrated units.</summary>
    public double OffsetY { get; set; }

    /// <summary>
    /// The colours along the noise value, from -1 (ramp position 0) to 1 (position 1); two stops at
    /// one position make a hard threshold (a dissolve pattern). <c>null</c> (the default): black to
    /// white.
    /// </summary>
    public ColorRamp Ramp { get; set; }

    /// <summary>A copy of these options.</summary>
    /// <returns>The copy.</returns>
    public NoiseShapeOptions Clone() => (NoiseShapeOptions)MemberwiseClone();
}
