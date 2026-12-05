using System;
using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>An axis-aligned box that may be empty.</summary>
internal struct BoundsBox : IEquatable<BoundsBox>
{
    /// <summary>The minimum corner.</summary>
    public Vector3 Min;

    /// <summary>The maximum corner.</summary>
    public Vector3 Max;

    /// <summary>A box from its corners.</summary>
    /// <param name="min">The minimum corner.</param>
    /// <param name="max">The maximum corner.</param>
    public BoundsBox(Vector3 min, Vector3 max)
    {
        Min = min;
        Max = max;
    }

    /// <summary>The empty box (minimum at the largest float, maximum at the lowest).</summary>
    public static BoundsBox Empty => new BoundsBox(new Vector3(float.MaxValue), new Vector3(float.MinValue));

    /// <summary>True when nothing was added.</summary>
    public readonly bool IsEmpty => !(Min.X <= Max.X && Min.Y <= Max.Y && Min.Z <= Max.Z);

    /// <summary>Grows the box to hold a point.</summary>
    /// <param name="point">The point.</param>
    public void AddPoint(Vector3 point)
    {
        Min = Vector3.Min(Min, point);
        Max = Vector3.Max(Max, point);
    }

    /// <summary>Grows the box to hold another (an empty one adds nothing).</summary>
    /// <param name="other">The other box.</param>
    public void Add(BoundsBox other)
    {
        if (other.IsEmpty) return;
        Min = Vector3.Min(Min, other.Min);
        Max = Vector3.Max(Max, other.Max);
    }

    /// <summary>The axis-aligned box that holds this box placed by <paramref name="matrix" /> (an affine transform).</summary>
    /// <param name="matrix">The transform.</param>
    /// <returns>The placed box.</returns>
    public readonly BoundsBox Transformed(in Matrix4x4 matrix)
    {
        if (IsEmpty) return this;
        Vector3 center = Vector3.Transform((Min + Max) * 0.5f, matrix);
        Vector3 half = (Max - Min) * 0.5f;
        Vector3 reach = (Vector3.Abs(new Vector3(matrix.M11, matrix.M12, matrix.M13)) * half.X)
            + (Vector3.Abs(new Vector3(matrix.M21, matrix.M22, matrix.M23)) * half.Y)
            + (Vector3.Abs(new Vector3(matrix.M31, matrix.M32, matrix.M33)) * half.Z);
        return new BoundsBox(center - reach, center + reach);
    }

    /// <inheritdoc />
    public readonly bool Equals(BoundsBox other) => Min == other.Min && Max == other.Max;

    /// <inheritdoc />
    public override readonly bool Equals(object obj) => obj is BoundsBox other && Equals(other);

    /// <inheritdoc />
    public override readonly int GetHashCode() => HashCode.Combine(Min, Max);

    /// <inheritdoc />
    public override readonly string ToString() => Min + ".." + Max;
}

/// <summary>
/// The model data the culling bounds are worked out from: the model's hierarchy, meshes, skins and clips, its draw
/// layout (as <see cref="Model" /> holds it) and - for the vertex pass, <see cref="ModelBounds.Measure" /> - its
/// vertices and skin influences as uploaded.
/// </summary>
internal sealed class ModelBoundsSource
{
    public IReadOnlyList<ModelNode> Nodes;
    public IReadOnlyList<ModelMesh> Meshes;
    public IReadOnlyList<ModelSkin> Skins;
    public IReadOnlyList<ModelAnimation> Animations;
    public int[] NodeOrder;
    public ModelDrawItem[] DrawItems;
    public int[] MorphWeightOffsets;
    public int MorphWeightCount;
    public float[] BakedMorphWeights;
    public int[] SkinPaletteOffsets;
    public int PaletteSize;
    public Vector3 BoundsMin;
    public Vector3 BoundsMax;
    public int TriangleCount;
    public ReadOnlyMemory<ModelVertex> Vertices;
    public ReadOnlyMemory<ModelSkinVertex> SkinVertices;
}

/// <summary>
/// What the vertex pass of the culling bounds keeps (<see cref="ModelBounds.Measure" />): per non-skinned draw item its
/// box in node space (with its morph reach), and per joint of every skin the box of the skin's vertices that joint
/// moves, in the joint's own space. Small; the vertices are not kept.
/// </summary>
internal sealed class ModelBoundsParts
{
    /// <summary>A part's box in its node's space, placed by the node's matrix.</summary>
    public (int Node, BoundsBox Local)[] NodeBoxes;

