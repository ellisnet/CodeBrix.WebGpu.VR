using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>The options of <see cref="StrokeLayout.Fill"/>.</summary>
public sealed class StrokeLayoutOptions
{
    /// <summary>The bands, broadest first (at least one; empty by default).</summary>
    public IList<StrokeSize> Sizes { get; set; } = new List<StrokeSize>();

    /// <summary>How far each place is moved off the grid, a fraction of the spacing (0.33 by default, as <c>FormationTargetOptions</c>).</summary>
    public float Jitter { get; set; } = 0.33f;

    /// <summary>The deviation of each stroke's angle from the field's, degrees (a normal draw; 6 by default).</summary>
    public float AngleJitter { get; set; } = 6f;

    /// <summary>The seed of every draw (1 by default).</summary>
    public long Seed { get; set; } = 1;
}
