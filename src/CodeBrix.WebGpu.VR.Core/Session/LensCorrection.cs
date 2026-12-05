namespace CodeBrix.WebGpu.VR;

/// <summary>
/// How the lens correction is computed.
/// </summary>
public enum LensCorrection
{
    /// <summary>The distortion model evaluated for every pixel (the default).</summary>
    PerPixel = 0,

    /// <summary>Directions precomputed on a grid and interpolated.</summary>
    Mesh = 1,
}
