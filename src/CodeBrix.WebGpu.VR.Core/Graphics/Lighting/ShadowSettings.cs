using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// The width and height of a model-renderer shadow map, in texels (each value is its texel count). Larger maps give
/// sharper shadows over a larger region, at 4 bytes a texel of GPU memory (1024: 4 MB, 2048: 16 MB, 4096: 64 MB; the
/// spotlights' map holds four such layers).
/// </summary>
public enum ShadowMapSize
{
    /// <summary>1024 x 1024 (the spotlights' default).</summary>
    Size1024 = 1024,

    /// <summary>2048 x 2048 (the sun's default).</summary>
    Size2048 = 2048,

    /// <summary>4096 x 4096.</summary>
    Size4096 = 4096,
}

/// <summary>
/// The shadow of the sun - the KEY light of <see cref="SceneLighting" /> (<see cref="SceneLighting.LightDirection" />) -
/// drawn by the native renderer (the lighting's sun shadow settings). Off by default, and no shadow pass runs unless it
/// is on. On, the renderer draws the instances that cast shadows into a shadow map seen from the sun before it draws
/// them, and the parts that receive shadows are darkened where the map says something is between them and the sun.
/// </summary>
/// <remarks>
/// <para>
/// ONE REGION: the map covers a box in world space (<see cref="RegionMin" />..<see cref="RegionMax" />); outside it nothing
/// is in shadow from the sun. Things outside the box still cast into it when they are between it and the sun (up to
/// twice the box's diagonal towards the sun). Only the key light casts; the additional directional lights do not. Keep
/// the box as small as the scene allows: a texel of the map is the box's width over the map size.
/// </para>
/// <para>
/// CASCADES (<see cref="Cascades" />, default 1: one map over the whole region): with 2 to <see cref="MaxCascades" /> the
/// view is cut in depth into that many slices out to <see cref="CascadeReach" />, and each slice has a map of its own
/// (<see cref="MapSize" /> each), fitted around that slice inside the region - small and sharp near the head, larger
/// further away. In a headset the slices are fitted to the union of both eyes' views. The region still bounds what casts and receives; beyond the reach nothing is in the sun's
/// shadow. The maps move with the camera in whole texels and keep their size as it turns, so the shadows' edges do not
/// crawl. Each cascade is one more shadow pass (its own culling and draw calls) and one more map of GPU memory.
/// </para>
/// <para>Sent with the scene's lighting (<see cref="Scene.ApplyLighting" />). The bias against shadow acne is fixed, not a setting.</para>
/// </remarks>
public sealed class SunShadowSettings
{
    /// <summary>The most cascades the sun's shadow has.</summary>
    public const int MaxCascades = 4;

    /// <summary>True to draw the sun's shadow. Default false.</summary>
    public bool Enabled { get; set; }

    /// <summary>The shadow map's size (each cascade's). Default <see cref="ShadowMapSize.Size2048" />.</summary>
    public ShadowMapSize MapSize { get; set; } = ShadowMapSize.Size2048;

    /// <summary>The lowest corner of the region the shadow covers, world space. Default (-10, -10, -10).</summary>
    public Vector3 RegionMin { get; set; } = new Vector3(-10f);

    /// <summary>The highest corner of the region. Default (10, 10, 10). Keep the region as small as the scene allows: the map's texels are spread over it.</summary>
    public Vector3 RegionMax { get; set; } = new Vector3(10f);

    /// <summary>
    /// How many samples of the map are averaged per pixel - how soft the shadow's edge is: 1 (one filtered sample: a hard
    /// edge), 4, 9 (default), 16 or 25; other values round to the nearest square (a square grid of samples one texel
    /// apart; 0 or less counts as 1, above 25 as 25).
    /// </summary>
    public int Softness { get; set; } = 9;

    /// <summary>
    /// How dark the shadow is, 0 (no shadow) to 1 (none of the sun's light; default). Ambient and image-based light are
    /// never shadowed, so even at 1 a shadow shows the ambient light.
    /// </summary>
    public float Strength { get; set; } = 1f;

