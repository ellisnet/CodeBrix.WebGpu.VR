using System;
using System.Numerics;
using System.Runtime.InteropServices;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// Where a <see cref="WaveField" /> is NOT open water: per cell 0 = water, 1 = solid (land: the water is held at 0 there
/// and waves reflect off it exactly as off a wall; values from 0.99 count as solid), anything between = shallows that damp
/// waves (an absorbing shore: a ramp of a few cells from 0 up to 1 makes a beach that swallows waves). Cell (column, row)
/// is stored at <c>row * columns + column</c>, row 0 at field y = 0. Coordinates 0..1 below run across the columns (x)
/// and down the rows (y). CPU data, uploaded once by <see cref="WaveField.SetMask" />; it must have the field's grid.
/// </summary>
public sealed class WaveMask
{
    private readonly float[] cells;

    /// <summary>All water (at least one cell on a side).</summary>
    /// <param name="columns">Cells across.</param>
    /// <param name="rows">Cells down.</param>
    public WaveMask(int columns, int rows)
    {
        Columns = Math.Max(columns, 1);
        Rows = Math.Max(rows, 1);
        cells = new float[Columns * Rows];
    }

    /// <summary>Cells across.</summary>
    public int Columns { get; }

    /// <summary>Cells down.</summary>
    public int Rows { get; }

    /// <summary>Every cell, row by row.</summary>
    public ReadOnlySpan<float> Cells => cells;

    /// <summary>From a function of the cell CENTRE in 0..1 coordinates, giving 0 (water) to 1 (solid); values outside are clamped.</summary>
    /// <param name="columns">Cells across.</param>
    /// <param name="rows">Cells down.</param>
    /// <param name="solid">The function of (u, v).</param>
    /// <returns>The mask.</returns>
    public static WaveMask FromFunction(int columns, int rows, Func<float, float, float> solid)
    {
        ArgumentNullException.ThrowIfNull(solid);
        WaveMask mask = new WaveMask(columns, rows);
        for (int row = 0; row < mask.Rows; row++)
        {
            for (int column = 0; column < mask.Columns; column++)
            {
                float u = (column + 0.5f) / mask.Columns;
                float v = (row + 0.5f) / mask.Rows;
                mask.Set(column, row, solid(u, v));
            }
        }

        return mask;
    }

    /// <summary>
    /// From a picture (any CodeBrix.Imaging image; its first frame): <paramref name="channel" /> 0 to 3 (0 red, 1 green,
    /// 2 blue, 3 alpha) of its 8-bit RGBA pixels, 0 to 255 read as 0 to 1, resampled bilinearly to the grid (the picture's
    /// top row is row 0).
    /// </summary>
    /// <param name="picture">The picture (not modified or disposed).</param>
    /// <param name="channel">The channel.</param>
    /// <param name="columns">Cells across.</param>
    /// <param name="rows">Cells down.</param>
    /// <returns>The mask.</returns>
    /// <exception cref="ArgumentOutOfRangeException">The channel is not 0 to 3.</exception>
    public static WaveMask FromPicture(Image picture, int channel, int columns, int rows)
    {
        ArgumentNullException.ThrowIfNull(picture);
        CheckChannel(channel);
        Image<Rgba32> rgba = picture as Image<Rgba32>;
        Image<Rgba32> converted = rgba == null ? picture.CloneAs<Rgba32>() : null;
        try
        {
            Image<Rgba32> source = rgba ?? converted;
            Rgba32[] pixels = new Rgba32[source.Width * source.Height];
            source.Frames.RootFrame.CopyPixelDataTo(pixels);
            return FromRgba(MemoryMarshal.AsBytes<Rgba32>(pixels), source.Width, source.Height, channel, columns, rows);
        }
        finally
        {
            converted?.Dispose();
        }
    }

