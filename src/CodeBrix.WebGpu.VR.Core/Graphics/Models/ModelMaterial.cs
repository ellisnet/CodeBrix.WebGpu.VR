using System;
using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// One texture reference of a <see cref="ModelMaterial" />: the texture (one of the model's own, which live inside the
/// model on the native side, or one put in by <see cref="Model.SetMaterialTexture" />), its sampler, the texture-coordinate set
/// and the KHR_texture_transform (identity when absent; its texCoord override is already applied to
/// <see cref="TexCoord" />).
/// </summary>
public readonly struct ModelTextureSlot
{
    /// <summary>Creates a slot.</summary>
    /// <param name="texture">The texture.</param>
    /// <param name="sampler">The sampler.</param>
    /// <param name="texCoord">The texture-coordinate set.</param>
    /// <param name="transform">The transform.</param>
    /// <param name="hasTransform">True when the file gave a transform.</param>
    /// <param name="textureIndex">The glTF texture index.</param>
    internal ModelTextureSlot(GpuTexture texture, SamplerDescription sampler, int texCoord, Matrix3x2 transform, bool hasTransform, int textureIndex)
    {
        Texture = texture;
        Sampler = sampler;
        TexCoord = texCoord;
        Transform = transform;
        HasTransform = hasTransform;
        TextureIndex = textureIndex;
    }

    /// <summary>The texture, or null when the slot is empty (or its image could not be decoded - see <see cref="Model.Warnings" />).</summary>
    public GpuTexture Texture { get; }

    /// <summary>The sampler (wrap modes and filters from the glTF sampler), or null for an empty slot.</summary>
    public SamplerDescription Sampler { get; }

    /// <summary>The texture-coordinate set (0 = TEXCOORD_0, 1 = TEXCOORD_1).</summary>
    public int TexCoord { get; }

    /// <summary>The texture-coordinate transform (<c>Vector2.Transform(uv, Transform)</c>), identity when none.</summary>
    public Matrix3x2 Transform { get; }

    /// <summary>True when the file gave a KHR_texture_transform.</summary>
    public bool HasTransform { get; }

    /// <summary>The glTF texture index, or -1 for an empty slot (and for a texture put by <see cref="Model.SetMaterialTexture" /> into a slot the file left empty).</summary>
    public int TextureIndex { get; }

    /// <summary>True when the slot names a texture (from the file, or put in by <see cref="Model.SetMaterialTexture" />).</summary>
    public bool IsPresent => TextureIndex >= 0 || Texture != null;

    /// <summary>The empty slot.</summary>
    internal static ModelTextureSlot Empty => new ModelTextureSlot(null, null, 0, Matrix3x2.Identity, false, -1);

    /// <summary>This slot with another texture: the sampler, texture-coordinate set, transform and glTF index stay.</summary>
    /// <param name="texture">The texture.</param>
    /// <returns>The slot.</returns>
    internal ModelTextureSlot WithTexture(GpuTexture texture) => new ModelTextureSlot(texture, Sampler, TexCoord, Transform, HasTransform, TextureIndex);
}

/// <summary>
/// A glTF material, captured completely as metallic-roughness parameters. The native renderer reads what it supports;
/// <see cref="ApproximatedFeatures" /> lists the extensions that are captured but only approximated. The native side
/// receives the materials with the model's data when the model is loaded, so for a loaded model the values here are
/// read-only: every setter of a loaded model's material throws <see cref="InvalidOperationException" />. Textures go
/// in with <see cref="Model.SetMaterialTexture" />, texture-coordinate transforms with
/// <see cref="Model.SetMaterialTextureTransform" />.
/// </summary>
public sealed class ModelMaterial
{
    internal ModelMaterial(int index, string name)
    {
        Index = index;
        Name = name;
    }

    /// <summary>The index in <see cref="Model.Materials" />, or -1 for the glTF default material.</summary>
    public int Index { get; }

    /// <summary>The name, or null.</summary>
    public string Name { get; }

    /// <summary>baseColorFactor (linear RGBA). Default white.</summary>
    public Vector4 BaseColorFactor { get; set { ThrowIfLocked(); field = value; } } = Vector4.One;

    /// <summary>baseColorTexture (sRGB texture).</summary>
    public ModelTextureSlot BaseColorTexture { get; internal set; } = ModelTextureSlot.Empty;

    /// <summary>metallicFactor. Default 1.</summary>
    public float MetallicFactor { get; set { ThrowIfLocked(); field = value; } } = 1f;

    /// <summary>roughnessFactor. Default 1.</summary>
    public float RoughnessFactor { get; set { ThrowIfLocked(); field = value; } } = 1f;

    /// <summary>metallicRoughnessTexture (linear; roughness in G, metallic in B).</summary>
    public ModelTextureSlot MetallicRoughnessTexture { get; internal set; } = ModelTextureSlot.Empty;

    /// <summary>normalTexture (linear, tangent space).</summary>
    public ModelTextureSlot NormalTexture { get; internal set; } = ModelTextureSlot.Empty;

    /// <summary>normalTexture.scale. Default 1.</summary>
    public float NormalScale { get; set { ThrowIfLocked(); field = value; } } = 1f;

    /// <summary>occlusionTexture (linear; occlusion in R).</summary>
    public ModelTextureSlot OcclusionTexture { get; internal set; } = ModelTextureSlot.Empty;

    /// <summary>occlusionTexture.strength. Default 1.</summary>
    public float OcclusionStrength { get; set { ThrowIfLocked(); field = value; } } = 1f;