    /// <summary>Per joint of the instance palette: its box in joint space, placed by the joint node's matrix.</summary>
    public BoundsBox[] JointBoxes;
}

/// <summary>
/// The CULLING BOUNDS of a model: its rest-pose bounds grown,
/// conservatively, to hold every pose the model's own clips reach, so that a moving instance is never culled while a
/// part of it is in view. CPU only, host-tested.
/// </summary>
/// <remarks>
/// <para>
/// Node animation: every clip is sampled at its keyframes and between them (often enough that no rotation turns more
/// than <see cref="MaxSampleTurn" /> from one sample to the next), the node matrices of each sampled pose computed, and
/// each part's box placed by its node's matrix. Skinned parts: for every joint, the box of the skin's vertices that
/// joint moves, in the joint's own space; each sampled pose places every joint's box by the joint's matrix (a skinned
/// vertex is a weighted average of its joints' placements, so it lies inside the boxes of its joints). Morph targets:
/// every target at full weight (the weight anywhere from 0 to 1, or to the node's default or a clip's key if those reach
/// further), all targets together. Then the box grows by <see cref="CullingMargin" /> of its diagonal on every side for
/// the motion between samples (only for a model with clips; a model without clips keeps the exact box).
/// </para>
/// <para>
/// Two steps, so loading stays cheap: <see cref="Measure" /> (one pass over the skinned and morphed parts' vertices, at
/// load, while the vertices are at hand) and <see cref="Sample" /> (the clips, when the bounds are first asked for).
/// Not covered: a pose set by hand outside the clips - an instance's <c>NeverCull</c> exists for that.
/// </para>
/// </remarks>
internal static class ModelBounds
{
    /// <summary>The largest turn of one rotation channel between two neighbouring samples (10 degrees).</summary>
    public const float MaxSampleTurn = 10f * MathF.PI / 180f;

    /// <summary>The fraction of the box's diagonal the culling bounds of an animated model grow by on every side.</summary>
    public const float CullingMargin = 0.02f;

    /// <summary>Samples per key interval of a cubic spline at least (for its overshoot).</summary>
    private const int CubicSteps = 4;

    /// <summary>Samples per key interval of a linear channel at least.</summary>
    private const int LinearSteps = 2;

    /// <summary>Samples per key interval at most.</summary>
    private const int MaxSteps = 64;

    /// <summary>Both steps at once: the model's culling bounds (minimum, maximum); (0, 0, 0) twice for a model that draws nothing.</summary>
    /// <param name="source">The model data, vertices included.</param>
    /// <returns>The bounds.</returns>
    public static (Vector3 Min, Vector3 Max) CullingBounds(ModelBoundsSource source) => Sample(source, Measure(source));

    /// <summary>The vertex pass: each part's box in node space, or (skinned) its vertices in the space of the joints that move them.</summary>
    /// <param name="source">The model data, vertices included (without them, a part's stored bounds stand in).</param>
    /// <returns>The boxes.</returns>
    public static ModelBoundsParts Measure(ModelBoundsSource source)
    {
        ModelBoundsParts parts = new ModelBoundsParts { NodeBoxes = Array.Empty<(int, BoundsBox)>(), JointBoxes = new BoundsBox[source.PaletteSize] };
        Array.Fill(parts.JointBoxes, BoundsBox.Empty);
        if (source.TriangleCount == 0) return parts;
        (float Low, float High)[] ranges = WeightRanges(source);
        List<(int Node, BoundsBox Local)> nodeBoxes = new List<(int, BoundsBox)>();
        foreach (ModelDrawItem item in source.DrawItems)
        {
            if ((uint)item.Mesh >= (uint)source.Meshes.Count) continue;
            IReadOnlyList<ModelPrimitive> primitives = source.Meshes[item.Mesh].Primitives;
            if ((uint)item.Primitive >= (uint)primitives.Count) continue;
            ModelPrimitive primitive = primitives[item.Primitive];
            ModelNode node = source.Nodes[item.Node];
            List<(ReadOnlyMemory<Vector3> Deltas, (float Low, float High) Range)> morphs = MorphRanges(primitive, node, source.MorphWeightOffsets[item.Node], ranges);

            // The renderer's rule: skinned when the primitive has skin data AND its node a skin.
            int skin = node.SkinIndex;
            if (skin >= 0 && skin < source.Skins.Count && primitive.IsSkinned)
            {
                AddSkinned(source, primitive, morphs, source.Skins[skin], source.SkinPaletteOffsets[skin], parts.JointBoxes);
            }
            else
            {
                nodeBoxes.Add((item.Node, MorphedVertices(source, primitive, morphs) ?? MorphedBox(primitive, morphs)));
            }
        }

        parts.NodeBoxes = nodeBoxes.ToArray();
        return parts;
    }

