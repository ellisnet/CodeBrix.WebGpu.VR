using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A placed <see cref="Model"/> in the native scene (made by <see cref="Model.CreateInstance(Matrix4x4)"/>): its world
/// matrix, visibility, tint, alpha, highlight, hidden nodes, pose overrides and its <see cref="Animation"/> player.
/// It is in the scene from its creation until <see cref="GraphicsResource.Dispose"/> (or its model's disposal).
/// </summary>
/// <remarks>
/// <para>
/// Every setter is a command (applied between two frames with the rest of its <see cref="VrSession.Batch"/>); reading
/// a value the application wrote returns it at once. Values only the native side computes - the animated pose
/// (<see cref="NodeMatrices"/>, <see cref="LocalTransforms"/>, <see cref="GetNodeWorldMatrix(int)"/>) - come from the
/// last PUBLISHED frame: the native side publishes an instance's pose only while <see cref="PublishPose"/> is true, and
/// the first read turns it on (until the first publication the rest pose is returned).
/// </para>
/// <para>
/// Changed from source A: a <see cref="SetLocalTransform"/> (or a pose edit) is a POSE OVERRIDE that replaces the
/// node's animated value every frame until <see cref="ClearPoseOverride"/> or <see cref="ResetPose"/> (with native
/// animation a one-off write would last one frame). Morph weights set here (<see cref="SetMorphWeight"/>,
/// <see cref="SetMorphWeights"/>) likewise REPLACE the clips' weights of that node every frame until
/// <see cref="ResetPose"/> clears them.
/// </para>
/// </remarks>
public sealed class ModelInstance : GraphicsResource
{
    private const uint FlagVisible = 1;
    private const uint FlagNeverCull = 2;
    private const uint FlagCastsShadows = 4;
    private const uint FlagReceivesShadows = 8;
    private const uint FlagPublishPose = 16;

    private Matrix4x4 world;
    private uint flags;
    private Vector3 tint = Vector3.One;
    private float alpha = 1f;
    private float emissiveStrength = 1f;
    private Vector3 highlight;
    private InstanceAnchor anchor;
    private bool[] hiddenNodes;
    private int hiddenCount;
    private float[] morphWeights;
    private System.Collections.Generic.HashSet<int> editMorphNodes;
    private AnimationPlayer player;
    private NodeTransform[] editCopy;
    private int editId;
    private int nextEditId;
    private ulong lastPoseVersion;

    private ModelInstance(Model model, ulong handle, Matrix4x4 world, uint flags)
        : base(model.Session, handle, model.Label)
    {
        Model = model;
        this.world = world;
        this.flags = flags;
    }

    internal static ModelInstance Create(Model model, Matrix4x4 world)
    {
        const uint flags = FlagVisible | FlagCastsShadows | FlagReceivesShadows;
        NativeCall.Check(NativeMethods.cbhmd_instance_create_model(model.Session.Native, model.Handle, NMat4.From(world), flags, out ulong handle), "Creating a model instance");
        return new ModelInstance(model, handle, world, flags);
    }

    /// <summary>The model it places.</summary>
    public Model Model { get; }

    /// <summary>Model to world (or to <see cref="Anchor"/>). Default identity.</summary>
    public Matrix4x4 World
    {
        get => world;
        set
        {
            ThrowIfDisposed();
            NativeCall.Check(NativeMethods.cbhmd_instance_world_set(Session.Native, Handle, NMat4.From(value)), "Moving a model instance");
            world = value;
        }
    }

    /// <summary>Whether it is drawn (a hidden instance costs nothing to draw; its clips still run). Default true.</summary>
    public bool Visible
    {
        get => (flags & FlagVisible) != 0;
        set => SetFlag(FlagVisible, value);
    }

    /// <summary>Multiplies the base colour of every material (linear). Default (1, 1, 1).</summary>
    public Vector3 Tint
    {
        get => tint;
        set
        {
            tint = value;
            SendLook();
        }
    }

    /// <summary>The opacity 0 to 1; below 1 the instance is drawn blended. Default 1.</summary>
    public float Alpha
    {
        get => alpha;
        set
        {
            alpha = value;
            SendLook();
        }
    }

    /// <summary>Scales the materials' emission (a command). Default 1.</summary>
    public float EmissiveStrength
    {
        get => emissiveStrength;
        set
        {
            emissiveStrength = value;
            SendLook();
        }
    }

