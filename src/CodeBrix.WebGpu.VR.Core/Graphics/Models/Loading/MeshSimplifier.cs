using System;
using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics.Loading;

/// <summary>
/// Load-time mesh simplification by vertex clustering, for distant copies of heavy models (a fallen log of 20,000
/// triangles seen from 15 m covers a few hundred pixels) and for the temples (whose walls the game cuts from the
/// simplified geometry).
/// </summary>
/// <remarks>
/// Space is cut into cubes of a given size; the vertices of one primitive that fall into the same cube, face the same way
/// (the dominant axis of the normal and its sign, so hard edges stay) and lie in the same 1/8 x 1/8 cell of texture
/// coordinates (so texture seams stay) become one vertex at their mean position, with the attributes of the original
/// vertex nearest to that mean and the mean normal. Triangles whose corners collapse together are dropped, and the same
/// triangle is kept once. Skinned primitives and primitives with morph targets are copied unchanged. The primitives'
/// bounds, the materials, nodes, skins and animations are kept. This is the forest game's simplification, step for
/// step, so the same cell gives the same geometry.
/// </remarks>
internal static class MeshSimplifier
{
    /// <summary>The texture-coordinate step that separates clusters (an eighth of the texture along each coordinate).</summary>
    private const float UvStep = 0.125f;

    /// <summary>Simplifies a model's content in place.</summary>
    /// <param name="content">The content (its vertex and index arrays and its primitives' ranges are replaced).</param>
    /// <param name="cell">The cube size (model units; metres for the game's models).</param>
    public static void Simplify(ModelContent content, float cell)
    {
        cell = Math.Max(cell, 1e-6f);
        ModelVertex[] source = content.Vertices;
        uint[] sourceIndices = content.Indices;
        List<ModelVertex> vertices = new List<ModelVertex>();
        List<uint> indices = new List<uint>();
        int largest = 0;
        foreach (ModelMesh mesh in content.Meshes)
        {
            foreach (ModelPrimitive primitive in mesh.Primitives)
            {
                int baseVertex = primitive.BaseVertex;
                int count = primitive.VertexCount;
                int first = (int)primitive.FirstIndex;
                int indexCount = (int)primitive.IndexCount;
                int newBase = vertices.Count;
                int firstIndex = indices.Count;
                if (primitive.IsSkinned || primitive.MorphTargets.Count > 0)
                {
                    for (int index = 0; index < count; index++) vertices.Add(source[baseVertex + index]);
                    for (int index = 0; index < indexCount; index++) indices.Add(sourceIndices[first + index]);
                }
                else
                {
                    // Cluster each vertex.
                    Dictionary<(int, int, int, int, int, int), int> clusterOf = new Dictionary<(int, int, int, int, int, int), int>();
                    List<List<int>> members = new List<List<int>>();
                    int[] map = new int[count];
                    for (int index = 0; index < count; index++)
                    {
                        ModelVertex v = source[baseVertex + index];
                        Vector3 p = Floor(v.Position / cell);
                        Vector2 uv = new Vector2(MathF.Floor(v.TexCoord0.X / UvStep), MathF.Floor(v.TexCoord0.Y / UvStep));
                        (int, int, int, int, int, int) key = ((int)p.X, (int)p.Y, (int)p.Z, NormalBin(v.Normal), (int)uv.X, (int)uv.Y);
                        if (!clusterOf.TryGetValue(key, out int id))
                        {
                            id = members.Count;
                            members.Add(new List<int>());
                            clusterOf[key] = id;
                        }

                        members[id].Add(index);
                        map[index] = id;
                    }

                    // One vertex per cluster that a kept triangle uses.
                    List<(int, int, int)> kept = new List<(int, int, int)>();
                    HashSet<(int, int, int)> seen = new HashSet<(int, int, int)>();
                    for (int index = 0; index + 2 < indexCount; index += 3)
                    {
                        int c0 = map[sourceIndices[first + index]];
                        int c1 = map[sourceIndices[first + index + 1]];
                        int c2 = map[sourceIndices[first + index + 2]];
                        if (c0 == c1 || c1 == c2 || c0 == c2) continue;

                        // The same triangle (in any rotation) only once.
                        int[] c = { c0, c1, c2 };
                        int r = 0;
                        for (int k = 1; k < 3; k++)
                        {
                            if (c[k] < c[r]) r = k;
                        }

                        if (seen.Add((c[r], c[(r + 1) % 3], c[(r + 2) % 3]))) kept.Add((c0, c1, c2));
                    }

                    Dictionary<int, uint> newIndex = new Dictionary<int, uint>();
                    foreach ((int a, int b, int c) in kept)
                    {
                        foreach (int id in new[] { a, b, c })
                        {
                            if (!newIndex.TryGetValue(id, out uint at))
                            {
                                at = (uint)newIndex.Count;
                                newIndex[id] = at;
                                List<int> group = members[id];
                                Vector3 sum = Vector3.Zero;
                                Vector3 normalSum = Vector3.Zero;
                                foreach (int member in group)
                                {
                                    sum += source[baseVertex + member].Position;
                                    normalSum += source[baseVertex + member].Normal;
                                }

                                Vector3 mean = sum / group.Count;
                                Vector3 normal = NormalizeOrZero(normalSum);
                                int nearest = group[0];
                                float best = Vector3.DistanceSquared(source[baseVertex + nearest].Position, mean);
                                for (int member = 1; member < group.Count; member++)
                                {
                                    float distance = Vector3.DistanceSquared(source[baseVertex + group[member]].Position, mean);
                                    if (distance < best)
                                    {
                                        best = distance;
                                        nearest = group[member];
                                    }
                                }

                                ModelVertex vertex = source[baseVertex + nearest];
                                vertex.Position = mean;
                                if (normal != Vector3.Zero) vertex.Normal = normal;
                                vertices.Add(vertex);
                            }

                            indices.Add(at);
                        }
                    }
                }

                primitive.BaseVertex = newBase;
                primitive.VertexCount = vertices.Count - newBase;
                primitive.FirstIndex = (uint)firstIndex;
                primitive.IndexCount = (uint)(indices.Count - firstIndex);
                largest = Math.Max(largest, primitive.VertexCount);
            }
        }

        content.Vertices = vertices.ToArray();
        content.Indices = indices.ToArray();
        content.VertexCount = content.Vertices.Length;
        content.IndexCount = content.Indices.Length;
        content.WideIndices = content.VertexCount > 0 && largest > 65536;
        content.SimplifiedCell = cell;
    }

    /// <summary>Which way a normal faces: its dominant axis and that axis's sign (0 +X, 1 -X, 2 +Y, 3 -Y, 4 +Z, 5 -Z).</summary>
    /// <param name="n">The normal.</param>
    /// <returns>The bin.</returns>
    private static int NormalBin(Vector3 n)
    {
        Vector3 a = Vector3.Abs(n);
        if (a.X >= a.Y && a.X >= a.Z) return n.X >= 0f ? 0 : 1;
        if (a.Y >= a.Z) return n.Y >= 0f ? 2 : 3;
        return n.Z >= 0f ? 4 : 5;
    }

    private static Vector3 Floor(Vector3 value) => new Vector3(MathF.Floor(value.X), MathF.Floor(value.Y), MathF.Floor(value.Z));

    private static Vector3 NormalizeOrZero(Vector3 value)
    {
        float length = value.Length();
        return length > 0f && float.IsFinite(length) ? value / length : Vector3.Zero;
    }
}
