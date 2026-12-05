using System;
using System.Collections.Generic;
using System.Numerics;
using System.Runtime.InteropServices;
using CodeBrix.WebGpu.VR.Graphics.Cbmd;

namespace CodeBrix.WebGpu.VR.Graphics.Loading;

/// <summary>
/// Turns loaded model content (<see cref="ModelContent" />) into the model data of the CodeBrix model data format and
/// writes one blob (<see cref="ModelDataWriter" />): the form in which models cross to the native library. Every field
/// maps one to one; a texture slot names the model's texture by its position in the model's distinct textures, a
/// sampler by its position in the model's distinct samplers (the same numbering the glTF loader made).
/// </summary>
internal static class CbmdConversion
{
    /// <summary>Writes models and the textures of their load as one blob.</summary>
    /// <param name="models">The models (in blob order).</param>
    /// <param name="textures">The load's textures (in blob order).</param>
    /// <returns>The blob.</returns>
    public static byte[] Write(IReadOnlyList<ModelContent> models, SharedTextures textures) => ModelDataWriter.Write(ToSet(models, textures));

    /// <summary>The model data set of models and the textures of their load.</summary>
    /// <param name="models">The models.</param>
    /// <param name="textures">The load's textures.</param>
    /// <returns>The set.</returns>
    public static ModelDataSet ToSet(IReadOnlyList<ModelContent> models, SharedTextures textures)
    {
        ModelDataSet set = new ModelDataSet();
        set.Textures.AddRange(textures.Data);
        foreach (ModelContent model in models) set.Models.Add(ToData(model));
        return set;
    }

    /// <summary>One model's data.</summary>
    /// <param name="content">The content.</param>
    /// <returns>The model data.</returns>
    public static ModelData ToData(ModelContent content)
    {
        ModelData data = new ModelData
        {
            Name = content.Name,
            Vertices = content.Vertices,
            Indices = content.Indices,
            IndexFormat = content.WideIndices ? ModelIndexFormat.Uint32 : ModelIndexFormat.Uint16,
            SkinVertices = content.SkinVertices.Length == 0 ? null : content.SkinVertices,
        };
        if (content.VertexCount == 0) data.IndexFormat = ModelIndexFormat.Uint32;
        foreach (ModelMaterial material in content.Materials) data.Materials.Add(Material(material, content));
        data.DefaultMaterial = Material(content.DefaultMaterial, content);
        foreach (ModelMesh mesh in content.Meshes) data.Meshes.Add(Mesh(mesh));
        foreach (ModelNode node in content.Nodes) data.Nodes.Add(Node(node));
        data.RootNodes.AddRange(content.RootNodes);
        foreach (ModelSkin skin in content.Skins)
        {
            ModelSkinData skinData = new ModelSkinData { Name = skin.Name, Skeleton = skin.Skeleton };
            skinData.Joints.AddRange(skin.Joints.ToArray());
            skinData.InverseBindMatrices.AddRange(skin.InverseBindMatrices.ToArray());
            data.Skins.Add(skinData);
        }

        foreach (ModelAnimation animation in content.Animations)
        {
            ModelAnimationData clip = new ModelAnimationData { Name = animation.Name };
            foreach (ModelAnimationChannel channel in animation.ChannelArray)
            {
                clip.Channels.Add(new ModelAnimationChannelData
                {
                    Node = channel.Node,
                    Path = channel.Path,
                    Interpolation = channel.Interpolation,
                    ComponentCount = channel.ComponentCount,
                    Times = channel.TimeArray,
                    Values = channel.ValueArray,
                });
            }

            data.Animations.Add(clip);
        }

        data.Textures.AddRange(content.SetTextures);
        foreach (SamplerDescription sampler in content.Samplers) data.Samplers.Add(Sampler(sampler));
        data.Warnings.AddRange(content.Warnings);
        return data;
    }

    private static ModelMaterialData Material(ModelMaterial material, ModelContent content) => new ModelMaterialData
    {
        Index = material.Index,
        Name = material.Name,
        BaseColorFactor = material.BaseColorFactor,
        BaseColorTexture = Slot(material.BaseColorTexture, content),
        MetallicFactor = material.MetallicFactor,
        RoughnessFactor = material.RoughnessFactor,
        MetallicRoughnessTexture = Slot(material.MetallicRoughnessTexture, content),
        NormalTexture = Slot(material.NormalTexture, content),
        NormalScale = material.NormalScale,
        OcclusionTexture = Slot(material.OcclusionTexture, content),
        OcclusionStrength = material.OcclusionStrength,
        EmissiveFactor = material.EmissiveFactor,
        EmissiveStrength = material.EmissiveStrength,
        EmissiveTexture = Slot(material.EmissiveTexture, content),
        AlphaMode = material.AlphaMode switch
        {
            MaterialAlphaMode.Mask => CbmdAlphaMode.Mask,
            MaterialAlphaMode.Blend => CbmdAlphaMode.Blend,
            _ => CbmdAlphaMode.Opaque,
        },
        AlphaCutoff = material.AlphaCutoff,
        DoubleSided = material.DoubleSided,
        Unlit = material.Unlit,
        IndexOfRefraction = material.IndexOfRefraction,
        ClearCoatFactor = material.ClearCoatFactor,
        ClearCoatRoughness = material.ClearCoatRoughness,
        SpecularFactor = material.SpecularFactor,
        SpecularColor = material.SpecularColor,
        TransmissionFactor = material.TransmissionFactor,
        ApproximatedFeatures = new List<string>(material.ApproximatedFeatures),
    };

