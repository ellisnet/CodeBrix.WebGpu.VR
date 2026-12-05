using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics.Lighting;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A light at a place in the scene - a <see cref="PointLight" /> or a <see cref="SpotLight" /> - that the native renderer
/// shades beside the directional lights (the scene's local lights, <c>Scene.LocalLights</c>). It lights a surface with
/// <c>Color * Intensity</c> at 1 m, by the inverse-square law eased to exactly zero at <see cref="Range" />
/// (<see cref="Falloff" />): at 1 m a local light of intensity <c>i</c> lights as much as a directional light of intensity
/// <c>i</c>. Mutating a light sends nothing: its position, direction and colour are sent with the scene's lighting
/// (<see cref="Scene.ApplyLighting" />), so a light that moves (or rides on a node:
/// <see cref="ModelInstance.GetNodeWorldMatrixNamed" />) is sent again after it moved.
/// </summary>
/// <remarks>
/// The renderer shades at most <see cref="SceneLighting.MaxLocalLights" /> of them: over that, it uses those that matter
/// most to the view from the HEAD (<see cref="Importance" />, among the lights whose reach gets into the view; both eyes
/// share the choice) and skips the rest. The curves here are the shader's, written again in C# so that they can be used
/// and tested on the CPU.
/// </remarks>
public abstract class LocalLight
{
    private protected LocalLight(Vector3 position, Color4 color, float intensity, float range)
    {
        Position = position;
        Color = color;
        Intensity = intensity;
        Range = range;
    }

    /// <summary>Where the light is, in world space.</summary>
    public Vector3 Position { get; set; }

    /// <summary>The colour, linear (alpha is ignored).</summary>
    public Color4 Color { get; set; }

    /// <summary>Scales the colour; 0 or less switches the light off.</summary>
    public float Intensity { get; set; }

    /// <summary>
    /// How far the light reaches, in world units: its light falls to exactly zero there. Must be above 0 (a light without
    /// a positive range lights nothing); <see cref="float.PositiveInfinity" /> for a light that never ends (the plain
    /// inverse square - it can never be skipped for being out of reach).
    /// </summary>
    public float Range { get; set; }

    /// <summary>The colour times the intensity, linear RGB.</summary>
    public Vector3 Radiance => new Vector3(Color.R, Color.G, Color.B) * Intensity;

    /// <summary>
    /// True when the light can light anything: a positive range, a colour and intensity that give some light, finite
    /// numbers, and (a spotlight) a direction.
    /// </summary>
    public bool IsLit
    {
        get
        {
            Vector3 radiance = Radiance;
            float range = Range;
            Vector3 position = Position;
            return IsFinite(radiance) && MathF.Max(radiance.X, MathF.Max(radiance.Y, radiance.Z)) > 0f && range > 0f && IsFinite(position) && HasDirection;
        }
    }

    /// <summary>True for a light whose kind needs no direction, or that has one.</summary>
    private protected virtual bool HasDirection => true;

    /// <summary>
    /// The distance curve every local light lights by, 0 to 1 / (1 cm)^2: the inverse square of the distance, eased to
    /// EXACTLY zero at <paramref name="range" /> by the window <c>(1 - (d / range)^4)^2</c> (the curve glTF's
    /// KHR_lights_punctual recommends): <c>window / max(d, 0.01)^2</c>. At 1 m it is (almost) 1 for a range much larger than
    /// 1 m; at and beyond the range it is 0. An infinite range gives the plain inverse square.
    /// </summary>
    /// <param name="distance">The distance from the light.</param>
    /// <param name="range">The light's range.</param>
    /// <returns>The factor of <see cref="Radiance" /> that reaches that distance.</returns>
    public static float Falloff(float distance, float range) => LocalLightShading.FalloffFactor(distance, float.IsFinite(range) ? 1f / range : 0f);