    /// <summary>The clip pass: the rest bounds grown by every part placed in the rest pose and in every sampled pose of every clip, with the margin for a model with clips.</summary>
    /// <param name="source">The model data (the vertices are not read).</param>
    /// <param name="parts">The boxes of <see cref="Measure" />.</param>
    /// <returns>The bounds; (0, 0, 0) twice for a model that draws nothing.</returns>
    public static (Vector3 Min, Vector3 Max) Sample(ModelBoundsSource source, ModelBoundsParts parts)
    {
        if (source.TriangleCount == 0) return (Vector3.Zero, Vector3.Zero);
        BoundsBox bounds = new BoundsBox(source.BoundsMin, source.BoundsMax);
        int nodeCount = source.Nodes.Count;
        NodeTransform[] rest = new NodeTransform[nodeCount];
        for (int index = 0; index < nodeCount; index++) rest[index] = source.Nodes[index].DefaultTransform;
        Matrix4x4[] matrices = new Matrix4x4[nodeCount];
        Place(source, parts, rest, matrices, ref bounds);
        bool sampled = false;
        NodeTransform[] locals = new NodeTransform[nodeCount];
        foreach (ModelAnimation clip in source.Animations)
        {
            foreach (float time in SampleTimes(clip))
            {
                rest.AsSpan().CopyTo(locals);
                ApplyClip(clip, time, locals);
                Place(source, parts, locals, matrices, ref bounds);
                sampled = true;
            }
        }

        if (sampled)
        {
            float margin = (bounds.Max - bounds.Min).Length() * CullingMargin;
            bounds.Min -= new Vector3(margin);
            bounds.Max += new Vector3(margin);
        }

        return (bounds.Min, bounds.Max);
    }

    /// <summary>
    /// The times a clip is sampled at: every key of every transform channel, and steps between keys - at least
    /// <see cref="LinearSteps" /> (cubic splines <see cref="CubicSteps" />), more for a rotation that turns far, so that
    /// no step turns more than <see cref="MaxSampleTurn" />. Sorted, each once.
    /// </summary>
    /// <param name="clip">The clip.</param>
    /// <returns>The times.</returns>
    public static List<float> SampleTimes(ModelAnimation clip)
    {
        List<float> times = new List<float>();
        foreach (ModelAnimationChannel channel in clip.ChannelArray)
        {
            if (channel.Path == AnimationPath.Weights) continue;
            float[] keys = channel.TimeArray;
            if (keys.Length == 0) continue;
            times.Add(keys[0]);
            for (int key = 0; key < keys.Length - 1; key++)
            {
                int steps = channel.Interpolation switch
                {
                    AnimationInterpolation.Step => 1,
                    AnimationInterpolation.Linear => Math.Max(LinearSteps, TurnSteps(channel, key)),
                    _ => Math.Max(CubicSteps, TurnSteps(channel, key)),
                };
                steps = Math.Min(steps, MaxSteps);
                float from = keys[key];
                float to = keys[key + 1];
                for (int step = 1; step <= steps; step++) times.Add(from + ((to - from) * step / steps));
            }
        }

        times.RemoveAll(time => !float.IsFinite(time));
        times.Sort();
        int write = 0;
        for (int read = 0; read < times.Count; read++)
        {
            if (write == 0 || times[read] != times[write - 1]) times[write++] = times[read];
        }

        times.RemoveRange(write, times.Count - write);
        return times;
    }

