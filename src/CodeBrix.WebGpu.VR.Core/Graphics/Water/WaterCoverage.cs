using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics.Water;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A water surface's coverage on the CPU: columns x rows cells over its rectangle, cell (column, row) at
/// <c>row * columns + column</c>, row 0 along the rectangle's edge of least local Z, column 0 along its edge of least local
/// X; 0 no water to 255 full water - the bytes the GPU picture of a <see cref="WaterMask" /> made from it holds, so
/// <see cref="Sample" /> is the shader's read. Coordinates 0..1 below run across the columns (u, local X) and the rows (v,
/// local Z); <see cref="WaterSurface.ToMask" /> maps a world point there. Distances of the edge's fade are in CELLS: make
/// the cells square on the surface (columns : rows as the size's x : z) for an even edge.
/// </summary>
public sealed class WaterCoverage
{
    /// <summary>The most cells per side.</summary>
    public const int MaxCells = 2048;

    private readonly byte[] cells;

    /// <summary>Water everywhere (1 to <see cref="MaxCells" /> cells a side).</summary>
    /// <param name="columns">Cells across.</param>
    /// <param name="rows">Cells down.</param>
    public WaterCoverage(int columns, int rows)
    {
        Columns = Math.Clamp(columns, 1, MaxCells);
        Rows = Math.Clamp(rows, 1, MaxCells);
        cells = new byte[Columns * Rows];
        Array.Fill(cells, (byte)255);
    }

    /// <summary>Cells across.</summary>
    public int Columns { get; }

    /// <summary>Cells down.</summary>
    public int Rows { get; }

    /// <summary>Every cell, row by row (0..255).</summary>
    public ReadOnlySpan<byte> Cells => cells;

    /// <summary>From a function of the cell CENTRE in 0..1 coordinates giving the coverage 0..1 (clamped; NaN is 0).</summary>
    /// <param name="columns">Cells across.</param>
    /// <param name="rows">Cells down.</param>
    /// <param name="coverage">The function of (u, v).</param>
    /// <returns>The coverage.</returns>
    public static WaterCoverage FromFunction(int columns, int rows, Func<float, float, float> coverage)
    {
        ArgumentNullException.ThrowIfNull(coverage);
        WaterCoverage grid = new WaterCoverage(columns, rows);
        for (int row = 0; row < grid.Rows; row++)
        {
            for (int column = 0; column < grid.Columns; column++)
            {
                grid.Set(column, row, coverage((column + 0.5f) / grid.Columns, (row + 0.5f) / grid.Rows));
            }
        }

        return grid;
    }

    /// <summary>
    /// The largest ellipse in the rectangle (a round pool on a square surface): full water inside, fading to none across
    /// <paramref name="feather" /> cells centred on its outline, the fade's outer end at the rectangle's edges (0: a hard
    /// edge, one cell's filtering).
    /// </summary>
    /// <param name="columns">Cells across.</param>
    /// <param name="rows">Cells down.</param>
    /// <param name="feather">The fade's width in cells.</param>
    /// <returns>The coverage.</returns>
    public static WaterCoverage Ellipse(int columns, int rows, float feather)
    {
        feather = MathF.Max(feather, 0f);
        float c = Math.Clamp(columns, 1, MaxCells);
        float r = Math.Clamp(rows, 1, MaxCells);
        Vector2 radii = Vector2.Max((new Vector2(c, r) * 0.5f) - new Vector2(feather * 0.5f), new Vector2(0.5f));
        return FromFunction(columns, rows, (u, v) =>
        {
            Vector2 p = new Vector2(u * c, v * r) - (new Vector2(c, r) * 0.5f);
            return EdgeCoverage(EllipseDistance(p, radii), feather);
        });
    }

    /// <summary>
    /// The inside of an outline (a pond): <paramref name="outline" /> its corners in 0..1 coordinates, in order (either way
    /// round; closed back to the first; crossing outlines count by the even-odd rule), full water inside, fading to none
    /// across <paramref name="feather" /> cells centred on the outline (0: a hard edge). Fewer than three corners: no water.
    /// </summary>
    /// <param name="columns">Cells across.</param>
    /// <param name="rows">Cells down.</param>
    /// <param name="outline">The corners.</param>
    /// <param name="feather">The fade's width in cells.</param>
    /// <returns>The coverage.</returns>
    public static WaterCoverage Polygon(int columns, int rows, IReadOnlyList<Vector2> outline, float feather)
    {
        ArgumentNullException.ThrowIfNull(outline);
        feather = MathF.Max(feather, 0f);
        float c = Math.Clamp(columns, 1, MaxCells);
        float r = Math.Clamp(rows, 1, MaxCells);
        Vector2[] corners = new Vector2[outline.Count];
        for (int index = 0; index < corners.Length; index++) corners[index] = outline[index] * new Vector2(c, r);
        return FromFunction(columns, rows, (u, v) => corners.Length < 3 ? 0f : EdgeCoverage(PolygonDistance(new Vector2(u * c, v * r), corners), feather));
    }

    /// <summary>One cell's coverage, 0..1 (0 outside the grid).</summary>
    /// <param name="column">The column.</param>
    /// <param name="row">The row.</param>
    /// <returns>The coverage.</returns>
    public float Get(int column, int row) => column >= 0 && row >= 0 && column < Columns && row < Rows ? cells[(row * Columns) + column] / 255f : 0f;