    /// <summary>
    /// The light that reaches a point, as a factor of <see cref="Radiance" /> (before the surface's angle to the light):
    /// the falloff, times the cone for a spotlight. 0 for a light that is not lit (<see cref="IsLit" />).
    /// </summary>
    /// <param name="point">The point, world space.</param>
    /// <returns>The factor.</returns>
    public float LightAt(Vector3 point)
    {
        if (!IsLit) return 0f;
        Vector3 toPoint = point - Position;
        float distance = toPoint.Length();
        return Falloff(distance, Range) * ConeAt(toPoint, distance);
    }

    /// <summary>
    /// How much the light matters to a view from <paramref name="cameraPosition" /> (in a headset, the head's position),
    /// the order in which the renderer keeps lights when there are more than it shades: the brightest channel of <see cref="Radiance" /> over the squared
    /// distance from the camera (at least 1 m). 0 for a light that is not lit.
    /// </summary>
    /// <param name="cameraPosition">The camera's position.</param>
    /// <returns>The importance.</returns>
    public float Importance(Vector3 cameraPosition)
    {
        if (!IsLit) return 0f;
        float distanceSquared = MathF.Max(Vector3.DistanceSquared(Position, cameraPosition), 1f);
        Vector3 radiance = Radiance;
        return MathF.Max(radiance.X, MathF.Max(radiance.Y, radiance.Z)) / distanceSquared;
    }

    /// <summary>The cone factor towards a point (1 for a point light).</summary>
    /// <param name="toPoint">From the light to the point.</param>
    /// <param name="distance">The length of <paramref name="toPoint" />.</param>
    /// <returns>The factor.</returns>
    private protected virtual float ConeAt(Vector3 toPoint, float distance) => 1f;

    /// <summary>True when every component is finite.</summary>
    /// <param name="value">The vector.</param>
    /// <returns>True when finite.</returns>
    private protected static bool IsFinite(Vector3 value) => float.IsFinite(value.X) && float.IsFinite(value.Y) && float.IsFinite(value.Z);
}

/// <summary>
/// A light at a point that shines the same way in every direction: a lamp, a candle, a glowing sign. Add it to
/// the scene's local lights (<c>Scene.LocalLights</c>); see <see cref="LocalLight" /> for how it lights.
/// </summary>
public sealed class PointLight : LocalLight
{
    /// <summary>Creates a point light.</summary>
    /// <param name="position">Where it is, world space.</param>
    /// <param name="color">The colour, linear.</param>
    /// <param name="intensity">Scales the colour (at 1 m it lights like a directional light of this intensity).</param>
    /// <param name="range">Where its light falls to exactly zero (above 0; infinity for no end).</param>
    public PointLight(Vector3 position, Color4 color, float intensity, float range)
        : base(position, color, intensity, range)
    {
    }

    /// <summary>Describes the light.</summary>
    /// <returns>For example <c>PointLight at &lt;0, 2, 0&gt;, intensity 3, range 10</c>.</returns>
    public override string ToString() => "PointLight at " + Position + ", intensity " + Intensity + ", range " + Range;
}

/// <summary>
/// A light at a point that shines in a cone: a torch, a stage light, a car's headlamp. As a <see cref="PointLight" />,
/// plus the direction of the cone's axis and its two angles: full brightness inside <see cref="InnerAngle" /> of the
/// axis, eased smoothly to nothing at <see cref="OuterAngle" /> (<see cref="Cone" />).
/// </summary>
public sealed class SpotLight : LocalLight
{
    /// <summary>The widest a spotlight's cone may be, from its axis: a quarter turn (a half space).</summary>
    internal const float MaxConeAngle = MathF.PI / 2f;

