using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Text;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// Initial settings for a <see cref="DrawingSession"/>. Every property has a sensible
/// default, so an options instance is only needed to override specific values. Colors and
/// sizes are expressed with the CodeBrix.Imaging <see cref="Color"/> and <see cref="Size"/>
/// types; callers holding backend values can use the fluent <c>Set…</c> helpers instead
/// (and read the backend equivalents via the <c>Get…AsDrawing</c> methods).
/// </summary>
public sealed class DrawingSessionOptions
{
    /// <summary>
    /// The default size of the calibrated drawing space: 1000 x 1000.
    /// </summary>
    public static readonly Size DefaultCalibrationSize = new Size(1000, 1000);

    /// <summary>
    /// The size of the calibrated (device-independent) drawing space that strokes are
    /// stored in. Choose an aspect ratio matching the drawing's background image; the
    /// default square space suits square images. This value cannot change after the
    /// session is created.
    /// </summary>
    public Size CalibrationSize { get; set; } = DefaultCalibrationSize;

    /// <summary>
    /// The alpha (0-255) that completed layers are composited with; the default of 100
    /// produces the translucent highlighter effect. Use 255 for fully opaque painting.
    /// </summary>
    public byte LayerOpacity { get; set; } = 100;

    /// <summary>
    /// The alpha (0-255) that the in-progress stroke is drawn with; the default of 200 is
    /// slightly more vivid than settled layer content.
    /// </summary>
    public byte ActiveStrokeOpacity { get; set; } = 200;

    /// <summary>
    /// The color that the drawing rectangle is filled with before the background image and
    /// layers are drawn; transparent by default.
    /// </summary>
    public Color BackgroundFillColor { get; set; } = Color.Transparent;

    /// <summary>
    /// The color that the whole canvas is cleared to at the start of every render;
    /// transparent by default so the drawing can overlay other content (for example a
    /// live video frame drawn by the host application).
    /// </summary>
    public Color SurfaceClearColor { get; set; } = Color.Transparent;

    /// <summary>
    /// The width of newly drawn strokes, in calibrated drawing units.
    /// </summary>
    public float StrokeWidth { get; set; } = Stroke.DefaultWidth;

    /// <summary>
    /// A font registry for the session to use as its <see cref="DrawingSession.Fonts"/> -
    /// for example one registry shared by several sessions; or <c>null</c> (the default) to
    /// give the session an empty registry of its own.
    /// </summary>
    public FontRegistry Fonts { get; set; }

    /// <summary>
    /// Sets <see cref="CalibrationSize"/> from a <see cref="DrawingSizeI"/>, for callers
    /// working in the rendering backend's value types.
    /// </summary>
    /// <param name="calibrationSize">The calibrated drawing space.</param>
    /// <returns>This same options instance, so the call can be chained.</returns>
    public DrawingSessionOptions SetCalibrationSize(DrawingSizeI calibrationSize)
    {
        CalibrationSize = GraphicsInterop.ToImaging(calibrationSize);
        return this;
    }

    /// <summary>
    /// Sets <see cref="BackgroundFillColor"/> from a <see cref="DrawingColor"/>, for
    /// callers working in the rendering backend's value types.
    /// </summary>
    /// <param name="color">The background fill color.</param>
    /// <returns>This same options instance, so the call can be chained.</returns>
    public DrawingSessionOptions SetBackgroundFillColor(DrawingColor color)
    {
        BackgroundFillColor = GraphicsInterop.ToImaging(color);
        return this;
    }

    /// <summary>
    /// Sets <see cref="SurfaceClearColor"/> from a <see cref="DrawingColor"/>, for
    /// callers working in the rendering backend's value types.
    /// </summary>
    /// <param name="color">The surface clear color.</param>
    /// <returns>This same options instance, so the call can be chained.</returns>
    public DrawingSessionOptions SetSurfaceClearColor(DrawingColor color)
    {
        SurfaceClearColor = GraphicsInterop.ToImaging(color);
        return this;
    }

    //The name-neutral accessor that DrawingSession reads, so the public accessor can carry
    //  a different name in each package without an #if at the call site
    internal DrawingSizeI CalibrationSizeValue => GraphicsInterop.ToGraphics(CalibrationSize);

    /// <summary>Gets <see cref="CalibrationSize"/> as a <see cref="DrawingSizeI"/>.</summary>
    /// <returns>The calibration size as a backend size.</returns>
    public DrawingSizeI GetCalibrationSizeAsDrawing() => GraphicsInterop.ToGraphics(CalibrationSize);

    /// <summary>Gets <see cref="BackgroundFillColor"/> as a <see cref="DrawingColor"/>.</summary>
    /// <returns>The background fill color as a backend color.</returns>
    public DrawingColor GetBackgroundFillColorAsDrawing() => GraphicsInterop.ToGraphics(BackgroundFillColor);

    /// <summary>Gets <see cref="SurfaceClearColor"/> as a <see cref="DrawingColor"/>.</summary>
    /// <returns>The surface clear color as a backend color.</returns>
    public DrawingColor GetSurfaceClearColorAsDrawing() => GraphicsInterop.ToGraphics(SurfaceClearColor);

    /// <summary>Gets <see cref="DefaultCalibrationSize"/> as a <see cref="DrawingSizeI"/>.</summary>
    /// <returns>The default calibration size as a backend size.</returns>
    public static DrawingSizeI GetDefaultCalibrationSizeAsDrawing() => GraphicsInterop.ToGraphics(DefaultCalibrationSize);
}
