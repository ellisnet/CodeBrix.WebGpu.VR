using System;

namespace CodeBrix.WebGpu.VR.Animation.Planes;

/// <summary>
/// The colour space the per-pixel arithmetic translated from the reference renderer's shaders
/// works in (bloom light added, a layer transition's colour mixed in, ownership seams blended,
/// particle dots composited). The reference renderer computes in LINEAR premultiplied values;
/// this library blends sRGB-ENCODED values everywhere, and <see cref="Encoded"/> is what every
/// one of those steps uses (<see cref="WorkingColorSpaces.Default"/>). The switch is internal: it
/// keeps a linear mode one change away without exposing it.
/// </summary>
internal enum WorkingColorSpace
{
    //The stored, sRGB-encoded values (the library's convention, consistent with the planes)
    Encoded = 0,

    //Linear light: premultiplied colour decoded before the arithmetic and encoded after it
    Linear = 1,
}

/// <summary>
/// The one place the working colour space of the translated shader arithmetic is chosen, and the
/// conversions in and out of it (premultiplied colour, straight alpha untouched).
/// </summary>
internal static class WorkingColorSpaces
{
    //THE SWITCH: every post-process step written from shader arithmetic reads this value
    internal const WorkingColorSpace Default = WorkingColorSpace.Encoded;

    //A straight encoded channel value (0..1) into the working space
    internal static float ToWorking(float encoded, WorkingColorSpace space)
        => space == WorkingColorSpace.Linear ? SrgbToLinear(encoded) : encoded;

    //A straight working-space channel value back to the encoded value
    internal static float FromWorking(float working, WorkingColorSpace space)
        => space == WorkingColorSpace.Linear ? LinearToSrgb(working) : working;

    //The sRGB transfer curve (the reference renderer's srgb_to_linear)
    internal static float SrgbToLinear(float c)
        => c <= 0.04045f ? c / 12.92f : MathF.Pow((c + 0.055f) / 1.055f, 2.4f);

    //Its inverse (the reference renderer's linear_to_srgb)
    internal static float LinearToSrgb(float c)
        => c <= 0.0031308f ? c * 12.92f : (1.055f * MathF.Pow(c, 1f / 2.4f)) - 0.055f;
}
