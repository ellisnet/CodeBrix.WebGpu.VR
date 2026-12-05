using System;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// An open pose edit of a <see cref="ModelInstance"/> (<see cref="ModelInstance.BeginPoseEdit"/>): a C#-side copy of
/// the last published local transforms to change; disposing it (the end of a <c>using</c>) sends the nodes that
/// changed as pose overrides in one command (they then replace the clips' values until cleared).
/// </summary>
public readonly ref struct ModelPoseEdit
{
    private readonly ModelInstance instance;
    private readonly int id;
    private readonly NodeTransform[] locals;

    internal ModelPoseEdit(ModelInstance instance, int id, NodeTransform[] locals)
    {
        this.instance = instance;
        this.id = id;
        this.locals = locals;
    }

    /// <summary>The instance being edited.</summary>
    public ModelInstance Instance => instance;

    /// <summary>The local transforms to change (one per node).</summary>
    public Span<NodeTransform> LocalTransforms => locals;

    /// <summary>The morph weights of a node's mesh, to change: sent when the edit ends (they then replace the clips' weights of that node until <see cref="ModelInstance.ResetPose"/>).</summary>
    /// <param name="node">The node.</param>
    /// <returns>The weights to change.</returns>
    public Span<float> GetMorphWeights(int node) => instance.EditMorphWeights(node);

    /// <summary>Ends the edit: the changed nodes become pose overrides.</summary>
    public void Dispose() => instance?.EndPoseEdit(id);
}
