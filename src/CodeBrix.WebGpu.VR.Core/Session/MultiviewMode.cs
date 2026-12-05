namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Whether the native renderer draws both eyes in ONE pass (multiview) or one pass per eye
/// (<see cref="RuntimeSettings.Multiview"/>, <see cref="SessionOptions.Multiview"/>). The numbers cross the native
/// interface.
/// </summary>
/// <remarks>
/// A frame with a visible water surface or on the HDR path (an HDR tone mapping or bloom) is always drawn in two passes,
/// whatever the setting. <see cref="VrSessionInfo.Multiview"/> says what the last frame did. Both ways give the same
/// pictures.
/// </remarks>
public enum MultiviewMode
{
    /// <summary>The native side chooses by its measured policy.</summary>
    Auto = 0,

    /// <summary>One pass per eye.</summary>
    Off = 1,

    /// <summary>Both eyes in one pass whenever the frame allows it.</summary>
    On = 2,
}