    /// <summary>Applies a clip's transform channels at a time over the given local transforms (morph weights are covered by their ranges instead).</summary>
    /// <param name="clip">The clip.</param>
    /// <param name="time">The clip time.</param>
    /// <param name="locals">The local transforms, written.</param>
    public static void ApplyClip(ModelAnimation clip, float time, Span<NodeTransform> locals)
    {
        Span<float> value = stackalloc float[4];
        foreach (ModelAnimationChannel channel in clip.ChannelArray)
        {
            if (channel.Path == AnimationPath.Weights || channel.ComponentCount > 4 || (uint)channel.Node >= (uint)locals.Length) continue;
            if (channel.KeyCount == 0) continue;
            value.Clear();
            channel.Sample(time, value);
            ref NodeTransform local = ref locals[channel.Node];
            switch (channel.Path)
            {
                case AnimationPath.Translation:
                    local.Translation = new Vector3(value[0], value[1], value[2]);
                    break;
                case AnimationPath.Rotation:
                    Quaternion rotation = new Quaternion(value[0], value[1], value[2], value[3]);
                    if (rotation.LengthSquared() > 0f) local.Rotation = Quaternion.Normalize(rotation);
                    break;
                case AnimationPath.Scale:
                    local.Scale = new Vector3(value[0], value[1], value[2]);
                    break;
            }
        }
    }

    /// <summary>Every node's model-space matrix for these local transforms, parents first (as an instance computes them: a node with a fixed matrix keeps it).</summary>
    /// <param name="nodes">The nodes.</param>
    /// <param name="order">The nodes, parents first.</param>
    /// <param name="locals">The local transforms.</param>
    /// <param name="matrices">Receives the matrices.</param>
    public static void PoseMatrices(IReadOnlyList<ModelNode> nodes, int[] order, ReadOnlySpan<NodeTransform> locals, Span<Matrix4x4> matrices)
    {
        matrices.Fill(Matrix4x4.Identity);
        foreach (int index in order)
        {
            ModelNode node = nodes[index];
            Matrix4x4 local = node.HasFixedMatrix ? node.LocalMatrix : locals[index].ToMatrix();
            matrices[index] = node.Parent >= 0 ? local * matrices[node.Parent] : local;
        }
    }

    /// <summary>Places every part's box for one pose and adds it to the bounds.</summary>
    private static void Place(ModelBoundsSource source, ModelBoundsParts parts, ReadOnlySpan<NodeTransform> locals, Matrix4x4[] matrices, ref BoundsBox bounds)
    {
        PoseMatrices(source.Nodes, source.NodeOrder, locals, matrices);
        foreach ((int node, BoundsBox local) in parts.NodeBoxes) bounds.Add(local.Transformed(matrices[node]));
        for (int skin = 0; skin < source.Skins.Count; skin++)
        {
            int offset = source.SkinPaletteOffsets[skin];
            ReadOnlySpan<int> joints = source.Skins[skin].Joints.Span;
            for (int joint = 0; joint < joints.Length; joint++)
            {
                int node = joints[joint];
                if (offset + joint < parts.JointBoxes.Length && (uint)node < (uint)matrices.Length) bounds.Add(parts.JointBoxes[offset + joint].Transformed(matrices[node]));
            }
        }
    }

    /// <summary>
    /// Per morph-weight slot: the range of (weight - the weight baked into the vertex buffer) the renderer can apply - the
    /// weight from 0 to 1, widened to the node's default and to every key of the clips' weight channels.
    /// </summary>
    private static (float Low, float High)[] WeightRanges(ModelBoundsSource source)
    {
        (float Low, float High)[] ranges = new (float, float)[source.MorphWeightCount];
        Array.Fill(ranges, (0f, 1f));
        void Widen(int slot, float value)
        {
            if ((uint)slot >= (uint)ranges.Length || !float.IsFinite(value)) return;
            ranges[slot] = (Math.Min(ranges[slot].Low, value), Math.Max(ranges[slot].High, value));
        }

        for (int index = 0; index < source.Nodes.Count; index++)
        {
            int offset = source.MorphWeightOffsets[index];
            if (offset < 0) continue;
            ReadOnlySpan<float> defaults = source.Nodes[index].DefaultMorphWeights.Span;
            for (int target = 0; target < defaults.Length; target++) Widen(offset + target, defaults[target]);
        }

        foreach (ModelAnimation clip in source.Animations)
        {
            foreach (ModelAnimationChannel channel in clip.ChannelArray)
            {
                if (channel.Path != AnimationPath.Weights || (uint)channel.Node >= (uint)source.MorphWeightOffsets.Length) continue;
                int offset = source.MorphWeightOffsets[channel.Node];
                if (offset < 0) continue;
                int components = channel.ComponentCount;
                bool cubic = channel.Interpolation == AnimationInterpolation.CubicSpline;
                int stride = cubic ? components * 3 : components;
                int first = cubic ? components : 0;
                float[] values = channel.ValueArray;
                for (int key = 0; key < channel.KeyCount; key++)
                {
                    for (int target = 0; target < components; target++)
                    {
                        int at = (key * stride) + first + target;
                        if (at < values.Length) Widen(offset + target, values[at]);
                    }
                }
            }
        }

        for (int slot = 0; slot < ranges.Length; slot++)
        {
            float baked = slot < source.BakedMorphWeights.Length ? source.BakedMorphWeights[slot] : 0f;
            ranges[slot] = (ranges[slot].Low - baked, ranges[slot].High - baked);
        }

        return ranges;
    }