    private static ModelTextureSlotData Slot(ModelTextureSlot slot, ModelContent content)
    {
        int texture = slot.Texture == null ? -1 : Array.IndexOf(content.Textures, slot.Texture);
        int sampler = texture < 0 || slot.Sampler == null ? -1 : Array.IndexOf(content.Samplers, slot.Sampler);
        return new ModelTextureSlotData
        {
            Texture = texture,
            Sampler = sampler,
            TexCoord = slot.TexCoord,
            HasTransform = slot.HasTransform,
            Transform = slot.Transform,
            TextureIndex = slot.TextureIndex,
        };
    }

    private static ModelMeshData Mesh(ModelMesh mesh)
    {
        ModelMeshData data = new ModelMeshData { Name = mesh.Name, DefaultMorphWeights = mesh.DefaultMorphWeights.ToArray() };
        foreach (ModelPrimitive primitive in mesh.Primitives)
        {
            ModelPrimitiveData p = new ModelPrimitiveData
            {
                Material = primitive.Material?.Index ?? -1,
                FirstIndex = primitive.FirstIndex,
                IndexCount = primitive.IndexCount,
                BaseVertex = primitive.BaseVertex,
                VertexCount = primitive.VertexCount,
                SkinBaseVertex = primitive.SkinBaseVertex,
                BoundsMin = primitive.BoundsMin,
                BoundsMax = primitive.BoundsMax,
                HasVertexColors = primitive.HasVertexColors,
                HasTexCoord1 = primitive.HasTexCoord1,
                HasTangents = primitive.HasTangents,
                TangentsGenerated = primitive.TangentsGenerated,
                NormalsGenerated = primitive.NormalsGenerated,
            };
            foreach (ModelMorphTarget target in primitive.MorphTargets)
            {
                p.MorphTargets.Add(new ModelMorphTargetData { PositionDeltas = ToArray(target.PositionDeltas), NormalDeltas = ToArray(target.NormalDeltas), TangentDeltas = ToArray(target.TangentDeltas) });
            }

            data.Primitives.Add(p);
        }

        return data;
    }

    private static ModelNodeData Node(ModelNode node)
    {
        ModelNodeData data = new ModelNodeData
        {
            Name = node.Name,
            Parent = node.Parent,
            Mesh = node.MeshIndex,
            Skin = node.SkinIndex,
            HasFixedMatrix = node.HasFixedMatrix,
            LocalMatrix = node.LocalMatrix,
            DefaultMorphWeights = node.DefaultMorphWeights.ToArray(),
            InScene = node.InScene,
        };
        if (!node.HasFixedMatrix)
        {
            data.Translation = node.DefaultTransform.Translation;
            data.Rotation = node.DefaultTransform.Rotation;
            data.Scale = node.DefaultTransform.Scale;
        }

        data.Children.AddRange(node.Children);
        return data;
    }

    private static ModelSamplerData Sampler(SamplerDescription sampler) => new ModelSamplerData
    {
        AddressModeU = Address(sampler.AddressModeU ?? sampler.AddressMode),
        AddressModeV = Address(sampler.AddressModeV ?? sampler.AddressMode),
        MagFilter = sampler.MagFilter == FilterMode.Nearest ? SamplerFilter.Nearest : SamplerFilter.Linear,
        MinFilter = sampler.MinFilter == FilterMode.Nearest ? SamplerFilter.Nearest : SamplerFilter.Linear,
        MipmapFilter = sampler.MipmapFilter == MipmapFilterMode.Nearest ? SamplerFilter.Nearest : SamplerFilter.Linear,
        MaxLod = sampler.MaxLod,
    };

    private static SamplerAddressMode Address(AddressMode mode) => mode switch
    {
        AddressMode.ClampToEdge => SamplerAddressMode.ClampToEdge,
        AddressMode.MirrorRepeat => SamplerAddressMode.MirrorRepeat,
        _ => SamplerAddressMode.Repeat,
    };

    private static T[] ToArray<T>(ReadOnlyMemory<T> memory) => MemoryMarshal.TryGetArray(memory, out ArraySegment<T> segment) && segment.Offset == 0 && segment.Count == segment.Array.Length ? segment.Array : memory.ToArray();
}