    /// <summary>
    /// From 8-bit RGBA pixels (four bytes a pixel, rows top to bottom): <paramref name="channel" /> 0 to 3, read and
    /// resampled as <see cref="FromPicture" /> does.
    /// </summary>
    /// <param name="rgba">The pixels.</param>
    /// <param name="width">The picture's width.</param>
    /// <param name="height">The picture's height.</param>
    /// <param name="channel">The channel.</param>
    /// <param name="columns">Cells across.</param>
    /// <param name="rows">Cells down.</param>
    /// <returns>The mask.</returns>
    /// <exception cref="ArgumentOutOfRangeException">The channel is not 0 to 3.</exception>
    /// <exception cref="ArgumentException">The picture is empty or its bytes do not match its size.</exception>
    public static WaveMask FromRgba(ReadOnlySpan<byte> rgba, int width, int height, int channel, int columns, int rows)
    {
        CheckChannel(channel);
        if (width <= 0 || height <= 0 || rgba.Length != width * height * 4)
        {
            throw new ArgumentException("The picture is " + width + " x " + height + " pixels but has " + rgba.Length + " bytes (RGBA needs " + (Math.Max(width, 0) * Math.Max(height, 0) * 4) + ").", nameof(rgba));
        }

        byte[] bytes = rgba.ToArray();
        float Texel(int x, int y) => bytes[(((y * width) + x) * 4) + channel] / 255f;
        return FromFunction(columns, rows, (u, v) =>
        {
            float x = MathF.Max((u * width) - 0.5f, 0f);
            float y = MathF.Max((v * height) - 0.5f, 0f);
            int x0 = Math.Min((int)MathF.Floor(x), width - 1);
            int y0 = Math.Min((int)MathF.Floor(y), height - 1);
            int x1 = Math.Min(x0 + 1, width - 1);
            int y1 = Math.Min(y0 + 1, height - 1);
            float fx = x - x0;
            float fy = y - y0;
            float top = Texel(x0, y0) + ((Texel(x1, y0) - Texel(x0, y0)) * fx);
            float bottom = Texel(x0, y1) + ((Texel(x1, y1) - Texel(x0, y1)) * fx);
            return top + ((bottom - top) * fy);
        });
    }

    /// <summary>The value of one cell (0 outside the grid).</summary>
    /// <param name="column">The column.</param>
    /// <param name="row">The row.</param>
    /// <returns>The value.</returns>
    public float Get(int column, int row) => column >= 0 && row >= 0 && column < Columns && row < Rows ? cells[(row * Columns) + column] : 0f;

    /// <summary>Sets one cell to <paramref name="solid" /> (clamped to 0..1; NaN is 0); cells outside the grid are ignored.</summary>
    /// <param name="column">The column.</param>
    /// <param name="row">The row.</param>
    /// <param name="solid">The value.</param>
    public void Set(int column, int row, float solid)
    {
        if (column < 0 || row < 0 || column >= Columns || row >= Rows) return;
        cells[(row * Columns) + column] = float.IsNaN(solid) ? 0f : Math.Clamp(solid, 0f, 1f);
    }

    /// <summary>
    /// Raises every cell whose centre lies within <paramref name="radius" /> of <paramref name="center" /> (both in 0..1
    /// coordinates, so the disc is round on a square field and stretched on a field that is not) to at least
    /// <paramref name="solid" />.
    /// </summary>
    /// <param name="center">The centre.</param>
    /// <param name="radius">The radius.</param>
    /// <param name="solid">The value.</param>
    public void AddDisc(Vector2 center, float radius, float solid)
    {
        for (int row = 0; row < Rows; row++)
        {
            for (int column = 0; column < Columns; column++)
            {
                Vector2 p = new Vector2((column + 0.5f) / Columns, (row + 0.5f) / Rows);
                if (Vector2.Distance(p, center) <= radius) Set(column, row, MathF.Max(Get(column, row), solid));
            }
        }
    }

    private static void CheckChannel(int channel)
    {
        if (channel < 0 || channel > 3)
        {
            throw new ArgumentOutOfRangeException(nameof(channel), "A mask is read from channel 0 (red), 1 (green), 2 (blue) or 3 (alpha); channel " + channel + " does not exist.");
        }
    }
}
