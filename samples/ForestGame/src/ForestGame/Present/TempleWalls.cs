using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using ForestGame.Rules.Sim;

namespace ForestGame.Present;

/// <summary>
/// Where a temple's walls and columns stand, from its geometry: what the player cannot walk
/// through (<see cref="Walls"/>). The temple's opaque triangles are cut at a few heights between
/// the ends of <see cref="BandLow"/> and <see cref="BandHigh"/> (above any step or platform the
/// player's feet would be on, below the lintels); every grid cell such a cut passes through is
/// blocked. Doorways and the gaps between columns stay open, so the player walks in where the
/// building has openings. Each blocked cell keeps the height of the walls there: the highest point of
/// the triangles that cut it (a player whose feet are above it is not blocked by it, and one coming
/// down there stands on it).
/// </summary>
public static class TempleWalls
{
    /// <summary>The lowest height (metres above the ground) that blocks walking: hip height; lower parts (steps, platforms, low rims) are walked over.</summary>
    public const float BandLow = 1.1f;

    /// <summary>The highest height that blocks walking: head height (lintels above it do not block).</summary>
    public const float BandHigh = 1.9f;

    /// <summary>The grid's cell size, metres.</summary>
    public const float Cell = 0.25f;

    /// <summary>
    /// The walls of a temple model placed at the world origin, unrotated, from its CPU data
    /// (<see cref="Model.Vertices"/>, <see cref="Model.Indices"/> and <see cref="Model.RestNodeMatrices"/>;
    /// the model must keep its CPU data). Glass and cloth (blended) and leaves (alpha-tested) do
    /// not block; skinned parts are left out.
    /// </summary>
    /// <param name="model">The temple.</param>
    /// <returns>The walls (empty when nothing blocks).</returns>
    public static Walls Of(Model model)
    {
        ArgumentNullException.ThrowIfNull(model);
        var heights = new float[5];
        for (int i = 0; i < heights.Length; i++)
        {
            heights[i] = BandLow + (BandHigh - BandLow) * i / 4f;
        }
        ReadOnlySpan<ModelVertex> vertices = model.Vertices.Span;
        ReadOnlySpan<uint> indices = model.Indices.Span;
        IReadOnlyList<Matrix4x4> rest = model.RestNodeMatrices;
        var segments = new List<(Vector2 A, Vector2 B, float Top)>();
        Span<Vector3> c = stackalloc Vector3[3];
        foreach (ModelNode node in model.Nodes)
        {
            if (!node.InScene || node.SkinIndex >= 0 || node.MeshIndex < 0 || node.MeshIndex >= model.Meshes.Count)
            {
                continue;
            }
            Matrix4x4 toWorld = rest[node.Index];
            foreach (ModelPrimitive p in model.Meshes[node.MeshIndex].Primitives)
            {
                bool solid = p.Material == null || p.Material.AlphaMode == MaterialAlphaMode.Opaque;
                if (!solid || p.IsSkinned)
                {
                    continue;
                }
                for (uint t = 0; t + 2 < p.IndexCount; t += 3)
                {
                    for (int k = 0; k < 3; k++)
                    {
                        c[k] = Vector3.Transform(vertices[p.BaseVertex + (int)indices[(int)(p.FirstIndex + t) + k]].Position, toWorld);
                    }
                    float lo = MathF.Min(c[0].Y, MathF.Min(c[1].Y, c[2].Y));
                    float hi = MathF.Max(c[0].Y, MathF.Max(c[1].Y, c[2].Y));
                    if (hi < BandLow || lo > BandHigh)
                    {
                        continue;
                    }
                    foreach (float h in heights)
                    {
                        if (Cut(c, h) is (Vector2 a, Vector2 b))
                        {
                            segments.Add((a, b, hi));
                        }
                    }
                }
            }
        }
        if (segments.Count == 0)
        {
            return Walls.Empty();
        }
        var min = new Vector2(float.MaxValue);
        var max = new Vector2(float.MinValue);
        foreach ((Vector2 a, Vector2 b, float _) in segments)
        {
            min = Vector2.Min(min, Vector2.Min(a, b));
            max = Vector2.Max(max, Vector2.Max(a, b));
        }
        Vector2 origin = min - new Vector2(Cell);
        int width = (int)MathF.Ceiling((max.X - origin.X) / Cell) + 1;
        int depth = (int)MathF.Ceiling((max.Y - origin.Y) / Cell) + 1;
        var walls = new Walls(origin, Cell, width, depth);
        foreach ((Vector2 a, Vector2 b, float top) in segments)
        {
            int steps = Math.Max(1, (int)MathF.Ceiling((b - a).Length() / (Cell * 0.5f)));
            for (int k = 0; k <= steps; k++)
            {
                walls.Block(Vector2.Lerp(a, b, k / (float)steps), top);
            }
        }
        return walls;
    }

    /// <summary>Where a triangle crosses the height <paramref name="h"/>: a segment in (x, z), if it does.</summary>
    private static (Vector2, Vector2)? Cut(ReadOnlySpan<Vector3> c, float h)
    {
        Span<Vector2> points = stackalloc Vector2[3];
        int n = 0;
        for (int e = 0; e < 3; e++)
        {
            Vector3 a = c[e];
            Vector3 b = c[(e + 1) % 3];
            if ((a.Y - h) * (b.Y - h) < 0f)
            {
                Vector3 q = Vector3.Lerp(a, b, (h - a.Y) / (b.Y - a.Y));
                points[n++] = new Vector2(q.X, q.Z);
            }
        }
        return n == 2 ? (points[0], points[1]) : null;
    }
}
