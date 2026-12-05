using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// The caustic net of light on the bottom seen through the water (<see cref="WaterLook.Caustics" />): a moving net of
/// bright cell edges at the point where the sun's light entered the water above the bottom, strengthened where a wave field
/// focuses light (under crests), fading with depth and with how the bottom faces the sun, and darkened in the sun's
/// shadow. It brightens the bottom's OWN lit colour (<c>bottom *= 1 + Strength * net</c>), so a dark or shadowed bottom
/// stays dark.
/// </summary>
public sealed class WaterCaustics
{
    /// <summary>How much the net brightens the bottom (0: none). Default 0.7.</summary>
    public float Strength { get; set; } = 0.7f;

    /// <summary>Net cells per scene unit. Default 1.4.</summary>
    public float Scale { get; set; } = 1.4f;

    /// <summary>How fast the net moves (cycles of its motion per second). Default 0.35.</summary>
    public float Speed { get; set; } = 0.35f;

    /// <summary>How much a wave field's curvature focuses the net (its Laplacian: brighter under crests, darker under troughs; 0 ignores the field). Default 0.5.</summary>
    public float Focus { get; set; } = 0.5f;

    /// <summary>The depth of water (scene units, straight down) over which the net fades to about a third (<c>exp(-depth / DepthFade)</c>). Default 4.</summary>
    public float DepthFade { get; set; } = 4f;
}

/// <summary>
/// Fine procedural ripples over a whole <see cref="WaterSurface" /> (<see cref="WaterSurface.Detail" />): four travelling
/// sines in seeded directions, an exact function of time, that only turn the normals (they never move the vertices) and
/// fade out where they are shorter than a few pixels (no shimmer far away).
/// </summary>
public sealed class WaterDetail
{
    /// <summary>The steepest slope the ripples add (0: none). Default 0.06.</summary>
    public float Strength { get; set; } = 0.06f;

    /// <summary>The longest ripple's wavelength in scene units (the others are shorter). Default 0.35.</summary>
    public float Wavelength { get; set; } = 0.35f;

    /// <summary>How fast the ripples travel, scene units per second. Default 0.4.</summary>
    public float Speed { get; set; } = 0.4f;

    /// <summary>Picks the directions (and the caustic net's pattern). Default 1.</summary>
    public uint Seed { get; set; } = 1;
}

/// <summary>
/// An optional thin-film rainbow sheen on the surface (<see cref="WaterLook.Sheen" />; OFF by default:
/// <see cref="Strength" /> 0): interference colours from a film whose thickness drifts over the water in broad bands and
/// grows with the waves' slope and height, so the colours shimmer where the water moves. A look, not physics: it is added
/// to the water's colour, scaled by how the scene is lit.
/// </summary>
public sealed class WaterSheen
{
    /// <summary>How strong the sheen is (0: off). Default 0.</summary>
    public float Strength { get; set; }

    /// <summary>Bands of film thickness per scene unit across the water. Default 0.35.</summary>
    public float Scale { get; set; } = 0.35f;

    /// <summary>How fast the colours drift, film cycles per second. Default 0.05.</summary>
    public float Drift { get; set; } = 0.05f;

    /// <summary>How much the slope thickens the film (colours change where the surface tilts). Default 4.</summary>
    public float SlopeGain { get; set; } = 4f;

    /// <summary>How much the height above the still level thickens it, per scene unit. Default 6.</summary>
    public float HeightGain { get; set; } = 6f;
}

/// <summary>
/// How a <see cref="WaterSurface" /> looks: absorption and scattering by the real depth of water, refraction, Fresnel
/// reflection, sun glints, the screen-space reflection switch, highlights of local lights, the sun's shadow, the soft
/// shore, caustics and the optional sheen. Lengths are scene units, colours linear RGB. Every default is the WebPlatform
/// renderer's.
/// </summary>
public sealed class WaterLook
{
    /// <summary>
    /// Absorption per scene unit of path through the water, linear RGB: red fades first, so deep water loses its red and the
    /// bottom turns blue-green. Default (0.45, 0.09, 0.05).
    /// </summary>
    public Vector3 Absorption { get; set; } = new Vector3(0.45f, 0.09f, 0.05f);

    /// <summary>The colour deep water turns (the light it scatters back), lit by the key light and the sky above. Default (0.01, 0.05, 0.08).</summary>
    public Vector3 ScatteringColor { get; set; } = new Vector3(0.01f, 0.05f, 0.08f);

    /// <summary>How fast that colour takes over, per unit of path. Default 0.12.</summary>
    public float Turbidity { get; set; } = 0.12f;

    /// <summary>How far slopes bend the view of the bottom (times the path through the water, capped at 2 units). Default 0.25.</summary>
    public float Refraction { get; set; } = 0.25f;

    /// <summary>Scales the Fresnel reflection (Schlick, F0 0.02). Default 1.</summary>
    public float Reflectivity { get; set; } = 1f;

    /// <summary>GGX roughness of the surface: the glints' size and how sharp reflections are. Default 0.06.</summary>
    public float Roughness { get; set; } = 0.06f;

    /// <summary>Scales the key light's highlight (the sun's glints; HDR, so they bloom). Default 1.</summary>
    public float SunGlint { get; set; } = 1f;

    /// <summary>The caustic net on the bottom; null for none (about 2 ms for both eyes on the development GPU). Default a <see cref="WaterCaustics" /> with its defaults.</summary>
    public WaterCaustics Caustics { get; set; } = new WaterCaustics();

    /// <summary>
    /// Reflect what is ON SCREEN by marching the captured depth (trees on the bank), with the environment behind; false
    /// reflects only the environment. Default true. COSTLY: about 13 ms of the default look's 20.6 ms for both eyes on
    /// the development GPU - turn it off on that class of GPU.
    /// </summary>
    public bool ScreenReflections { get; set; } = true;

    /// <summary>
    /// Highlights of the lighting's point lights and spotlights (at most <see cref="SceneLighting.MaxLocalLights" />, chosen
    /// as the model renderer chooses them; no spotlight shadows on the water). Default true.
    /// </summary>
    public bool LocalLightHighlights { get; set; } = true;

    /// <summary>The glints and caustics go dark in the sun's shadow (when the lighting's sun shadow is on). Default true.</summary>
    public bool ReceivesShadows { get; set; } = true;

    /// <summary>Water thinner than this (path through it) fades to clear, so the shoreline has no hard edge. Default 0.12.</summary>
    public float SoftShore { get; set; } = 0.12f;

    /// <summary>The optional thin-film sheen (off by default; null counts as off).</summary>
    public WaterSheen Sheen { get; set; } = new WaterSheen();
}
