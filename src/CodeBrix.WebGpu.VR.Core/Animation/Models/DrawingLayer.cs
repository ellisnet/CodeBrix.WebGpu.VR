using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Effects;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Water;

namespace CodeBrix.WebGpu.VR.Animation.Models;

/// <summary>
/// A named collection of drawing elements - freehand <see cref="Stroke"/> values and
/// geometric <see cref="DrawingShape"/> values - that are rendered together in the layer's
/// color (unless a shape carries its own). Layers are composited independently, so
/// overlapping elements within one layer never darken each other when the layer is
/// rendered translucently (the "highlighter" effect).
/// </summary>
public sealed class DrawingLayer
{
    private readonly List<DrawingElement> _elements = new List<DrawingElement>();
    private readonly object _elementsLocker = new object();

    private DrawingColor _color;
    private float _opacity = 1f;
    private DrawingTransform _transform = DrawingTransform.Identity;
    private float _parallax = 1f;
    private double? _startTime;
    private double? _endTime;
    private SessionBlendMode _blendMode = SessionBlendMode.Normal;

    /// <summary>
    /// The display name of the layer (for example <c>"Pain"</c>). Layer names are treated
    /// as case-sensitive identifiers and never change after the layer is created.
    /// </summary>
    public string Name { get; }

    /// <summary>
    /// The color that the layer's elements are drawn with (except shapes that carry their
    /// own color). Changing the color causes the layer to be fully re-rendered on the
    /// next draw.
    /// </summary>
    public Color Color
    {
        get => GraphicsInterop.ToImaging(_color);
        set => SetColor(GraphicsInterop.ToGraphics(value));
    }

    /// <summary>
    /// Sets <see cref="Color"/> from a <see cref="DrawingColor"/>, for callers working
    /// in the rendering backend's value types.
    /// </summary>
    /// <param name="color">The color that the layer's elements are drawn with.</param>
    public void SetColor(DrawingColor color)
    {
        if (_color != color)
        {
            _color = color;
            BumpResetVersion();
        }
    }

    //The name-neutral accessor that this library's own rendering code reads, so the public
    //  accessor below can carry a different name in each package without an #if at any call site
    internal DrawingColor ColorValue => _color;

    /// <summary>Gets <see cref="Color"/> as a <see cref="DrawingColor"/>.</summary>
    /// <returns>The layer color as a backend color.</returns>
    public DrawingColor GetColorAsDrawing() => _color;

    /// <summary>
    /// A multiplier, 0..1, on the alpha this layer is composited with: the layer is drawn at
    /// the renderer's <c>LayerOpacity</c> multiplied by this value (and by the session's
    /// whole-drawing <c>Opacity</c>). The default of 1 composites exactly as before; animate
    /// it to fade one layer in or out. Changing it never re-rasterizes the layer's elements.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to NaN or a value outside 0..1.</exception>
    public float Opacity
    {
        get => _opacity;
        set
        {
            if (Single.IsNaN(value) || value < 0f || value > 1f) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _opacity = value;
        }
    }

    /// <summary>
    /// Whether the layer is shown; <c>true</c> by default (exactly today's behaviour). A hidden
    /// layer is SKIPPED: the live render neither updates its cache nor composites it (it costs
    /// nothing while hidden, unlike a layer at <see cref="Opacity"/> 0, whose cache is still kept
    /// up to date), and exports, plane-image exports, masks of every meaning, ownership maps and
    /// safe-area checks leave it out as if it were not in the session. Its elements, animations
    /// and cache are kept (its bindings and animated shapes still follow the session's time, so it
    /// is up to date the moment it shows), and showing it again costs at most one redraw of this
    /// layer. A hidden
    /// layer still works as another layer's matte (<c>DrawingMask.FromLayer</c>, which never used
    /// the matte layer's own opacity either). Animate it as a step value with a
    /// <c>BoolTrack</c> bound to <see cref="AnimatedProperty.IsVisible"/>.
    /// </summary>
    public bool IsVisible { get; set; } = true;