    /// <summary>
    /// How many maps the shadow is drawn in: 1 (default) one map over the whole region (the three cascade settings below
    /// are then not used); 2 to <see cref="MaxCascades" /> one map per slice of the camera's view in depth. 0 or less
    /// counts as 1, above 4 as 4.
    /// </summary>
    public int Cascades { get; set; } = 1;

    /// <summary>
    /// How far from the camera the cascades reach, in world units of depth along the camera's view direction; beyond it
    /// nothing is in the sun's shadow. Default <see cref="float.PositiveInfinity" />: as far as the region (the distance
    /// from the camera to the region's furthest corner, rounded up in steps of about a fifth so that the cascades do not
    /// change size while the camera moves a little); a value that is not a positive number counts the same. Never beyond
    /// the region or the camera's far plane. The smaller the reach, the sharper every cascade.
    /// </summary>
    public float CascadeReach { get; set; } = float.PositiveInfinity;

    /// <summary>
    /// Where the slices are cut between the camera and the reach: 0 in equal steps, 1 in equal ratios (each slice the same
    /// number of times deeper than the one before: the finest near the camera), between a mix of the two. Default 0.7.
    /// </summary>
    public float CascadeSplitWeight { get; set; } = 0.7f;

    /// <summary>
    /// The share of each slice's depth, at its far end, over which its shadow blends into the next one's (the last slice's
    /// fades out towards the reach), 0 (a hard switch) to 0.5. Default 0.1. A point in a band reads two maps.
    /// </summary>
    public float CascadeBlend { get; set; } = 0.1f;

    /// <summary>The number of cascades drawn: <see cref="Cascades" /> limited to 1..<see cref="MaxCascades" />.</summary>
    internal int CascadeCount => Cascades < 1 ? 1 : Cascades > MaxCascades ? MaxCascades : Cascades;

    /// <summary>
    /// The sun's shadow switched ON over the region <paramref name="min" />..<paramref name="max" /> (for example a
    /// model's bounds placed in the world), with the other defaults.
    /// </summary>
    /// <param name="min">The region's lowest corner.</param>
    /// <param name="max">The region's highest corner.</param>
    /// <returns>New settings.</returns>
    public static SunShadowSettings Covering(Vector3 min, Vector3 max) => new SunShadowSettings { Enabled = true, RegionMin = min, RegionMax = max };

    /// <summary>
    /// Sets <see cref="Cascades" /> and <see cref="CascadeReach" /> on THESE settings and returns them, for one-line set-up:
    /// <c>SunShadowSettings.Covering(min, max).WithCascades(4, 400f)</c>.
    /// </summary>
    /// <param name="cascades">The cascades (2 to <see cref="MaxCascades" />; 1 for the single map).</param>
    /// <param name="reach">How far they reach from the camera (<see cref="float.PositiveInfinity" />: as far as the region).</param>
    /// <returns>These settings.</returns>
    public SunShadowSettings WithCascades(int cascades, float reach)
    {
        Cascades = cascades;
        CascadeReach = reach;
        return this;
    }
}

/// <summary>
/// The shadows of the spotlights that cast them (<see cref="SpotLight.CastsShadows" />), drawn by the native renderer
/// (the lighting's spotlight shadow settings). At most <see cref="SceneLighting.MaxShadowedSpotlights" /> spotlights cast
/// shadows at once - the first casting spotlights among the chosen local lights, most important first; the others still
/// light, without shadows. Each has one layer of one shadow map; the map sees the spot's whole cone (up to
/// 85 degrees from its axis) out to its range.
/// </summary>
public sealed class SpotShadowSettings
{
    /// <summary>The size of each spotlight's shadow map. Default <see cref="ShadowMapSize.Size1024" />.</summary>
    public ShadowMapSize MapSize { get; set; } = ShadowMapSize.Size1024;

    /// <summary>Samples averaged per pixel (as <see cref="SunShadowSettings.Softness" />). Default 9.</summary>
    public int Softness { get; set; } = 9;

    /// <summary>How dark the shadow is, 0 to 1 (as <see cref="SunShadowSettings.Strength" />). Default 1.</summary>
    public float Strength { get; set; } = 1f;
}
