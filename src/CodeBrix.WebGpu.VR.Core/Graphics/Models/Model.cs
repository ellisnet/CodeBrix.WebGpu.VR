using System;
using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A glTF 2.0 model loaded into a session (<c>GraphicsContext.LoadModel</c>): data shared by any number of instances.
/// The managed side read the file (CodeBrix.Graphics3D.Gltf2), decoded its images (CodeBrix.Imaging) and keeps
/// everything an application reads - meshes, materials, nodes, skins, morph targets, animation clips, bounds - while
/// the native library got the same data in one blob and draws it. Every primitive's vertices live in ONE vertex array
/// (<see cref="ModelVertex" />), every index in ONE index array, skinning data in one skin vertex array; they stay
/// readable here (<see cref="Vertices"/>, <see cref="Indices"/>, <see cref="SkinVertices"/>) while
/// <see cref="ModelLoadOptions.KeepCpuData"/> is true (the default).
/// </summary>
/// <remarks>Disposing the model destroys it on the native side, with its instances and its textures.</remarks>
public sealed partial class Model : GraphicsResource
{
    private readonly List<GpuTexture> textures;
    private readonly bool keepCpuData;
    private ModelBoundsParts boundsParts;
    private bool cullingBoundsKnown;
    private Vector3 cullingBoundsMin;
    private Vector3 cullingBoundsMax;
    private Matrix4x4[] restNodeMatrices;

    internal Model(VrSession session, ulong handle, ModelContent content)
        : base(session, handle, content.Label)
    {
        Name = content.Name;
        SourcePath = content.SourcePath;
        Meshes = content.Meshes;
        Materials = content.Materials;
        DefaultMaterial = content.DefaultMaterial;
        Nodes = content.Nodes;
        RootNodes = content.RootNodes;
        Skins = content.Skins;
        Animations = content.Animations;
        textures = new List<GpuTexture>(content.Textures);
        Samplers = content.Samplers;
        VertexCount = content.VertexCount;
        IndexCount = content.IndexCount;
        Warnings = content.Warnings;
        NodeOrder = content.NodeOrder;
        DrawItems = content.DrawItems;
        MorphWeightOffsets = content.MorphWeightOffsets;
        MorphWeightCount = content.MorphWeightCount;
        foreach (ModelMaterial material in Materials) material.Owner = this;
        DefaultMaterial.Owner = this;
        ComputeBounds();
        ComputePaletteAndMorphLayout();
        boundsParts = ModelBounds.Measure(CreateBoundsSource(content.Vertices, content.SkinVertices));
        foreach (ModelAnimation animation in content.Animations)
        {
            MaxAnimationChannels = Math.Max(MaxAnimationChannels, animation.ChannelArray.Length);
            foreach (ModelAnimationChannel channel in animation.ChannelArray) MaxAnimationComponents = Math.Max(MaxAnimationComponents, channel.ComponentCount);
        }

        keepCpuData = content.Options == null || content.Options.KeepCpuData;
        if (keepCpuData)
        {
            Vertices = content.Vertices;
            Indices = content.Indices;
            SkinVertices = content.SkinVertices;
        }
        else
        {
            content.Vertices = Array.Empty<ModelVertex>();
            content.Indices = Array.Empty<uint>();
            content.SkinVertices = Array.Empty<ModelSkinVertex>();
        }

        Content = content;
    }

    /// <summary>The file name without its extension (or the name given for a stream).</summary>
    public string Name { get; }

    /// <summary>The file the model was loaded from, or null for a stream.</summary>
    public string SourcePath { get; }

    /// <summary>The meshes (glTF mesh order).</summary>
    public IReadOnlyList<ModelMesh> Meshes { get; }

    /// <summary>The materials (glTF material order).</summary>
    public IReadOnlyList<ModelMaterial> Materials { get; }

    /// <summary>The glTF default material, used by primitives that name none.</summary>
    public ModelMaterial DefaultMaterial { get; }

    /// <summary>Every node (glTF node order).</summary>
    public IReadOnlyList<ModelNode> Nodes { get; }

