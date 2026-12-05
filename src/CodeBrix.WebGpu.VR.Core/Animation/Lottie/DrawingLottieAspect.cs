namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>How a Lottie document is fitted into its destination rectangle (the same four fits as an SVG element's).</summary>
public enum DrawingLottieAspect
{
    /// <summary>Fit inside, centred, keeping the document's proportions (the default).</summary>
    Meet = 0,

    /// <summary>Cover the destination, centred, keeping the proportions; clipped to the destination.</summary>
    Slice = 1,

    /// <summary>Each axis stretched to the destination.</summary>
    Stretch = 2,

    /// <summary>One document unit per calibrated unit, at the destination's top-left corner.</summary>
    None = 3,
}
