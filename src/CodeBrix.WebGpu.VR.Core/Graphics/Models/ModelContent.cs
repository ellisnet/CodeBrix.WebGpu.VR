using CodeBrix.WebGpu.VR.Graphics.Loading;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>One (node, mesh primitive) pair an instance draws.</summary>
/// <param name="Node">The node index.</param>
/// <param name="Mesh">The mesh index.</param>
/// <param name="Primitive">The primitive index within the mesh.</param>
internal readonly record struct ModelDrawItem(int Node, int Mesh, int Primitive);

/// <summary>
/// Everything the glTF loader produces for a <see cref="Model" /> (the CPU side; the same content went into the model
/// data blob that crosses to the native library).
/// </summary>
internal sealed class ModelContent
{
    /// <summary>The model name.</summary>
    public string Name;

    /// <summary>The label (the options' label, else the name).</summary>
    public string Label;

    /// <summary>The file's full path, or null for a stream.</summary>
    public string SourcePath;

    /// <summary>The meshes.</summary>
    public ModelMesh[] Meshes;

    /// <summary>The materials.</summary>
    public ModelMaterial[] Materials;

    /// <summary>The glTF default material.</summary>
    public ModelMaterial DefaultMaterial;

    /// <summary>The nodes.</summary>
    public ModelNode[] Nodes;

    /// <summary>The scene's root nodes.</summary>
    public int[] RootNodes;

    /// <summary>The skins.</summary>
    public ModelSkin[] Skins;

    /// <summary>The animation clips.</summary>
    public ModelAnimation[] Animations;

    /// <summary>The distinct textures the materials use (model textures, handle 0).</summary>
    public GpuTexture[] Textures;

    /// <summary>For each of <see cref="Textures" />, its position in the blob's texture list.</summary>
    public int[] SetTextures;

    /// <summary>The distinct samplers the materials use.</summary>
    public SamplerDescription[] Samplers;

    /// <summary>The shared vertex array.</summary>
    public ModelVertex[] Vertices;

    /// <summary>The shared index array (each relative to its primitive's base vertex).</summary>
    public uint[] Indices;

    /// <summary>The skin vertex array (empty without skinned primitives).</summary>
    public ModelSkinVertex[] SkinVertices;

    /// <summary>True when some primitive has more than 65 536 vertices (32-bit indices in the blob).</summary>
    public bool WideIndices;

    /// <summary>The number of vertices.</summary>
    public int VertexCount;

    /// <summary>The number of indices.</summary>
    public int IndexCount;

    /// <summary>What was skipped or approximated.</summary>
    public string[] Warnings;

    /// <summary>The nodes, parents first.</summary>
    public int[] NodeOrder;

    /// <summary>What one instance draws.</summary>
    public ModelDrawItem[] DrawItems;

    /// <summary>Where each node's morph weights start in an instance's weight array (-1 for none).</summary>
    public int[] MorphWeightOffsets;

    /// <summary>The total number of per-instance morph weights.</summary>
    public int MorphWeightCount;

    /// <summary>Where the model came from (to load it again for a simplified copy).</summary>
    public ModelImportSource Source;

    /// <summary>The options it was loaded with.</summary>
    public ModelLoadOptions Options;

    /// <summary>The cell size it was simplified with (0: not simplified).</summary>
    public float SimplifiedCell;
}