    /// <summary>The root nodes of the model's scene (the file's default scene, else its first).</summary>
    public IReadOnlyList<int> RootNodes { get; }

    /// <summary>The skins.</summary>
    public IReadOnlyList<ModelSkin> Skins { get; }

    /// <summary>The animation clips (names and durations on each; play them per instance with its animation player).</summary>
    public IReadOnlyList<ModelAnimation> Animations { get; }

    /// <summary>
    /// The distinct textures the materials use (the model's own, which live inside the model on the native side and
    /// have no handle of their own), with any texture put in by <see cref="SetMaterialTexture" />.
    /// </summary>
    public IReadOnlyList<GpuTexture> Textures => textures;

    /// <summary>The distinct samplers the materials use.</summary>
    public IReadOnlyList<SamplerDescription> Samplers { get; }

    /// <summary>The number of vertices in the shared vertex array.</summary>
    public int VertexCount { get; }

    /// <summary>The number of indices in the shared index array.</summary>
    public int IndexCount { get; }

    /// <summary>The number of triangles one instance draws.</summary>
    public int TriangleCount { get; private set; }

    /// <summary>
    /// The shared vertex array (every primitive's vertices; a primitive's indices are relative to its
    /// <see cref="ModelPrimitive.BaseVertex"/>), or empty when the model was loaded with
    /// <see cref="ModelLoadOptions.KeepCpuData"/> false.
    /// </summary>
    public ReadOnlyMemory<ModelVertex> Vertices { get; }

    /// <summary>
    /// The shared index array (a primitive's indices start at <see cref="ModelPrimitive.FirstIndex"/>, each relative to
    /// its <see cref="ModelPrimitive.BaseVertex"/>), or empty without <see cref="ModelLoadOptions.KeepCpuData"/>.
    /// </summary>
    public ReadOnlyMemory<uint> Indices { get; }

    /// <summary>
    /// The skin vertex array of the skinned primitives (a skinned primitive's start at its
    /// <see cref="ModelPrimitive.SkinBaseVertex"/>), or empty (no skinned primitive, or no
    /// <see cref="ModelLoadOptions.KeepCpuData"/>).
    /// </summary>
    public ReadOnlyMemory<ModelSkinVertex> SkinVertices { get; }

    /// <summary>
    /// Every node's REST-POSE model-space matrix (node order): the node's rest local transform (or its fixed matrix)
    /// times its parent's, as an instance in its rest pose places it. A non-skinned primitive of node <c>n</c> is at
    /// <c>Vector3.Transform(vertex.Position, RestNodeMatrices[n])</c> in model space (skinned primitives are stored in
    /// their bind pose, already in model space). Computed on first use.
    /// </summary>
    public IReadOnlyList<Matrix4x4> RestNodeMatrices
    {
        get
        {
            if (restNodeMatrices == null)
            {
                NodeTransform[] locals = new NodeTransform[Nodes.Count];
                for (int index = 0; index < locals.Length; index++) locals[index] = Nodes[index].DefaultTransform;
                Matrix4x4[] matrices = new Matrix4x4[Nodes.Count];
                ModelBounds.PoseMatrices(Nodes, NodeOrder, locals, matrices);
                restNodeMatrices = matrices;
            }

            return restNodeMatrices;
        }
    }

    /// <summary>The minimum corner of the model-space bounds in the rest pose (skinned primitives in their bind pose).</summary>
    public Vector3 BoundsMin { get; private set; }

    /// <summary>The maximum corner of the model-space bounds in the rest pose.</summary>
    public Vector3 BoundsMax { get; private set; }

    /// <summary>The centre of the rest-pose bounds.</summary>
    public Vector3 BoundsCenter => (BoundsMin + BoundsMax) * 0.5f;

