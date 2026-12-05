using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics.Loading;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

public sealed partial class Model
{
    private readonly List<ModelInstance> instances = new List<ModelInstance>();
    private Dictionary<(int, ModelTextureKind), GpuTexture> originalTextures;

    /// <summary>
    /// Whether the native side has made the model (its blob read, its mip chains built, its data uploaded on a loading
    /// thread). Instances created before are drawn from the frame it is ready. A failed model never becomes ready
    /// (<see cref="IsFailed"/>; the reason arrives as a <see cref="VrEventKind.ResourceFailed"/> event).
    /// </summary>
    public bool IsReady => !IsDisposed && Handle != 0 && Session.ResourceStatus(Handle) == 2;

    /// <summary>Whether the native side could not make the model.</summary>
    public bool IsFailed => !IsDisposed && Handle != 0 && Session.ResourceStatus(Handle) == 3;

    /// <summary>
    /// Places an instance of the model at the origin. It is in the scene from now on (drawn once the model is ready,
    /// while <see cref="ModelInstance.Visible"/>) until it is disposed.
    /// </summary>
    /// <returns>The instance.</returns>
    public ModelInstance CreateInstance() => CreateInstance(Matrix4x4.Identity);

    /// <summary>
    /// Places an instance of the model at <paramref name="world"/>. It is in the scene from now on (drawn once the
    /// model is ready, while <see cref="ModelInstance.Visible"/>) until it is disposed.
    /// </summary>
    /// <param name="world">Model to world.</param>
    /// <returns>The instance.</returns>
    public ModelInstance CreateInstance(Matrix4x4 world)
    {
        ThrowIfDisposed();
        ModelInstance instance = ModelInstance.Create(this, world);
        lock (instances)
        {
            instances.Add(instance);
        }

        return instance;
    }

    /// <summary>
    /// Replaces a texture of one material for every instance (a command): an ordinary, animated or text texture, or
    /// null to put the model's own texture back. Colour slots want an sRGB texture, data slots a linear one; a normal
    /// map or an occlusion texture put into an empty slot switches that shading on.
    /// </summary>
    /// <param name="material">The material's index (<see cref="Materials"/>; the default material is <c>Materials.Count</c>).</param>
    /// <param name="kind">The texture slot.</param>
    /// <param name="texture">The texture, or null for the model's own.</param>
    /// <exception cref="ArgumentOutOfRangeException">The material index is out of range.</exception>
    /// <exception cref="ArgumentException">The texture is one of a model's own textures (they live inside their model).</exception>
    public void SetMaterialTexture(int material, ModelTextureKind kind, GpuTexture texture)
    {
        ThrowIfDisposed();
        if (material < 0 || material > Materials.Count)
        {
            throw new ArgumentOutOfRangeException(nameof(material));
        }

        if (texture != null)
        {
            texture.ThrowIfDisposed();
            if (texture.IsModelTexture)
            {
                throw new ArgumentException("A model's own texture cannot be put into another material: it lives inside its model.", nameof(texture));
            }
        }

        NativeCall.Check(NativeMethods.cbhmd_model_material_texture_set(Session.Native, Handle, material, (uint)kind, texture?.Handle ?? 0), "Setting a material's texture");
        int index = material == Materials.Count ? -1 : material;
        (int, ModelTextureKind) key = (index, kind);
        originalTextures ??= new Dictionary<(int, ModelTextureKind), GpuTexture>();
        if (!originalTextures.ContainsKey(key))
        {
            originalTextures[key] = GetMaterial(index).GetTextureSlot(kind).Texture;
        }

        GpuTexture shown = texture ?? originalTextures[key];
        if (shown != null)
        {
            PutMaterialTexture(index, kind, shown);
        }
    }

    /// <summary>
    /// Sets the texture-coordinate transform of one texture slot of one material, for every instance (a scrolling or
    /// flipped texture; a command). The material draws with per-slot transforms from then on.
    /// </summary>
    /// <param name="material">The material's index (<see cref="Materials"/>; the default material is <c>Materials.Count</c>).</param>
    /// <param name="kind">The texture slot.</param>
    /// <param name="transform">The transform (<c>Vector2.Transform(uv, transform)</c>).</param>
    public void SetMaterialTextureTransform(int material, ModelTextureKind kind, Matrix3x2 transform)
    {
        ThrowIfDisposed();
        if (material < 0 || material > Materials.Count)
        {
            throw new ArgumentOutOfRangeException(nameof(material));
        }

        NativeCall.Check(NativeMethods.cbhmd_model_material_texture_transform_set(Session.Native, Handle, material, (uint)kind, NMat3x2.From(transform)), "Setting a material's texture transform");
    }

    /// <summary>
    /// A simplified copy of the model (vertex clustering on a grid of <paramref name="cellSize"/> metres; the textures
    /// are kept): a new model, loaded natively like this one. The temples' far levels and wall finding use it.
    /// </summary>
    /// <param name="cellSize">The grid cell in metres (above 0).</param>
    /// <returns>The simplified model.</returns>
    public Model CreateSimplified(float cellSize)
    {
        ThrowIfDisposed();
        if (!(cellSize > 0f))
        {
            throw new ArgumentOutOfRangeException(nameof(cellSize), "The cell size must be above 0.");
        }

        ModelImportResult result = ModelImport.Simplify(Content, cellSize);
        return Session.Graphics.CreateModels(result, Content.Options)[0];
    }

    /// <summary>Forgets a disposed instance.</summary>
    internal void Forget(ModelInstance instance)
    {
        lock (instances)
        {
            instances.Remove(instance);
        }
    }

    /// <summary>The model's instances go with it (disposed first, so their handles are released too).</summary>
    private protected override void OnDisposing()
    {
        ModelInstance[] all;
        lock (instances)
        {
            all = instances.ToArray();
            instances.Clear();
        }

        foreach (ModelInstance i in all)
        {
            i.Dispose();
        }
    }
}
