using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics.Water;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// THE WAVE FIELD ON THE CPU: the same arithmetic as the native <see cref="WaveField" />, step for step, with no GPU -
/// for game logic that must read heights, for small grids (it is slow: a 256 x 256 field at 120 steps per second costs
/// several milliseconds a frame) and for tests. The application steps it itself (<see cref="Update" />). Its picture is
/// <see cref="Surface" />: per cell the height, dh/dx, dh/dy and the Laplacian, in float; a GPU picture of the same field
/// read back (RGBA16Float) compares with <see cref="HeightDifference" />.
/// </summary>
public sealed class CpuWaveField
{
    private readonly WaveCore core;
    private readonly Vector4[] surface;
    private float[] current;
    private float[] previous;

    /// <summary>A calm field.</summary>
    /// <param name="options">The options (copied).</param>
    /// <exception cref="ArgumentException">An option is out of range (as <see cref="WaveField" />).</exception>
    public CpuWaveField(WaveFieldOptions options)
    {
        core = new WaveCore(options);
        int cells = core.Options.Columns * core.Options.Rows;
        current = new float[cells];
        previous = new float[cells];
        surface = new Vector4[cells];
    }

    /// <summary>A copy of the options as they are now.</summary>
    public WaveFieldOptions Options => core.Options.Clone();

    /// <summary>The field's extent in field units.</summary>
    public Vector2 Size => core.Options.Size;

    /// <summary>The size of one cell in field units.</summary>
    public Vector2 CellSize => core.Coefficients.Cell;

    /// <summary>The rain as set, or null.</summary>
    public WaveRain? Rain => core.Rain;

    /// <summary>The picture: per cell, row by row from row 0, height, dh/dx, dh/dy and the Laplacian (as the native field's picture holds them).</summary>
    public ReadOnlySpan<Vector4> Surface => surface;

    /// <summary>The heights of the latest step, row by row (not interpolated).</summary>
    public ReadOnlySpan<float> Heights => current;

    /// <summary>As <see cref="WaveField.SimulatedTime" />.</summary>
    public double SimulatedTime => core.SimulatedTime;

    /// <summary>As <see cref="WaveField.StepsTaken" />.</summary>
    public long StepsTaken => core.StepsTaken;

    /// <summary>As <see cref="WaveField.LastStepCount" />.</summary>
    public int LastStepCount => core.LastStepCount;

    /// <summary>As <see cref="WaveField.SetWaveSpeed" />.</summary>
    /// <param name="unitsPerSecond">The speed.</param>
    public void SetWaveSpeed(float unitsPerSecond) => core.SetWaveSpeed(unitsPerSecond);

    /// <summary>As <see cref="WaveField.SetDamping" />.</summary>
    /// <param name="keptPerSecond">The damping.</param>
    public void SetDamping(float keptPerSecond) => core.SetDamping(keptPerSecond);

    /// <summary>As <see cref="WaveField.SetEdge" />.</summary>
    /// <param name="edge">The edge.</param>
    public void SetEdge(WaveEdge edge) => core.SetEdge(edge);

    /// <summary>As <see cref="WaveField.SetMask" />.</summary>
    /// <param name="mask">The mask, or null.</param>
    public void SetMask(WaveMask mask) => core.SetMask(mask);

    /// <summary>As <see cref="WaveField.Drop" />.</summary>
    /// <param name="drop">The drop.</param>
    public void Drop(WaveDrop drop) => core.Drop(drop);

    /// <summary>As <see cref="WaveField.SetWake" />.</summary>
    /// <param name="slot">The slot.</param>
    /// <param name="wake">The wake, or null.</param>
    public void SetWake(int slot, WaveWake? wake) => core.SetWake(slot, wake);

    /// <summary>As <see cref="WaveField.SetRain" />.</summary>
    /// <param name="rain">The rain, or null.</param>
    public void SetRain(WaveRain? rain) => core.SetRain(rain);

    /// <summary>As <see cref="WaveField.StirPress" />.</summary>
    /// <param name="pointerId">The pointer.</param>
    /// <param name="fieldPoint">The field point, or null off the water.</param>
    /// <param name="stir">The stir, or null for the defaults.</param>
    public void StirPress(int pointerId, Vector2? fieldPoint, WaveStir? stir = null) => core.StirPress(pointerId, fieldPoint, stir ?? new WaveStir());

    /// <summary>As <see cref="WaveField.StirMove" />.</summary>
    /// <param name="pointerId">The pointer.</param>
    /// <param name="fieldPoint">The field point, or null off the water.</param>
    /// <param name="stir">The stir, or null for the defaults.</param>
    public void StirMove(int pointerId, Vector2? fieldPoint, WaveStir? stir = null) => core.StirMove(pointerId, fieldPoint, stir ?? new WaveStir());

    /// <summary>As <see cref="WaveField.StirRelease" />.</summary>
    /// <param name="pointerId">The pointer.</param>
    public void StirRelease(int pointerId) => core.StirRelease(pointerId);

    /// <summary>
    /// Steps the field by <paramref name="delta" /> clock seconds, as the native field does every frame: the queued
    /// disturbances, then the steps the fixed rate calls for, then the picture. A delta of 0 keeps the picture.
    /// </summary>
    /// <param name="delta">The clock seconds since the last update.</param>
    public void Update(double delta)
    {
        WaveUpdatePlan plan = core.Plan(delta);
        if (plan == null) return;
        int columns = core.Options.Columns;
        int rows = core.Options.Rows;
        WaveCoefficients c = core.Coefficients;
        float[] mask = core.Mask;
        if (!plan.IsCalm) WaveMath.DisturbGrid(current, previous, mask, columns, rows, c, core.Options.Size, plan.Drops, plan.Wakes);
        for (int step = 0; step < plan.Steps; step++)
        {
            WaveMath.StepGrid(current, previous, mask, columns, rows, c);
            (current, previous) = (previous, current);
        }

        WaveMath.PublishGrid(current, previous, mask, columns, rows, c, plan.Fraction, surface);
    }

    /// <summary>As <see cref="WaveField.Reset" />.</summary>
    public void Reset()
    {
        core.Reset();
        Array.Clear(current);
        Array.Clear(previous);
        Array.Clear(surface);
    }

    /// <summary>
    /// The largest difference of the HEIGHTS between this field's picture and a GPU field's picture read back as bytes
    /// (RGBA16Float, eight bytes per texel, tightly packed rows). The GPU stores
    /// halves, so expect differences of about a thousandth of the heights.
    /// </summary>
    /// <param name="gpuPicture">The bytes read back.</param>
    /// <returns>The largest difference.</returns>
    /// <exception cref="ArgumentException">The bytes are not a picture of this grid.</exception>
    public float HeightDifference(ReadOnlySpan<byte> gpuPicture)
    {
        if (gpuPicture.Length != surface.Length * 8)
        {
            throw new ArgumentException("A picture of " + core.Options.Columns + " x " + core.Options.Rows + " texels of RGBA16Float has " + (surface.Length * 8) + " bytes; got " + gpuPicture.Length + ".", nameof(gpuPicture));
        }

        float largest = 0f;
        for (int k = 0; k < surface.Length; k++)
        {
            float gpu = WaveMath.HalfToSingle((ushort)(gpuPicture[8 * k] | (gpuPicture[(8 * k) + 1] << 8)));
            largest = MathF.Max(largest, MathF.Abs(gpu - surface[k].X));
        }

        return largest;
    }
}
