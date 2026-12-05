using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Numerics;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using CodeBrix.Imaging;
using CodeBrix.Imaging.Formats.Jpeg;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Cbds;
using CodeBrix.WebGpu.VR.Animation.Captions;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Layout;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Native;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.SafeAreas;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Text;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// The main entry point of the 2D drawing contract (namespace CodeBrix.WebGpu.VR.Animation): a drawing -
/// named, coloured <see cref="DrawingLayer"/>s of shapes, text, pictures, freehand strokes and effects, with
/// keyframe tracks bound to them, a camera, overlays and a transition between layers - DESCRIBED here and DRAWN
/// by the native library. A session is shown on a panel in the world (the panel's pixel size is the picture's
/// size; the session's calibrated units are fitted into it, aspect kept and centred, as
/// <see cref="GetDrawingRect(SizeF)"/> maps them). What crosses is the session's DESCRIPTION, written whole by
/// <see cref="Commit"/> (version 1 replaces the whole drawing each time; element ids keep the native caches); the
/// native side evaluates every track, binding and time window at the drawing's clock every frame. Nothing is
/// drawn on this side: there is no canvas, and the exports (<c>ExportPixels</c>, <c>ExportPng</c>, masks, ownership
/// maps) are native renders that wait for the GPU.
/// <para>
/// COORDINATES AND COLOURS: calibrated drawing units, x to the right, y DOWN, origin at the top-left of the
/// calibrated rectangle; colours 8-bit sRGB-encoded with straight alpha; times in seconds of the drawing's clock;
/// angles in degrees, clockwise, unless a member says otherwise.
/// </para>
/// <para>
/// POINTER INPUT: a controller ray's hit on the panel gives a pixel of the panel; pass it to
/// <see cref="PointerPressed(PointF, SizeF)"/> with the panel's pixel size (or the normalised forms); the
/// recorded strokes are part of the description.
/// </para>
/// </summary>
public sealed class DrawingSession : IDisposable
{
    private readonly object _layersLocker = new object();
    private readonly List<DrawingLayer> _layers = new List<DrawingLayer>();
    private readonly List<DrawingLayer> _strokeOrder = new List<DrawingLayer>();

    private readonly SessionState _state;

    private ImageSource _ownedBackgroundImage;
    private Stroke _activeStroke;
    private Stopwatch _activeStrokeTimer;
    private DrawingLayer _activeStrokeLayer;

    private readonly DrawingAnimations _animations = new DrawingAnimations();

    private readonly object _reportsLocker = new object();
    private readonly List<SessionReport> _pendingReports = new List<SessionReport>();
    private readonly HashSet<SessionReport> _seenReports = new HashSet<SessionReport>();

    //The session's renderer, for tests that look at its caches
    internal SessionState State => _state;

    /// <summary>
    /// The size of the calibrated drawing space that all of the session's strokes are
    /// expressed in.
    /// </summary>
    public Size CalibrationSize => _state.CalibrationSize;

    //The name-neutral accessor that this class's own code reads, so the public accessor
    //  can carry a different name in each package without an #if at any call site
    private DrawingSizeI CalibrationSizeValue => _state.CalibrationSizeValue;

    /// <summary>Gets <see cref="CalibrationSize"/> as a <see cref="DrawingSizeI"/>.</summary>
    /// <returns>The calibration size as a backend size.</returns>
    public DrawingSizeI GetCalibrationSizeAsDrawing() => _state.CalibrationSizeValue;

    /// <summary>
    /// The layers of the drawing, bottom-most first, as configured via <see cref="AddLayer(string, Color)"/>.
    /// </summary>
    public IReadOnlyList<DrawingLayer> Layers
    {
        get
        {
            lock (_layersLocker) { return _layers.ToArray(); }
        }
    }

    /// <summary>
    /// The layer that newly drawn strokes are committed to. Set automatically to the first
    /// layer added; change it to switch "ink colors" (for example from a Pain layer to a
    /// Numbness layer).
    /// </summary>
    public DrawingLayer ActiveLayer { get; set; }

    /// <summary>
    /// The width of newly drawn strokes, in calibrated drawing units.
    /// </summary>
    public float StrokeWidth { get; set; }

    /// <summary>
    /// The alpha (0-255) that completed layers are composited with; 100 (the default)
    /// produces the translucent highlighter effect, 255 paints fully opaque.
    /// </summary>
    public byte LayerOpacity
    {
        get => _state.LayerOpacity;
        set => _state.LayerOpacity = value;
    }

    /// <summary>
    /// The alpha (0-255) that the in-progress stroke is drawn with.
    /// </summary>
    public byte ActiveStrokeOpacity
    {
        get => _state.ActiveStrokeOpacity;
        set => _state.ActiveStrokeOpacity = value;
    }

    /// <summary>
    /// The opacity, 0..1, of the whole drawing: every layer, composited together as one
    /// group, faded over the background fill and image (which are not faded) - a
    /// whole-frame fade in or out. Over an opaque <see cref="BackgroundFillColor"/> that is
    /// a fade from (or to) that color, and exported frames stay opaque. The default of 1
    /// renders exactly as before; <see cref="LayerOpacity"/> keeps its meaning, and each
    /// layer's own <see cref="DrawingLayer.Opacity"/> multiplies in as well. Setting it
    /// raises <see cref="RedrawRequested"/>.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to NaN or a value outside 0..1.</exception>
    public float Opacity
    {
        get => _state.Opacity;
        set
        {
            if (_state.Opacity == value) { return; }
            _state.Opacity = value;
            RaiseRedrawRequested();
        }
    }

    /// <summary>
    /// The fonts this session's text uses (see <see cref="DrawText(string, float, float, float, Color?, TextAlign, float, string)"/>): an empty registry of
    /// the session's own unless <see cref="DrawingSessionOptions.Fonts"/> supplied one.
    /// Register at least one font file before drawing text - system fonts are never used.
    /// </summary>
    public FontRegistry Fonts { get; }

    /// <summary>
    /// A safe-area mask drawn over the live <c>Render</c>
    /// output - a preview aid; or <c>null</c> (the default) for none. Exports never include
    /// it: to bake a mask into an exported still, pass an overlay to the export overloads
    /// that take one. Setting it raises <see cref="RedrawRequested"/>.
    /// </summary>
    public SafeAreaOverlay SafeAreaOverlay
    {
        get => _state.SafeAreaOverlay;
        set
        {
            _state.SafeAreaOverlay = value;
            RaiseRedrawRequested();
        }
    }

    /// <summary>
    /// A debugging read-out - timecode, frame number and (optionally) the active cue names -
    /// drawn over the live <c>Render</c> output on top of
    /// everything; or <c>null</c> (the default) for none. Exports never include it: to bake
    /// one into a still, pass it to the export overloads that take a
    /// <see cref="Rendering.DebugOverlay"/>. Setting it raises <see cref="RedrawRequested"/>.
    /// </summary>
    public DebugOverlay DebugOverlay
    {
        get => _state.DebugOverlay;
        set
        {
            _state.DebugOverlay = value;
            RaiseRedrawRequested();
        }
    }