    /// <summary>
    /// The minimum corner of the model's CULLING BOUNDS: the rest-pose bounds (<see cref="BoundsMin" />..<see cref="BoundsMax" />)
    /// grown to hold every pose the model's own clips reach - every clip sampled over the rest pose (often enough that no
    /// rotation turns more than 10 degrees between samples), skinned parts round each moving joint, every morph target at
    /// any weight from 0 to 1 - plus a margin of 2% of the diagonal for a model with clips. A model without clips keeps
    /// its exact box. The box to frame or pick an animated model by. Not covered: a pose set by hand beyond the clips.
    /// Worked out once: the vertex part at load, the clips the first time either corner is read. (0, 0, 0) for a model
    /// that draws nothing.
    /// </summary>
    public Vector3 CullingBoundsMin
    {
        get
        {
            EnsureCullingBounds();
            return cullingBoundsMin;
        }
    }

    /// <summary>The maximum corner of the model's culling bounds (see <see cref="CullingBoundsMin" />).</summary>
    public Vector3 CullingBoundsMax
    {
        get
        {
            EnsureCullingBounds();
            return cullingBoundsMax;
        }
    }

    /// <summary>What was skipped or approximated while loading (unsupported primitive modes, undecodable images, approximated material extensions ...). Empty for a fully supported file.</summary>
    public IReadOnlyList<string> Warnings { get; }

    /// <summary>True when at least one part the model draws has an alpha-blended material.</summary>
    public bool HasBlendedParts
    {
        get
        {
            foreach (ModelDrawItem item in DrawItems)
            {
                if (Meshes[item.Mesh].Primitives[item.Primitive].Material.IsTranslucent) return true;
            }

            return false;
        }
    }

    /// <summary>True when at least one part the model draws is opaque or alpha-tested.</summary>
    public bool HasOpaqueParts
    {
        get
        {
            foreach (ModelDrawItem item in DrawItems)
            {
                if (!Meshes[item.Mesh].Primitives[item.Primitive].Material.IsTranslucent) return true;
            }

            return false;
        }
    }

    /// <summary>The name of every animation clip in clip order (the index is the clip's index); null for an unnamed clip.</summary>
    public IReadOnlyList<string> AnimationNames
    {
        get
        {
            string[] names = new string[Animations.Count];
            for (int index = 0; index < names.Length; index++) names[index] = Animations[index].Name;
            return names;
        }
    }

    /// <summary>The name of every node in node order (the index is the node's index); null for an unnamed node.</summary>
    public IReadOnlyList<string> NodeNames
    {
        get
        {
            string[] names = new string[Nodes.Count];
            for (int index = 0; index < names.Length; index++) names[index] = Nodes[index].Name;
            return names;
        }
    }

    /// <summary>
    /// The nodes at least one animation clip moves (translation, rotation, scale or morph weights), each once, in node
    /// order.
    /// </summary>
    public IReadOnlyList<int> AnimatedNodes
    {
        get
        {
            bool[] animated = new bool[Nodes.Count];
            foreach (ModelAnimation animation in Animations)
            {
                foreach (ModelAnimationChannel channel in animation.ChannelArray)
                {
                    if ((uint)channel.Node < (uint)animated.Length) animated[channel.Node] = true;
                }
            }

            List<int> nodes = new List<int>();
            for (int node = 0; node < animated.Length; node++)
            {
                if (animated[node]) nodes.Add(node);
            }

            return nodes;
        }
    }

    /// <summary>The loaded content (what a simplified copy is made from; its vertex arrays are empty without <see cref="ModelLoadOptions.KeepCpuData"/>).</summary>
    internal ModelContent Content { get; }

    /// <summary>The nodes in an order where every parent precedes its children.</summary>
    internal int[] NodeOrder { get; }

    /// <summary>What one instance draws: every (node, primitive) of the scene's mesh nodes.</summary>
    internal ModelDrawItem[] DrawItems { get; }

    /// <summary>Where each node's morph weights start in an instance's weight array (-1 for none).</summary>
    internal int[] MorphWeightOffsets { get; }

    /// <summary>The total number of per-instance morph weights.</summary>
    internal int MorphWeightCount { get; }

    /// <summary>Where each skin's joints start in an instance's joint palette (index = skin index).</summary>
    internal int[] SkinPaletteOffsets { get; private set; }