    /// <summary>
    /// Light the instance gives off on top of its own emission (linear RGB; VR addition): the forest game's marks for
    /// an animal in reach or ready to hand over. Default zero.
    /// </summary>
    public Vector3 Highlight
    {
        get => highlight;
        set
        {
            highlight = value;
            SendLook();
        }
    }

    /// <summary>Never culled against the eyes' views (a command). Default false.</summary>
    public bool NeverCull
    {
        get => (flags & FlagNeverCull) != 0;
        set => SetFlag(FlagNeverCull, value);
    }

    /// <summary>Casts shadows into the sun's and the spotlights' shadow maps while they are on (a command). Default true.</summary>
    public bool CastsShadows
    {
        get => (flags & FlagCastsShadows) != 0;
        set => SetFlag(FlagCastsShadows, value);
    }

    /// <summary>Is darkened by shadows while they are on (a command). Default true.</summary>
    public bool ReceivesShadows
    {
        get => (flags & FlagReceivesShadows) != 0;
        set => SetFlag(FlagReceivesShadows, value);
    }

    /// <summary>
    /// Whether the native side publishes this instance's pose every frame (VR addition; costs a copy of its node
    /// matrices a frame). Turned on by the first read of a pose member. Default false.
    /// </summary>
    public bool PublishPose
    {
        get => (flags & FlagPublishPose) != 0;
        set => SetFlag(FlagPublishPose, value);
    }

    /// <summary>What <see cref="World"/> is relative to (VR addition): a held object anchored to a hand follows it with no frame of lag.</summary>
    public InstanceAnchor Anchor
    {
        get => anchor;
        set
        {
            ThrowIfDisposed();
            NativeCall.Check(NativeMethods.cbhmd_instance_anchor_set(Session.Native, Handle, (uint)value), "Anchoring a model instance");
            anchor = value;
        }
    }

    /// <summary>True when any node is hidden (<see cref="SetNodeVisible"/>).</summary>
    public bool HasHiddenNodes => hiddenCount > 0;

    /// <summary>The instance's animation player (made on first use).</summary>
    public AnimationPlayer Animation => player ??= new AnimationPlayer(this);

    /// <summary>True once <see cref="Animation"/> was used.</summary>
    public bool HasAnimationPlayer => player != null;

    /// <summary>True between <see cref="BeginPoseEdit"/> and the end of the edit.</summary>
    public bool IsEditingPose => editId != 0;

    /// <summary>
    /// The model-space matrix of every node in the last published pose (the rest pose before the first publication).
    /// Reading it turns <see cref="PublishPose"/> on.
    /// </summary>
    public ReadOnlySpan<Matrix4x4> NodeMatrices
    {
        get
        {
            if (!TryReadPose(out Matrix4x4[] worlds, out _))
            {
                return Model.RestNodeMatrices is Matrix4x4[] rest ? rest : new System.Collections.Generic.List<Matrix4x4>(Model.RestNodeMatrices).ToArray();
            }

            Matrix4x4.Invert(world, out Matrix4x4 inverse);
            Matrix4x4[] model = new Matrix4x4[worlds.Length];
            for (int i = 0; i < worlds.Length; i++)
            {
                model[i] = worlds[i] * inverse;
            }

            return model;
        }
    }

    /// <summary>
    /// The local transform of every node in the last published pose (the clips' values; overrides are not included),
    /// or the rest pose before the first publication. Reading it turns <see cref="PublishPose"/> on.
    /// </summary>
    public ReadOnlySpan<NodeTransform> LocalTransforms
    {
        get
        {
            if (TryReadPose(out _, out NodeTransform[] locals))
            {
                return locals;
            }

            NodeTransform[] rest = new NodeTransform[Model.Nodes.Count];
            for (int i = 0; i < rest.Length; i++)
            {
                rest[i] = Model.Nodes[i].DefaultTransform;
            }

            return rest;
        }
    }

    /// <summary>Counts the poses published so far (0 before the first; VR: one per published frame).</summary>
    public int PoseVersion
    {
        get
        {
            TryReadPose(out _, out _);
            return (int)Math.Min(lastPoseVersion, int.MaxValue);
        }
    }

    /// <summary>The local transform of a node in the last published pose.</summary>
    /// <param name="node">The node.</param>
    /// <returns>Its local transform.</returns>
    public NodeTransform GetLocalTransform(int node) => LocalTransforms[node];

