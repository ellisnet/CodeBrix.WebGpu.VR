using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// One tiled PBR ground material: textures made with the <c>CreateTexture*</c> methods (Poly Haven's layout: base
/// colour sRGB, normal map in the OpenGL convention, ARM = ambient occlusion / roughness / metallic, both linear), or
/// a plain colour (<see cref="Tint"/> with no textures).
/// </summary>
public sealed class GroundMaterial
{
    /// <summary>The base-colour texture (sRGB), or null for the plain <see cref="Tint"/>.</summary>
    public GpuTexture BaseColor { get; set; }

    /// <summary>The OpenGL-convention normal map (linear), or null.</summary>
    public GpuTexture Normal { get; set; }

    /// <summary>The ambient occlusion (R) / roughness (G) / metallic (B) texture (linear), or null.</summary>
    public GpuTexture Arm { get; set; }

    /// <summary>The metres one repetition of the textures covers. Default 1.</summary>
    public float TileSize { get; set; } = 1f;

    /// <summary>Multiplies the base colour (linear; white keeps the texture's colour; with no texture it IS the colour).</summary>
    public Color4 Tint { get; set; } = Color4.White;
}

/// <summary>
/// A flat square ground (<see cref="GraphicsContext.CreateGround"/>): <see cref="Size"/> metres on a side at
/// <see cref="Height"/>, centred on <see cref="Center"/> (x, z), covered with <see cref="Primary"/> and, where a smooth
/// noise pattern says so, <see cref="Secondary"/> (moss or leaf litter in patches of <see cref="PatchSize"/> metres).
/// Distant ground fades into the fog. A <see cref="Size"/> of 0 or less makes an ENDLESS ground that never shows an edge.
/// </summary>
public sealed class GroundSettings
{
    /// <summary>The centre of the square: world x and z.</summary>
    public Vector2 Center { get; set; }

    /// <summary>The side length in metres (0 or less: endless).</summary>
    public float Size { get; set; }

    /// <summary>The height (y) of the ground plane.</summary>
    public float Height { get; set; }

    /// <summary>The main material.</summary>
    public GroundMaterial Primary { get; set; } = new GroundMaterial { Tint = new Color4(0.3f, 0.3f, 0.3f) };

    /// <summary>A second material in patches, or null.</summary>
    public GroundMaterial Secondary { get; set; }

    /// <summary>The size of the patches in metres. Default 8.</summary>
    public float PatchSize { get; set; } = 8f;
}

/// <summary>
/// A ground kept on the GPU (<see cref="GraphicsContext.CreateGround"/>); <c>Scene.Ground = ground</c> switches to it
/// at no cost (two grounds made at the start make a level change free).
/// </summary>
public sealed class Ground : GraphicsResource
{
    internal Ground(VrSession session, ulong handle, GroundSettings settings)
        : base(session, handle, null)
    {
        Settings = settings;
    }

    /// <summary>The settings it was made with.</summary>
    public GroundSettings Settings { get; }

    /// <summary>Whether the native side has made it.</summary>
    public bool IsReady => !IsDisposed && Session.ResourceStatus(Handle) == 2;
}
