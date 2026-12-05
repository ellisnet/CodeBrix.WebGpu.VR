using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics.Water;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A wave field's picture laid over a whole <see cref="WaterSurface" /> (<see cref="WaterSurface.Field" />): the field's
/// column 0, row 0 at the surface's corner of least local X and Z, its columns along local X, its rows along local Z,
/// stretched to the surface's size. It refers to a native <see cref="WaveField" /> (<see cref="Of" />) or to a texture
/// holding such a picture.
/// </summary>
public sealed class WaterField
{
    /// <summary>A picture over the surface from a texture.</summary>
    /// <param name="texture">An RGBA16Float picture laid out as a wave field's (per texel the height, dh/dx, dh/dy and the Laplacian). Not owned.</param>
    /// <param name="size">The field's extent in field units.</param>
    public WaterField(GpuTexture texture, Vector2 size)
    {
        Texture = texture ?? throw new ArgumentNullException(nameof(texture));
        Size = size;
    }

    private WaterField(WaveField field)
    {
        WaveField = field;
        Size = field.Size;
    }

    /// <summary>The wave field shown, or null for a texture's picture. Not owned.</summary>
    public WaveField WaveField { get; }

    /// <summary>The texture shown, or null for a wave field. Not owned.</summary>
    public GpuTexture Texture { get; }

    /// <summary>The field's extent in field units (<see cref="WaveField.Size" />): what <see cref="WaterSurface.FieldPoint" /> maps to, and how the field's slopes are scaled onto the surface.</summary>
    public Vector2 Size { get; set; }

    /// <summary>Multiplies the field's heights (and slopes) on the surface. Default 1.</summary>
    public float HeightScale { get; set; } = 1f;

    /// <summary>Moves the grid's vertices by the heights too (else only the normals change). Default true.</summary>
    public bool Displace { get; set; } = true;

    /// <summary>The field's picture over the surface: the field and its size, height scale 1, displacement on.</summary>
    /// <param name="field">The wave field.</param>
    /// <returns>The water field.</returns>
    public static WaterField Of(WaveField field)
    {
        ArgumentNullException.ThrowIfNull(field);
        return new WaterField(field);
    }
}

/// <summary>
/// One rectangle of water in a 3D scene, drawn by the native water renderer once registered with the scene
/// (<c>Scene.Add(surface)</c>; its property changes are sent by <see cref="Commit" />). It is a SURFACE, not a fluid: a grid of
/// <see cref="Grid" /> x <see cref="Grid" /> quads at the still water level, moved by a wave field's heights and by
/// open-water waves, its normals from both plus fine ripples, and every pixel's colour worked out from the scene captured
/// behind it, per eye (the most expensive feature of the scene: it costs nothing unless a surface is in it). A <see cref="WaterMask" /> gives it another shape
/// inside its rectangle; a <see cref="Flow" /> carries its fine detail along (a river).
/// </summary>
/// <remarks>
/// The CPU answers (<see cref="FieldPoint" />, <see cref="HeightAt" />, <see cref="NormalAt" />, <see cref="OpacityAt" />)
/// let an application stir the water with a controller's ray and float things on it.
/// </remarks>
public sealed partial class WaterSurface
{
    /// <summary>The most quads per side.</summary>
    public const int MaxGrid = 512;

    /// <summary>The still surface's centre; its Y is the water level. Default zero.</summary>
    public Vector3 Center { get; set; }

    /// <summary>The extent along local X and Z (before rotation), scene units. Default (10, 10).</summary>
    public Vector2 Size { get; set; } = new Vector2(10f, 10f);

    /// <summary>The rotation about +Y, radians. Default 0.</summary>
    public float Rotation { get; set; }

    /// <summary>Quads per side of the drawn grid, 1 to <see cref="MaxGrid" /> (1: one flat quad). Default 64.</summary>
    public int Grid { get; set; } = 64;

    /// <summary>A wave field over the whole surface, or null (the default).</summary>
    public WaterField Field { get; set; }

    /// <summary>Open-water waves (in WORLD x and z, so neighbouring surfaces share them), or null (the default).</summary>
    public OpenWaterWaves OpenWaves { get; set; }

    /// <summary>Fine procedural ripples everywhere (null counts as none).</summary>
    public WaterDetail Detail { get; set; } = new WaterDetail();

    /// <summary>How it looks (null counts as the defaults).</summary>
    public WaterLook Look { get; set; } = new WaterLook();

    /// <summary>Where inside the rectangle there is water (a round pool, a pond's outline); null (the default): all of it. Not owned.</summary>
    public WaterMask Mask { get; set; }

    /// <summary>
    /// The flow, world units per second along world x and z (a river, a channel): it carries the detail ripples, the caustic
    /// net and the sheen's bands downstream (exact in time, no jump however long it runs). The wave field and the
    /// open-water waves do not flow: the field is a picture fixed to the surface and its shores, and the open-water waves
    /// travel at their own speeds in world space. A flow that is not finite counts as zero. Default zero.
    /// </summary>
    public Vector2 Flow { get; set; }

    /// <summary>One quad's side in scene units (the larger of the two), what decides which open-water waves move the vertices.</summary>
    public float GridCell => MathF.Max(Size.X, Size.Y) / Math.Max(Grid, 1);

    /// <summary>The extent of the field units <see cref="FieldPoint" /> maps to: the field's, or the surface's own size without a field.</summary>
    private Vector2 FieldSize => Field?.Size ?? Size;

