namespace CodeBrix.WebGpu.VR.Animation.Fills;

/// <summary>
/// The space two colors are mixed in - by <see cref="ColorMix"/>, by a
/// <see cref="CodeBrix.WebGpu.VR.Animation.Animation.ColorRamp"/> and between the stops of a
/// <see cref="GradientFill"/>. <see cref="Srgb"/> is the default everywhere and mixes exactly as
/// the library always has; the others are opt-in.
/// </summary>
public enum ColorInterpolation
{
    /// <summary>
    /// Each 8-bit sRGB channel, alpha too, straight (not premultiplied), rounded half away from
    /// zero (the default - what ramps, color tracks and gradients have always done).
    /// </summary>
    Srgb = 0,

    /// <summary>
    /// Linear light (sRGB primaries), premultiplied by alpha: physically even blending of light;
    /// mid tones come out lighter than in sRGB (black to white is 188 in the middle, not 128).
    /// </summary>
    LinearRgb = 1,

    /// <summary>
    /// Oklab, premultiplied by alpha: perceptually even steps; two bright colors do not pass
    /// through grey (blue to yellow keeps its colorfulness through the middle).
    /// </summary>
    Oklab = 2,

    /// <summary>
    /// Oklch (lightness, chroma, hue), premultiplied by alpha, the hue along the SHORTER arc; a
    /// grey end (no chroma) takes the other end's hue. Keeps chroma through the mix, so it can pass
    /// through hues neither end has (blue to yellow through green or pink, by the arc).
    /// </summary>
    Oklch = 3,
}
