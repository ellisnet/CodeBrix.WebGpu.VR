namespace CodeBrix.WebGpu.VR.Animation.Planes;

/// <summary>
/// The kinds of coherent noise <see cref="DrawingNoise"/> produces.
/// </summary>
public enum DrawingNoiseKind
{
    /// <summary>
    /// Value noise: a random value at every whole-number lattice point, blended smoothly between
    /// them. Blobby and soft; good for clouds, mottling and slow flicker.
    /// </summary>
    Value = 0,

    /// <summary>
    /// Gradient (Perlin-style) noise: a random direction at every lattice point, which gives
    /// finer, more natural-looking detail than value noise and exactly 0 at the lattice points.
    /// </summary>
    Gradient = 1,

    /// <summary>
    /// The light net of a pool floor: bright, curved lines along the edges of a lattice of cells
    /// whose points circle slowly as z grows, the space warped by two sines (see
    /// <see cref="DrawingNoise.Caustics(double, double, double, long)"/>). -1 is the dark floor
    /// between the lines, 1 the brightest line. Computed with 32-bit hashing in single precision,
    /// the same pattern the <c>NoiseShape</c> element draws.
    /// </summary>
    Caustics = 2,
}
