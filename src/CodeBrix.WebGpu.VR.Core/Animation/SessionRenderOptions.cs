using System;
using System.Collections.Generic;
using CodeBrix.WebGpu.VR.Animation.Water;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// How a live render (<c>DrawingSession.Render</c> and <c>DrawingRenderer.Render</c> with
/// options) puts the session's whole picture onto a canvas that may already hold something - a
/// video frame, another session's picture: a <see cref="BlendMode"/> and an <see cref="Opacity"/>
/// for the picture as one group. The options are read at each render and change nothing in the
/// session, so one session can be drawn differently from frame to frame.
/// <para>
/// THE PICTURE is everything the session draws: the surface clear colour and background fill and
/// image (the "background"), the layers and the in-progress stroke. Unlike the session's own
/// <c>Opacity</c> - which fades the layers as a group over an UNFADED background - this opacity
/// fades the background too; the two multiply. The safe-area and debug overlays are drawn over
/// the picture afterwards, never blended or faded. With the defaults (normal blending, opacity
/// 1) a render is exactly the render without options. Pass <c>clearCanvas: false</c> to blend
/// over what the canvas already holds; with a cleared canvas the picture is blended over the
/// clear colour.
/// </para>
/// <para>
/// THE LOOK: <see cref="Paint"/> (as authored, a line drawing, flat colours), <see cref="Effects"/>
/// (false draws every element, group and layer without its blur, glow and shadow) and
/// <see cref="AuthoredLayers"/> (layers drawn as authored whatever the other two say) change how
/// the session's content is drawn for this render only. A render with a look draws every layer
/// afresh (the live layer caches hold the authored drawing and are left as they are).
/// </para>
/// </summary>
public sealed class SessionRenderOptions
{
    private float _opacity = 1f;
    private SessionBlendMode _blendMode = SessionBlendMode.Normal;
    private SessionPaint _paint = SessionPaint.AsAuthored;
    private WaterRefraction _refraction;

    /// <summary>
    /// How the picture combines with what the canvas already holds; <see cref="SessionBlendMode.Normal"/>
    /// by default.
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
    /// The opacity of the whole picture, background included, 0..1 (default 1).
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
    /// How the shapes are painted (see <see cref="SessionPaint"/>): <see cref="SessionPaint.AsAuthored"/>
    /// by default, a line drawing (<see cref="SessionPaint.Line(LinePaint)"/>) or flat colours
    /// (<see cref="SessionPaint.Flat"/>). Setting <c>null</c> restores the default.
    /// </summary>
    public SessionPaint Paint
    {
        get => _paint;
        set => _paint = value ?? SessionPaint.AsAuthored;
    }

    /// <summary>
    /// False to draw every element, group and layer WITHOUT its effects (blur, glow, drop shadow);
    /// <c>true</c> by default. A layer's frame operations and its part in a layer transition are kept.
    /// </summary>
    public bool Effects { get; set; } = true;

    /// <summary>
    /// The names of layers drawn AS AUTHORED whatever <see cref="Paint"/> and <see cref="Effects"/>
    /// say (empty by default): the exceptions to the look. Names compare as layer names do
    /// (case-sensitive).
    /// </summary>
    public IList<string> AuthoredLayers { get; } = new List<string>();

    /// <summary>
    /// The session's whole live picture (its background and layers) seen THROUGH WATER (see
    /// <see cref="WaterRefraction"/>); or <c>null</c> (the default) for none. The water's coordinates
    /// are calibrated units under the camera (parallax 1); <see cref="WaterRefraction.FollowsLayer"/>
    /// changes nothing here. Applied to the picture before it is put down in the blend mode and
    /// opacity; overlays are drawn afterwards, unbent. Setting checks and copies it (an unusable one
    /// throws); the getter returns a copy.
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

    //The refraction as set (not copied: the renderer reads it)
    internal WaterRefraction RefractionValue => _refraction;

    //A copy with the same look (paint, effects, authored layers) and refraction, and the default blend
    //  and opacity
    internal SessionRenderOptions WithLookOnly()
    {
        var copy = new SessionRenderOptions { Paint = _paint, Effects = Effects, _refraction = _refraction };
        foreach (string name in AuthoredLayers) { copy.AuthoredLayers.Add(name); }
        return copy;
    }

    //True when the picture goes through a group of its own
    internal bool NeedsGroup => _blendMode != SessionBlendMode.Normal || _opacity < 1f;

    //True when the content is drawn differently from the authored drawing
    internal bool HasLook => _paint.Kind != SessionPaintKind.AsAuthored || !Effects;
}
