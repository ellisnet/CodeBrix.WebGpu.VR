using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics.Effects;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>How glows and particles combine with what is drawn.</summary>
public enum GlowBlend
{
    /// <summary>Light is ADDED to the target (order-independent; the target's alpha is kept). The glow layer's look, and the usual one for sparks, fire and magic.</summary>
    Additive = 0,

    /// <summary>Ordinary transparency: premultiplied colour blended OVER the target (smoke, dust). Not sorted: where such sprites overlap, the later one in the buffer covers the earlier.</summary>
    Transparent = 1,
}

/// <summary>
/// A pulse of a <see cref="Glow" />'s brightness, evaluated on the GPU from the native scene time (seconds since the
/// session opened): a raised cosine that is at full brightness at the start of each cycle and at
/// <c>1 - Depth</c> halfway through.
/// </summary>
/// <param name="Rate">Cycles per second.</param>
/// <param name="Depth">How far the brightness dips, 0 (no pulse) to 1 (down to dark).</param>
/// <param name="Phase">Where in its cycle the pulse is at time 0, in cycles (0..1): glows with different phases pulse out of step.</param>
public readonly record struct GlowPulse(float Rate, float Depth, float Phase)
{
    /// <summary>The default pulse: once a second, half deep, phase 0.</summary>
    public GlowPulse()
        : this(1f, 0.5f, 0f)
    {
    }
}

/// <summary>
/// One glow: a round soft light seen from every side - brightest at its centre, falling smoothly to nothing at half its
/// size from the centre.
/// </summary>
/// <param name="Position">The centre, in scene units.</param>
/// <param name="Size">The width of the glow in scene units (it fades to nothing at half this distance from the centre).</param>
/// <param name="Color">The colour, LINEAR (not sRGB-encoded).</param>
/// <param name="Intensity">Multiplies the colour; above 1 on the HDR path makes the glow bright enough for bloom.</param>
public readonly record struct Glow(Vector3 Position, float Size, Vector3 Color, float Intensity)
{
    /// <summary>An optional pulse of the brightness (null: steady).</summary>
    public GlowPulse? Pulse { get; init; }

    /// <summary>The same glow with a pulse.</summary>
    /// <param name="pulse">The pulse.</param>
    /// <returns>The glow.</returns>
    public Glow WithPulse(GlowPulse pulse) => this with { Pulse = pulse };

    /// <summary>The instance record the shader reads.</summary>
    internal GlowInstance ToInstance()
    {
        GlowPulse pulse = Pulse ?? new GlowPulse(0f, 0f, 0f);
        return new GlowInstance(
            new Vector4(Position, MathF.Max(Size, 0f)),
            new Vector4(Vector3.Max(Color, Vector3.Zero), 1f),
            new Vector4(MathF.Max(Intensity, 0f), pulse.Rate, Math.Clamp(pulse.Depth, 0f, 1f), pulse.Phase));
    }
}

/// <summary>
/// How a glow added with <see cref="GlowLayer.AddOriented" /> faces: <see cref="Camera" /> (what
/// <see cref="GlowLayer.Add" /> draws; also <c>default</c>; in a headset it faces EACH EYE, the billboard taken per
/// view), or FIXED in the scene (<see cref="Fixed" />, <see cref="Flat" />).
/// </summary>
public readonly record struct GlowFacing
{
    private GlowFacing(bool isFixed, Vector3 right, Vector3 up)
    {
        IsFixed = isFixed;
        Right = right;
        Up = up;
    }

    /// <summary>Facing the camera from every side, round - what <see cref="GlowLayer.Add" /> draws.</summary>
    public static GlowFacing Camera => default;

    /// <summary>True for a glow fixed in the scene; false for a camera-facing one.</summary>
    public bool IsFixed { get; }

    /// <summary>The direction of the glow's width, in scene units per half size (fixed glows only).</summary>
    public Vector3 Right { get; }

    /// <summary>The direction of the glow's height, in scene units per half size (fixed glows only; the top of the layer's texture is at its end).</summary>
    public Vector3 Up { get; }

    /// <summary>
    /// FIXED IN THE SCENE: the glow spans <paramref name="right" /> and <paramref name="up" /> from its centre, each times
    /// half its size, so it lies or stands where it is put and is seen at an angle. Unit axes give a glow as wide as a
    /// camera-facing one; LONGER OR SHORTER AXES STRETCH OR SQUEEZE IT (the round falloff becomes an ellipse). Seen from
    /// both sides; edge-on it vanishes. Axes that are not at right angles give a slanted shape; a zero axis draws nothing.
    /// </summary>
    /// <param name="right">The width direction.</param>
    /// <param name="up">The height direction.</param>
    /// <returns>The facing.</returns>
    public static GlowFacing Fixed(Vector3 right, Vector3 up) => new GlowFacing(true, right, up);

    /// <summary>
    /// A glow fixed flat across <paramref name="normal" /> (it faces along it; zero means +Y), its height
    /// <paramref name="aspect" /> times its width: <c>Flat(Vector3.UnitY, 1)</c> lies round on the ground (width along +X,
    /// height along -Z), <c>Flat(Vector3.UnitZ, 3)</c> stands upright facing +Z, three times as tall as it is wide (width
    /// along +X, height along +Y). Any normal that is not straight up or down gives an upright glow.
    /// </summary>
    /// <param name="normal">The direction the glow faces.</param>
    /// <param name="aspect">Height over width (negative counts as 0).</param>
    /// <returns>The facing.</returns>
    public static GlowFacing Flat(Vector3 normal, float aspect)
    {
        float length = normal.Length();
        normal = length > 1e-12f && float.IsFinite(length) ? normal / length : Vector3.UnitY;
        Vector3 right = MathF.Abs(normal.Y) > 0.999f ? Vector3.UnitX : Vector3.Normalize(Vector3.Cross(Vector3.UnitY, normal));
        Vector3 up = Vector3.Normalize(Vector3.Cross(normal, right));
        return Fixed(right, up * MathF.Max(aspect, 0f));
    }

    /// <summary>The axes record of the second instance stream (fixed glows).</summary>
    internal GlowAxes Axes => new GlowAxes(Right, Up);
}

/// <summary>
/// The NEAR FADE of a <see cref="GlowLayer" />: a glow fades out as the camera (in a headset, the eye) comes close to it,
/// so that a glow the eye is inside does not wash over the whole view. Distances are the eye's distance from the glow's
/// centre IN GLOW SIZES (a 2-wide glow 3 units away is 1.5 sizes away): no change from <see cref="End" /> on, gone at
/// <see cref="Start" /> and closer, a smooth step between. One setting for the layer's camera-facing and oriented glows
/// alike.
/// </summary>
/// <param name="Start">Where the glow is gone, in sizes (at least 0). Default 0.5 (the camera at the glow's edge).</param>
/// <param name="End">Where the fade begins, in sizes (taken as just beyond Start when it is not). Default 2.</param>
public readonly record struct GlowNearFade(float Start, float End)
{
    /// <summary>The default near fade: gone at 0.5 sizes, untouched from 2.</summary>
    public GlowNearFade()
        : this(0.5f, 2f)
    {
    }

    /// <summary>The shader's terms: start at least 0, end beyond start (so end above 0 means "on").</summary>
    internal Vector2 ShaderTerms
    {
        get
        {
            float start = float.IsFinite(Start) && Start > 0f ? Start : 0f;
            float end = float.IsFinite(End) ? MathF.Max(End, start + 1e-3f) : start + 1e-3f;
            return new Vector2(start, end);
        }
    }
}