    /// <summary>
    /// Sets a POSE OVERRIDE: the node's local transform is <paramref name="transform"/> every frame, replacing the
    /// clips' value, until <see cref="ClearPoseOverride"/> or <see cref="ResetPose"/> (a command).
    /// </summary>
    /// <param name="node">The node.</param>
    /// <param name="transform">Its local transform.</param>
    public unsafe void SetLocalTransform(int node, in NodeTransform transform)
    {
        CheckNode(node);
        NNodeTransform t = ToNative(transform);
        NativeCall.Check(NativeMethods.cbhmd_instance_pose_override_set(Session.Native, Handle, &node, &t, 1, 0), "Setting a pose override");
    }

    /// <summary>Clears a node's pose override (VR addition; a command).</summary>
    /// <param name="node">The node.</param>
    public unsafe void ClearPoseOverride(int node)
    {
        CheckNode(node);
        NativeCall.Check(NativeMethods.cbhmd_instance_pose_override_set(Session.Native, Handle, &node, null, 1, 1), "Clearing a pose override");
    }

    /// <summary>Clears every pose override and the morph weights set here (a command).</summary>
    public unsafe void ResetPose()
    {
        ThrowIfDisposed();
        morphWeights = null;
        NativeCall.Check(NativeMethods.cbhmd_instance_pose_override_set(Session.Native, Handle, null, null, 0, 2), "Clearing the pose overrides");
        NativeCall.Check(NativeMethods.cbhmd_instance_morph_weights_set(Session.Native, Handle, -1, 0, null, 0), "Clearing the morph weights");
    }

    /// <summary>
    /// Starts a pose edit: a C#-side copy of the last published local transforms (and the morph weights) to change;
    /// the end of the edit (<c>using</c>) sends the nodes that changed as pose overrides, in one command.
    /// </summary>
    /// <returns>The edit.</returns>
    public ModelPoseEdit BeginPoseEdit()
    {
        ThrowIfDisposed();
        if (editId != 0)
        {
            throw new InvalidOperationException("A pose edit is already open on this instance.");
        }

        editCopy = LocalTransforms.ToArray();
        editId = ++nextEditId;
        return new ModelPoseEdit(this, editId, editCopy);
    }

    /// <summary>Ends the open pose edit (as disposing it does).</summary>
    public void EndPoseEdit() => EndPoseEdit(editId);

    internal unsafe void EndPoseEdit(int id)
    {
        if (id == 0 || id != editId)
        {
            return;
        }

        editId = 0;
        if (editMorphNodes != null)
        {
            foreach (int node in editMorphNodes)
            {
                SendMorphWeights(node, MorphWeightSpan(node));
            }

            editMorphNodes = null;
        }

        NodeTransform[] before = LocalTransforms.ToArray();
        System.Collections.Generic.List<int> nodes = new System.Collections.Generic.List<int>();
        System.Collections.Generic.List<NNodeTransform> locals = new System.Collections.Generic.List<NNodeTransform>();
        for (int i = 0; i < editCopy.Length && i < before.Length; i++)
        {
            NodeTransform a = editCopy[i];
            NodeTransform b = before[i];
            if (a.Translation != b.Translation || a.Rotation != b.Rotation || a.Scale != b.Scale)
            {
                nodes.Add(i);
                locals.Add(ToNative(a));
            }
        }

        editCopy = null;
        if (nodes.Count == 0)
        {
            return;
        }

        int[] n = nodes.ToArray();
        NNodeTransform[] l = locals.ToArray();
        fixed (int* pn = n)
        fixed (NNodeTransform* pl = l)
        {
            NativeCall.Check(NativeMethods.cbhmd_instance_pose_override_set(Session.Native, Handle, pn, pl, (uint)n.Length, 0), "Ending a pose edit");
        }
    }

    /// <summary>A node's world matrix in the last published pose (the rest pose before the first publication).</summary>
    /// <param name="node">The node.</param>
    /// <returns>The matrix.</returns>
    public Matrix4x4 GetNodeWorldMatrix(int node)
    {
        if (TryReadPose(out Matrix4x4[] worlds, out _))
        {
            return worlds[node];
        }

        return Model.RestNodeMatrices[node] * world;
    }

    /// <summary>The world matrix of the first node called <paramref name="name"/>, or null when there is none.</summary>
    /// <param name="name">The node's name.</param>
    /// <returns>The matrix, or null.</returns>
    public Matrix4x4? GetNodeWorldMatrixNamed(string name)
    {
        int node = Model.FindNode(name);
        return node < 0 ? null : GetNodeWorldMatrix(node);
    }

