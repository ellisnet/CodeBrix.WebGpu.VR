namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// The options of <c>DetailMap.FromPictureEdges</c>.
/// The defaults give exactly <c>DetailMap.FromPictureEdges</c>
/// with no smoothing.
/// </summary>
public sealed class EdgeDetailOptions
{
    /// <summary>How far the edge strength is blurred, picture pixels (a Gaussian sigma; 0, the default, = none).</summary>
    public float Smoothing { get; set; }

    /// <summary>
    /// The share of the picture's edges, above 0 and at most 1, at or below whose strength the map
    /// reaches full detail - counting ONLY the pixels whose edge strength is above 0 after the
    /// smoothing (flat pixels are not edges); every stronger pixel is clamped to 1. 1 (the default)
    /// maps only the largest edge to 1; 0.9 maps the strongest tenth of the edges to full detail, so
    /// mid-strength edges come out stronger.
    /// </summary>
    public float FullDetailPercentile { get; set; } = 1f;

    /// <summary>A copy.</summary>
    /// <returns>The copy.</returns>
    public EdgeDetailOptions Clone() => new EdgeDetailOptions { Smoothing = Smoothing, FullDetailPercentile = FullDetailPercentile };
}