    /// <summary>emissiveFactor (linear RGB). Default black.</summary>
    public Vector3 EmissiveFactor { get; set { ThrowIfLocked(); field = value; } }

    /// <summary>KHR_materials_emissive_strength. Default 1.</summary>
    public float EmissiveStrength { get; set { ThrowIfLocked(); field = value; } } = 1f;

    /// <summary>emissiveTexture (sRGB).</summary>
    public ModelTextureSlot EmissiveTexture { get; internal set; } = ModelTextureSlot.Empty;

    /// <summary>alphaMode (OPAQUE, MASK, BLEND). Default <see cref="MaterialAlphaMode.Opaque" />.</summary>
    public MaterialAlphaMode AlphaMode { get; set { ThrowIfLocked(); field = value; } } = MaterialAlphaMode.Opaque;

    /// <summary>alphaCutoff (used by MASK). Default 0.5.</summary>
    public float AlphaCutoff { get; set { ThrowIfLocked(); field = value; } } = 0.5f;

    /// <summary>doubleSided. Default false.</summary>
    public bool DoubleSided { get; set { ThrowIfLocked(); field = value; } }

    /// <summary>KHR_materials_unlit: the base colour is shown without lighting.</summary>
    public bool Unlit { get; set { ThrowIfLocked(); field = value; } }

    /// <summary>KHR_materials_ior. Default 1.5.</summary>
    public float IndexOfRefraction { get; set { ThrowIfLocked(); field = value; } } = 1.5f;

    /// <summary>KHR_materials_clearcoat factor (0 = none). Approximated.</summary>
    public float ClearCoatFactor { get; set { ThrowIfLocked(); field = value; } }

    /// <summary>KHR_materials_clearcoat roughness. Approximated.</summary>
    public float ClearCoatRoughness { get; set { ThrowIfLocked(); field = value; } }

    /// <summary>KHR_materials_specular factor. Default 1. Approximated.</summary>
    public float SpecularFactor { get; set { ThrowIfLocked(); field = value; } } = 1f;

    /// <summary>KHR_materials_specular colour. Default white. Approximated.</summary>
    public Vector3 SpecularColor { get; set { ThrowIfLocked(); field = value; } } = Vector3.One;

    /// <summary>KHR_materials_transmission factor (0 = none). Approximated.</summary>
    public float TransmissionFactor { get; set { ThrowIfLocked(); field = value; } }

    /// <summary>
    /// True when the emissive is multiplied by the vertex colour (COLOR_0), so one material carries many lamp colours.
    /// Default false (the file never sets it).
    /// </summary>
    /// <exception cref="InvalidOperationException">Set on a loaded model's material (the native side has its copy).</exception>
    public bool EmissiveVertexColor { get; set { ThrowIfLocked(); field = value; } }

    /// <summary>The extensions on this material that are captured but only approximated by the renderer (for example "KHR_materials_clearcoat").</summary>
    public IReadOnlyList<string> ApproximatedFeatures { get; internal set; } = Array.Empty<string>();

    /// <summary>True when the base colour is alpha-blended.</summary>
    public bool IsTranslucent => AlphaMode == MaterialAlphaMode.Blend;

    /// <summary>The model whose material this is (set when the model is made; null while loading).</summary>
    internal Model Owner { get; set; }

    /// <summary>One texture slot by kind (<see cref="BaseColorTexture" />, <see cref="MetallicRoughnessTexture" />, ...).</summary>
    /// <param name="kind">The slot.</param>
    /// <returns>The slot.</returns>
    /// <exception cref="ArgumentOutOfRangeException">The kind is not a slot.</exception>
    public ModelTextureSlot GetTextureSlot(ModelTextureKind kind) => kind switch
    {
        ModelTextureKind.BaseColor => BaseColorTexture,
        ModelTextureKind.MetallicRoughness => MetallicRoughnessTexture,
        ModelTextureKind.Normal => NormalTexture,
        ModelTextureKind.Occlusion => OcclusionTexture,
        ModelTextureKind.Emissive => EmissiveTexture,
        _ => throw new ArgumentOutOfRangeException(nameof(kind), kind, "Not a material texture slot."),
    };

    /// <summary>Replaces one texture slot (the model checks the lock first).</summary>
    /// <param name="kind">The slot.</param>
    /// <param name="slot">The new slot.</param>
    internal void SetTextureSlot(ModelTextureKind kind, ModelTextureSlot slot)
    {
        switch (kind)
        {
            case ModelTextureKind.BaseColor: BaseColorTexture = slot; break;
            case ModelTextureKind.MetallicRoughness: MetallicRoughnessTexture = slot; break;
            case ModelTextureKind.Normal: NormalTexture = slot; break;
            case ModelTextureKind.Occlusion: OcclusionTexture = slot; break;
            case ModelTextureKind.Emissive: EmissiveTexture = slot; break;
            default: throw new ArgumentOutOfRangeException(nameof(kind), kind, "Not a material texture slot.");
        }
    }

    private void ThrowIfLocked()
    {
        if (Owner != null && Owner.MaterialsLocked)
        {
            throw new InvalidOperationException(this + " of model '" + Owner.Label + "' cannot change: the native side received the materials with the model's data when it was loaded. Put textures in with Model.SetMaterialTexture and change texture-coordinate transforms with Model.SetMaterialTextureTransform.");
        }
    }

    /// <summary>The name and index.</summary>
    /// <returns>For example <c>ModelMaterial 2 'colormap'</c>.</returns>
    public override string ToString() => "ModelMaterial " + Index + (Name == null ? string.Empty : " '" + Name + "'");
}