    /// <summary>
    /// The scene time, seconds (0 by default). SETTING it shows the scene at that moment: every
    /// binding in <see cref="Animations"/> is applied (in the order bound), every
    /// <see cref="AnimatedShape"/> on the layers (and inside groups) is rebuilt for the time,
    /// and from then on elements exist only inside their time windows
    /// (<see cref="DrawingElement.StartTime"/>, <see cref="DrawingElement.EndTime"/>) - in the
    /// live render and in every export. Setting the same time again re-applies everything.
    /// Seeking backwards needs no rebuilding. Raises <see cref="RedrawRequested"/>.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to a value that is not finite.</exception>
    public double Time
    {
        get => _state.Time;
        set
        {
            if (!Double.IsFinite(value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            ThrowIfDisposed();
            _state.Time = value;
            _animations.Apply(value);
            foreach (DrawingLayer layer in Layers)
            {
                foreach (DrawingElement element in layer.GetElements())
                {
                    UpdateAnimatedShapes(element, value, 0);
                    ReportCaptionCues(element, value);
                }
            }
            RaiseRedrawRequested();
        }
    }

    /// <summary>
    /// The keyframe tracks and time callbacks bound to this scene's elements, groups, layers
    /// and camera; applied whenever <see cref="Time"/> is set. Empty at first.
    /// </summary>
    public DrawingAnimations Animations => _animations;

    /// <summary>
    /// A view over the whole scene - pan, zoom and roll, see <see cref="DrawingCamera"/> -
    /// applied while drawing, live and in exports; or <c>null</c> (the default) for none. Each
    /// layer follows it by its <see cref="DrawingLayer.Parallax"/> (0 = fixed to the frame).
    /// Setting it raises <see cref="RedrawRequested"/>; changing the camera's own properties
    /// does not (the next render picks them up).
    /// </summary>
    public DrawingCamera Camera
    {
        get => _state.Camera;
        set
        {
            _state.Camera = value;
            RaiseRedrawRequested();
        }
    }

    /// <summary>
    /// The color that the drawing rectangle is filled with before the background image and
    /// layers are drawn.
    /// </summary>
    public Color BackgroundFillColor
    {
        get => _state.BackgroundFillColor;
        set => _state.BackgroundFillColor = value;
    }

    /// <summary>Sets <see cref="BackgroundFillColor"/> from a <see cref="DrawingColor"/>.</summary>
    /// <param name="color">The background fill color.</param>
    public void SetBackgroundFillColor(DrawingColor color) => _state.SetBackgroundFillColor(color);

    /// <summary>Gets <see cref="BackgroundFillColor"/> as a <see cref="DrawingColor"/>.</summary>
    /// <returns>The background fill color as a backend color.</returns>
    public DrawingColor GetBackgroundFillColorAsDrawing() => _state.BackgroundFillColorValue;

    /// <summary>
    /// The color that the whole canvas is cleared to at the start of every render (what shows OUTSIDE the drawing
    /// rectangle where the calibrated space, aspect-fitted, leaves margins). Exports never draw it (they start from
    /// transparent, as the source library's do).
    /// <para>
    /// ON A VR PANEL the panel's texture is the canvas: it is cleared to this color before the drawing (the background
    /// fill and the background picture then cover the drawing rectangle, the layers come on top), and the texture is
    /// composited over the world PREMULTIPLIED - so transparent (the default) shows the world through the margins, an
    /// opaque color fills them, and a translucent one tints the world behind them (applied once: the source library's
    /// live render, which clears its canvas and then draws a scene that holds the clear color again, applies a
    /// translucent clear color twice).
    /// </para>
    /// </summary>
    public Color SurfaceClearColor
    {
        get => _state.SurfaceClearColor;
        set => _state.SurfaceClearColor = value;
    }

    /// <summary>Sets <see cref="SurfaceClearColor"/> from a <see cref="DrawingColor"/>.</summary>
    /// <param name="color">The surface clear color.</param>
    public void SetSurfaceClearColor(DrawingColor color) => _state.SetSurfaceClearColor(color);

    /// <summary>Gets <see cref="SurfaceClearColor"/> as a <see cref="DrawingColor"/>.</summary>
    /// <returns>The surface clear color as a backend color.</returns>
    public DrawingColor GetSurfaceClearColorAsDrawing() => _state.SurfaceClearColorValue;

    /// <summary>
    /// Indicates whether any layer currently holds at least one completed element (stroke or shape).
    /// </summary>
    public bool HasStrokes
    {
        get
        {
            lock (_layersLocker)
            {
                foreach (DrawingLayer layer in _layers)
                {
                    if (layer.ElementCount > 0) { return true; }
                }
            }
            return false;
        }
    }

    /// <summary>
    /// The total number of completed elements (strokes and shapes) across all layers.
    /// </summary>
    public int StrokeCount
    {
        get
        {
            var count = 0;
            lock (_layersLocker)
            {
                foreach (DrawingLayer layer in _layers)
                {
                    count += layer.ElementCount;
                }
            }
            return count;
        }
    }

    /// <summary>
    /// Indicates whether a stroke is currently in progress (the pointer is down).
    /// </summary>
    public bool IsPointerActive => _activeStroke != null;

    /// <summary>
    /// Indicates whether this session has been disposed.
    /// </summary>
    public bool IsDisposed { get; private set; }

    /// <summary>
    /// Raised whenever the drawing's appearance has changed and the hosting view should
    /// invalidate (repaint) its canvas. May be raised on any thread; hosting views should
    /// marshal to their UI thread as needed.
    /// </summary>
    public event EventHandler RedrawRequested;

    /// <summary>
    /// Raised whenever the set of completed elements changes - a stroke or shape was
    /// committed, undone, or the drawing was cleared. Useful for re-evaluating Save/Clear
    /// command availability.
    /// </summary>
    public event EventHandler DrawingChanged;

    //The ids the session's elements have in its descriptions: assigned on first use, kept for the element's life
    private readonly ConditionalWeakTable<DrawingElement, object> _elementIds = new ConditionalWeakTable<DrawingElement, object>();
    private int _lastElementId;

    internal uint ElementIdOf(DrawingElement element)
        => (uint)(int)_elementIds.GetValue(element, _ => Interlocked.Increment(ref _lastElementId));

    //Where Commit sends the description (the panels the session is attached to; none until the native layer
    //  attaches it)
    private readonly List<IDrawingCommitTarget> _commitTargets = new List<IDrawingCommitTarget>();

    /// <summary>
    /// The playback controller that drives the drawing's native clock while the session is attached to a panel
    /// (play, pause, seek, speed), or <c>null</c>: the clock then stays at <see cref="Time"/>.
    /// </summary>
    public PlaybackController Playback { get; set; }

    /// <summary>
    /// Sends the session's description to the native library now (to every panel it is attached to): the whole
    /// drawing - layers, elements, tracks, bindings, camera, overlays, render options and the resources it names -
    /// replacing what was sent before. Does nothing while the session is attached nowhere.
    /// </summary>
    /// <exception cref="ObjectDisposedException">Thrown when the session has been disposed.</exception>
    /// <exception cref="InvalidOperationException">Thrown when something in the drawing cannot cross (the message says what).</exception>
    public void Commit()
    {
        ThrowIfDisposed();
        IDrawingCommitTarget[] targets;
        lock (_commitTargets) { targets = _commitTargets.ToArray(); }
        if (targets.Length == 0) { return; }
        DrawingDescription description = DrawingDescription.Capture(this);
        foreach (IDrawingCommitTarget target in targets) { target.Commit(this, description); }
    }

    //Attaches and detaches the places a commit goes (the native layer's panels)
    internal void AddCommitTarget(IDrawingCommitTarget target)
    {
        lock (_commitTargets) { if (!_commitTargets.Contains(target)) { _commitTargets.Add(target); } }
    }

    internal void RemoveCommitTarget(IDrawingCommitTarget target)
    {
        lock (_commitTargets) { _commitTargets.Remove(target); }
    }

    /// <summary>
    /// Creates a new drawing session.
    /// </summary>
    /// <param name="options">Initial settings; when omitted, defaults are used (see <see cref="DrawingSessionOptions"/>).</param>
    public DrawingSession(DrawingSessionOptions options = null)
    {
        options = options ?? new DrawingSessionOptions();

        _state = new SessionState(GraphicsInterop.ToGraphics(options.CalibrationSize))
        {
            LayerOpacity = options.LayerOpacity,
            ActiveStrokeOpacity = options.ActiveStrokeOpacity,
            BackgroundFillColor = options.BackgroundFillColor,
            SurfaceClearColor = options.SurfaceClearColor,
        };
        StrokeWidth = options.StrokeWidth;
        Fonts = options.Fonts ?? new FontRegistry();
    }

    #region Image-based factory methods

    /// <summary>
    /// The length, in calibrated units, of the longest side of a drawing space derived by
    /// the <c>CreateForImage</c> factory methods when
    /// <see cref="CalibrationSizing.DeriveFromBackgroundImage"/> is chosen.
    /// </summary>
    public const int CalibrationLongSide = 1000;

    /// <summary>
    /// Creates a drawing session for annotating an image, with an explicitly stated
    /// calibrated drawing space: the encoded image (PNG, JPEG, etc.) becomes the session's
    /// background, and <paramref name="calibrationSize"/> becomes the calibration size.
    /// Match its aspect ratio to the image's to avoid stretching the image.
    /// </summary>
    /// <param name="encodedImage">The encoded image bytes to annotate.</param>
    /// <param name="calibrationSize">The calibrated drawing space; both dimensions must be positive.</param>
    /// <param name="options">
    /// Other initial settings; when omitted, defaults are used. Its
    /// <see cref="DrawingSessionOptions.CalibrationSize"/> is replaced by
    /// <paramref name="calibrationSize"/>.
    /// </param>
    /// <returns>A new session with the image as its background.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="encodedImage"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the bytes cannot be decoded as an image.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension of <paramref name="calibrationSize"/> is less than 1.</exception>
    public static DrawingSession CreateForImage(byte[] encodedImage, DrawingSizeI calibrationSize, DrawingSessionOptions options = null)
    {
        if (calibrationSize.Width < 1 || calibrationSize.Height < 1)
        {
            throw new ArgumentOutOfRangeException(nameof(calibrationSize));
        }
        return CreateForEncodedImage(encodedImage, imageSize => calibrationSize, options);
    }

    /// <summary>
    /// Creates a drawing session for annotating an image, with an explicitly stated
    /// calibrated drawing space: the encoded image (PNG, JPEG, etc.) becomes the session's
    /// background, and <paramref name="calibrationSize"/> becomes the calibration size.
    /// Match its aspect ratio to the image's to avoid stretching the image.
    /// </summary>
    /// <param name="encodedImage">The encoded image bytes to annotate.</param>
    /// <param name="calibrationSize">The calibrated drawing space; both dimensions must be positive.</param>
    /// <param name="options">
    /// Other initial settings; when omitted, defaults are used. Its
    /// <see cref="DrawingSessionOptions.CalibrationSize"/> is replaced by
    /// <paramref name="calibrationSize"/>.
    /// </param>
    /// <returns>A new session with the image as its background.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="encodedImage"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the bytes cannot be decoded as an image.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension of <paramref name="calibrationSize"/> is less than 1.</exception>
    public static DrawingSession CreateForImage(byte[] encodedImage, Size calibrationSize, DrawingSessionOptions options = null)
        => CreateForImage(encodedImage, GraphicsInterop.ToGraphics(calibrationSize), options);

    /// <summary>
    /// Creates a drawing session for annotating an image: the encoded image (PNG, JPEG,
    /// etc.) becomes the session's background, and the calibrated drawing space is set
    /// according to the explicitly chosen <paramref name="sizing"/> behavior.
    /// </summary>
    /// <param name="encodedImage">The encoded image bytes to annotate.</param>
    /// <param name="sizing">How the session's calibration size is determined.</param>
    /// <param name="options">Other initial settings; when omitted, defaults are used.</param>
    /// <returns>A new session with the image as its background.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="encodedImage"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the bytes cannot be decoded as an image.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="sizing"/> is not a defined value.</exception>
    public static DrawingSession CreateForImage(byte[] encodedImage, CalibrationSizing sizing, DrawingSessionOptions options = null)
    {
        return CreateForEncodedImage(encodedImage, imageSize => ResolveCalibrationSize(sizing, imageSize, options), options);
    }

    /// <summary>
    /// Creates a drawing session for annotating an image supplied as raw 32-bit BGRA
    /// pixels - for example a webcam frame or photo capture - with the calibrated drawing
    /// space set according to the explicitly chosen <paramref name="sizing"/> behavior.
    /// The pixels are copied, so the caller may reuse its buffer immediately.
    /// </summary>
    /// <param name="bgraPixels">The image's tightly packed 32-bit BGRA pixels.</param>
    /// <param name="width">The image's width in pixels.</param>
    /// <param name="height">The image's height in pixels.</param>
    /// <param name="sizing">How the session's calibration size is determined.</param>
    /// <param name="options">Other initial settings; when omitted, defaults are used.</param>
    /// <param name="mirrorHorizontally">
    /// <c>true</c> to flip the image left-to-right - for example so a webcam still reads
    /// like a mirror, matching a mirrored ("selfie") live preview.
    /// </param>
    /// <returns>A new session with the image as its background.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="bgraPixels"/> is null.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a dimension is less than 1, or <paramref name="sizing"/> is not a defined value.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="bgraPixels"/> is too small for the stated dimensions.</exception>
    public static DrawingSession CreateForImage(byte[] bgraPixels, int width, int height,
        CalibrationSizing sizing, DrawingSessionOptions options = null, bool mirrorHorizontally = false)
    {
        ImageSource picture = DecodeBgraPixels(bgraPixels, width, height, mirrorHorizontally);
        DrawingSizeI calibrationSize = ResolveCalibrationSize(sizing, new DrawingSizeI(width, height), options);
        DrawingSession session = CreateWithCalibration(calibrationSize, options);
        session._ownedBackgroundImage = picture;
        session._state.BackgroundImage = picture;
        return session;
    }

    /// <summary>
    /// Creates a drawing session for annotating an image supplied as raw 32-bit BGRA
    /// pixels, with an explicitly stated calibrated drawing space. Match the calibration
    /// size's aspect ratio to the image's to avoid stretching. The pixels are copied, so
    /// the caller may reuse its buffer immediately.
    /// </summary>
    /// <param name="bgraPixels">The image's tightly packed 32-bit BGRA pixels.</param>
    /// <param name="width">The image's width in pixels.</param>
    /// <param name="height">The image's height in pixels.</param>
    /// <param name="calibrationSize">The calibrated drawing space; both dimensions must be positive.</param>
    /// <param name="options">
    /// Other initial settings; when omitted, defaults are used. Its
    /// <see cref="DrawingSessionOptions.CalibrationSize"/> is replaced by
    /// <paramref name="calibrationSize"/>.
    /// </param>
    /// <param name="mirrorHorizontally"><c>true</c> to flip the image left-to-right.</param>
    /// <returns>A new session with the image as its background.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="bgraPixels"/> is null.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a dimension of the image or of <paramref name="calibrationSize"/> is less than 1.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="bgraPixels"/> is too small for the stated dimensions.</exception>
    public static DrawingSession CreateForImage(byte[] bgraPixels, int width, int height,
        DrawingSizeI calibrationSize, DrawingSessionOptions options = null, bool mirrorHorizontally = false)
    {
        if (calibrationSize.Width < 1 || calibrationSize.Height < 1)
        {
            throw new ArgumentOutOfRangeException(nameof(calibrationSize));
        }

        ImageSource picture = DecodeBgraPixels(bgraPixels, width, height, mirrorHorizontally);
        DrawingSession session = CreateWithCalibration(calibrationSize, options);
        session._ownedBackgroundImage = picture;
        session._state.BackgroundImage = picture;
        return session;
    }

    /// <summary>
    /// Creates a drawing session for annotating an image supplied as raw 32-bit BGRA
    /// pixels, with an explicitly stated calibrated drawing space. Match the calibration
    /// size's aspect ratio to the image's to avoid stretching. The pixels are copied, so
    /// the caller may reuse its buffer immediately.
    /// </summary>
    /// <param name="bgraPixels">The image's tightly packed 32-bit BGRA pixels.</param>
    /// <param name="width">The image's width in pixels.</param>
    /// <param name="height">The image's height in pixels.</param>
    /// <param name="calibrationSize">The calibrated drawing space; both dimensions must be positive.</param>
    /// <param name="options">
    /// Other initial settings; when omitted, defaults are used. Its
    /// <see cref="DrawingSessionOptions.CalibrationSize"/> is replaced by
    /// <paramref name="calibrationSize"/>.
    /// </param>
    /// <param name="mirrorHorizontally"><c>true</c> to flip the image left-to-right.</param>
    /// <returns>A new session with the image as its background.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="bgraPixels"/> is null.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a dimension of the image or of <paramref name="calibrationSize"/> is less than 1.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="bgraPixels"/> is too small for the stated dimensions.</exception>
    public static DrawingSession CreateForImage(byte[] bgraPixels, int width, int height,
        Size calibrationSize, DrawingSessionOptions options = null, bool mirrorHorizontally = false)
        => CreateForImage(bgraPixels, width, height, GraphicsInterop.ToGraphics(calibrationSize), options, mirrorHorizontally);

    private static DrawingSession CreateForEncodedImage(
        byte[] encodedImage,
        Func<DrawingSizeI, DrawingSizeI> calibrationForImageSize,
        DrawingSessionOptions options)
    {
        if (encodedImage == null) { throw new ArgumentNullException(nameof(encodedImage)); }

        ImageSource decoded = DecodeEncodedImage(encodedImage);
        DrawingSizeI calibrationSize = calibrationForImageSize(new DrawingSizeI(decoded.Width, decoded.Height));
        DrawingSession session = CreateWithCalibration(calibrationSize, options);
        session._ownedBackgroundImage = decoded;
        session._state.BackgroundImage = decoded;
        return session;
    }

    //Decodes an image with CodeBrix.Imaging (the native library never decodes images)
    private static ImageSource DecodeEncodedImage(byte[] encodedImage)
    {
        try
        {
            return ImageSource.FromEncoded(encodedImage);
        }
        catch (ArgumentException exception)
        {
            throw new ArgumentException("The provided bytes could not be decoded as an image.", nameof(encodedImage), exception);
        }
    }

    //Opaque BGRA pixels (their alpha is not used) as a picture, mirrored left to right when asked
    private static ImageSource DecodeBgraPixels(byte[] bgraPixels, int width, int height, bool mirrorHorizontally)
    {
        if (bgraPixels == null) { throw new ArgumentNullException(nameof(bgraPixels)); }
        if (width < 1) { throw new ArgumentOutOfRangeException(nameof(width)); }
        if (height < 1) { throw new ArgumentOutOfRangeException(nameof(height)); }

        int required = width * height * 4;
        if (bgraPixels.Length < required)
        {
            throw new ArgumentException(
                $"The pixel buffer holds {bgraPixels.Length} bytes but {width} x {height} 32-bit BGRA pixels require {required}.",
                nameof(bgraPixels));
        }

        var rgba = new byte[required];
        for (int y = 0; y < height; y++)
        {
            for (int x = 0; x < width; x++)
            {
                int from = ((y * width) + (mirrorHorizontally ? width - 1 - x : x)) * 4;
                int to = ((y * width) + x) * 4;
                rgba[to] = bgraPixels[from + 2];
                rgba[to + 1] = bgraPixels[from + 1];
                rgba[to + 2] = bgraPixels[from];
                rgba[to + 3] = 255;
            }
        }
        return ImageSource.FromRgba(rgba, width, height);
    }

    private static DrawingSizeI ResolveCalibrationSize(CalibrationSizing sizing, DrawingSizeI imageSize, DrawingSessionOptions options)
    {
        switch (sizing)
        {
            case CalibrationSizing.FromOptions:
                return (options ?? new DrawingSessionOptions()).CalibrationSizeValue;

            case CalibrationSizing.DeriveFromBackgroundImage:
                return DeriveCalibrationSize(imageSize);

            default:
                throw new ArgumentOutOfRangeException(nameof(sizing));
        }
    }

    private static DrawingSession CreateWithCalibration(DrawingSizeI calibrationSize, DrawingSessionOptions options)
    {
        var effective = new DrawingSessionOptions
        {
            CalibrationSize = GraphicsInterop.ToImaging(calibrationSize),
        };
        if (options != null)
        {
            effective.LayerOpacity = options.LayerOpacity;
            effective.ActiveStrokeOpacity = options.ActiveStrokeOpacity;
            effective.BackgroundFillColor = options.BackgroundFillColor;
            effective.SurfaceClearColor = options.SurfaceClearColor;
            effective.StrokeWidth = options.StrokeWidth;
            effective.Fonts = options.Fonts;
        }
        return new DrawingSession(effective);
    }

    private static DrawingSizeI DeriveCalibrationSize(DrawingSizeI imageSize)
    {
        int width = Math.Max(1, imageSize.Width);
        int height = Math.Max(1, imageSize.Height);

        return width >= height
            ? new DrawingSizeI(CalibrationLongSide,
                Math.Max(1, (int)Math.Round(CalibrationLongSide * (height / (double)width), MidpointRounding.AwayFromZero)))
            : new DrawingSizeI(
                Math.Max(1, (int)Math.Round(CalibrationLongSide * (width / (double)height), MidpointRounding.AwayFromZero)),
                CalibrationLongSide);
    }

    #endregion

    #region Layer management

    /// <summary>
    /// Adds a new drawing layer on top of any existing layers. The first layer added
    /// becomes the <see cref="ActiveLayer"/>.
    /// </summary>
    /// <param name="name">The display name of the layer; must be unique within the session.</param>
    /// <param name="color">The color that the layer's strokes are drawn with.</param>
    /// <returns>The newly created layer.</returns>
    /// <exception cref="ArgumentException">
    /// Thrown when <paramref name="name"/> is null/whitespace, or a layer with that name already exists.
    /// </exception>
    public DrawingLayer AddLayer(string name, DrawingColor color)
    {
        ThrowIfDisposed();
        var layer = new DrawingLayer(name, color);

        lock (_layersLocker)
        {
            foreach (DrawingLayer existing in _layers)
            {
                if (String.Equals(existing.Name, layer.Name, StringComparison.Ordinal))
                {
                    throw new ArgumentException($"A layer named '{layer.Name}' already exists.", nameof(name));
                }
            }
            _layers.Add(layer);
            ActiveLayer = ActiveLayer ?? layer;
        }

        return layer;
    }

    /// <summary>
    /// Adds a new drawing layer on top of any existing layers. The first layer added
    /// becomes the <see cref="ActiveLayer"/>.
    /// </summary>
    /// <param name="name">The display name of the layer; must be unique within the session.</param>
    /// <param name="color">The color that the layer's strokes are drawn with.</param>
    /// <returns>The newly created layer.</returns>
    /// <exception cref="ArgumentException">
    /// Thrown when <paramref name="name"/> is null/whitespace, or a layer with that name already exists.
    /// </exception>
    public DrawingLayer AddLayer(string name, Color color) => AddLayer(name, GraphicsInterop.ToGraphics(color));

    /// <summary>
    /// Finds a layer by its (case-sensitive) name.
    /// </summary>
    /// <param name="name">The name of the layer to find.</param>
    /// <returns>The matching layer; or <c>null</c> when no layer has that name.</returns>
    public DrawingLayer GetLayer(string name)
    {
        if (String.IsNullOrWhiteSpace(name)) { return null; }
        string trimmed = name.Trim();

        lock (_layersLocker)
        {
            foreach (DrawingLayer layer in _layers)
            {
                if (String.Equals(layer.Name, trimmed, StringComparison.Ordinal)) { return layer; }
            }
        }
        return null;
    }

    /// <summary>
    /// Removes a layer (and all of its strokes) from the session.
    /// </summary>
    /// <param name="layer">The layer to remove.</param>
    /// <returns><c>true</c> when the layer was found and removed.</returns>
    public bool RemoveLayer(DrawingLayer layer)
    {
        if (layer == null) { return false; }

        bool removed;
        lock (_layersLocker)
        {
            removed = _layers.Remove(layer);
            if (removed)
            {
                _strokeOrder.RemoveAll(l => ReferenceEquals(l, layer));
                if (ReferenceEquals(ActiveLayer, layer))
                {
                    ActiveLayer = _layers.Count > 0 ? _layers[0] : null;
                }
            }
        }

        if (removed)
        {
            RaiseDrawingChanged();
            RaiseRedrawRequested();
        }
        return removed;
    }

    #endregion

    #region Background image

    /// <summary>
    /// Decodes the given encoded image (PNG, JPEG, etc.) and uses it as the drawing's
    /// background. The session owns the decoded bitmap and disposes it when replaced or
    /// when the session is disposed.
    /// </summary>
    /// <param name="encodedImage">The encoded image bytes; pass <c>null</c> to remove the background image.</param>
    /// <exception cref="ArgumentException">Thrown when the bytes cannot be decoded as an image.</exception>
    public void SetBackgroundImage(byte[] encodedImage)
    {
        ThrowIfDisposed();
        DisposeOwnedBackground();

        if (encodedImage == null)
        {
            _state.BackgroundImage = null;
        }
        else
        {
            ImageSource decoded = DecodeEncodedImage(encodedImage);
            _ownedBackgroundImage = decoded;
            _state.BackgroundImage = decoded;
        }

        RaiseRedrawRequested();
    }

    /// <summary>
    /// Uses raw 32-bit BGRA pixels - for example a webcam frame or photo capture - as the
    /// drawing's background. The pixels are copied (so the caller may reuse its buffer
    /// immediately) and the session owns the resulting bitmap. Note that, like every
    /// background setter, this does NOT change the session's calibration size; to derive
    /// the drawing space from the image, create the session with a raw-pixels
    /// <c>CreateForImage</c> factory overload instead.
    /// </summary>
    /// <param name="bgraPixels">The image's tightly packed 32-bit BGRA pixels.</param>
    /// <param name="width">The image's width in pixels.</param>
    /// <param name="height">The image's height in pixels.</param>
    /// <param name="mirrorHorizontally">
    /// <c>true</c> to flip the image left-to-right - for example so a webcam still reads
    /// like a mirror, matching a mirrored ("selfie") live preview.
    /// </param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="bgraPixels"/> is null.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a dimension is less than 1.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="bgraPixels"/> is too small for the stated dimensions.</exception>
    public void SetBackgroundImage(byte[] bgraPixels, int width, int height, bool mirrorHorizontally = false)
    {
        ThrowIfDisposed();
        ImageSource picture = DecodeBgraPixels(bgraPixels, width, height, mirrorHorizontally);

        DisposeOwnedBackground();
        _ownedBackgroundImage = picture;
        _state.BackgroundImage = picture;

        RaiseRedrawRequested();
    }

    #endregion

    #region Pointer input

    //A panel's view is its picture: the view size, in whole pixels, is the size the drawing is rendered at (the
    //  source library mapped a view through the size of the canvas it last rendered to)
    private static DrawingSizeI ViewPixels(DrawingSize viewSize)
        => new DrawingSizeI(Math.Max(1, (int)Math.Round(viewSize.Width)), Math.Max(1, (int)Math.Round(viewSize.Height)));

    /// <summary>
    /// Begins a new stroke at the given pointer position. Call from the hosting view's
    /// pointer-pressed (or mouse-down) handler. A press outside the drawing area is ignored.
    /// </summary>
    /// <param name="viewPoint">The pointer position, in the hosting control's logical coordinates.</param>
    /// <param name="viewSize">The logical size of the hosting control.</param>
    /// <returns><c>true</c> when a stroke was started (the view should capture the pointer).</returns>
    public bool PointerPressed(DrawingPoint viewPoint, DrawingSize viewSize)
    {
        ThrowIfDisposed();

        DrawingLayer layer = ActiveLayer;
        if (layer == null || !(viewSize.Width >= 1f) || !(viewSize.Height >= 1f)) { return false; }

        DrawingPointI? calibrated = CanvasCalibration.ViewPointToCalibrated(
            viewPoint, viewSize, ViewPixels(viewSize), CalibrationSizeValue);
        if (!calibrated.HasValue) { return false; }

        return BeginStrokeAtCalibrated(calibrated.Value, layer);
    }

    /// <summary>
    /// Begins a new stroke at the given pointer position. Call from the hosting view's
    /// pointer-pressed (or mouse-down) handler. A press outside the drawing area is ignored.
    /// </summary>
    /// <param name="viewPoint">The pointer position, in the hosting control's logical coordinates.</param>
    /// <param name="viewSize">The logical size of the hosting control.</param>
    /// <returns><c>true</c> when a stroke was started (the view should capture the pointer).</returns>
    public bool PointerPressed(PointF viewPoint, SizeF viewSize)
        => PointerPressed(GraphicsInterop.ToGraphics(viewPoint), GraphicsInterop.ToGraphics(viewSize));

    /// <summary>
    /// Extends the in-progress stroke to the given pointer position. Call from the hosting
    /// view's pointer-moved (or mouse-move) handler; calls made while no stroke is in
    /// progress are ignored, so the handler does not need to track button state itself.
    /// Positions outside the drawing area are clamped to its edge.
    /// </summary>
    /// <param name="viewPoint">The pointer position, in the hosting control's logical coordinates.</param>
    /// <param name="viewSize">The logical size of the hosting control.</param>
    /// <returns><c>true</c> when the stroke was extended with a new point.</returns>
    public bool PointerMoved(DrawingPoint viewPoint, DrawingSize viewSize)
    {
        ThrowIfDisposed();
        if (_activeStroke == null) { return false; }

        if (!(viewSize.Width >= 1f) || !(viewSize.Height >= 1f)) { return false; }
        DrawingPointI? calibrated = CanvasCalibration.ViewPointToCalibrated(
            viewPoint, viewSize, ViewPixels(viewSize), CalibrationSizeValue, clampToDrawingArea: true);
        if (!calibrated.HasValue) { return false; }

        return ExtendStrokeToCalibrated(calibrated.Value);
    }

    /// <summary>
    /// Extends the in-progress stroke to the given pointer position. Call from the hosting
    /// view's pointer-moved (or mouse-move) handler; calls made while no stroke is in
    /// progress are ignored, so the handler does not need to track button state itself.
    /// Positions outside the drawing area are clamped to its edge.
    /// </summary>
    /// <param name="viewPoint">The pointer position, in the hosting control's logical coordinates.</param>
    /// <param name="viewSize">The logical size of the hosting control.</param>
    /// <returns><c>true</c> when the stroke was extended with a new point.</returns>
    public bool PointerMoved(PointF viewPoint, SizeF viewSize)
        => PointerMoved(GraphicsInterop.ToGraphics(viewPoint), GraphicsInterop.ToGraphics(viewSize));

    /// <summary>
    /// Begins a new stroke at the given NORMALIZED drawing-space position - (0, 0) is the
    /// drawing space's top-left corner, (1, 1) its bottom-right. Unlike the view-coordinate
    /// <see cref="PointerPressed(DrawingPoint, DrawingSize)"/>, this works in the calibrated drawing
    /// space directly, needs no prior <c>Render</c>
    /// call, and never depends on a canvas or view size - ideal for programmatic input
    /// sources such as computer-vision hand or object tracking. A position outside the
    /// 0..1 range is ignored (mirroring how a view-coordinate press outside the drawing
    /// area is ignored). The stroke completes through the same
    /// <see cref="PointerReleased"/> / <see cref="PointerCanceled"/> calls as view-driven
    /// strokes, and the two input styles may be mixed freely.
    /// </summary>
    /// <param name="normX">The horizontal position across the drawing space, 0..1.</param>
    /// <param name="normY">The vertical position down the drawing space, 0..1.</param>
    /// <returns><c>true</c> when a stroke was started.</returns>
    public bool PointerPressedNormalized(float normX, float normY)
    {
        ThrowIfDisposed();

        DrawingLayer layer = ActiveLayer;
        if (layer == null) { return false; }
        if (Single.IsNaN(normX) || Single.IsNaN(normY)
            || normX < 0f || normX > 1f || normY < 0f || normY > 1f)
        {
            return false;
        }

        return BeginStrokeAtCalibrated(NormalizedToCalibrated(normX, normY), layer);
    }

    /// <summary>
    /// Extends the in-progress stroke to the given NORMALIZED drawing-space position -
    /// the programmatic companion of <see cref="PointerMoved(DrawingPoint, DrawingSize)"/> (see
    /// <see cref="PointerPressedNormalized"/>). Calls made while no stroke is in progress
    /// are ignored; positions outside the 0..1 range are clamped to the drawing area's
    /// edge, matching the view-coordinate behavior.
    /// </summary>
    /// <param name="normX">The horizontal position across the drawing space, 0..1.</param>
    /// <param name="normY">The vertical position down the drawing space, 0..1.</param>
    /// <returns><c>true</c> when the stroke was extended with a new point.</returns>
    public bool PointerMovedNormalized(float normX, float normY)
    {
        ThrowIfDisposed();
        if (_activeStroke == null) { return false; }
        if (Single.IsNaN(normX) || Single.IsNaN(normY)) { return false; }

        return ExtendStrokeToCalibrated(NormalizedToCalibrated(normX, normY));
    }

    private DrawingPointI NormalizedToCalibrated(float normX, float normY)
    {
        DrawingSizeI calibration = CalibrationSizeValue;
        return new DrawingPointI(
            (int)Math.Round(Math.Clamp(normX, 0f, 1f) * calibration.Width, MidpointRounding.AwayFromZero),
            (int)Math.Round(Math.Clamp(normY, 0f, 1f) * calibration.Height, MidpointRounding.AwayFromZero));
    }

    private bool BeginStrokeAtCalibrated(DrawingPointI calibrated, DrawingLayer layer)
    {
        //A new press while a stroke is somehow still active commits the earlier stroke first
        if (_activeStroke != null) { PointerReleased(); }

        _activeStrokeTimer = Stopwatch.StartNew();
        _activeStroke = new Stroke(StrokeWidth, DateTimeOffset.UtcNow);
        _activeStrokeLayer = layer;
        _activeStroke.AddPoint(calibrated.X, calibrated.Y, 0);

        RaiseRedrawRequested();
        return true;
    }

    private bool ExtendStrokeToCalibrated(DrawingPointI calibrated)
    {
        bool added = _activeStroke.AddPoint(calibrated.X, calibrated.Y,
            (int)Math.Min(_activeStrokeTimer.ElapsedMilliseconds, Int32.MaxValue));

        if (added) { RaiseRedrawRequested(); }
        return added;
    }

    /// <summary>
    /// Completes the in-progress stroke and commits it to the active layer. Call from the
    /// hosting view's pointer-released (or mouse-up) handler. A stroke that never moved
    /// commits as a single-point dot.
    /// </summary>
    /// <returns><c>true</c> when a stroke was committed.</returns>
    public bool PointerReleased()
    {
        ThrowIfDisposed();

        Stroke stroke = _activeStroke;
        DrawingLayer layer = _activeStrokeLayer;
        _activeStroke = null;
        _activeStrokeLayer = null;
        _activeStrokeTimer = null;

        if (stroke == null || layer == null || stroke.PointCount < 1) { return false; }

        layer.AddStroke(stroke);
        lock (_layersLocker) { _strokeOrder.Add(layer); }

        RaiseDrawingChanged();
        RaiseRedrawRequested();
        return true;
    }

    /// <summary>
    /// Discards the in-progress stroke without committing it - for example when pointer
    /// capture is lost to another control or window.
    /// </summary>
    public void PointerCanceled()
    {
        if (_activeStroke == null) { return; }

        _activeStroke = null;
        _activeStrokeLayer = null;
        _activeStrokeTimer = null;
        RaiseRedrawRequested();
    }

    #endregion

    #region Drawing primitives

    /// <summary>
    /// Draws a straight line from (<paramref name="x1"/>, <paramref name="y1"/>) to
    /// (<paramref name="x2"/>, <paramref name="y2"/>) on the active layer. All coordinates
    /// are in calibrated drawing units.
    /// </summary>
    /// <param name="x1">The horizontal position of the start point.</param>
    /// <param name="y1">The vertical position of the start point.</param>
    /// <param name="x2">The horizontal position of the end point.</param>
    /// <param name="y2">The vertical position of the end point.</param>
    /// <param name="thickness">The line thickness, in calibrated drawing units.</param>
    /// <param name="color">The line's color; or <c>null</c> (the default) to use the active layer's color.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public DrawingShape DrawLine(float x1, float y1, float x2, float y2,
        float thickness = Stroke.DefaultWidth, Color? color = null)
        => CommitShape(new LineShape(x1, y1, x2, y2, thickness, color));

    /// <summary>
    /// Draws an arrow pointing from (<paramref name="x1"/>, <paramref name="y1"/>) to
    /// (<paramref name="x2"/>, <paramref name="y2"/>) on the active layer. All coordinates
    /// are in calibrated drawing units.
    /// </summary>
    /// <param name="x1">The horizontal position of the tail.</param>
    /// <param name="y1">The vertical position of the tail.</param>
    /// <param name="x2">The horizontal position of the tip.</param>
    /// <param name="y2">The vertical position of the tip.</param>
    /// <param name="thickness">The line thickness, in calibrated drawing units.</param>
    /// <param name="color">The arrow's color; or <c>null</c> (the default) to use the active layer's color.</param>
    /// <param name="headLength">The length of each side of the arrow head; when omitted, a proportional default is used.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public DrawingShape DrawArrow(float x1, float y1, float x2, float y2,
        float thickness = Stroke.DefaultWidth, Color? color = null, float? headLength = null)
        => CommitShape(new ArrowShape(x1, y1, x2, y2, thickness, color, headLength));