    /// <summary>The most channels any clip has.</summary>
    internal int MaxAnimationChannels { get; }

    /// <summary>The most floats one key value of any channel has.</summary>
    internal int MaxAnimationComponents { get; }

    /// <summary>The number of joint matrices in an instance's palette (all skins).</summary>
    internal int PaletteSize { get; private set; }

    /// <summary>
    /// The mesh default weight baked into the vertex array for every per-instance morph weight slot (laid out like
    /// <see cref="MorphWeightOffsets" />): a renderer applies <c>(weight - baked) * delta</c>.
    /// </summary>
    internal float[] BakedMorphWeights { get; private set; }

    /// <summary>
    /// Always true: the native side received the materials with the model's data when it was loaded, so the
    /// materials' setters refuse changes.
    /// </summary>
    internal bool MaterialsLocked => true;

    /// <summary>
    /// The managed half of <see cref="SetMaterialTexture"/>: puts <paramref name="texture"/> into one slot of a
    /// material (the slot's sampler, texture-coordinate set and transform stay) and adds it to <see cref="Textures"/>
    /// once.
    /// </summary>
    /// <param name="material">The material's index, or -1 for the default material.</param>
    /// <param name="kind">The slot.</param>
    /// <param name="texture">The texture.</param>
    /// <exception cref="ArgumentOutOfRangeException">The material index is out of range, or the kind is not a slot.</exception>
    internal void PutMaterialTexture(int material, ModelTextureKind kind, GpuTexture texture)
    {
        ArgumentNullException.ThrowIfNull(texture);
        ModelMaterial target = GetMaterial(material);
        if (!textures.Contains(texture)) textures.Add(texture);
        target.SetTextureSlot(kind, target.GetTextureSlot(kind).WithTexture(texture));
    }

    /// <summary>A material by index, -1 for the default material.</summary>
    /// <param name="material">The index.</param>
    /// <returns>The material.</returns>
    /// <exception cref="ArgumentOutOfRangeException">The index is out of range.</exception>
    internal ModelMaterial GetMaterial(int material)
    {
        if (material == -1) return DefaultMaterial;
        if ((uint)material >= (uint)Materials.Count)
        {
            throw new ArgumentOutOfRangeException(nameof(material), material, "The model has " + Materials.Count + " material(s), so there is no material " + material + "; pass an index below that, or -1 for the default material.");
        }

        return Materials[material];
    }

    /// <summary>The index of the first animation with a name, or -1.</summary>
    /// <param name="name">The name.</param>
    /// <returns>The index.</returns>
    public int FindAnimation(string name)
    {
        for (int index = 0; index < Animations.Count; index++)
        {
            if (string.Equals(Animations[index].Name, name, StringComparison.Ordinal)) return index;
        }

        return -1;
    }

    /// <summary>The index of the first node with a name, or -1.</summary>
    /// <param name="name">The name.</param>
    /// <returns>The index.</returns>
    public int FindNode(string name)
    {
        for (int index = 0; index < Nodes.Count; index++)
        {
            if (string.Equals(Nodes[index].Name, name, StringComparison.Ordinal)) return index;
        }

        return -1;
    }

    /// <summary>The data the culling bounds are worked out from, with the given vertices and skin influences (empty: the parts' stored bounds stand in).</summary>
    /// <param name="vertices">The model's vertices (all primitives).</param>
    /// <param name="skinVertices">The model's skin influences.</param>
    /// <returns>The source.</returns>
    internal ModelBoundsSource CreateBoundsSource(ReadOnlyMemory<ModelVertex> vertices, ReadOnlyMemory<ModelSkinVertex> skinVertices) => new ModelBoundsSource
    {
        Nodes = Nodes,
        Meshes = Meshes,
        Skins = Skins,
        Animations = Animations,
        NodeOrder = NodeOrder,
        DrawItems = DrawItems,
        MorphWeightOffsets = MorphWeightOffsets,
        MorphWeightCount = MorphWeightCount,
        BakedMorphWeights = BakedMorphWeights,
        SkinPaletteOffsets = SkinPaletteOffsets,
        PaletteSize = PaletteSize,
        BoundsMin = BoundsMin,
        BoundsMax = BoundsMax,
        TriangleCount = TriangleCount,
        Vertices = vertices,
        SkinVertices = skinVertices,
    };

