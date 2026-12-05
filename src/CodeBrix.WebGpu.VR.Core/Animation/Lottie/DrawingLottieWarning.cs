namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>
/// One thing a Lottie document uses that is not drawn, or not drawn as written: its kind and a
/// sentence that says what was found (naming the layer) and what happens to it.
/// </summary>
/// <param name="Kind">Why it is not drawn as written.</param>
/// <param name="Message">What was found and what happens to it.</param>
public sealed record DrawingLottieWarning(DrawingLottieWarningKind Kind, string Message);
