namespace CodeBrix.WebGpu.VR.Animation.Effects;

/// <summary>
/// A canvas's weave for a <see cref="SurfaceFinish"/>: two crossed families of threads (a plain
/// weave, over and under) in the LAYER's coordinates. The defaults: spacing 3, depth 0.35,
/// irregularity 0.3, angle 0, seed 0.
/// </summary>
public sealed class CanvasWeave
{
    /// <summary>Layer units (calibrated units) from one thread to the next, above 0. 3.</summary>
    public float Spacing { get; set; } = 3f;

    /// <summary>The threads' height, in the paint's height units (a stroke at load 1 and impasto 1 is 1 high), at least 0. 0.35.</summary>
    public float Depth { get; set; } = 0.35f;

    /// <summary>How unevenly the threads run and how their thickness varies, 0..1. 0.3.</summary>
    public float Irregularity { get; set; } = 0.3f;

    /// <summary>The weave turned by this many degrees (clockwise). 0.</summary>
    public float Angle { get; set; }

    /// <summary>The irregularity's seed. 0.</summary>
    public uint Seed { get; set; }

    /// <summary>A copy of this weave.</summary>
    /// <returns>The copy.</returns>
    public CanvasWeave Clone() => (CanvasWeave)MemberwiseClone();
}