    /// <summary>
    /// The rest-pose bounds of a model's draw items (non-skinned primitives placed by their node's rest matrix, skinned
    /// ones as stored) and its triangle count; (0, 0, 0) twice when it draws no triangles.
    /// </summary>
    /// <param name="nodes">The nodes.</param>
    /// <param name="meshes">The meshes.</param>
    /// <param name="order">The nodes, parents first.</param>
    /// <param name="drawItems">The draw items.</param>
    /// <param name="min">The minimum corner.</param>
    /// <param name="max">The maximum corner.</param>
    /// <returns>The triangle count.</returns>
    internal static int ComputeRestBounds(IReadOnlyList<ModelNode> nodes, IReadOnlyList<ModelMesh> meshes, int[] order, ModelDrawItem[] drawItems, out Vector3 min, out Vector3 max)
    {
        Matrix4x4[] matrices = new Matrix4x4[nodes.Count];
        foreach (int node in order)
        {
            ModelNode data = nodes[node];
            Matrix4x4 local = data.HasFixedMatrix ? data.LocalMatrix : data.DefaultTransform.ToMatrix();
            matrices[node] = data.Parent >= 0 ? local * matrices[data.Parent] : local;
        }

        min = new Vector3(float.MaxValue);
        max = new Vector3(float.MinValue);
        int triangles = 0;
        foreach (ModelDrawItem item in drawItems)
        {
            ModelPrimitive primitive = meshes[item.Mesh].Primitives[item.Primitive];
            triangles += primitive.TriangleCount;
            Matrix4x4 matrix = primitive.IsSkinned ? Matrix4x4.Identity : matrices[item.Node];
            for (int corner = 0; corner < 8; corner++)
            {
                Vector3 point = new Vector3(
                    (corner & 1) == 0 ? primitive.BoundsMin.X : primitive.BoundsMax.X,
                    (corner & 2) == 0 ? primitive.BoundsMin.Y : primitive.BoundsMax.Y,
                    (corner & 4) == 0 ? primitive.BoundsMin.Z : primitive.BoundsMax.Z);
                Vector3 transformed = Vector3.Transform(point, matrix);
                min = Vector3.Min(min, transformed);
                max = Vector3.Max(max, transformed);
            }
        }

        if (triangles == 0)
        {
            min = Vector3.Zero;
            max = Vector3.Zero;
        }

        return triangles;
    }

    private void EnsureCullingBounds()
    {
        if (cullingBoundsKnown) return;
        (cullingBoundsMin, cullingBoundsMax) = ModelBounds.Sample(CreateBoundsSource(default, default), boundsParts);
        boundsParts = null;
        cullingBoundsKnown = true;
    }

    private void ComputePaletteAndMorphLayout()
    {
        int[] offsets = new int[Skins.Count];
        int size = 0;
        for (int skin = 0; skin < offsets.Length; skin++)
        {
            offsets[skin] = size;
            size += Skins[skin].JointCount;
        }

        SkinPaletteOffsets = offsets;
        PaletteSize = size;
        float[] baked = new float[MorphWeightCount];
        for (int node = 0; node < Nodes.Count; node++)
        {
            int offset = MorphWeightOffsets[node];
            if (offset < 0) continue;
            ReadOnlySpan<float> defaults = Meshes[Nodes[node].MeshIndex].DefaultMorphWeights.Span;
            defaults.CopyTo(baked.AsSpan(offset, defaults.Length));
        }

        BakedMorphWeights = baked;
    }

    private void ComputeBounds()
    {
        TriangleCount = ComputeRestBounds(Nodes, Meshes, NodeOrder, DrawItems, out Vector3 min, out Vector3 max);
        BoundsMin = min;
        BoundsMax = max;
    }
}
