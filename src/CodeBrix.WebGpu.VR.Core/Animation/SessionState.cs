using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.SafeAreas;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// The whole-drawing state of a <see cref="DrawingSession"/> that the source library kept in its CPU renderer:
/// calibration size, background colour and picture, opacities, time, camera, overlays and the transition between
/// two layers. Plain data: it is part of the drawing's description; the native side renders it.
/// </summary>
internal sealed class SessionState
{
    private float _opacity = 1f;
    private double _time;

    /// <summary>A state for a calibrated drawing space.</summary>
    /// <param name="calibrationSize">The calibrated size, at least 1 x 1.</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a side is below 1.</exception>
    public SessionState(DrawingSizeI calibrationSize)
    {
        if (calibrationSize.Width < 1 || calibrationSize.Height < 1)
        {
            throw new ArgumentOutOfRangeException(nameof(calibrationSize));
        }
        CalibrationSizeValue = calibrationSize;
    }

    /// <summary>The calibrated size.</summary>
    public Size CalibrationSize => GraphicsInterop.ToImaging(CalibrationSizeValue);

    /// <summary>The calibrated size as a drawing value.</summary>
    public DrawingSizeI CalibrationSizeValue { get; }

    /// <summary>The background picture drawn under the layers (stretched over the drawing rectangle), or null.</summary>
    public ImageSource BackgroundImage { get; set; }

    /// <summary>The colour under the background picture.</summary>
    public Color BackgroundFillColor
    {
        get => GraphicsInterop.ToImaging(BackgroundFillColorValue);
        set => BackgroundFillColorValue = GraphicsInterop.ToGraphics(value);
    }

    /// <summary>Sets the background colour from a drawing colour.</summary>
    /// <param name="color">The colour.</param>
    public void SetBackgroundFillColor(DrawingColor color) => BackgroundFillColorValue = color;

    /// <summary>The background colour as a drawing colour.</summary>
    public DrawingColor BackgroundFillColorValue { get; private set; } = DrawingColors.Transparent;

    /// <summary>The colour the whole surface is cleared to outside the drawing rectangle.</summary>
    public Color SurfaceClearColor
    {
        get => GraphicsInterop.ToImaging(SurfaceClearColorValue);
        set => SurfaceClearColorValue = GraphicsInterop.ToGraphics(value);
    }

    /// <summary>Sets the clear colour from a drawing colour.</summary>
    /// <param name="color">The colour.</param>
    public void SetSurfaceClearColor(DrawingColor color) => SurfaceClearColorValue = color;

    /// <summary>The clear colour as a drawing colour.</summary>
    public DrawingColor SurfaceClearColorValue { get; private set; } = DrawingColors.Transparent;

    /// <summary>The opacity of every layer's colour, 0..255.</summary>
    public byte LayerOpacity { get; set; } = 100;

    /// <summary>The opacity of the stroke being drawn, 0..255.</summary>
    public byte ActiveStrokeOpacity { get; set; } = 200;

    /// <summary>The whole drawing's opacity, 0..1.</summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to NaN or outside 0..1.</exception>
    public float Opacity
    {
        get => _opacity;
        set
        {
            if (Single.IsNaN(value) || value < 0f || value > 1f) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _opacity = value;
        }
    }

    /// <summary>The safe-area overlay drawn over the drawing, or null.</summary>
    public SafeAreaOverlay SafeAreaOverlay { get; set; }

    /// <summary>The debug overlay drawn over the drawing, or null.</summary>
    public DebugOverlay DebugOverlay { get; set; }

    /// <summary>The drawing's time, seconds.</summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to NaN.</exception>
    public double Time
    {
        get => _time;
        set
        {
            if (Double.IsNaN(value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _time = value;
        }
    }

    /// <summary>The camera, or null.</summary>
    public DrawingCamera Camera { get; set; }

    /// <summary>The transition between two layers, or null.</summary>
    public LayerTransitionSetting LayerTransition { get; private set; }

    /// <summary>True while a transition between layers is set.</summary>
    public bool HasLayerTransition => LayerTransition != null;

    /// <summary>Sets a transition at a fixed fraction.</summary>
    /// <param name="outgoingLayer">The layer being left.</param>
    /// <param name="incomingLayer">The layer arriving.</param>
    /// <param name="transition">The transition.</param>
    /// <param name="fraction">The fraction (clamped when drawn).</param>
    /// <exception cref="ArgumentNullException">Thrown when an argument is null.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the fraction is NaN.</exception>
    public void SetLayerTransition(string outgoingLayer, string incomingLayer, DrawingTransition transition, float fraction)
    {
        CheckTransitionArguments(outgoingLayer, incomingLayer, transition);
        if (Single.IsNaN(fraction)) { throw new ArgumentOutOfRangeException(nameof(fraction)); }
        LayerTransition = new LayerTransitionSetting(outgoingLayer, incomingLayer, transition, fraction, null);
    }

    /// <summary>Sets a transition whose fraction follows a float track of the drawing's time.</summary>
    /// <param name="outgoingLayer">The layer being left.</param>
    /// <param name="incomingLayer">The layer arriving.</param>
    /// <param name="transition">The transition.</param>
    /// <param name="fractionTrack">The fraction over time.</param>
    /// <exception cref="ArgumentNullException">Thrown when an argument is null.</exception>
    public void SetLayerTransition(string outgoingLayer, string incomingLayer, DrawingTransition transition, KeyframeTrack<float> fractionTrack)
    {
        CheckTransitionArguments(outgoingLayer, incomingLayer, transition);
        if (fractionTrack == null) { throw new ArgumentNullException(nameof(fractionTrack)); }
        LayerTransition = new LayerTransitionSetting(outgoingLayer, incomingLayer, transition, 0f, fractionTrack);
    }

    /// <summary>Removes the transition.</summary>
    public void ClearLayerTransition() => LayerTransition = null;

    private static void CheckTransitionArguments(string outgoingLayer, string incomingLayer, DrawingTransition transition)
    {
        if (outgoingLayer == null) { throw new ArgumentNullException(nameof(outgoingLayer)); }
        if (incomingLayer == null) { throw new ArgumentNullException(nameof(incomingLayer)); }
        if (transition == null) { throw new ArgumentNullException(nameof(transition)); }
    }
}
