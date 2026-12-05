namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>The options of <see cref="DirectionField.FromNoise"/>.</summary>
public sealed class NoiseFieldOptions
{
    /// <summary>The third noise coordinate (often a time times a speed - passed in, never read from a clock); or <c>null</c> (the default) for 2D noise.</summary>
    public double? Z { get; set; }

    /// <summary>How many half turns the noise's full swing (-1..1) turns the direction by: the angle is <c>BaseAngle + Turns x 180 x noise</c>. 1 by default.</summary>
    public float Turns { get; set; } = 1f;

    /// <summary>The direction where the noise is 0, degrees (0 by default).</summary>
    public float BaseAngle { get; set; }

    /// <summary>The fractal octaves, 1 to 30 (1, the default, is plain noise; lacunarity 2, gain 0.5).</summary>
    public int Octaves { get; set; } = 1;

    /// <summary>A copy.</summary>
    /// <returns>The copy.</returns>
    public NoiseFieldOptions Clone() => new NoiseFieldOptions { Z = Z, Turns = Turns, BaseAngle = BaseAngle, Octaves = Octaves };
}
