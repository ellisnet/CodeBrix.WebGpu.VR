using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// The lighting of the scene: a key directional light (the sun), up to seven more directional lights, an ambient term
/// (a hemisphere or image-based light from an environment), local lights (point lights and spotlights), the sun's and
/// the spotlights' shadows and an exposure. Assign it to <see cref="Scene.Lighting"/> (or call
/// <see cref="Scene.ApplyLighting"/> after changing it): mutating the object sends nothing, assigning sends the whole
/// state - the lighting, the local lights and the shadows - as one batch.
/// </summary>
/// <remarks>
/// <para>
/// How the native renderer uses it: the sun travels along <see cref="LightDirection"/> with the colour
/// <see cref="LightColor"/> times <see cref="LightIntensity"/>; <see cref="AdditionalLights"/> are drawn too (up to seven,
/// each taking one of the <see cref="MaxLocalLights"/> local-light places). The ambient is either a hemisphere,
/// <see cref="AmbientColor"/> from the sky and <see cref="AmbientGroundColor"/> (or <see cref="AmbientColor"/> when null)
/// from below, or image-based light from <see cref="Environment"/> (<see cref="Ambient"/>). Everything models and the
/// ground output is multiplied by <see cref="Exposure"/> before the tone curve. All colours are linear.
/// </para>
/// <para>
/// COSTS on the development GPU (both eyes): four local lights about 1.7 ms, sixteen about 6.4 ms (mostly the ground);
/// the sun's shadow about 1.8 ms in a simple scene and 7.7 ms in the dense forest at three 2048 cascades with 2 x 2
/// filtering (about 2.7 ms with two 1024 cascades, hard, over 20 m). An empty light list and shadows that are off cost
/// nothing.
/// </para>
/// <para>
/// Changed from source A: <see cref="Ambient"/> defaults to <see cref="AmbientLighting.Hemisphere"/> unless an
/// <see cref="Environment"/> is set (source A always defaults to the environment, falling back on its default sky).
/// </para>
/// </remarks>
public sealed class SceneLighting
{
    /// <summary>The most directional lights the model renderer will shade (the key light plus seven additional ones).</summary>
    public const int MaxDirectionalLights = 8;

    /// <summary>The most local lights the model renderer will shade at once (fewer while additional directional lights take places).</summary>
    public const int MaxLocalLights = 16;

    /// <summary>The most spotlights that will cast shadows at once, besides the sun.</summary>
    public const int MaxShadowedSpotlights = 4;

    private AmbientLighting? ambient;

    /// <summary>The direction the key light TRAVELS (from the light into the scene). Default a sun high to the front-left.</summary>
    public Vector3 LightDirection { get; set; } = Vector3.Normalize(new Vector3(-0.4f, -1f, -0.5f));

    /// <summary>The key light's colour (linear). Default white.</summary>
    public Color4 LightColor { get; set; } = Color4.White;

    /// <summary>Scales the key light's colour; 0 switches it off. Default 1.</summary>
    public float LightIntensity { get; set; } = 1f;

    /// <summary>More directional lights (up to seven are drawn). Empty by default.</summary>
    public List<DirectionalLight> AdditionalLights { get; } = new List<DirectionalLight>();

    /// <summary>
    /// The point lights and spotlights (at most <see cref="MaxLocalLights"/> are shaded at once, chosen by importance from
    /// the point between the eyes; null entries are skipped). Empty by default (no cost).
    /// </summary>
    public List<LocalLight> LocalLights { get; } = new List<LocalLight>();

    /// <summary>
    /// The sun's shadow (off by default: no shadow pass runs). Every setting is drawn: with one cascade the map covers the
    /// whole region; with more, the cascades are fitted to both eyes' views inside the region out to
    /// <see cref="SunShadowSettings.CascadeReach"/> (infinity: the region's farthest corner, at most 1000). The map size
    /// (512 to 4096) is shared with the spotlights' maps; the softness is 1, 4 or 9 samples (the nearest is used). Null
    /// counts as off.
    /// </summary>
    public SunShadowSettings SunShadows { get; set; } = new SunShadowSettings();

    /// <summary>
    /// The spotlights' shadows (for the spotlights with <see cref="SpotLight.CastsShadows"/>; nothing runs while none
    /// casts). Null switches them off.
    /// </summary>
    public SpotShadowSettings SpotShadows { get; set; } = new SpotShadowSettings();

    /// <summary>
    /// The ambient light from the sky (linear): the colour of the upper hemisphere of the hemispheric ambient, and the
    /// ambient of lit meshes. Default 25% grey.
    /// </summary>
    public Color4 AmbientColor { get; set; } = new Color4(0.25f, 0.25f, 0.25f);

    /// <summary>
    /// The colour of the lower (ground) hemisphere of the ambient, or null for the same colour as
    /// <see cref="AmbientColor" /> (a uniform ambient). Default null.
    /// </summary>
    public Color4? AmbientGroundColor { get; set; }

    /// <summary>The direction the sky hemisphere's colour comes from (normalised natively; zero counts as +Y). Default +Y.</summary>
    public Vector3 AmbientUp { get; set; } = Vector3.UnitY;

    /// <summary>Scales everything models and the ground output (lit, emissive and unlit colours alike). Default 1.</summary>
    public float Exposure { get; set; } = 1f;

    /// <summary>
    /// Where the ambient light comes from. Default <see cref="AmbientLighting.Hemisphere"/>, or
    /// <see cref="AmbientLighting.Environment"/> once <see cref="Environment"/> is set (until this is set explicitly).
    /// </summary>
    public AmbientLighting Ambient
    {
        get => ambient ?? (Environment != null ? AmbientLighting.Environment : AmbientLighting.Hemisphere);
        set => ambient = value;
    }

    /// <summary>
    /// The environment of the image-based light (<see cref="AmbientLighting.Environment"/>); null with that ambient means
    /// the session's <see cref="GraphicsContext.DefaultEnvironment"/>. Not owned. Default null.
    /// </summary>
    public EnvironmentMap Environment { get; set; }

    /// <summary>Scales the image-based light. Default 1.</summary>
    public float EnvironmentIntensity { get; set; } = 1f;

    /// <summary>The environment's turn about +Y, radians. Default 0.</summary>
    public float EnvironmentRotation { get; set; }
}

/// <summary>Where the ambient (indirect) light comes from.</summary>
public enum AmbientLighting
{
    /// <summary>Image-based lighting from <see cref="SceneLighting.Environment" /> (or the session's default sky).</summary>
    Environment,

    /// <summary>
    /// A colour gradient between <see cref="SceneLighting.AmbientColor" /> (sky) and
    /// <see cref="SceneLighting.AmbientGroundColor" /> (ground).
    /// </summary>
    Hemisphere,
}

/// <summary>A directional light: a direction it travels in, a linear colour and an intensity.</summary>
public struct DirectionalLight
{
    /// <summary>Creates a light.</summary>
    /// <param name="direction">The direction the light TRAVELS (from the light into the scene).</param>
    /// <param name="color">The colour (linear).</param>
    /// <param name="intensity">Scales the colour.</param>
    public DirectionalLight(Vector3 direction, Color4 color, float intensity = 1f)
    {
        Direction = direction;
        Color = color;
        Intensity = intensity;
    }

    /// <summary>The direction the light travels.</summary>
    public Vector3 Direction { get; set; }

    /// <summary>The colour (linear).</summary>
    public Color4 Color { get; set; }

    /// <summary>Scales the colour.</summary>
    public float Intensity { get; set; }
}