    /// <summary>Shows or hides a node and its descendants (a command; the pose is still computed).</summary>
    /// <param name="node">The node.</param>
    /// <param name="visible">Shown.</param>
    public void SetNodeVisible(int node, bool visible)
    {
        CheckNode(node);
        NativeCall.Check(NativeMethods.cbhmd_instance_node_visibility_set(Session.Native, Handle, node, Interop.Native.Flag(visible)), "Showing or hiding a node");
        hiddenNodes ??= new bool[Model.Nodes.Count];
        if (hiddenNodes[node] == visible)
        {
            hiddenNodes[node] = !visible;
            hiddenCount += visible ? -1 : 1;
        }
    }

    /// <summary>Shows or hides the first node called <paramref name="name"/>.</summary>
    /// <param name="name">The node's name.</param>
    /// <param name="visible">Shown.</param>
    /// <returns>False when the model has no node of that name.</returns>
    public bool SetNodeVisibleNamed(string name, bool visible)
    {
        int node = Model.FindNode(name);
        if (node < 0)
        {
            return false;
        }

        SetNodeVisible(node, visible);
        return true;
    }

    /// <summary>True unless the node itself was hidden (its ancestors are not asked).</summary>
    /// <param name="node">The node.</param>
    /// <returns>Whether it is visible.</returns>
    public bool IsNodeVisible(int node) => hiddenNodes == null || (uint)node >= (uint)hiddenNodes.Length || !hiddenNodes[node];

    /// <summary>Shows every node again (a command).</summary>
    public void ShowAllNodes()
    {
        ThrowIfDisposed();
        NativeCall.Check(NativeMethods.cbhmd_instance_node_visibility_set(Session.Native, Handle, -1, 1), "Showing every node");
        hiddenNodes = null;
        hiddenCount = 0;
    }

    /// <summary>The morph weights of a node's mesh: the values set here, or the model's defaults.</summary>
    /// <param name="node">The node.</param>
    /// <returns>The weights.</returns>
    public ReadOnlySpan<float> GetMorphWeights(int node) => MorphWeightSpan(node);

    /// <summary>
    /// Sets one morph weight of a node's mesh (a command): the node's weights set here replace the clips' every frame
    /// until <see cref="ResetPose"/>.
    /// </summary>
    /// <param name="node">The node.</param>
    /// <param name="target">The morph target.</param>
    /// <param name="weight">The weight.</param>
    public void SetMorphWeight(int node, int target, float weight)
    {
        ThrowIfDisposed();
        Span<float> span = MorphWeightSpan(node);
        span[target] = weight;
        SendMorphWeights(node, span);
    }

    /// <summary>
    /// Sets the morph weights of a node's mesh from its first target (a command): they replace the clips' weights of
    /// that node every frame until <see cref="ResetPose"/>.
    /// </summary>
    /// <param name="node">The node.</param>
    /// <param name="weights">The weights.</param>
    public void SetMorphWeights(int node, ReadOnlySpan<float> weights)
    {
        ThrowIfDisposed();
        Span<float> span = MorphWeightSpan(node);
        weights.Slice(0, Math.Min(weights.Length, span.Length)).CopyTo(span);
        SendMorphWeights(node, span);
    }

    /// <summary>Sends a node's weights (all of its targets) as the native side's override.</summary>
    /// <param name="node">The node.</param>
    /// <param name="weights">Its weights.</param>
    internal unsafe void SendMorphWeights(int node, ReadOnlySpan<float> weights)
    {
        if (weights.IsEmpty)
        {
            return;
        }

        fixed (float* w = weights)
        {
            NativeCall.Check(NativeMethods.cbhmd_instance_morph_weights_set(Session.Native, Handle, node, 0, w, (uint)weights.Length), "Setting morph weights");
        }
    }

    /// <summary>The world-space culling bounds as last applied (VR addition), or null while the model loads.</summary>
    public unsafe (Vector3 Min, Vector3 Max)? WorldBounds
    {
        get
        {
            ThrowIfDisposed();
            NVec3 min;
            NVec3 max;
            int status = NativeMethods.cbhmd_instance_bounds_read(Session.Native, Handle, &min, &max);
            if (status == (int)VrStatus.WrongState)
            {
                return null;
            }

            NativeCall.Check(status, "Reading an instance's bounds");
            return (Interop.Native.ToVector3(min), Interop.Native.ToVector3(max));
        }
    }