    /// <summary>
    /// When the layer starts to be shown, in seconds of the session's
    /// <see cref="CodeBrix.WebGpu.VR.Animation.DrawingSession.Time"/>; or <c>null</c> (the default) for
    /// "from the beginning" - an element's <see cref="DrawingElement.StartTime"/> for a whole
    /// layer. Outside its time window the layer is treated exactly as a hidden layer (see
    /// <see cref="IsVisible"/>): skipped by the live render, exports, masks, ownership maps and
    /// safe-area checks, while its elements' own time windows still apply inside it. A layer used
    /// as a matte (<c>DrawingMask.FromLayer</c>) ignores its window, as it ignores its visibility.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to NaN.</exception>
    public double? StartTime
    {
        get => _startTime;
        set
        {
            if (value.HasValue && Double.IsNaN(value.Value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _startTime = value;
        }
    }

    /// <summary>
    /// When the layer stops being shown (exclusive), in seconds of the session's time; or
    /// <c>null</c> (the default) for "until the end". The layer is shown while
    /// <c>StartTime &lt;= time &lt; EndTime</c> and <see cref="IsVisible"/> is <c>true</c>.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to NaN.</exception>
    public double? EndTime
    {
        get => _endTime;
        set
        {
            if (value.HasValue && Double.IsNaN(value.Value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _endTime = value;
        }
    }

    /// <summary>
    /// Indicates whether the layer is drawn at a moment: it is <see cref="IsVisible"/>, and the
    /// moment is at or after <see cref="StartTime"/> (when set) and before <see cref="EndTime"/>
    /// (when set). Without a time window this is exactly <see cref="IsVisible"/>.
    /// </summary>
    /// <param name="seconds">The moment, seconds of session time.</param>
    /// <returns><c>true</c> when the layer is drawn then.</returns>
    public bool IsVisibleAt(double seconds)
        => IsVisible && (!_startTime.HasValue || seconds >= _startTime.Value) && (!_endTime.HasValue || seconds < _endTime.Value);

    /// <summary>
    /// How the layer combines with the layers below it (and, when the session is not faded, the
    /// background); <see cref="SessionBlendMode.Normal"/> (the default) composites it exactly as
    /// before. The layer's own content - its elements, then its <see cref="Mask"/>, then its
    /// <see cref="Effects"/> - is finished first, and the finished layer is then put down in this
    /// mode at its opacity (<c>LayerOpacity</c> x <see cref="Opacity"/>). When the session's
    /// <c>Opacity</c> is below 1 the layers are composited inside one faded group, so a blended
    /// layer then mixes with the layers below it but not with the background. A layer used as a
    /// matte ignores its blend mode. Changing it never re-rasterizes the layer's elements.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to a value that is not defined.</exception>
    public SessionBlendMode BlendMode
    {
        get => _blendMode;
        set
        {
            if (!Enum.IsDefined(value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _blendMode = value;
        }
    }

    /// <summary>
    /// Where the whole layer is drawn: every element on it moved, rotated and scaled about an
    /// anchor, in calibrated drawing units - applied while drawing (not by resampling a
    /// picture), so the result is as sharp as untransformed content. The identity (the
    /// default) draws the layer exactly as before; setting <c>null</c> restores it. A change
    /// redraws this layer's cache on the next render.
    /// </summary>
    public DrawingTransform Transform
    {
        get => _transform;
        set => _transform = value ?? DrawingTransform.Identity;
    }

    /// <summary>
    /// How much the session's camera moves this layer: 1 (the default) moves it fully with the
    /// scene, 0 fixes it to the frame (a title or HUD the camera never touches), values between
    /// give the depth effect of a distant background, values above 1 a near foreground. The
    /// camera's pan and rotation are multiplied by it and its zoom raised to its power.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to a value that is not finite.</exception>
    public float Parallax
    {
        get => _parallax;
        set
        {
            if (!Single.IsFinite(value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _parallax = value;
        }
    }

    /// <summary>
    /// What part of the layer's content is shown - only inside or outside a path, only where
    /// another layer's elements are, or scaled by a pixel plane (see <see cref="DrawingMask"/>);
    /// or <c>null</c> (the default) for all of it. The mask is in the layer's element coordinates
    /// and is applied to the layer's whole content once, before its <see cref="Effects"/> and its
    /// opacity. A layer with a mask or effects is redrawn whole whenever anything on it (or in its
    /// mask) changes, instead of incrementally. Changing it takes effect on the next render.
    /// </summary>
    public DrawingMask Mask { get; set; }

    /// <summary>
    /// Pixel effects - blur, glow and drop shadow - applied to the layer's whole content (after
    /// its <see cref="Mask"/>), computed in shared managed code (see <see cref="DrawingEffects"/>);
    /// or <c>null</c> (the default) for none. Changing it takes effect on the next render.
    /// </summary>
    public DrawingEffects Effects { get; set; }

    /// <summary>
    /// Whole-frame operations - a tone curve, a gamma, a vignette and a bloom - applied to
    /// everything the layer draws, with the pixel planes' formulas (see
    /// <see cref="DrawingFrameOperations"/>); or <c>null</c> (the default) for none. They are
    /// applied where the <see cref="Mask"/> and <see cref="Effects"/> are, after the effects'
    /// blur and before the glow and shadow are put under the content; like them they make the
    /// layer redraw whole when anything on it changes. Changing it takes effect on the next render.
    /// </summary>
    public DrawingFrameOperations FrameOperations { get; set; }

    //True when the layer has frame operations that change something
    internal bool HasFrameOperations => FrameOperations != null && !FrameOperations.IsEmpty;

    private SurfaceFinish _surfaceFinish;
    private WaterRefraction _refraction;
    private WaterReflection _reflection;

    /// <summary>
    /// The layer drawn as a painted SURFACE - the canvas's weave and the thickness of its stroke sets'
    /// paint, lit from a direction (see <see cref="CodeBrix.WebGpu.VR.Animation.Effects.SurfaceFinish"/>); or <c>null</c> (the
    /// default) for none. Setting checks and copies the finish (an unusable one throws and the layer
    /// keeps its own); the getter returns a copy - set it again to change it (to move the light, for
    /// example). The layer is then post-processed whole, like a layer with effects. Not drawn under the
    /// line and flat looks or with effects off.
    /// </summary>
    /// <exception cref="ArgumentException">Thrown when set to an unusable finish (the message says what to change).</exception>
    public SurfaceFinish SurfaceFinish
    {
        get => _surfaceFinish?.Clone();
        set
        {
            SurfaceFinish copy = value?.Clone();
            copy?.Validate();
            _surfaceFinish = copy;
        }
    }

    /// <summary>
    /// The layer's picture seen THROUGH WATER (see <see cref="WaterRefraction"/>); or <c>null</c> (the
    /// default) for none. Setting checks and copies it (an unusable one throws and the layer keeps its
    /// own); the getter returns a copy - set it again whenever the water changes (a new drop is a new
    /// field). The layer is then post-processed whole, and redrawn whenever the time changes.
    /// </summary>
    /// <exception cref="ArgumentException">Thrown when set to an unusable refraction (the message names the value).</exception>
    public WaterRefraction Refraction
    {
        get => _refraction?.Clone();
        set
        {
            WaterRefraction copy = value?.Clone();
            copy?.Validate();
            _refraction = copy;
        }
    }

    /// <summary>
    /// The layer MIRRORED below a waterline (see <see cref="WaterReflection"/>); or <c>null</c> (the
    /// default) for none. Setting checks and copies it (an unusable one throws and the layer keeps its
    /// own); the getter returns a copy. The layer is then post-processed whole.
    /// </summary>
    /// <exception cref="ArgumentException">Thrown when set to an unusable reflection (the message names the value).</exception>
    public WaterReflection Reflection
    {
        get => _reflection?.Clone();
        set
        {
            WaterReflection copy = value?.Clone();
            copy?.Validate();
            _reflection = copy;
        }
    }

    //The finish and water as set (not copied: the renderer reads them)
    internal SurfaceFinish SurfaceFinishValue => _surfaceFinish;

    internal WaterRefraction RefractionValue => _refraction;

    internal WaterReflection ReflectionValue => _reflection;

    //True when the layer's bitmap is post-processed (masked, with effects, frame operations, a surface
    //  finish or water)
    internal bool HasPostProcessing => Mask != null || (Effects != null && !Effects.IsEmpty) || HasFrameOperations
        || _surfaceFinish != null || _refraction != null || _reflection != null;

    /// <summary>
    /// Marks every element on this layer as one that matters for a safe-area check (see
    /// <see cref="DrawingElement.IsSafeAreaChecked"/>, which marks single elements).
    /// Defaults to <c>false</c>; it never changes how the layer is drawn.
    /// </summary>
    public bool IsSafeAreaChecked { get; set; }

    /// <summary>
    /// The total number of completed elements (strokes and shapes) currently on the layer.
    /// </summary>
    public int ElementCount
    {
        get
        {
            lock (_elementsLocker) { return _elements.Count; }
        }
    }

    /// <summary>
    /// A version counter that increases every time the layer changes in a way that
    /// invalidates previously rendered content (an element was removed, the layer was
    /// cleared, or the color changed). Renderers compare this value to decide whether
    /// their cached layer bitmap must be discarded and fully redrawn.
    /// </summary>
    public int ResetVersion { get; private set; }

    /// <summary>
    /// Creates a new, empty drawing layer.
    /// </summary>
    /// <param name="name">The display name of the layer.</param>
    /// <param name="color">The color that the layer's elements are drawn with.</param>
    /// <exception cref="ArgumentException">Thrown when <paramref name="name"/> is null or whitespace.</exception>
    public DrawingLayer(string name, DrawingColor color)
    {
        if (String.IsNullOrWhiteSpace(name)) { throw new ArgumentException("A layer name is required.", nameof(name)); }
        Name = name.Trim();
        _color = color;
    }

    /// <summary>
    /// Creates a new, empty drawing layer.
    /// </summary>
    /// <param name="name">The display name of the layer.</param>
    /// <param name="color">The color that the layer's elements are drawn with.</param>
    /// <exception cref="ArgumentException">Thrown when <paramref name="name"/> is null or whitespace.</exception>
    public DrawingLayer(string name, Color color)
        : this(name, GraphicsInterop.ToGraphics(color))
    {
    }

    /// <summary>
    /// Adds a completed stroke to the end of the layer's element list.
    /// </summary>
    /// <param name="stroke">The stroke to add; empty strokes (no points) are ignored.</param>
    /// <returns><c>true</c> when the stroke was added; <c>false</c> when it was null or empty.</returns>
    public bool AddStroke(Stroke stroke)
    {
        if (stroke == null || stroke.PointCount < 1) { return false; }
        lock (_elementsLocker)
        {
            _elements.Add(stroke);
        }
        return true;
    }

    /// <summary>
    /// Adds a geometric shape to the end of the layer's element list.
    /// </summary>
    /// <param name="shape">The shape to add.</param>
    /// <returns><c>true</c> when the shape was added; <c>false</c> when it was null.</returns>
    public bool AddShape(DrawingShape shape)
    {
        if (shape == null) { return false; }
        lock (_elementsLocker)
        {
            _elements.Add(shape);
        }
        return true;
    }

    /// <summary>
    /// Removes the most recently added element (stroke or shape) from the layer - i.e. a
    /// simple "undo".
    /// </summary>
    /// <returns><c>true</c> when an element was removed; <c>false</c> when the layer was already empty.</returns>
    public bool RemoveLastElement()
    {
        lock (_elementsLocker)
        {
            if (_elements.Count < 1) { return false; }
            _elements.RemoveAt(_elements.Count - 1);
        }
        BumpResetVersion();
        return true;
    }

    /// <summary>
    /// Removes all elements from the layer.
    /// </summary>
    public void Clear()
    {
        bool changed;
        lock (_elementsLocker)
        {
            changed = _elements.Count > 0;
            _elements.Clear();
        }
        if (changed) { BumpResetVersion(); }
    }

    /// <summary>
    /// Returns a snapshot copy of the layer's elements (strokes and shapes), in the order
    /// they were added - which is the order they render in.
    /// </summary>
    /// <returns>A new array holding the layer's elements.</returns>
    public DrawingElement[] GetElements()
    {
        lock (_elementsLocker) { return _elements.ToArray(); }
    }

    /// <summary>
    /// Returns a snapshot copy of only the freehand strokes on the layer, in the order
    /// they were added.
    /// </summary>
    /// <returns>A new array holding the layer's strokes.</returns>
    public Stroke[] GetStrokes()
    {
        lock (_elementsLocker)
        {
            var strokes = new List<Stroke>(_elements.Count);
            foreach (DrawingElement element in _elements)
            {
                if (element is Stroke stroke) { strokes.Add(stroke); }
            }
            return strokes.ToArray();
        }
    }

    private void BumpResetVersion() => ResetVersion = unchecked(ResetVersion + 1);

    /// <inheritdoc />
    public override string ToString() => $"{Name} ({ElementCount} elements)";
}
