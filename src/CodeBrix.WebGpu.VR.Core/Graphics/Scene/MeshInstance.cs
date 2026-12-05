using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A placed <see cref="Mesh"/> with a <see cref="LitMaterial"/> (VR addition; replaces source A's
/// <c>MeshRenderer.Draw</c>): in the scene from <see cref="Scene.CreateMeshInstance"/> until it is disposed. The native
/// side merges instances of one mesh and material into instanced draws.
/// </summary>
public sealed class MeshInstance : GraphicsResource
{
    private Matrix4x4 world;
    private bool visible = true;
    private LitMaterial material;
    private InstanceAnchor anchor;

    internal MeshInstance(VrSession session, ulong handle, Mesh mesh, LitMaterial material, Matrix4x4 world)
        : base(session, handle, mesh.Label)
    {
        Mesh = mesh;
        this.material = material;
        this.world = world;
    }

    /// <summary>The mesh it places.</summary>
    public Mesh Mesh { get; }

    /// <summary>Model to world (or to <see cref="Anchor"/>); a command.</summary>
    public Matrix4x4 World
    {
        get => world;
        set
        {
            ThrowIfDisposed();
            NativeCall.Check(NativeMethods.cbhmd_instance_world_set(Session.Native, Handle, NMat4.From(value)), "Moving a mesh instance");
            world = value;
        }
    }

    /// <summary>Whether it is drawn (a hidden instance costs nothing); a command. Default true.</summary>
    public bool Visible
    {
        get => visible;
        set
        {
            ThrowIfDisposed();
            NativeCall.Check(NativeMethods.cbhmd_instance_flags_set(Session.Native, Handle, value ? 1u : 0u, 1u), "Showing or hiding a mesh instance");
            visible = value;
        }
    }

    /// <summary>Its material; setting it is a command.</summary>
    public LitMaterial Material
    {
        get => material;
        set
        {
            System.ArgumentNullException.ThrowIfNull(value);
            ThrowIfDisposed();
            NativeCall.Check(NativeMethods.cbhmd_instance_material_set(Session.Native, Handle, value.Handle), "Changing a mesh instance's material");
            material = value;
        }
    }

    /// <summary>What <see cref="World"/> is relative to (a held object follows its hand with no frame of lag).</summary>
    public InstanceAnchor Anchor
    {
        get => anchor;
        set
        {
            ThrowIfDisposed();
            NativeCall.Check(NativeMethods.cbhmd_instance_anchor_set(Session.Native, Handle, (uint)value), "Anchoring a mesh instance");
            anchor = value;
        }
    }
}