    /// <summary>
    /// Where a picking ray meets the STILL surface, in the field units of its <see cref="Field" /> (or of a field of the
    /// surface's own size without one), (0, 0) at the field's column 0, row 0 - for stirring a <see cref="WaveField" />
    /// and for <see cref="WaveField.Drop" />. Null when the ray misses the rectangle, runs parallel to it or meets it
    /// behind its origin, or meets it where a mask with CPU coverage leaves no water (<see cref="OpacityAt" /> 0; a mask
    /// without it is not consulted). For example
    /// <c>field.StirMove(id, surface.FieldPoint(new Ray(pose.Position, pose.Forward)))</c>.
    /// </summary>
    /// <param name="ray">The ray.</param>
    /// <returns>The field point, or null.</returns>
    public Vector2? FieldPoint(Ray ray)
    {
        if (MathF.Abs(ray.Direction.Y) < 1e-8f) return null;
        float t = (Center.Y - ray.Origin.Y) / ray.Direction.Y;
        if (float.IsNaN(t) || t < 0f) return null;
        Vector3 hit = ray.Origin + (ray.Direction * t);
        Vector3 local = WaterMath.RotateY(hit - Center, -Rotation);
        Vector2 half = Size * 0.5f;
        if (MathF.Abs(local.X) > half.X || MathF.Abs(local.Z) > half.Y) return null;
        if (Mask != null && Mask.OpacityAt(ToMask(hit)) <= 0f) return null;
        return ToField(hit);
    }

    /// <summary>A world point's place in field units (as <see cref="FieldPoint" />, without the bounds check; its height is ignored).</summary>
    /// <param name="world">The world point.</param>
    /// <returns>The field point.</returns>
    public Vector2 ToField(Vector3 world)
    {
        Vector3 local = WaterMath.RotateY(world - Center, -Rotation);
        Vector2 size = Vector2.Max(Size, new Vector2(1e-6f));
        return (new Vector2(local.X, local.Z) + (size * 0.5f)) / size * FieldSize;
    }

    /// <summary>
    /// A world point's place in the mask's 0..1 coordinates (<see cref="WaterCoverage" />: u along local X, v along local
    /// Z, (0, 0) at the corner of least local X and Z; its height is ignored; outside 0..1 off the rectangle).
    /// </summary>
    /// <param name="world">The world point.</param>
    /// <returns>The mask point.</returns>
    public Vector2 ToMask(Vector3 world)
    {
        Vector3 local = WaterMath.RotateY(world - Center, -Rotation);
        Vector2 size = Vector2.Max(Size, new Vector2(1e-6f));
        return (new Vector2(local.X, local.Z) + (size * 0.5f)) / size;
    }

    /// <summary>A field point's place in the world, on the still surface.</summary>
    /// <param name="field">The field point.</param>
    /// <returns>The world point.</returns>
    public Vector3 ToWorld(Vector2 field)
    {
        Vector2 local = (field / Vector2.Max(FieldSize, new Vector2(1e-6f)) * Size) - (Size * 0.5f);
        return Center + WaterMath.RotateY(new Vector3(local.X, 0f, local.Y), Rotation);
    }

    /// <summary>
    /// How much water is drawn above the world point (x, z), 0..1: 0 off the rectangle and where the mask leaves no water,
    /// the mask's edge fade, 1 elsewhere (everywhere on the rectangle without a mask, or with a mask without CPU coverage) -
    /// so as not to float things on land. The soft shore (which depends on the scene's depth) is not included.
    /// </summary>
    /// <param name="x">World x.</param>
    /// <param name="z">World z.</param>
    /// <returns>The opacity.</returns>
    public float OpacityAt(float x, float z)
    {
        Vector2 uv = ToMask(new Vector3(x, Center.Y, z));
        if (!(uv.X >= 0f && uv.X <= 1f) || !(uv.Y >= 0f && uv.Y <= 1f)) return 0f;
        return Mask == null ? 1f : Mask.OpacityAt(uv);
    }

    /// <summary>
    /// The surface's height above the world point (x, z) at <paramref name="seconds" />: the water level plus the
    /// open-water waves' height there - to float things. The WAVE FIELD's heights are not included: they live on the GPU
    /// (a <see cref="CpuWaveField" /> driven the same way answers them on the CPU). Neither the rectangle nor the mask is consulted: anywhere it answers the
    /// height the water would have there (<see cref="OpacityAt" /> says whether water is drawn); the flow does not move the
    /// open-water waves.
    /// </summary>
    /// <param name="x">World x.</param>
    /// <param name="z">World z.</param>
    /// <param name="seconds">The time (the native scene time the surface is drawn with: seconds since the session opened).</param>
    /// <returns>The height.</returns>
    public float HeightAt(float x, float z, double seconds) => Center.Y + (OpenWaves?.HeightAt(x, z, seconds) ?? 0f);

    /// <summary>
    /// The surface's unit normal above the world point (x, z) at <paramref name="seconds" />, from the open-water waves (+Y
    /// without them; the wave field is not included) - to tilt a floating thing. Like <see cref="HeightAt" />, it does not
    /// consult the rectangle or the mask.
    /// </summary>
    /// <param name="x">World x.</param>
    /// <param name="z">World z.</param>
    /// <param name="seconds">The time.</param>
    /// <returns>The normal.</returns>
    public Vector3 NormalAt(float x, float z, double seconds) => OpenWaves?.NormalAt(x, z, seconds) ?? Vector3.UnitY;

    /// <summary>
    /// Sends the surface's properties as they are now (a command): its place, size, grid, field, waves, detail, look,
    /// mask (with its threshold) and flow. Changing a property sends nothing until this is called.
    /// </summary>
    public void Commit() => OnCommit();

    /// <summary>Called by <see cref="Commit" />: sends the surface's state.</summary>
    partial void OnCommit();
}
