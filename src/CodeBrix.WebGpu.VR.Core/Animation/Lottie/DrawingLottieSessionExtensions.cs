using System;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>The session's Lottie helper: <c>session.DrawLottie(lottie, destination)</c>.</summary>
public static class DrawingLottieSessionExtensions
{
    /// <summary>
    /// Adds a Lottie animation to the session's active layer as a <see cref="DrawingLottieShape"/>,
    /// fitted into a destination rectangle and playing at the session's time as the options say.
    /// </summary>
    /// <param name="session">The session.</param>
    /// <param name="lottie">The document (shared, not copied); keep it alive while the session may render it.</param>
    /// <param name="destination">Where the document is fitted, calibrated units.</param>
    /// <param name="aspect">How it is fitted; <see cref="DrawingLottieAspect.Meet"/> by default.</param>
    /// <param name="options">How it plays; <c>null</c> loops the whole document from session time 0.</param>
    /// <returns>The shape that was added (set its pictures and play options through it).</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="session"/> or <paramref name="lottie"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the options' range names an unknown marker or holds no frames.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public static DrawingLottieShape DrawLottie(this DrawingSession session, DrawingLottie lottie, RectangleF destination,
        DrawingLottieAspect aspect = DrawingLottieAspect.Meet, LottiePlayOptions options = null)
    {
        if (session == null) { throw new ArgumentNullException(nameof(session)); }
        var shape = new DrawingLottieShape(lottie, destination, aspect, options);
        session.DrawShape(shape);
        return shape;
    }
}