    /// <summary>The morph targets of a primitive the renderer applies, each with its weight range; empty when it applies none.</summary>
    private static List<(ReadOnlyMemory<Vector3> Deltas, (float Low, float High) Range)> MorphRanges(ModelPrimitive primitive, ModelNode node, int offset, (float Low, float High)[] ranges)
    {
        List<(ReadOnlyMemory<Vector3>, (float, float))> morphs = new List<(ReadOnlyMemory<Vector3>, (float, float))>();
        if (offset < 0) return morphs;
        int count = Math.Min(primitive.MorphTargets.Count, node.DefaultMorphWeights.Length);
        for (int target = 0; target < count; target++)
        {
            ReadOnlyMemory<Vector3> deltas = primitive.MorphTargets[target].PositionDeltas;
            if (deltas.Length == 0 || offset + target >= ranges.Length) continue;
            morphs.Add((deltas, ranges[offset + target]));
        }

        return morphs;
    }

    /// <summary>How far a delta can move a vertex along each axis for weights in a range: (least, most).</summary>
    private static (Vector3 Least, Vector3 Most) Reach(Vector3 delta, (float Low, float High) range)
    {
        Vector3 a = delta * range.Low;
        Vector3 b = delta * range.High;
        return (Vector3.Min(a, b), Vector3.Max(a, b));
    }

    /// <summary>
    /// A primitive's box with every morph target anywhere in its range, vertex by vertex: each vertex widened by how far
    /// every target can move IT. Null when the primitive has no morph targets (its stored bounds are exact) or its
    /// vertices are not at hand.
    /// </summary>
    private static BoundsBox? MorphedVertices(ModelBoundsSource source, ModelPrimitive primitive, List<(ReadOnlyMemory<Vector3> Deltas, (float Low, float High) Range)> morphs)
    {
        if (morphs.Count == 0) return null;
        if (!TryRecords(source.Vertices, primitive.BaseVertex, primitive.VertexCount, out ReadOnlySpan<ModelVertex> vertices)) return null;
        BoundsBox bounds = BoundsBox.Empty;
        for (int index = 0; index < vertices.Length; index++)
        {
            Vector3 least = vertices[index].Position;
            Vector3 most = least;
            foreach ((ReadOnlyMemory<Vector3> deltas, (float Low, float High) range) in morphs)
            {
                if (index >= deltas.Length) continue;
                (Vector3 low, Vector3 high) = Reach(deltas.Span[index], range);
                least += low;
                most += high;
            }

            bounds.AddPoint(least);
            bounds.AddPoint(most);
        }

        return bounds;
    }

    /// <summary>A primitive's box with every morph target anywhere in its range, without its vertices: the stored bounds widened by the most any target moves any vertex, all targets added together.</summary>
    private static BoundsBox MorphedBox(ModelPrimitive primitive, List<(ReadOnlyMemory<Vector3> Deltas, (float Low, float High) Range)> morphs)
    {
        BoundsBox bounds = new BoundsBox(primitive.BoundsMin, primitive.BoundsMax);
        foreach ((ReadOnlyMemory<Vector3> deltas, (float Low, float High) range) in morphs)
        {
            Vector3 least = Vector3.Zero;
            Vector3 most = Vector3.Zero;
            ReadOnlySpan<Vector3> span = deltas.Span;
            int count = Math.Min(span.Length, primitive.VertexCount);
            for (int index = 0; index < count; index++)
            {
                (Vector3 low, Vector3 high) = Reach(span[index], range);
                least = Vector3.Min(least, low);
                most = Vector3.Max(most, high);
            }

            bounds.Min += least;
            bounds.Max += most;
        }

        return bounds;
    }

