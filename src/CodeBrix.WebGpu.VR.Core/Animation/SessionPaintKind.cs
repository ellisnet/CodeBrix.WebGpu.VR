namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// The kinds of render-time look a <see cref="SessionPaint"/> is.
/// </summary>
public enum SessionPaintKind
{
    /// <summary>Every shape as it was authored (the default).</summary>
    AsAuthored = 0,

    /// <summary>A line drawing: every shape as an outline in one stroke style and colour (<see cref="LinePaint"/>).</summary>
    Line = 1,

    /// <summary>Every shape one solid colour taken from its own fill; outlines as authored.</summary>
    Flat = 2,
}
