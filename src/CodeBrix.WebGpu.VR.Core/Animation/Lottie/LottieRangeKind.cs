namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>Which kind of span a <see cref="LottieRange"/> names.</summary>
public enum LottieRangeKind
{
    /// <summary>The document's in point to its out point.</summary>
    Whole = 0,

    /// <summary>A first frame to a frame playback stops before.</summary>
    Frames = 1,

    /// <summary>The span of a named marker.</summary>
    Marker = 2,
}