    /// <summary>
    /// Draws a circle of radius <paramref name="radius"/> centered at
    /// (<paramref name="centerX"/>, <paramref name="centerY"/>) on the active layer. All
    /// coordinates are in calibrated drawing units.
    /// </summary>
    /// <param name="centerX">The horizontal position of the center.</param>
    /// <param name="centerY">The vertical position of the center.</param>
    /// <param name="radius">The radius, in calibrated drawing units; must be positive.</param>
    /// <param name="thickness">The outline thickness, in calibrated drawing units (not used when filled, but it must still be positive).</param>
    /// <param name="color">The circle's color; or <c>null</c> (the default) to use the active layer's color.</param>
    /// <param name="filled"><c>true</c> to fill the circle solid; <c>false</c> (the default) for an outline.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public DrawingShape DrawCircle(float centerX, float centerY, float radius,
        float thickness = Stroke.DefaultWidth, Color? color = null, bool filled = false)
        => CommitShape(new CircleShape(centerX, centerY, radius, thickness, color, filled));

    /// <summary>
    /// Draws an axis-aligned ellipse centered at (<paramref name="centerX"/>,
    /// <paramref name="centerY"/>) on the active layer. All coordinates are in calibrated
    /// drawing units.
    /// </summary>
    /// <param name="centerX">The horizontal position of the center.</param>
    /// <param name="centerY">The vertical position of the center.</param>
    /// <param name="radiusX">The horizontal radius; must be positive.</param>
    /// <param name="radiusY">The vertical radius; must be positive.</param>
    /// <param name="thickness">The outline thickness, in calibrated drawing units (not used when filled, but it must still be positive).</param>
    /// <param name="color">The ellipse's color; or <c>null</c> (the default) to use the active layer's color.</param>
    /// <param name="filled"><c>true</c> to fill the ellipse solid; <c>false</c> (the default) for an outline.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public DrawingShape DrawEllipse(float centerX, float centerY, float radiusX, float radiusY,
        float thickness = Stroke.DefaultWidth, Color? color = null, bool filled = false)
        => CommitShape(new EllipseShape(centerX, centerY, radiusX, radiusY, thickness, color, filled));

    /// <summary>
    /// Draws an axis-aligned rectangle with its top-left corner at (<paramref name="x"/>,
    /// <paramref name="y"/>) on the active layer. All coordinates are in calibrated
    /// drawing units.
    /// </summary>
    /// <param name="x">The horizontal position of the left edge.</param>
    /// <param name="y">The vertical position of the top edge.</param>
    /// <param name="width">The width; must be positive.</param>
    /// <param name="height">The height; must be positive.</param>
    /// <param name="thickness">The outline thickness, in calibrated drawing units (not used when filled, but it must still be positive).</param>
    /// <param name="color">The rectangle's color; or <c>null</c> (the default) to use the active layer's color.</param>
    /// <param name="filled"><c>true</c> to fill the rectangle solid; <c>false</c> (the default) for an outline.</param>
    /// <param name="cornerRadius">The corner radius; zero (the default) for square corners.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public DrawingShape DrawRectangle(float x, float y, float width, float height,
        float thickness = Stroke.DefaultWidth, Color? color = null, bool filled = false, float cornerRadius = 0f)
        => CommitShape(new RectangleShape(x, y, width, height, thickness, color, filled, cornerRadius));

    /// <summary>
    /// Draws a connected series of line segments through the given points on the active
    /// layer - optionally closed into a polygon, and optionally filled. All coordinates
    /// are in calibrated drawing units.
    /// </summary>
    /// <param name="points">The points, as (X, Y) pairs; at least two are required.</param>
    /// <param name="thickness">The outline thickness, in calibrated drawing units (not used when filled, but it must still be positive).</param>
    /// <param name="color">The polyline's color; or <c>null</c> (the default) to use the active layer's color.</param>
    /// <param name="closed"><c>true</c> to connect the last point back to the first.</param>
    /// <param name="filled"><c>true</c> to fill the resulting polygon solid (implies closed).</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="points"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when fewer than two points are provided.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public DrawingShape DrawPolyline(IReadOnlyList<(float X, float Y)> points,
        float thickness = Stroke.DefaultWidth, Color? color = null, bool closed = false, bool filled = false)
    {
        if (points == null) { throw new ArgumentNullException(nameof(points)); }

        var polylinePoints = new PointF[points.Count];
        for (int i = 0; i < points.Count; i++)
        {
            polylinePoints[i] = new PointF(points[i].X, points[i].Y);
        }
        return CommitShape(new PolylineShape(polylinePoints, thickness, color, closed, filled));
    }

    /// <summary>
    /// Draws a line of text on the active layer, in a font from the session's
    /// <see cref="Fonts"/>, as filled glyph outlines. All coordinates and sizes are in
    /// calibrated drawing units; (<paramref name="x"/>, <paramref name="y"/>) is the anchor
    /// on the baseline. The returned shape is a <see cref="TextShape"/> whose
    /// <see cref="TextShape.Width"/> reports the measured line width.
    /// </summary>
    /// <param name="text">The text; null or empty draws nothing (but still commits a shape).</param>
    /// <param name="x">The anchor's horizontal position (left edge, center or right edge by <paramref name="align"/>).</param>
    /// <param name="y">The baseline's vertical position.</param>
    /// <param name="size">The em size; must be positive.</param>
    /// <param name="color">The text's color; or <c>null</c> (the default) to use the active layer's color.</param>
    /// <param name="align">How the line sits about <paramref name="x"/>; <see cref="TextAlign.Left"/> by default.</param>
    /// <param name="tracking">Extra space after every character but the last, as a fraction of <paramref name="size"/>.</param>
    /// <param name="familyName">The family; or <c>null</c> (the default) for the first registered font.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="size"/> is not positive or <paramref name="tracking"/> is not finite.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered, or the session has no active layer.</exception>
    public TextShape DrawText(string text, float x, float y, float size, Color? color = null,
        TextAlign align = TextAlign.Left, float tracking = 0f, string familyName = null)
    {
        ThrowIfDisposed();
        var shape = new TextShape(text, x, y, size, Fonts, color, align, tracking, familyName);
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Draws a single line of text on the active layer with the font's kerning switched on or off
    /// (the other overload always kerns, when the font carries kerning data). Otherwise the same as
    /// <see cref="DrawText(string, float, float, float, Color?, TextAlign, float, string)"/>.
    /// </summary>
    /// <param name="text">The text; null or empty draws nothing (but still commits a shape).</param>
    /// <param name="x">The anchor's horizontal position (left edge, center or right edge by <paramref name="align"/>).</param>
    /// <param name="y">The baseline's vertical position.</param>
    /// <param name="size">The em size; must be positive.</param>
    /// <param name="color">The text's color; or <c>null</c> to use the active layer's color.</param>
    /// <param name="align">How the line sits about <paramref name="x"/>.</param>
    /// <param name="tracking">Extra space after every character but the last, as a fraction of <paramref name="size"/>.</param>
    /// <param name="familyName">The family; or <c>null</c> for the first registered font.</param>
    /// <param name="kerning"><c>true</c> to apply the font's kerning; <c>false</c> to space glyphs by their plain advances.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="size"/> is not positive, <paramref name="tracking"/> is not finite, or <paramref name="align"/> is not Left, Center or Right.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered, or the session has no active layer.</exception>
    public TextShape DrawText(string text, float x, float y, float size, Color? color, TextAlign align, float tracking,
        string familyName, bool kerning)
    {
        ThrowIfDisposed();
        var shape = new TextShape(text, x, y, size, Fonts, color, align, tracking, familyName, kerning);
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Draws a single line of text on the active layer, choosing what is drawn for characters the
    /// font does not have (see <see cref="MissingCharacterMode"/>; the other overloads draw the
    /// font's own <c>.notdef</c> glyph). Otherwise the same as
    /// <see cref="DrawText(string, float, float, float, Color?, TextAlign, float, string, bool)"/>.
    /// Text with missing characters is reported once (<see cref="TakeReports"/>) whatever the mode.
    /// </summary>
    /// <param name="text">The text; null or empty draws nothing (but still commits a shape).</param>
    /// <param name="x">The anchor's horizontal position (left edge, center or right edge by <paramref name="align"/>).</param>
    /// <param name="y">The baseline's vertical position.</param>
    /// <param name="size">The em size; must be positive.</param>
    /// <param name="color">The text's color; or <c>null</c> to use the active layer's color.</param>
    /// <param name="align">How the line sits about <paramref name="x"/>.</param>
    /// <param name="tracking">Extra space after every character but the last, as a fraction of <paramref name="size"/>.</param>
    /// <param name="familyName">The family; or <c>null</c> for the first registered font.</param>
    /// <param name="kerning"><c>true</c> to apply the font's kerning; <c>false</c> to space glyphs by their plain advances.</param>
    /// <param name="missingCharacters">What is drawn for a character the font lacks.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="size"/> is not positive, <paramref name="tracking"/> is not finite, or <paramref name="align"/> or <paramref name="missingCharacters"/> is not defined.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered, or the session has no active layer.</exception>
    public TextShape DrawText(string text, float x, float y, float size, Color? color, TextAlign align, float tracking,
        string familyName, bool kerning, MissingCharacterMode missingCharacters)
    {
        ThrowIfDisposed();
        var shape = new TextShape(text, x, y, size, Fonts, color, align, tracking, familyName, kerning, missingCharacters);
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Draws a single line of text on the active layer, choosing what is drawn for missing
    /// characters and where the glyphs come from (see <see cref="TextShapingMode"/>; the other
    /// overloads use <see cref="TextShapingMode.WholeParagraph"/>). Pass
    /// <see cref="TextShapingMode.PerCluster"/> to reproduce the text layout of earlier versions. Otherwise the
    /// same as <see cref="DrawText(string, float, float, float, Color?, TextAlign, float, string, bool, MissingCharacterMode)"/>.
    /// </summary>
    /// <param name="text">The text; null or empty draws nothing (but still commits a shape).</param>
    /// <param name="x">The anchor's horizontal position (left edge, center or right edge by <paramref name="align"/>).</param>
    /// <param name="y">The baseline's vertical position.</param>
    /// <param name="size">The em size; must be positive.</param>
    /// <param name="color">The text's color; or <c>null</c> to use the active layer's color.</param>
    /// <param name="align">How the line sits about <paramref name="x"/>.</param>
    /// <param name="tracking">Extra space after every character but the last, as a fraction of <paramref name="size"/>.</param>
    /// <param name="familyName">The family; or <c>null</c> for the first registered font.</param>
    /// <param name="kerning"><c>true</c> to apply the font's kerning; <c>false</c> to space glyphs by their plain advances.</param>
    /// <param name="missingCharacters">What is drawn for a character the font lacks.</param>
    /// <param name="shaping">Where the glyphs come from.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="size"/> is not positive, <paramref name="tracking"/> is not finite, or <paramref name="align"/>, <paramref name="missingCharacters"/> or <paramref name="shaping"/> is not defined.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered, or the session has no active layer.</exception>
    public TextShape DrawText(string text, float x, float y, float size, Color? color, TextAlign align, float tracking,
        string familyName, bool kerning, MissingCharacterMode missingCharacters, TextShapingMode shaping)
    {
        ThrowIfDisposed();
        var shape = new TextShape(text, x, y, size, Fonts, color, align, tracking, familyName, kerning, missingCharacters, shaping);
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Lays out a block of text in this session's <see cref="Fonts"/> (see
    /// <see cref="TextLayoutEngine.Layout(FontRegistry, string, float, string, TextLayoutOptions)"/>):
    /// several lines, wrapped to a width, aligned, spaced and trimmed as the options say. Nothing is
    /// drawn - draw the result with <see cref="DrawTextBlock"/> or a <see cref="TextBlockShape"/>.
    /// </summary>
    /// <param name="text">The text; null is treated as empty.</param>
    /// <param name="size">The em size, in calibrated drawing units.</param>
    /// <param name="familyName">The family; or <c>null</c> for the first registered font.</param>
    /// <param name="options">The layout settings; or <c>null</c> for the defaults.</param>
    /// <returns>The laid-out block.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the size or an option is out of range.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered.</exception>
    public TextLayoutResult LayoutText(string text, float size, string familyName = null, TextLayoutOptions options = null)
    {
        ThrowIfDisposed();
        TextLayoutResult layout = TextLayoutEngine.Layout(Fonts, text, size, familyName, options);
        ReportMissingCharacters(layout);
        return layout;
    }

    /// <summary>
    /// Lays out a sequence of styled runs as one block in this session's <see cref="Fonts"/> (see
    /// <see cref="TextLayoutEngine.Layout(FontRegistry, IReadOnlyList{TextRunDescriptor}, TextLayoutOptions)"/>).
    /// </summary>
    /// <param name="runs">The runs; at least one.</param>
    /// <param name="options">The layout settings; or <c>null</c> for the defaults.</param>
    /// <returns>The laid-out block.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="runs"/> is null or holds a null run.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="runs"/> is empty or a family is not registered.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when an option is out of range.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered.</exception>
    public TextLayoutResult LayoutText(IReadOnlyList<TextRunDescriptor> runs, TextLayoutOptions options = null)
    {
        ThrowIfDisposed();
        TextLayoutResult layout = TextLayoutEngine.Layout(Fonts, runs, options);
        ReportMissingCharacters(layout);
        return layout;
    }

    /// <summary>
    /// Adds a laid-out block of text to the active layer, filled in a flat color, with its box's
    /// top-left corner at (<paramref name="x"/>, <paramref name="y"/>). For a gradient, an outline,
    /// a reveal or pieces, build a <see cref="TextBlockShape"/> and add it with
    /// <see cref="DrawShape(DrawingShape)"/>.
    /// </summary>
    /// <param name="layout">The laid-out text (from <see cref="LayoutText(string, float, string, TextLayoutOptions)"/>).</param>
    /// <param name="x">Where the box's left edge goes, calibrated units.</param>
    /// <param name="y">Where the box's top edge goes, calibrated units.</param>
    /// <param name="color">The text's color; or <c>null</c> for the active layer's.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="layout"/> is null.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public TextBlockShape DrawTextBlock(TextLayoutResult layout, float x, float y, Color? color = null)
    {
        ThrowIfDisposed();
        var shape = new TextBlockShape(layout, x, y, color);
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Adds burned-in captions to the active layer: an element that shows the cues of a
    /// <see cref="CaptionTrack"/> active at the session's <see cref="Time"/> (see
    /// <see cref="CaptionPresenter"/>), in this session's <see cref="Fonts"/>.
    /// </summary>
    /// <param name="track">The captions.</param>
    /// <param name="layout">The frame and safe area to place them in; or <c>null</c> for the whole calibrated drawing (no safe-area guide).</param>
    /// <param name="style">How they look; or <c>null</c> for the readable defaults.</param>
    /// <returns>The element that was added (an <see cref="AnimatedShape"/>), which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="track"/> is null.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a style value is out of range.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer, or no font is registered when a cue shows.</exception>
    public AnimatedShape DrawCaptions(CaptionTrack track, DrawingLayout layout = null, CaptionStyle style = null)
    {
        ThrowIfDisposed();
        if (track == null) { throw new ArgumentNullException(nameof(track)); }
        //The cue for each time is placed and drawn natively (the native caption presenter); characters a cue's font
        //  does not have are reported natively too
        var shape = new AnimatedShape(new CaptionSource(track, layout, style));
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Draws the live particles of a particle system at one moment on the active layer, as
    /// soft round dots in each particle's own colour, size and opacity (see
    /// <see cref="ParticlesShape"/>). Particle positions and sizes are read as calibrated
    /// drawing units. The particles are taken once, now: draw a new shape for each frame.
    /// </summary>
    /// <param name="system">The particle system to draw.</param>
    /// <param name="time">The moment, in seconds, whose particles to draw.</param>
    /// <param name="softness">How soft each dot's edge is, 0..1 (1, the default, fades from the centre; 0 draws plain discs).</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="system"/> is null.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="time"/> is not finite or <paramref name="softness"/> is outside 0..1.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public ParticlesShape DrawParticles(DrawingParticleSystem system, double time, float softness = 1f)
    {
        ThrowIfDisposed();
        var shape = new ParticlesShape(system, time, softness);
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Draws the live particles of a particle system at one moment on the active layer, with the
    /// given edge (see <see cref="ParticleEdgeMode"/>; <see cref="ParticleEdgeMode.Falloff"/> is the
    /// reference renderer's dot, computed per output pixel).
    /// </summary>
    /// <param name="system">The particle system to draw.</param>
    /// <param name="time">The moment, in seconds, whose particles to draw.</param>
    /// <param name="softness">How soft each dot's edge is, 0..1.</param>
    /// <param name="edgeMode">How the soft edge is drawn.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="system"/> is null.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="time"/> is not finite, <paramref name="softness"/> is outside 0..1 or <paramref name="edgeMode"/> is not defined.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public ParticlesShape DrawParticles(DrawingParticleSystem system, double time, float softness, ParticleEdgeMode edgeMode)
    {
        ThrowIfDisposed();
        var shape = new ParticlesShape(system, time, softness, edgeMode);
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Runs a transition between two of the session's layers: the INCOMING layer over the OUTGOING
    /// one at <paramref name="fraction"/> (0 = only the outgoing layer, 1 = only the incoming one;
    /// clamped). Compute the fraction from the frame's time and set it every frame, or use the
    /// overloads that take a function or a track of the session's <see cref="Time"/>. The planes'
    /// formulas and parameters, sizes in calibrated units: see
    /// <c>DrawingRenderer.SetLayerTransition</c>.
    /// </summary>
    /// <param name="outgoingLayer">The name of the layer being left.</param>
    /// <param name="incomingLayer">The name of the layer arriving.</param>
    /// <param name="transition">The transition (a dissolve, a wipe of any shape, a slide, a push or a fade through a colour).</param>
    /// <param name="fraction">How far it has gone, 0..1 (clamped).</param>
    /// <exception cref="ArgumentNullException">Thrown when a name or the transition is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the session has no layer of a given name.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="fraction"/> is NaN.</exception>
    public void SetLayerTransition(string outgoingLayer, string incomingLayer, DrawingTransition transition, float fraction)
    {
        ThrowIfDisposed();
        CheckTransitionLayers(outgoingLayer, incomingLayer);
        _state.SetLayerTransition(outgoingLayer, incomingLayer, transition, fraction);
        RaiseRedrawRequested();
    }

    /// <summary>
    /// Runs a transition between two of the session's layers whose fraction follows a float track of
    /// the session's <see cref="Time"/> (for example eased from 0 to 1 over a second).
    /// </summary>
    /// <param name="outgoingLayer">The name of the layer being left.</param>
    /// <param name="incomingLayer">The name of the layer arriving.</param>
    /// <param name="transition">The transition.</param>
    /// <param name="fractionTrack">The fraction over time.</param>
    /// <exception cref="ArgumentNullException">Thrown when a name, the transition or the track is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the session has no layer of a given name.</exception>
    public void SetLayerTransition(string outgoingLayer, string incomingLayer, DrawingTransition transition, KeyframeTrack<float> fractionTrack)
    {
        if (fractionTrack == null) { throw new ArgumentNullException(nameof(fractionTrack)); }
        ThrowIfDisposed();
        CheckTransitionLayers(outgoingLayer, incomingLayer);
        _state.SetLayerTransition(outgoingLayer, incomingLayer, transition, fractionTrack);
        RaiseRedrawRequested();
    }

    /// <summary>Ends the transition between layers: both layers are drawn as they are again.</summary>
    public void ClearLayerTransition()
    {
        ThrowIfDisposed();
        _state.ClearLayerTransition();
        RaiseRedrawRequested();
    }

    /// <summary>True while a transition between layers is set.</summary>
    public bool HasLayerTransition => _state.HasLayerTransition;

    private void CheckTransitionLayers(string outgoingLayer, string incomingLayer)
    {
        if (outgoingLayer == null) { throw new ArgumentNullException(nameof(outgoingLayer)); }
        if (incomingLayer == null) { throw new ArgumentNullException(nameof(incomingLayer)); }
        if (GetLayer(outgoingLayer) == null) { throw new ArgumentException($"The session has no layer named '{outgoingLayer}': add it first.", nameof(outgoingLayer)); }
        if (GetLayer(incomingLayer) == null) { throw new ArgumentException($"The session has no layer named '{incomingLayer}': add it first.", nameof(incomingLayer)); }
    }

    /// <summary>
    /// Adds a general path to the active layer: outlined with round caps and joins (or filled).
    /// For dashes, other caps and joins, a fill under an outline, a gradient, trimming (draw-on)
    /// or morphing, build a <see cref="PathShape"/> and add it with <see cref="DrawShape(DrawingShape)"/>.
    /// </summary>
    /// <param name="geometry">The path, in calibrated drawing units.</param>
    /// <param name="thickness">The outline thickness; positive for an outline. When filled it is not used, and 0 is accepted.</param>
    /// <param name="color">The colour; or <c>null</c> for the layer's.</param>
    /// <param name="filled"><c>true</c> to fill the path instead of outlining it.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="geometry"/> is null.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public PathShape DrawPath(PathGeometry geometry, float thickness = Stroke.DefaultWidth, Color? color = null, bool filled = false)
    {
        ThrowIfDisposed();
        var shape = new PathShape(geometry, thickness, color, filled);
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Adds a painterly brushstroke (a tapered, bowed lozenge - see <see cref="BrushStrokeShape"/>)
    /// to the active layer, filled in a flat colour.
    /// </summary>
    /// <param name="centerX">The horizontal position of the stroke's centre, calibrated units.</param>
    /// <param name="centerY">The vertical position of the stroke's centre, calibrated units.</param>
    /// <param name="length">Its length end to end; positive.</param>
    /// <param name="width">Its width at the middle; positive.</param>
    /// <param name="angle">Its direction, in degrees, clockwise on screen from +x (y points down) - the unit of a path point's angle.</param>
    /// <param name="bend">How far it bows sideways at the middle, as a fraction of its length.</param>
    /// <param name="color">The colour; or <c>null</c> for the layer's.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a value is not finite, or the length or width is not positive.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public BrushStrokeShape DrawBrushStroke(float centerX, float centerY, float length, float width, float angle,
        float bend = 0f, Color? color = null)
    {
        ThrowIfDisposed();
        var shape = new BrushStrokeShape(centerX, centerY, length, width, angle, bend, BrushStrokeShape.DefaultProfile, color);
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Adds a stroke set - tens of thousands of brushstrokes drawn as ONE element by the stroke
    /// rasteriser - to the active layer (see <see cref="BrushStrokesShape"/>).
    /// </summary>
    /// <param name="shape">The stroke set's shape (its set, tips, anchors, pickup and options).</param>
    /// <returns>The same shape, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="shape"/> is null.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public BrushStrokesShape DrawBrushStrokes(BrushStrokesShape shape)
    {
        if (shape == null) { throw new ArgumentNullException(nameof(shape)); }
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Adds a picture to the active layer, stretched into a destination rectangle. The shape
    /// refers to the source and never disposes it: keep the source alive while the session may
    /// render it.
    /// </summary>
    /// <param name="source">The picture.</param>
    /// <param name="destination">Where it is drawn, calibrated units.</param>
    /// <param name="sampling">How pixels are sampled; bilinear by default.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="source"/> is null.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public ImageShape DrawImage(ImageSource source, RectangleF destination, ImageSampling sampling = ImageSampling.Linear)
    {
        ThrowIfDisposed();
        var shape = new ImageShape(source, destination, null, sampling);
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Adds a sprite to the active layer: a sheet's frames shown one at a time in a destination
    /// rectangle, advancing with the session's <see cref="Time"/> at a frame rate (0 for a fixed
    /// frame chosen by the sprite's <see cref="SpriteShape.FrameIndex"/>).
    /// </summary>
    /// <param name="sheet">The frames.</param>
    /// <param name="destination">Where each frame is drawn, calibrated units.</param>
    /// <param name="framesPerSecond">How fast the frames advance; 0 for none.</param>
    /// <param name="playback">How the frames repeat; loop by default.</param>
    /// <param name="sampling">How the frames are resampled to the destination; bilinear by default.</param>
    /// <returns>The shape that was added, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="sheet"/> is null.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public SpriteShape DrawSprite(SpriteSheet sheet, RectangleF destination, double framesPerSecond = 0,
        SpritePlayback playback = SpritePlayback.Loop, ImageSampling sampling = ImageSampling.Linear)
    {
        ThrowIfDisposed();
        var shape = new SpriteShape(sheet, destination, framesPerSecond, playback, sampling);
        CommitShape(shape);
        return shape;
    }

    /// <summary>
    /// Adds a pre-built (or custom) shape to the active layer.
    /// </summary>
    /// <param name="shape">The shape to add.</param>
    /// <returns>The same shape, which <see cref="UndoLastStroke"/> can remove.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="shape"/> is null.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the session has no active layer.</exception>
    public DrawingShape DrawShape(DrawingShape shape)
    {
        if (shape == null) { throw new ArgumentNullException(nameof(shape)); }
        return CommitShape(shape);
    }

    private DrawingShape CommitShape(DrawingShape shape)
    {
        ThrowIfDisposed();

        DrawingLayer layer = ActiveLayer;
        if (layer == null)
        {
            throw new InvalidOperationException("Add a layer to the session before drawing shapes.");
        }

        layer.AddShape(shape);
        lock (_layersLocker) { _strokeOrder.Add(layer); }
        ReportMissingCharacters(shape);

        RaiseDrawingChanged();
        RaiseRedrawRequested();
        return shape;
    }

    #endregion

    #region Rendering and export

    //A native render of the drawing as it stands (its description is written for the render; it waits for the GPU)
    private void RenderPixels(Span<byte> destination, DrawingSizeI outputSize, bool includeBackground,
        SafeAreaOverlay safeAreaOverlay, DebugOverlay debugOverlay)
    {
        if (outputSize.Width < 1 || outputSize.Height < 1) { throw new ArgumentOutOfRangeException(nameof(outputSize)); }
        long required = (long)outputSize.Width * outputSize.Height * 4;
        if (destination.Length < required)
        {
            throw new ArgumentException($"The buffer holds {destination.Length} bytes but a {outputSize.Width} x {outputSize.Height} picture needs {required}.", nameof(destination));
        }
        DrawingNative.Current.RenderPixels(this, destination, outputSize, includeBackground, safeAreaOverlay, debugOverlay);
    }

    //Straight-alpha RGBA as PNG (CodeBrix.Imaging encodes)
    private static byte[] EncodePng(byte[] rgba, int width, int height)
    {
        using Image<Rgba32> image = Image.LoadPixelData<Rgba32>(rgba, width, height, null);
        using var stream = new MemoryStream();
        image.SaveAsPng(stream);
        return stream.ToArray();
    }

    //RGBA as JPEG at a quality (CodeBrix.Imaging encodes)
    private static byte[] EncodeJpeg(byte[] rgba, int width, int height, int quality)
    {
        using Image<Rgba32> image = Image.LoadPixelData<Rgba32>(rgba, width, height, null);
        using var stream = new MemoryStream();
        image.SaveAsJpeg(stream, new JpegEncoder { Quality = quality });
        return stream.ToArray();
    }

    /// <summary>
    /// The rectangle that the drawing occupies within a view (or canvas) of the given size:
    /// the centered aspect-fit rectangle with the calibration space's aspect ratio. Useful
    /// for positioning overlays - cursors, markers, hit regions - that must line up with
    /// the drawing: a normalized drawing-space position (nx, ny) lands at
    /// (rect.X + nx * rect.Width, rect.Y + ny * rect.Height).
    /// </summary>
    /// <param name="viewSize">The size of the view or canvas.</param>
    /// <returns>The drawing's aspect-fit rectangle; empty when <paramref name="viewSize"/> is unusable.</returns>
    public RectangleF GetDrawingRect(SizeF viewSize)
        => GraphicsInterop.ToImaging(GetDrawingRect(GraphicsInterop.ToGraphics(viewSize)));

    /// <summary>
    /// The rectangle that the drawing occupies within a view (or canvas) of the given size -
    /// the <see cref="DrawingSize"/>-typed companion of <see cref="GetDrawingRect(SizeF)"/>.
    /// </summary>
    /// <param name="viewSize">The size of the view or canvas.</param>
    /// <returns>The drawing's aspect-fit rectangle; empty when <paramref name="viewSize"/> is unusable.</returns>
    public DrawingRect GetDrawingRect(DrawingSize viewSize)
        => CanvasCalibration.GetDrawingRect(viewSize, CalibrationSizeValue);

    /// <summary>
    /// Scales a length from calibrated drawing units to view (or canvas) units for a view
    /// of the given size - for example to draw a cursor ring whose radius matches what a
    /// stroke of that calibrated width will actually cover on screen.
    /// </summary>
    /// <param name="calibratedLength">The length, in calibrated drawing units (e.g. a stroke width or brush radius).</param>
    /// <param name="viewSize">The size of the view or canvas.</param>
    /// <returns>The equivalent length in view units; the input value when the sizes are unusable.</returns>
    public float ScaleToView(float calibratedLength, SizeF viewSize)
        => ScaleToView(calibratedLength, GraphicsInterop.ToGraphics(viewSize));

    /// <summary>
    /// Scales a length from calibrated drawing units to view (or canvas) units - the
    /// <see cref="DrawingSize"/>-typed companion of <see cref="ScaleToView(float, SizeF)"/>.
    /// </summary>
    /// <param name="calibratedLength">The length, in calibrated drawing units.</param>
    /// <param name="viewSize">The size of the view or canvas.</param>
    /// <returns>The equivalent length in view units; the input value when the sizes are unusable.</returns>
    public float ScaleToView(float calibratedLength, DrawingSize viewSize)
    {
        DrawingRect drawingRect = GetDrawingRect(viewSize);
        if (drawingRect.IsEmpty || calibratedLength <= 0) { return calibratedLength; }

        DrawingSizeI calibration = CalibrationSizeValue;
        return calibratedLength * (drawingRect.Width / calibration.Width);
    }

    /// <summary>
    /// The output size that the parameterless export methods use: the background image's
    /// pixel size when a background image is set (so an annotated photo exports at its
    /// original resolution), otherwise the <see cref="CalibrationSize"/>. Both match the
    /// drawing space's aspect ratio, so a default-size export is never distorted.
    /// </summary>
    public Size DefaultExportSize
    {
        get
        {
            ImageSource background = _state.BackgroundImage;
            return background != null
                ? new Size(background.Width, background.Height)
                : CalibrationSize;
        }
    }

    /// <summary>Gets <see cref="DefaultExportSize"/> as a <see cref="DrawingSizeI"/>.</summary>
    /// <returns>The default export size as a backend size.</returns>
    public DrawingSizeI GetDefaultExportSizeAsDrawing() => GraphicsInterop.ToGraphics(DefaultExportSize);

    /// <summary>
    /// Renders the completed drawing to PNG-encoded image bytes at the <see cref="DefaultExportSize"/>.
    /// </summary>
    /// <param name="includeBackground">When <c>true</c> (the default), the background renders behind the layers.</param>
    /// <returns>The PNG-encoded image bytes.</returns>
    public byte[] ExportPng(bool includeBackground = true) => ExportPng(DefaultExportSize, includeBackground);

    /// <summary>
    /// Renders the completed drawing to JPEG-encoded image bytes at the <see cref="DefaultExportSize"/>.
    /// </summary>
    /// <param name="quality">The JPEG quality, 1-100; defaults to 90.</param>
    /// <returns>The JPEG-encoded image bytes.</returns>
    public byte[] ExportJpeg(int quality = 90) => ExportJpeg(DefaultExportSize, quality);

    /// <summary>
    /// Renders the completed drawing to PNG-encoded image bytes.
    /// </summary>
    /// <param name="outputSize">The pixel size of the image to produce.</param>
    /// <param name="includeBackground">When <c>true</c> (the default), the background renders behind the layers.</param>
    /// <returns>The PNG-encoded image bytes.</returns>
    public byte[] ExportPng(DrawingSizeI outputSize, bool includeBackground = true)
    {
        return EncodePng(ExportPixels(outputSize, includeBackground), outputSize.Width, outputSize.Height);
    }

    /// <summary>
    /// Renders the completed drawing to PNG-encoded image bytes.
    /// </summary>
    /// <param name="outputSize">The pixel size of the image to produce.</param>
    /// <param name="includeBackground">When <c>true</c> (the default), the background renders behind the layers.</param>
    /// <returns>The PNG-encoded image bytes.</returns>
    public byte[] ExportPng(Size outputSize, bool includeBackground = true)
        => ExportPng(GraphicsInterop.ToGraphics(outputSize), includeBackground);

    /// <summary>
    /// Renders the completed drawing to JPEG-encoded image bytes. JPEG has no alpha
    /// channel, so the background is always included and transparent areas render black
    /// unless an opaque <see cref="BackgroundFillColor"/> is set.
    /// </summary>
    /// <param name="outputSize">The pixel size of the image to produce.</param>
    /// <param name="quality">The JPEG quality, 1-100; defaults to 90.</param>
    /// <returns>The JPEG-encoded image bytes.</returns>
    public byte[] ExportJpeg(DrawingSizeI outputSize, int quality = 90)
    {
        if (quality < 1 || quality > 100) { throw new ArgumentOutOfRangeException(nameof(quality)); }
        return EncodeJpeg(ExportPixels(outputSize, true), outputSize.Width, outputSize.Height, quality);
    }

    /// <summary>
    /// Renders the completed drawing to JPEG-encoded image bytes. JPEG has no alpha
    /// channel, so the background is always included and transparent areas render black
    /// unless an opaque <see cref="BackgroundFillColor"/> is set.
    /// </summary>
    /// <param name="outputSize">The pixel size of the image to produce.</param>
    /// <param name="quality">The JPEG quality, 1-100; defaults to 90.</param>
    /// <returns>The JPEG-encoded image bytes.</returns>
    public byte[] ExportJpeg(Size outputSize, int quality = 90)
        => ExportJpeg(GraphicsInterop.ToGraphics(outputSize), quality);

    /// <summary>
    /// Renders the completed drawing to a stream in PNG format.
    /// </summary>
    /// <param name="destination">The stream to write the PNG image to.</param>
    /// <param name="outputSize">The pixel size of the image to produce.</param>
    /// <param name="includeBackground">When <c>true</c> (the default), the background renders behind the layers.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="destination"/> is null.</exception>
    public void ExportPng(Stream destination, DrawingSizeI outputSize, bool includeBackground = true)
    {
        if (destination == null) { throw new ArgumentNullException(nameof(destination)); }
        byte[] bytes = ExportPng(outputSize, includeBackground);
        destination.Write(bytes, 0, bytes.Length);
    }

    /// <summary>
    /// Renders the completed drawing to a stream in PNG format.
    /// </summary>
    /// <param name="destination">The stream to write the PNG image to.</param>
    /// <param name="outputSize">The pixel size of the image to produce.</param>
    /// <param name="includeBackground">When <c>true</c> (the default), the background renders behind the layers.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="destination"/> is null.</exception>
    public void ExportPng(Stream destination, Size outputSize, bool includeBackground = true)
        => ExportPng(destination, GraphicsInterop.ToGraphics(outputSize), includeBackground);

    /// <summary>
    /// Renders the completed drawing - exactly as <c>ExportImage</c> would -
    /// and writes the frame into a caller buffer as plain 8-bit RGBA bytes: four bytes per
    /// pixel in R, G, B, A order, rows top to bottom with no padding (a stride of width x 4),
    /// with STRAIGHT (not premultiplied) alpha - the layout of a CodeBrix.Imaging
    /// <c>Image&lt;Rgba32&gt;</c>. The fast way to feed frames to a video encoder or a window
    /// texture: no PNG encode and decode per frame. Reuse one buffer for every frame.
    /// </summary>
    /// <param name="destination">The buffer to fill; at least width x height x 4 bytes (any extra bytes are left untouched).</param>
    /// <param name="outputSize">The pixel size of the frame to produce.</param>
    /// <param name="includeBackground">
    /// When <c>true</c> (the default), the background fill and image render behind the
    /// layers; when <c>false</c>, the layers render over transparency and the alpha bytes
    /// carry it.
    /// </param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension of <paramref name="outputSize"/> is less than 1.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="destination"/> is too small for the frame.</exception>
    public void ExportPixels(Span<byte> destination, Size outputSize, bool includeBackground = true)
    {
        ThrowIfDisposed();
        RenderPixels(destination, GraphicsInterop.ToGraphics(outputSize), includeBackground, null, null);
    }

    /// <summary>
    /// Writes the completed drawing into a caller buffer as plain, straight-alpha RGBA bytes
    /// - the <see cref="DrawingSizeI"/>-typed companion of <see cref="ExportPixels(Span{byte}, Size, bool)"/>.
    /// </summary>
    /// <param name="destination">The buffer to fill; at least width x height x 4 bytes.</param>
    /// <param name="outputSize">The pixel size of the frame to produce.</param>
    /// <param name="includeBackground">When <c>true</c> (the default), the background renders behind the layers.</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension of <paramref name="outputSize"/> is less than 1.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="destination"/> is too small for the frame.</exception>
    public void ExportPixels(Span<byte> destination, DrawingSizeI outputSize, bool includeBackground = true)
    {
        ThrowIfDisposed();
        RenderPixels(destination, outputSize, includeBackground, null, null);
    }

    /// <summary>
    /// Writes the completed drawing into a caller buffer as plain, straight-alpha RGBA bytes,
    /// with a safe-area mask drawn over the finished frame - for a preview still. Apart from
    /// the mask this is exactly <see cref="ExportPixels(Span{byte}, Size, bool)"/>.
    /// </summary>
    /// <param name="destination">The buffer to fill; at least width x height x 4 bytes.</param>
    /// <param name="outputSize">The pixel size of the frame to produce.</param>
    /// <param name="includeBackground">When <c>true</c>, the background renders behind the layers.</param>
    /// <param name="safeAreaOverlay">The safe-area mask to draw over the frame; or <c>null</c> for none.</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension of <paramref name="outputSize"/> is less than 1.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="destination"/> is too small for the frame.</exception>
    public void ExportPixels(Span<byte> destination, Size outputSize, bool includeBackground, SafeAreaOverlay safeAreaOverlay)
    {
        ThrowIfDisposed();
        RenderPixels(destination, GraphicsInterop.ToGraphics(outputSize), includeBackground, safeAreaOverlay, null);
    }

    /// <summary>
    /// Renders the completed drawing to a new array of plain, straight-alpha RGBA bytes
    /// (width x height x 4, laid out as described on <see cref="ExportPixels(Span{byte}, Size, bool)"/>).
    /// </summary>
    /// <param name="outputSize">The pixel size of the frame to produce.</param>
    /// <param name="includeBackground">When <c>true</c> (the default), the background renders behind the layers.</param>
    /// <returns>The frame's RGBA bytes.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension of <paramref name="outputSize"/> is less than 1.</exception>
    public byte[] ExportPixels(Size outputSize, bool includeBackground = true)
    {
        if (outputSize.Width < 1 || outputSize.Height < 1) { throw new ArgumentOutOfRangeException(nameof(outputSize)); }
        var pixels = new byte[(long)outputSize.Width * outputSize.Height * 4];
        ExportPixels(pixels, outputSize, includeBackground);
        return pixels;
    }

    /// <summary>
    /// Renders the completed drawing to a new array of plain, straight-alpha RGBA bytes - the
    /// <see cref="DrawingSizeI"/>-typed companion of <see cref="ExportPixels(Size, bool)"/>.
    /// </summary>
    /// <param name="outputSize">The pixel size of the frame to produce.</param>
    /// <param name="includeBackground">When <c>true</c> (the default), the background renders behind the layers.</param>
    /// <returns>The frame's RGBA bytes.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension of <paramref name="outputSize"/> is less than 1.</exception>
    public byte[] ExportPixels(DrawingSizeI outputSize, bool includeBackground = true)
        => ExportPixels(GraphicsInterop.ToImaging(outputSize), includeBackground);

    /// <summary>
    /// Renders the completed drawing at the <see cref="DefaultExportSize"/> to a new array of
    /// plain, straight-alpha RGBA bytes.
    /// </summary>
    /// <param name="includeBackground">When <c>true</c> (the default), the background renders behind the layers.</param>
    /// <returns>The frame's RGBA bytes (DefaultExportSize width x height x 4).</returns>
    public byte[] ExportPixels(bool includeBackground = true) => ExportPixels(DefaultExportSize, includeBackground);

    /// <summary>
    /// Renders the completed drawing to PNG-encoded bytes with a safe-area mask drawn over
    /// the finished frame. Apart from the mask this is exactly <see cref="ExportPng(Size, bool)"/>.
    /// </summary>
    /// <param name="outputSize">The pixel size of the image to produce.</param>
    /// <param name="includeBackground">When <c>true</c>, the background renders behind the layers.</param>
    /// <param name="safeAreaOverlay">The safe-area mask to draw over the frame; or <c>null</c> for none.</param>
    /// <returns>The PNG-encoded image bytes.</returns>
    public byte[] ExportPng(Size outputSize, bool includeBackground, SafeAreaOverlay safeAreaOverlay)
    {
        return ExportPng(outputSize, includeBackground, safeAreaOverlay, null);
    }

    /// <summary>
    /// Writes the completed drawing into a caller buffer as plain, straight-alpha RGBA bytes,
    /// with preview overlays drawn over the finished frame - a safe-area mask, a debugging
    /// read-out, or both (either may be <c>null</c>). Apart from the overlays this is exactly
    /// <see cref="ExportPixels(Span{byte}, Size, bool)"/>.
    /// </summary>
    /// <param name="destination">The buffer to fill; at least width x height x 4 bytes.</param>
    /// <param name="outputSize">The pixel size of the frame to produce.</param>
    /// <param name="includeBackground">When <c>true</c>, the background renders behind the layers.</param>
    /// <param name="safeAreaOverlay">The safe-area mask to draw; or <c>null</c> for none.</param>
    /// <param name="debugOverlay">The debugging read-out to draw on top; or <c>null</c> for none.</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension of <paramref name="outputSize"/> is less than 1.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="destination"/> is too small for the frame.</exception>
    public void ExportPixels(Span<byte> destination, Size outputSize, bool includeBackground,
        SafeAreaOverlay safeAreaOverlay, DebugOverlay debugOverlay)
    {
        ThrowIfDisposed();
        RenderPixels(destination, GraphicsInterop.ToGraphics(outputSize), includeBackground, safeAreaOverlay, debugOverlay);
    }

    /// <summary>
    /// Renders the completed drawing to PNG-encoded bytes with preview overlays drawn over the
    /// finished frame - a safe-area mask, a debugging read-out, or both (either may be
    /// <c>null</c>). Apart from the overlays this is exactly <see cref="ExportPng(Size, bool)"/>.
    /// </summary>
    /// <param name="outputSize">The pixel size of the image to produce.</param>
    /// <param name="includeBackground">When <c>true</c>, the background renders behind the layers.</param>
    /// <param name="safeAreaOverlay">The safe-area mask to draw; or <c>null</c> for none.</param>
    /// <param name="debugOverlay">The debugging read-out to draw on top; or <c>null</c> for none.</param>
    /// <returns>The PNG-encoded image bytes.</returns>
    public byte[] ExportPng(Size outputSize, bool includeBackground, SafeAreaOverlay safeAreaOverlay, DebugOverlay debugOverlay)
    {
        if (outputSize.Width < 1 || outputSize.Height < 1) { throw new ArgumentOutOfRangeException(nameof(outputSize)); }
        var pixels = new byte[(long)outputSize.Width * outputSize.Height * 4];
        ExportPixels(pixels, outputSize, includeBackground, safeAreaOverlay, debugOverlay);
        return EncodePng(pixels, outputSize.Width, outputSize.Height);
    }

    /// <summary>
    /// Exports a MASK of everything drawn: one value 0..1 per pixel, rows top first (width x height values) - how
    /// much the layers cover each pixel (<see cref="MaskMeaning.Coverage"/>). Rendered natively and read back (it
    /// waits for the GPU; for tests and saving, not for every frame). (The source library returned a
    /// <c>DrawingPlane</c>, a CPU picture type the VR contract does not carry.)
    /// </summary>
    /// <param name="outputSize">The pixel size of the mask.</param>
    /// <returns>The values.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension is less than 1.</exception>
    public float[] ExportMask(Size outputSize) => ExportMask(outputSize, MaskMeaning.Coverage);

    /// <summary>Exports a coverage mask of everything drawn at <see cref="DefaultExportSize"/>.</summary>
    /// <returns>The values.</returns>
    public float[] ExportMask() => ExportMask(DefaultExportSize);

    /// <summary>Exports a mask of everything drawn with a meaning (see <see cref="MaskMeaning"/>).</summary>
    /// <param name="outputSize">The pixel size of the mask.</param>
    /// <param name="meaning">What a value means.</param>
    /// <returns>The values, rows top first.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension is less than 1 or the meaning is unknown.</exception>
    public float[] ExportMask(Size outputSize, MaskMeaning meaning)
    {
        ThrowIfDisposed();
        CheckMask(outputSize, meaning);
        return DrawingNative.Current.RenderMask(this, null, outputSize, meaning);
    }

    /// <summary>Exports a mask of everything drawn at <see cref="DefaultExportSize"/> with a meaning.</summary>
    /// <param name="meaning">What a value means.</param>
    /// <returns>The values.</returns>
    public float[] ExportMask(MaskMeaning meaning) => ExportMask(DefaultExportSize, meaning);

    /// <summary>Exports a coverage mask of one layer.</summary>
    /// <param name="layer">The layer (of this session).</param>
    /// <param name="outputSize">The pixel size of the mask.</param>
    /// <returns>The values.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="layer"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the layer is not this session's.</exception>
    public float[] ExportMask(DrawingLayer layer, Size outputSize) => ExportMask(layer, outputSize, MaskMeaning.Coverage);

    /// <summary>Exports a coverage mask of one layer at <see cref="DefaultExportSize"/>.</summary>
    /// <param name="layer">The layer.</param>
    /// <returns>The values.</returns>
    public float[] ExportMask(DrawingLayer layer) => ExportMask(layer, DefaultExportSize);

    /// <summary>Exports a mask of one layer with a meaning.</summary>
    /// <param name="layer">The layer (of this session).</param>
    /// <param name="outputSize">The pixel size of the mask.</param>
    /// <param name="meaning">What a value means.</param>
    /// <returns>The values.</returns>
    public float[] ExportMask(DrawingLayer layer, Size outputSize, MaskMeaning meaning)
    {
        ThrowIfDisposed();
        CheckOwnLayer(layer);
        CheckMask(outputSize, meaning);
        return DrawingNative.Current.RenderMask(this, layer, outputSize, meaning);
    }

    /// <summary>Exports a mask of one layer at <see cref="DefaultExportSize"/> with a meaning.</summary>
    /// <param name="layer">The layer.</param>
    /// <param name="meaning">What a value means.</param>
    /// <returns>The values.</returns>
    public float[] ExportMask(DrawingLayer layer, MaskMeaning meaning) => ExportMask(layer, DefaultExportSize, meaning);

    private static void CheckMask(Size outputSize, MaskMeaning meaning)
    {
        if (outputSize.Width < 1 || outputSize.Height < 1) { throw new ArgumentOutOfRangeException(nameof(outputSize)); }
        if (!Enum.IsDefined(meaning)) { throw new ArgumentOutOfRangeException(nameof(meaning)); }
    }

    /// <summary>
    /// Exports the OWNERSHIP MAP of everything drawn: for each pixel, which element owns it -
    /// the last element in painting order whose area covers the pixel's centre, under the
    /// hard-edged rule of <see cref="MaskMeaning.HardEdged"/> (identical in both packages).
    /// Elements are numbered across the layers, bottom layer first, each layer's elements in
    /// order (see <see cref="DrawingOwnershipMap"/>); pixels nothing covers hold
    /// <see cref="DrawingOwnershipMap.Nobody"/>. The drawing occupies its centered aspect-fit
    /// rectangle, as in every export, and elements count as they stand at <see cref="Time"/>.
    /// </summary>
    /// <param name="outputSize">The pixel size of the map.</param>
    /// <returns>A new map.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension of <paramref name="outputSize"/> is less than 1.</exception>
    public DrawingOwnershipMap ExportOwnershipMap(Size outputSize)
    {
        ThrowIfDisposed();
        return DrawingNative.Current.CreateOwnershipMap(this, null, outputSize);
    }

    /// <summary>
    /// Exports the ownership map of everything drawn at the <see cref="DefaultExportSize"/> (see
    /// <see cref="ExportOwnershipMap(Size)"/>).
    /// </summary>
    /// <returns>A new map.</returns>
    public DrawingOwnershipMap ExportOwnershipMap() => ExportOwnershipMap(DefaultExportSize);

    /// <summary>
    /// Exports the ownership map of ONE layer's elements (numbered in that layer's order; see
    /// <see cref="ExportOwnershipMap(Size)"/>).
    /// </summary>
    /// <param name="layer">One of this session's layers.</param>
    /// <param name="outputSize">The pixel size of the map.</param>
    /// <returns>A new map.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="layer"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="layer"/> is not one of this session's layers.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when either dimension of <paramref name="outputSize"/> is less than 1.</exception>
    public DrawingOwnershipMap ExportOwnershipMap(DrawingLayer layer, Size outputSize)
    {
        ThrowIfDisposed();
        CheckOwnLayer(layer);
        return DrawingNative.Current.CreateOwnershipMap(this, layer, outputSize);
    }

    /// <summary>
    /// Exports the ownership map of one layer's elements at the <see cref="DefaultExportSize"/>
    /// (see <see cref="ExportOwnershipMap(DrawingLayer, Size)"/>).
    /// </summary>
    /// <param name="layer">One of this session's layers.</param>
    /// <returns>A new map.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="layer"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="layer"/> is not one of this session's layers.</exception>
    public DrawingOwnershipMap ExportOwnershipMap(DrawingLayer layer) => ExportOwnershipMap(layer, DefaultExportSize);

    private void CheckOwnLayer(DrawingLayer layer)
    {
        if (layer == null) { throw new ArgumentNullException(nameof(layer)); }
        bool owned;
        lock (_layersLocker) { owned = _layers.Contains(layer); }
        if (!owned) { throw new ArgumentException("The layer does not belong to this session.", nameof(layer)); }
    }

    #endregion

    #region Safe areas

    //The layer's view as a matrix, for measuring: its transform, then the camera as the layer feels it (the
    //  identity when it has neither)
    private Matrix3x2 GetLayerViewMatrix(DrawingLayer layer)
    {
        DrawingCamera camera = _state.Camera;
        DrawingSizeI calibration = CalibrationSizeValue;
        bool hasCamera = camera != null && camera.TryGetEffective(calibration.Width, calibration.Height,
            layer.Parallax, out _, out _, out _, out _);
        DrawingTransform transform = layer.Transform;
        if (!hasCamera && transform.IsIdentity) { return Matrix3x2.Identity; }
        Matrix3x2 cameraMatrix = hasCamera ? camera.GetMatrix(CalibrationSize, layer.Parallax) : Matrix3x2.Identity;
        return transform.ToMatrix() * cameraMatrix;
    }

    /// <summary>
    /// Checks the marked elements against a safe-area guide for a frame of the
    /// <see cref="DefaultExportSize"/>; see <see cref="CheckSafeArea(SafeAreaGuide, Size, SafeAreaCheckOptions)"/>.
    /// </summary>
    /// <param name="guide">The guide to check against.</param>
    /// <param name="options">Optional settings (duration, which elements); or <c>null</c> for the defaults.</param>
    /// <returns>The findings; empty when every checked element is clear.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="guide"/> is null.</exception>
    public IReadOnlyList<SafeAreaFinding> CheckSafeArea(SafeAreaGuide guide, SafeAreaCheckOptions options = null)
        => CheckSafeArea(guide, DefaultExportSize, options);

    /// <summary>
    /// Checks the elements that matter against a safe-area guide, for frames of the given
    /// size: every element whose own <see cref="DrawingElement.IsSafeAreaChecked"/> flag is
    /// set, or that sits on a layer whose <see cref="DrawingLayer.IsSafeAreaChecked"/> flag
    /// is set (or every element, with <see cref="SafeAreaCheckOptions.CheckAllElements"/>),
    /// is measured by its bounds and compared with each unsafe zone the guide lays out on
    /// the frame. The frame is the whole exported image; the drawing occupies its centered
    /// aspect-fit rectangle, exactly as in an export. Purely advisory: the check never
    /// changes the drawing and never throws because of what it finds. Elements whose
    /// bounds are unknown (custom shapes that do not override
    /// <see cref="DrawingShape.GetBounds"/>) are skipped silently unless
    /// <see cref="SafeAreaCheckOptions.ReportUncheckedElements"/> asks for them to be listed.
    /// <para>
    /// "NOW" IS <see cref="Time"/>: the check looks at the session as it stands at its current
    /// Time - that one moment decides which time-keyed elements exist, where animated and
    /// transformed elements are, and which of the guide's time rules apply. To check another
    /// moment, set <see cref="Time"/> first.
    /// </para>
    /// </summary>
    /// <param name="guide">The guide to check against (a preset from <see cref="SafeAreaGuides"/>, a custom guide, or a combination).</param>
    /// <param name="frameSize">The pixel size of the frames the drawing will be exported at.</param>
    /// <param name="options">Optional settings (duration, which elements); or <c>null</c> for the defaults.</param>
    /// <returns>
    /// The findings, in layer order then element order - one per element per zone it
    /// reaches into; empty when every checked element is clear.
    /// </returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="guide"/> is null.</exception>
    public IReadOnlyList<SafeAreaFinding> CheckSafeArea(SafeAreaGuide guide, Size frameSize, SafeAreaCheckOptions options = null)
    {
        if (guide == null) { throw new ArgumentNullException(nameof(guide)); }
        ThrowIfDisposed();
        options ??= new SafeAreaCheckOptions();

        var findings = new List<SafeAreaFinding>();
        if (frameSize.Width < 1 || frameSize.Height < 1) { return findings; }

        double time = _state.Time;
        IReadOnlyList<SafeAreaZone> zones = guide.GetUnsafeZones(
            new SizeF(frameSize.Width, frameSize.Height), time, options.Duration);
        Size calibration = CalibrationSize;
        RectangleF drawingRect = CanvasCalibration.GetDrawingRect(frameSize, calibration);
        float scale = drawingRect.Width / calibration.Width;
        if (!(scale > 0f)) { return findings; }

        foreach (DrawingLayer layer in Layers)
        {
            if (!layer.IsVisibleAt(time)) { continue; }
            Matrix3x2 view = GetLayerViewMatrix(layer);
            DrawingElement[] elements = layer.GetElements();
            for (int i = 0; i < elements.Length; i++)
            {
                DrawingElement element = elements[i];
                if (!options.CheckAllElements && !layer.IsSafeAreaChecked && !element.IsSafeAreaChecked) { continue; }
                if (element.IsDynamic && !element.IsVisibleAt(time)) { continue; }

                RectangleF? bounds = GetElementBounds(element, time, view);
                if (!bounds.HasValue)
                {
                    if (options.ReportUncheckedElements)
                    {
                        findings.Add(new SafeAreaFinding(SafeAreaFindingKind.CouldNotCheck, layer, element, i, null, null, null));
                    }
                    continue;
                }

                RectangleF b = bounds.Value;
                var frameBounds = new RectangleF(
                    drawingRect.X + (b.X * scale), drawingRect.Y + (b.Y * scale), b.Width * scale, b.Height * scale);
                foreach (SafeAreaZone zone in zones)
                {
                    RectangleF overlap = RectangleF.Intersect(frameBounds, zone.Bounds);
                    if (overlap.Width <= 0f || overlap.Height <= 0f) { continue; }

                    var calibratedOverlap = new RectangleF(
                        (overlap.X - drawingRect.X) / scale, (overlap.Y - drawingRect.Y) / scale,
                        overlap.Width / scale, overlap.Height / scale);
                    findings.Add(new SafeAreaFinding(SafeAreaFindingKind.Overlap, layer, element, i, zone, calibratedOverlap, overlap));
                }
            }
        }
        return findings;
    }

    //An element's bounds as the frame sees them: its own bounds (for a group, of the children
    //  that exist at the time), through its own transform, then through its layer's view
    //  (the layer transform and the camera); plain elements on plain layers are untouched
    private static RectangleF? GetElementBounds(DrawingElement element, double time, Matrix3x2 view)
    {
        try
        {
            RectangleF? bounds;
            if (element is DrawingGroup group)
            {
                bounds = group.GetBoundsAt(time);
                if (bounds.HasValue && !group.Transform.IsIdentity) { bounds = group.Transform.TransformBounds(bounds.Value); }
            }
            else
            {
                bounds = element.GetTransformedBounds();
            }
            if (bounds.HasValue && !view.IsIdentity) { bounds = DrawingTransform.TransformBounds(bounds.Value, view); }
            if (bounds.HasValue)
            {
                RectangleF b = bounds.Value;
                if (!Single.IsFinite(b.X) || !Single.IsFinite(b.Y) || !Single.IsFinite(b.Width) || !Single.IsFinite(b.Height)
                    || b.Width < 0f || b.Height < 0f)
                {
                    return null;
                }
            }
            return bounds;
        }
        catch (Exception e) when (e is not OutOfMemoryException)
        {
            //A custom shape whose bounds cannot be computed counts as "unknown", never as a failure
            return null;
        }
    }

    #endregion

    #region Clearing and undo

    /// <summary>
    /// Removes all strokes from every layer and discards any in-progress stroke. Layers
    /// themselves (and the active-layer selection) are kept.
    /// </summary>
    public void Clear()
    {
        ThrowIfDisposed();

        _activeStroke = null;
        _activeStrokeLayer = null;
        _activeStrokeTimer = null;

        lock (_layersLocker)
        {
            foreach (DrawingLayer layer in _layers)
            {
                layer.Clear();
            }
            _strokeOrder.Clear();
        }

        RaiseDrawingChanged();
        RaiseRedrawRequested();
    }

    /// <summary>
    /// Removes the most recently committed element (stroke or shape), regardless of which
    /// layer it was committed to.
    /// </summary>
    /// <returns><c>true</c> when an element was removed.</returns>
    public bool UndoLastStroke()
    {
        ThrowIfDisposed();

        var removed = false;
        lock (_layersLocker)
        {
            while (_strokeOrder.Count > 0 && !removed)
            {
                DrawingLayer layer = _strokeOrder[_strokeOrder.Count - 1];
                _strokeOrder.RemoveAt(_strokeOrder.Count - 1);
                removed = layer.RemoveLastElement();
            }
        }

        if (removed)
        {
            RaiseDrawingChanged();
            RaiseRedrawRequested();
        }
        return removed;
    }

    #endregion

    //Rebuilds animated shapes for a time - on a layer, inside groups, and inside what an
    //  animated shape built - skipping plain elements without looking inside them
    private static void UpdateAnimatedShapes(DrawingElement element, double seconds, int depth)
    {
        if (!element.IsDynamic) { return; }
        if (depth > 64)
        {
            throw new InvalidOperationException("Groups and animated shapes are nested too deeply (does one contain itself?).");
        }

        if (element is AnimatedShape animated)
        {
            animated.Update(seconds);
            DrawingShape current = animated.Current;
            if (current != null) { UpdateAnimatedShapes(current, seconds, depth + 1); }
        }
        else if (element is DrawingGroup group)
        {
            foreach (DrawingElement child in group.GetChildren())
            {
                UpdateAnimatedShapes(child, seconds, depth + 1);
            }
        }
        else
        {
            element.OnSessionTime(seconds);
        }
    }

    private void RaiseRedrawRequested() => RedrawRequested?.Invoke(this, EventArgs.Empty);

    private void RaiseDrawingChanged() => DrawingChanged?.Invoke(this, EventArgs.Empty);

    private void DisposeOwnedBackground()
    {
        if (_ownedBackgroundImage != null)
        {
            if (ReferenceEquals(_state.BackgroundImage, _ownedBackgroundImage))
            {
                _state.BackgroundImage = null;
            }
            _ownedBackgroundImage.Dispose();
            _ownedBackgroundImage = null;
        }
    }

    private void ThrowIfDisposed()
    {
        if (IsDisposed) { throw new ObjectDisposedException(nameof(DrawingSession)); }
    }

    #region Reports

    /// <summary>
    /// Takes the reports made since the last call: problems the session noticed that did not stop
    /// it drawing - text drawn or laid out with characters its font does not have
    /// (<see cref="SessionReportKind.MissingCharacters"/>, reported by
    /// <see cref="LayoutText(string, float, string, TextLayoutOptions)"/>, the
    /// <see cref="DrawText(string, float, float, float, Color?, TextAlign, float, string)"/> overloads,
    /// <see cref="DrawTextBlock"/> and <see cref="DrawShape(DrawingShape)"/> of a text shape or
    /// block) - and the application's own (<see cref="AddReport"/>). Each distinct report (same
    /// kind, same message) is made ONCE in the session's life, however often its cause recurs.
    /// Take them after building or drawing and show or log them. Thread-safe.
    /// </summary>
    /// <returns>The reports, oldest first; empty when there are none.</returns>
    public IReadOnlyList<SessionReport> TakeReports()
    {
        if (ReportsDocumentWarnings) { ReportDocumentWarnings(); }
        lock (_reportsLocker)
        {
            SessionReport[] reports = _pendingReports.ToArray();
            _pendingReports.Clear();
            return reports;
        }
    }

    /// <summary>
    /// Adds a message of the application's own to the session's reports (kind
    /// <see cref="SessionReportKind.Application"/>), taken by <see cref="TakeReports"/> with the
    /// session's own; like them, a message already reported in the session's life is not
    /// reported again.
    /// </summary>
    /// <param name="message">The message.</param>
    /// <exception cref="ArgumentException">Thrown when <paramref name="message"/> is null or white space.</exception>
    public void AddReport(string message) => Report(new SessionReport(SessionReportKind.Application, message));

    /// <summary>
    /// Puts the warnings of every loaded document the session draws (an SVG element, a Lottie
    /// animation) into its reports (<see cref="TakeReports"/>): one
    /// <see cref="SessionReportKind.DocumentWarning"/> per warning, prefixed <c>"SVG document: "</c>
    /// or <c>"Lottie document: "</c>, each once in the session's life. The documents are
    /// looked at when the reports are taken, so warnings a document raises while it is drawn (a
    /// filter it cannot evaluate) are reported after the frame that drew it. Default <c>false</c>:
    /// read a document's own warning list yourself.
    /// </summary>
    public bool ReportsDocumentWarnings { get; set; }

    private void ReportDocumentWarnings()
    {
        foreach (DrawingLayer layer in Layers)
        {
            foreach (DrawingElement element in layer.GetElements()) { ReportDocumentWarnings(element); }
        }
    }

    private void ReportDocumentWarnings(DrawingElement element)
    {
        switch (element)
        {
            case DrawingGroup group:
                foreach (DrawingElement child in group.GetChildren()) { ReportDocumentWarnings(child); }
                break;
            case DrawingShape shape when shape.GetDocumentReports() is IReadOnlyList<string> lines:
                foreach (string line in lines) { Report(new SessionReport(SessionReportKind.DocumentWarning, line)); }
                break;
        }
    }

    //Records a report unless the same one was made before in this session's life
    //Missing characters (the source library's reports, answered by the native text engine - the engine that draws):
    //  a text shape when it is drawn, a laid-out block when it is laid out, a caption cue when it first shows
    private void ReportMissingCharacters(DrawingShape shape)
    {
        if (shape is TextShape text && Fonts.Count > 0 && text.HasMissingCharacters)
        {
            Report(new SessionReport(SessionReportKind.MissingCharacters,
                DescribeMissing(text.Text, text.MissingCharacters, "the font \"" + text.FamilyName + "\"")));
        }
        else if (shape is TextBlockShape block)
        {
            ReportMissingCharacters(block.Layout);
        }
    }

    private void ReportMissingCharacters(TextLayoutResult layout)
    {
        if (layout == null || !layout.HasMissingCharacters) { return; }
        Report(new SessionReport(SessionReportKind.MissingCharacters, DescribeMissing(layout.Text, layout.MissingCharacters, "its font")));
    }

    private void ReportCaptionCues(DrawingElement element, double seconds)
    {
        if (element is not AnimatedShape { Captions: { } captions } || Fonts.Count == 0) { return; }
        foreach (CaptionCue cue in captions.Track.GetActiveCues(seconds))
        {
            string family = cue.Style?.FamilyName ?? captions.Style?.FamilyName;
            IReadOnlyList<MissingCharacter> missing = Fonts.GetMissingCharacters(cue.Text, family);
            if (missing.Count > 0)
            {
                Report(new SessionReport(SessionReportKind.MissingCharacters, DescribeMissing(cue.Text, missing, "its font")));
            }
        }
    }

    //"The text "..." uses characters the font "X" does not have: U+65E5 '日'. ..." - each distinct
    //  character once, at most eight named (the source library's wording)
    private static string DescribeMissing(string text, IReadOnlyList<MissingCharacter> missing, string fontDescription)
    {
        var distinct = new List<Rune>();
        foreach (MissingCharacter m in missing)
        {
            if (!distinct.Contains(m.Character)) { distinct.Add(m.Character); }
        }
        var names = new List<string>();
        for (int i = 0; i < distinct.Count && i < 8; i++)
        {
            names.Add("U+" + distinct[i].Value.ToString("X4", CultureInfo.InvariantCulture) + " '" + distinct[i] + "'");
        }
        string list = String.Join(", ", names) + (distinct.Count > 8 ? ", and " + (distinct.Count - 8) + " more" : String.Empty);
        string shown = text.Length > 40 ? text.Substring(0, 40) + "..." : text;
        return $"The text \"{shown}\" uses characters {fontDescription} does not have: {list}. They are drawn by the text's missing-character mode "
            + "(the font's own .notdef glyph unless another mode was chosen); register a font that has them, or draw with MissingCharacterMode.ShowTofu to see where they are.";
    }

    internal void Report(SessionReport report)
    {
        lock (_reportsLocker)
        {
            if (_seenReports.Add(report)) { _pendingReports.Add(report); }
        }
    }

    //Reports the missing characters of every text block in a caption shape, and returns it

    //"The text "..." uses characters the font "X" does not have: U+65E5 '日'. ..." - each distinct
    //  character once, at most eight named

    #endregion

    /// <inheritdoc />
    public void Dispose()
    {
        if (IsDisposed) { return; }
        IsDisposed = true;

        RedrawRequested = null;
        DrawingChanged = null;

        _activeStroke = null;
        _activeStrokeLayer = null;
        _activeStrokeTimer = null;

        DisposeOwnedBackground();
    }
}
