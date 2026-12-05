namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// One of the five texture slots of a <see cref="ModelMaterial" />, in the order the model shader binds them (texture
/// binding = slot number + 1, sampler binding = slot number + 6).
/// </summary>
public enum ModelTextureKind
{
    /// <summary>The base colour texture (<see cref="ModelMaterial.BaseColorTexture" />; sRGB).</summary>
    BaseColor,

    /// <summary>The metallic-roughness texture (<see cref="ModelMaterial.MetallicRoughnessTexture" />; linear, roughness in G, metallic in B).</summary>
    MetallicRoughness,

    /// <summary>The normal texture (<see cref="ModelMaterial.NormalTexture" />; linear, tangent space).</summary>
    Normal,

    /// <summary>The occlusion texture (<see cref="ModelMaterial.OcclusionTexture" />; linear, occlusion in R).</summary>
    Occlusion,

    /// <summary>The emissive texture (<see cref="ModelMaterial.EmissiveTexture" />; sRGB).</summary>
    Emissive,
}