    /// <summary>Creates a spotlight that casts no shadows.</summary>
    /// <param name="position">Where it is, world space.</param>
    /// <param name="direction">The direction it shines (the cone's axis; need not be unit length).</param>
    /// <param name="color">The colour, linear.</param>
    /// <param name="intensity">Scales the colour.</param>
    /// <param name="range">Where its light falls to exactly zero (above 0; infinity for no end).</param>
    /// <param name="innerAngle">The angle from the axis, in radians, inside which the light is at full brightness.</param>
    /// <param name="outerAngle">The angle from the axis, in radians, where the light has faded to nothing.</param>
    public SpotLight(Vector3 position, Vector3 direction, Color4 color, float intensity, float range, float innerAngle, float outerAngle)
        : base(position, color, intensity, range)
    {
        Direction = direction;
        InnerAngle = innerAngle;
        OuterAngle = outerAngle;
    }

    /// <summary>The direction the light shines (the cone's axis), world space; need not be unit length. A zero direction switches the light off.</summary>
    public Vector3 Direction { get; set; }

    /// <summary>The angle from the axis, in radians, inside which the light is at full brightness; at most <see cref="OuterAngle" /> (a larger value counts as <see cref="OuterAngle" />: a hard edge).</summary>
    public float InnerAngle { get; set; }

    /// <summary>The angle from the axis, in radians, where the light has faded to nothing; at most a quarter turn (larger counts as a quarter turn).</summary>
    public float OuterAngle { get; set; }

    /// <summary>
    /// True when the spotlight casts shadows. Default false. At most <see cref="SceneLighting.MaxShadowedSpotlights" />
    /// spotlights cast at once: the first casting spotlights among the local lights the renderer shades, most important
    /// first; the others still light, without shadows. The shadow covers the cone (up to 85 degrees from the axis) out to
    /// <see cref="LocalLight.Range" /> (the far plane for an infinite range); its map size, softness and strength are the
    /// lighting's spotlight shadow settings (<see cref="SpotShadowSettings" />).
    /// </summary>
    public bool CastsShadows { get; set; }

    /// <summary>The outer angle as the renderer uses it: within 0.001 radians and a quarter turn.</summary>
    internal float ClampedOuterAngle => float.IsNaN(OuterAngle) ? MaxConeAngle : Math.Clamp(OuterAngle, 0.001f, MaxConeAngle);

    /// <summary>The inner angle as the renderer uses it: within 0 and the outer angle.</summary>
    internal float ClampedInnerAngle => float.IsNaN(InnerAngle) ? 0f : Math.Clamp(InnerAngle, 0f, ClampedOuterAngle);

    /// <inheritdoc />
    private protected override bool HasDirection
    {
        get
        {
            Vector3 direction = Direction;
            return IsFinite(direction) && direction.LengthSquared() > 0f;
        }
    }

    /// <summary>
    /// How much of the light reaches a direction <paramref name="angle" /> radians off the cone's axis, 0 to 1: 1 within
    /// the inner angle, 0 at and beyond the outer one, and between them a smooth step (<c>t * t * (3 - 2t)</c> of where
    /// the angle's cosine lies between the two angles' cosines).
    /// </summary>
    /// <param name="angle">The angle from the axis, in radians.</param>
    /// <returns>The factor.</returns>
    public float Cone(float angle) => LocalLightShading.ConeFactor(MathF.Cos(angle), MathF.Cos(ClampedInnerAngle), MathF.Cos(ClampedOuterAngle));

    /// <summary>Describes the light.</summary>
    /// <returns>For example <c>SpotLight at &lt;0, 4, 0&gt; towards &lt;0, -1, 0&gt;, intensity 3, range 8, 0.3..0.6 rad</c>.</returns>
    public override string ToString() => "SpotLight at " + Position + " towards " + Direction + ", intensity " + Intensity + ", range " + Range + ", " + InnerAngle + ".." + OuterAngle + " rad";

    /// <inheritdoc />
    private protected override float ConeAt(Vector3 toPoint, float distance)
    {
        Vector3 axis = Vector3.Normalize(Direction);
        float cosine = distance > 0f ? Vector3.Dot(toPoint, axis) / distance : 1f;
        return LocalLightShading.ConeFactor(cosine, MathF.Cos(ClampedInnerAngle), MathF.Cos(ClampedOuterAngle));
    }
}