    /// <summary>A pose edit's writable morph weights of a node: sent when the edit ends.</summary>
    /// <param name="node">The node.</param>
    /// <returns>The weights.</returns>
    internal Span<float> EditMorphWeights(int node)
    {
        Span<float> span = MorphWeightSpan(node);
        (editMorphNodes ??= new System.Collections.Generic.HashSet<int>()).Add(node);
        return span;
    }

    internal Span<float> MorphWeightSpan(int node)
    {
        CheckNode(node);
        if (morphWeights == null)
        {
            float[] baked = Model.BakedMorphWeights;
            morphWeights = baked != null ? (float[])baked.Clone() : new float[Model.MorphWeightCount];
        }

        int offset = Model.MorphWeightOffsets != null && node < Model.MorphWeightOffsets.Length ? Model.MorphWeightOffsets[node] : -1;
        if (offset < 0)
        {
            return Span<float>.Empty;
        }

        int count = Model.Nodes[node].MeshIndex >= 0 ? Model.Meshes[Model.Nodes[node].MeshIndex].MorphTargetCount : 0;
        return morphWeights.AsSpan(offset, Math.Min(count, morphWeights.Length - offset));
    }

    private unsafe bool TryReadPose(out Matrix4x4[] worlds, out NodeTransform[] locals)
    {
        worlds = null;
        locals = null;
        ThrowIfDisposed();
        if (!PublishPose)
        {
            PublishPose = true;
            return false;
        }

        int n = Model.Nodes.Count;
        NMat4[] w = new NMat4[Math.Max(1, n)];
        NNodeTransform[] l = new NNodeTransform[Math.Max(1, n)];
        uint count;
        ulong version;
        ulong frame;
        int status;
        fixed (NMat4* pw = w)
        fixed (NNodeTransform* pl = l)
        {
            status = NativeMethods.cbhmd_instance_pose_read(Session.Native, Handle, pw, pl, (uint)w.Length, &count, &version, &frame);
        }

        if (status == (int)VrStatus.WrongState)
        {
            return false;
        }

        NativeCall.Check(status, "Reading an instance's pose");
        lastPoseVersion = version;
        worlds = new Matrix4x4[count];
        locals = new NodeTransform[count];
        for (int i = 0; i < count; i++)
        {
            worlds[i] = w[i].ToMatrix();
            locals[i] = new NodeTransform(Interop.Native.ToVector3(l[i].Translation), new Quaternion(l[i].Rotation.X, l[i].Rotation.Y, l[i].Rotation.Z, l[i].Rotation.W), Interop.Native.ToVector3(l[i].Scale));
        }

        return count > 0;
    }

    private void CheckNode(int node)
    {
        ThrowIfDisposed();
        if ((uint)node >= (uint)Model.Nodes.Count)
        {
            throw new ArgumentOutOfRangeException(nameof(node), "The model has " + Model.Nodes.Count + " nodes.");
        }
    }

    private void SetFlag(uint flag, bool on)
    {
        ThrowIfDisposed();
        uint next = on ? flags | flag : flags & ~flag;
        NativeCall.Check(NativeMethods.cbhmd_instance_flags_set(Session.Native, Handle, next, flag), "Changing a model instance's flags");
        flags = next;
    }

    private unsafe void SendLook()
    {
        ThrowIfDisposed();
        NInstanceLook look = new NInstanceLook
        {
            Tint = Interop.Native.FromVector3(tint),
            Alpha = alpha,
            EmissiveStrength = emissiveStrength,
            Highlight = Interop.Native.FromVector3(highlight),
        };
        NativeCall.Check(NativeMethods.cbhmd_instance_look_set(Session.Native, Handle, &look), "Changing a model instance's look");
    }

    private static NNodeTransform ToNative(in NodeTransform t) => new NNodeTransform
    {
        Translation = Interop.Native.FromVector3(t.Translation),
        Rotation = new NVec4 { X = t.Rotation.X, Y = t.Rotation.Y, Z = t.Rotation.Z, W = t.Rotation.W },
        Scale = Interop.Native.FromVector3(t.Scale),
    };

    private protected override void OnDisposing()
    {
        Model.Forget(this);
        Session.ForgetPlayer(Handle);
    }
}
