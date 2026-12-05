using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A mesh of the native scene: CPU geometry (<see cref="MeshData"/>) copied to the native library once, drawn by
/// <see cref="MeshInstance"/>s (<see cref="Scene.CreateMeshInstance"/>). Made by
/// <see cref="GraphicsContext.CreateMesh(MeshData, string)"/>.
/// </summary>
public sealed class Mesh : GraphicsResource
{
    internal Mesh(VrSession session, ulong handle, int vertexCount, int indexCount, Vector3 boundsMin, Vector3 boundsMax, string label)
        : base(session, handle, label)
    {
        VertexCount = vertexCount;
        IndexCount = indexCount;
        BoundsMin = boundsMin;
        BoundsMax = boundsMax;
    }

    /// <summary>The number of vertices.</summary>
    public int VertexCount { get; }

    /// <summary>The number of indices (three per triangle).</summary>
    public int IndexCount { get; }

    /// <summary>The minimum corner of the vertices' bounds (model space).</summary>
    public Vector3 BoundsMin { get; }

    /// <summary>The maximum corner of the vertices' bounds (model space).</summary>
    public Vector3 BoundsMax { get; }

    /// <summary>Whether the native side has made it (from the frame after its creation).</summary>
    public bool IsReady => !IsDisposed && Session.ResourceStatus(Handle) == 2;
}
