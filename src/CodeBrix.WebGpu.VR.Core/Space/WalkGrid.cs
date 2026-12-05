using System;
using System.Numerics;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// A grid of ground cells that block walking (walls and columns), seen from above: <see cref="Columns"/> cells
/// along +X and <see cref="Rows"/> along +Z from <see cref="Origin"/>, each <see cref="Cell"/> metres square.
/// </summary>
public sealed class WalkGrid
{
    /// <summary>
    /// A grid with every cell free.
    /// </summary>
    /// <param name="origin">The first cell's low corner: world x (X) and z (Y), metres.</param>
    /// <param name="cell">A cell's side, metres (above 0).</param>
    /// <param name="columns">Cells along +X.</param>
    /// <param name="rows">Cells along +Z.</param>
    public WalkGrid(Vector2 origin, float cell, int columns, int rows)
    {
        if (!(cell > 0f))
        {
            throw new ArgumentOutOfRangeException(nameof(cell), "A cell's side must be above 0.");
        }

        ArgumentOutOfRangeException.ThrowIfNegativeOrZero(columns);
        ArgumentOutOfRangeException.ThrowIfNegativeOrZero(rows);
        Origin = origin;
        Cell = cell;
        Columns = columns;
        Rows = rows;
        Blocked = new bool[columns * rows];
    }

    /// <summary>The first cell's low corner: world x (X) and z (Y), metres.</summary>
    public Vector2 Origin { get; }

    /// <summary>A cell's side, metres.</summary>
    public float Cell { get; }

    /// <summary>Cells along +X.</summary>
    public int Columns { get; }

    /// <summary>Cells along +Z.</summary>
    public int Rows { get; }

    /// <summary>Whether each cell blocks, row by row (row 0 at the lowest z): index <c>row * Columns + column</c>.</summary>
    public bool[] Blocked { get; }

    /// <summary>Blocks the cell that holds the world point (x, z); a point outside the grid changes nothing.</summary>
    /// <param name="point">World x (X) and z (Y), metres.</param>
    public void Block(Vector2 point)
    {
        Vector2 q = (point - Origin) / Cell;
        int x = (int)MathF.Floor(q.X);
        int z = (int)MathF.Floor(q.Y);
        if (x >= 0 && z >= 0 && x < Columns && z < Rows)
        {
            Blocked[z * Columns + x] = true;
        }
    }

    /// <summary>The cells packed as the native interface takes them: row-major from the lowest z,
    /// ceil(columns / 8) bytes a row, bit (x % 8) of byte (x / 8) set = blocked.</summary>
    internal byte[] PackBits()
    {
        int rowBytes = (Columns + 7) / 8;
        byte[] bits = new byte[rowBytes * Rows];
        for (int z = 0; z < Rows; z++)
        {
            for (int x = 0; x < Columns; x++)
            {
                if (Blocked[z * Columns + x])
                {
                    bits[z * rowBytes + x / 8] |= (byte)(1 << (x % 8));
                }
            }
        }

        return bits;
    }
}