    /// <summary>
    /// Adds a skinned primitive's vertices (each with its morph reach) to the boxes of the joints that move them, in each
    /// joint's own space. Without the vertex or skin data the whole primitive's box goes to every joint of the skin.
    /// </summary>
    private static void AddSkinned(ModelBoundsSource source, ModelPrimitive primitive, List<(ReadOnlyMemory<Vector3> Deltas, (float Low, float High) Range)> morphs, ModelSkin skin, int offset, BoundsBox[] jointBoxes)
    {
        ReadOnlyMemory<Matrix4x4> inverseBinds = skin.InverseBindMatrices;
        int jointCount = skin.JointCount;
        Matrix4x4 InverseBind(int joint) => joint < inverseBinds.Length ? inverseBinds.Span[joint] : Matrix4x4.Identity;
        bool haveVertices = TryRecords(source.Vertices, primitive.BaseVertex, primitive.VertexCount, out ReadOnlySpan<ModelVertex> vertices);
        ReadOnlySpan<ModelSkinVertex> influences = default;
        bool haveInfluences = primitive.SkinBaseVertex >= 0 && TryRecords(source.SkinVertices, primitive.SkinBaseVertex, primitive.VertexCount, out influences);
        if (!haveVertices || !haveInfluences)
        {
            BoundsBox whole = MorphedBox(primitive, morphs);
            for (int joint = 0; joint < jointCount; joint++)
            {
                if (offset + joint < jointBoxes.Length) jointBoxes[offset + joint].Add(whole.Transformed(InverseBind(joint)));
            }

            return;
        }

        Span<int> joints = stackalloc int[4];
        Span<float> weights = stackalloc float[4];
        for (int index = 0; index < vertices.Length; index++)
        {
            Vector3 position = vertices[index].Position;
            BoundsBox reached = new BoundsBox(position, position);
            foreach ((ReadOnlyMemory<Vector3> deltas, (float Low, float High) range) in morphs)
            {
                if (index >= deltas.Length) continue;
                (Vector3 low, Vector3 high) = Reach(deltas.Span[index], range);
                reached.Min += low;
                reached.Max += high;
            }

            ModelSkinVertex influence = influences[index];
            joints[0] = influence.Joint0;
            joints[1] = influence.Joint1;
            joints[2] = influence.Joint2;
            joints[3] = influence.Joint3;
            weights[0] = influence.Weights.X;
            weights[1] = influence.Weights.Y;
            weights[2] = influence.Weights.Z;
            weights[3] = influence.Weights.W;
            bool point = morphs.Count == 0;
            for (int slot = 0; slot < 4; slot++)
            {
                int joint = joints[slot];
                if (!(weights[slot] > 0f) || joint >= jointCount || offset + joint >= jointBoxes.Length) continue;

                // A box with no morph reach is a point: placing the point is the same as placing the box.
                if (point) jointBoxes[offset + joint].AddPoint(Vector3.Transform(position, InverseBind(joint)));
                else jointBoxes[offset + joint].Add(reached.Transformed(InverseBind(joint)));
            }
        }
    }

    /// <summary>Records from a first one on; false when the memory does not hold them all.</summary>
    private static bool TryRecords<T>(ReadOnlyMemory<T> memory, int first, int count, out ReadOnlySpan<T> records)
    {
        records = default;
        if (first < 0 || count < 0 || (long)first + count > memory.Length) return false;
        records = memory.Span.Slice(first, count);
        return true;
    }

    /// <summary>The steps a rotation channel needs between key <paramref name="key" /> and the next so that no step turns more than <see cref="MaxSampleTurn" />; 1 for other channels.</summary>
    private static int TurnSteps(ModelAnimationChannel channel, int key)
    {
        if (channel.Path != AnimationPath.Rotation || channel.ComponentCount != 4) return 1;
        bool cubic = channel.Interpolation == AnimationInterpolation.CubicSpline;
        float[] values = channel.ValueArray;
        bool At(int k, out Quaternion q)
        {
            int start = cubic ? ((k * 3) + 1) * 4 : k * 4;
            q = default;
            if (start + 4 > values.Length) return false;
            q = new Quaternion(values[start], values[start + 1], values[start + 2], values[start + 3]);
            if (!(q.LengthSquared() > 0f)) return false;
            q = Quaternion.Normalize(q);
            return true;
        }

        if (!At(key, out Quaternion a) || !At(key + 1, out Quaternion b)) return 1;
        float turn = 2f * MathF.Acos(MathF.Min(MathF.Abs(Quaternion.Dot(a, b)), 1f));
        return (int)MathF.Ceiling(turn / MaxSampleTurn);
    }
}
