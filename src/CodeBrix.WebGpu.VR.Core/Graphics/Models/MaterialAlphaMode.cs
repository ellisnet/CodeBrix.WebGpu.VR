namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// How a material treats alpha (the glTF alpha modes, plus the mesh renderer's original rule): used by
/// <see cref="ModelMaterial.AlphaMode" /> and by lit materials.
/// </summary>
public enum MaterialAlphaMode
{
    /// <summary>The original rule of lit materials: alpha-blended when the base colour's alpha is below 1, otherwise opaque with the alpha written as computed.</summary>
    Auto,

    /// <summary>Opaque: alpha is ignored and written as 1.</summary>
    Opaque,

    /// <summary>Alpha-tested: fragments below the alpha cutoff are discarded, the rest are opaque.</summary>
    Mask,

    /// <summary>Alpha-blended (straight alpha), drawn after the opaque draws with depth writes off.</summary>
    Blend,
}
