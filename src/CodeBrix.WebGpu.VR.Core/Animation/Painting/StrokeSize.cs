namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// One band of stroke sizes for <see cref="StrokeLayout.Fill"/>: the strokes' size, how far apart
/// they are placed, and where the band applies. Sizes are numbers - the library has no brush styles.
/// </summary>
public sealed class StrokeSize
{
    /// <summary>A band everywhere (<see cref="MinDetail"/> 0) with no size variation.</summary>
    /// <param name="length">The strokes' length, calibrated units (positive).</param>
    /// <param name="width">The strokes' width, calibrated units (positive).</param>
    /// <param name="spacing">The grid spacing they are placed at, calibrated units (positive).</param>
    public StrokeSize(float length, float width, float spacing)
    {
        Length = length;
        Width = width;
        Spacing = spacing;
    }

    /// <summary>The strokes' length, calibrated units (positive).</summary>
    public float Length { get; set; }

    /// <summary>The strokes' width, calibrated units (positive).</summary>
    public float Width { get; set; }

    /// <summary>The grid spacing they are placed at, calibrated units (positive; see <c>FormationTargets.Fill</c>).</summary>
    public float Spacing { get; set; }

    /// <summary>The band is placed where the detail map is at least this (0 or less, the default: everywhere, also without a detail map).</summary>
    public float MinDetail { get; set; }

    /// <summary>Each stroke's length and width are scaled together by <c>1 + Variation x u</c>, u drawn uniformly in -1..1 per stroke: 0 (the default) .. below 1.</summary>
    public float Variation { get; set; }

    /// <summary>A copy.</summary>
    /// <returns>The copy.</returns>
    public StrokeSize Clone() => new StrokeSize(Length, Width, Spacing) { MinDetail = MinDetail, Variation = Variation };
}