    /// <summary>Sets one cell's coverage (0..1, clamped, stored as the byte the picture holds; NaN is 0); cells outside the grid are ignored.</summary>
    /// <param name="column">The column.</param>
    /// <param name="row">The row.</param>
    /// <param name="coverage">The coverage.</param>
    public void Set(int column, int row, float coverage)
    {
        if (column < 0 || row < 0 || column >= Columns || row >= Rows) return;
        float value = float.IsNaN(coverage) ? 0f : Math.Clamp(coverage, 0f, 1f);
        cells[(row * Columns) + column] = (byte)MathF.Round(value * 255f, MidpointRounding.AwayFromZero);
    }

    /// <summary>The coverage at <paramref name="uv" /> (0..1 coordinates) as the shader reads the picture: bilinear between the cell centres, the edge cells held beyond them (clamp to edge).</summary>
    /// <param name="uv">The point.</param>
    /// <returns>The coverage.</returns>
    public float Sample(Vector2 uv)
    {
        float width = Columns;
        float height = Rows;
        float x = Math.Clamp((uv.X * width) - 0.5f, 0f, width - 1f);
        float y = Math.Clamp((uv.Y * height) - 0.5f, 0f, height - 1f);
        if (float.IsNaN(x) || float.IsNaN(y)) return 0f;
        int x0 = (int)MathF.Floor(x);
        int y0 = (int)MathF.Floor(y);
        int x1 = Math.Min(x0 + 1, Columns - 1);
        int y1 = Math.Min(y0 + 1, Rows - 1);
        float fx = x - x0;
        float fy = y - y0;
        float top = Get(x0, y0) + ((Get(x1, y0) - Get(x0, y0)) * fx);
        float bottom = Get(x0, y1) + ((Get(x1, y1) - Get(x0, y1)) * fx);
        return top + ((bottom - top) * fy);
    }

    /// <summary>A mask's threshold as the shader uses it: 0..0.99, 0 for NaN.</summary>
    /// <param name="threshold">The threshold.</param>
    /// <returns>The shader's threshold.</returns>
    internal static float ShaderThreshold(float threshold) => float.IsNaN(threshold) ? 0f : Math.Clamp(threshold, 0f, 0.99f);

    /// <summary>The water's opacity at the mask point from a mask's CPU coverage and threshold (the shader's read and edge fade): 0 where nothing is drawn, the fade, 1 inside; 1 without coverage.</summary>
    /// <param name="coverage">The coverage, or null.</param>
    /// <param name="threshold">The threshold.</param>
    /// <param name="uv">The mask point.</param>
    /// <returns>The opacity.</returns>
    internal static float CoverageOpacity(WaterCoverage coverage, float threshold, Vector2 uv) =>
        coverage == null ? 1f : WaterMath.MaskOpacity(coverage.Sample(uv), ShaderThreshold(threshold)) ?? 0f;

    /// <summary>The coverage at a signed distance (cells; negative inside) from an outline faded over <paramref name="feather" /> cells: 1 inside, 0.5 on the outline, 0 outside.</summary>
    /// <param name="distance">The signed distance.</param>
    /// <param name="feather">The fade's width.</param>
    /// <returns>The coverage.</returns>
    internal static float EdgeCoverage(float distance, float feather)
    {
        if (feather <= 0f) return distance <= 0f ? 1f : 0f;
        return Math.Clamp(0.5f - (distance / feather), 0f, 1f);
    }

    /// <summary>The signed distance (negative inside) from <paramref name="p" /> to the ellipse of semi-axes <paramref name="radii" /> about the origin: exact on the axes and for a circle, a close estimate between.</summary>
    /// <param name="p">The point.</param>
    /// <param name="radii">The semi-axes.</param>
    /// <returns>The signed distance.</returns>
    internal static float EllipseDistance(Vector2 p, Vector2 radii)
    {
        float k0 = (p / radii).Length();
        float k1 = (p / (radii * radii)).Length();
        if (k1 <= 1e-12f) return -MathF.Min(radii.X, radii.Y);
        return k0 * (k0 - 1f) / k1;
    }

    /// <summary>The signed distance (negative inside, by the even-odd rule) from <paramref name="p" /> to a closed outline.</summary>
    /// <param name="p">The point.</param>
    /// <param name="corners">The corners (at least one).</param>
    /// <returns>The signed distance.</returns>
    internal static float PolygonDistance(Vector2 p, IReadOnlyList<Vector2> corners)
    {
        float nearest = float.MaxValue;
        bool inside = false;
        Vector2 previous = corners[corners.Count - 1];
        foreach (Vector2 corner in corners)
        {
            Vector2 edge = corner - previous;
            float t = Math.Clamp(Vector2.Dot(p - previous, edge) / MathF.Max(edge.LengthSquared(), 1e-12f), 0f, 1f);
            nearest = MathF.Min(nearest, Vector2.Distance(previous + (edge * t), p));
            if ((corner.Y > p.Y) != (previous.Y > p.Y) && p.X < previous.X + ((p.Y - previous.Y) / (corner.Y - previous.Y) * edge.X)) inside = !inside;
            previous = corner;
        }

        return inside ? -nearest : nearest;
    }
}
