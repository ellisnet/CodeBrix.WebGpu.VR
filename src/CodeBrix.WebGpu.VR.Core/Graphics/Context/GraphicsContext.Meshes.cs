using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

public sealed partial class GraphicsContext
{
    /// <summary>Copies mesh data to the native library as a mesh (place it with <see cref="Scene.CreateMeshInstance"/>).</summary>
    /// <param name="data">The vertices and triangle-list indices.</param>
    /// <param name="label">A label, or null.</param>
    /// <returns>The mesh.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="data"/> is null.</exception>
    /// <exception cref="VrException">The data is empty, not a triangle list, or names a vertex that does not exist.</exception>
    public Mesh CreateMesh(MeshData data, string label = null)
    {
        ArgumentNullException.ThrowIfNull(data);
        return CreateMesh(data.Vertices, data.Indices, label);
    }

    /// <summary>Copies vertices and triangle-list indices to the native library as a mesh.</summary>
    /// <param name="vertices">The vertices.</param>
    /// <param name="indices">The indices (three per triangle).</param>
    /// <param name="label">A label, or null.</param>
    /// <returns>The mesh.</returns>
    /// <exception cref="VrException">The data is empty, not a triangle list, or names a vertex that does not exist.</exception>
    public unsafe Mesh CreateMesh(ReadOnlySpan<MeshVertex> vertices, ReadOnlySpan<uint> indices, string label = null)
    {
        ThrowIfClosed();
        Vector3 min = new Vector3(float.MaxValue);
        Vector3 max = new Vector3(float.MinValue);
        foreach (MeshVertex v in vertices)
        {
            min = Vector3.Min(min, v.Position);
            max = Vector3.Max(max, v.Position);
        }

        if (vertices.IsEmpty)
        {
            min = max = Vector3.Zero;
        }

        ulong handle;
        fixed (MeshVertex* v = vertices)
        fixed (uint* i = indices)
        {
            NativeCall.Check(NativeMethods.cbhmd_mesh_create(Session.Native, (byte*)v, (uint)vertices.Length, i, (uint)indices.Length, out handle), "Creating a mesh");
        }

        return new Mesh(Session, handle, vertices.Length, indices.Length, min, max, label);
    }

    /// <summary>
    /// Creates a lit material for meshes (source A's <c>MeshRenderer.CreateMaterial</c>, with the same parameters).
    /// </summary>
    /// <param name="baseColor">The base colour (linear; alpha below 1 blends).</param>
    /// <param name="texture">A base-colour texture, or null.</param>
    /// <param name="doubleSided">True to draw back faces too.</param>
    /// <param name="label">A label, or null.</param>
    /// <param name="sampler">How the texture is sampled, or null (linear filtering, repeating).</param>
    /// <returns>The material.</returns>
    /// <exception cref="VrException">The texture belongs to another session or was disposed.</exception>
    public LitMaterial CreateMaterial(Color4 baseColor, GpuTexture texture = null, bool doubleSided = false, string label = null, SamplerDescription sampler = null)
    {
        ThrowIfClosed();
        if (texture != null && texture.IsModelTexture)
        {
            throw new ArgumentException("A model's texture lives inside its model and cannot be a material's texture; make a texture with CreateTextureFromRgba or CreateTextureFromFile.", nameof(texture));
        }

        return LitMaterial.Create(Session, baseColor, texture, doubleSided, label, sampler);
    }
}
