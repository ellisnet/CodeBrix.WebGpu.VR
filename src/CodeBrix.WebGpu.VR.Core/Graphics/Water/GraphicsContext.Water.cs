using System;
using CodeBrix.WebGpu.VR.Graphics.Water;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>Wave fields and water masks (water surfaces are constructed and added with <see cref="Scene.Add(WaterSurface)"/>).</summary>
public sealed partial class GraphicsContext
{
    /// <summary>Creates a calm wave field, simulated by the native side every frame on the session's clock.</summary>
    /// <param name="options">The options (copied), or null for the defaults.</param>
    /// <returns>The wave field.</returns>
    /// <exception cref="ArgumentException">
    /// A grid outside <see cref="WaveField.MinGridSize" /> to <see cref="WaveField.MaxGridSize" />, a size that is not
    /// positive, a rate or step cap out of range, or a wave speed too fast for the rate.
    /// </exception>
    public unsafe WaveField CreateWaveField(WaveFieldOptions options = null)
    {
        ThrowIfClosed();
        options ??= new WaveFieldOptions();
        WaveMath.CheckOptions(options);
        WaveEdge edge = options.Edge.Kind == WaveEdgeKind.Absorb ? WaveEdge.Absorb(WaveMath.BandWidth(options.Edge.Width, options.Columns, options.Rows)) : options.Edge;
        NWaveFieldOptions n = new NWaveFieldOptions
        {
            Size = (uint)sizeof(NWaveFieldOptions),
            Columns = (uint)options.Columns,
            Rows = (uint)options.Rows,
            Extent = new NVec2 { X = options.Size.X, Y = options.Size.Y },
            WaveSpeed = options.WaveSpeed,
            Damping = options.Damping,
            EdgeKind = edge.Kind switch { WaveEdgeKind.Absorb => 1u, WaveEdgeKind.Wrap => 2u, _ => 0u },
            EdgeWidth = (uint)Math.Max(edge.Width, 0),
            StepsPerSecond = options.StepsPerSecond,
            MaxStepsPerFrame = (uint)options.MaxStepsPerFrame,
        };
        NativeCall.Check(NativeMethods.cbhmd_wave_field_create(Session.Native, &n, out ulong handle), "Creating a wave field");
        return new WaveField(Session, handle, options);
    }

    /// <summary>
    /// Creates a water mask from a coverage (<see cref="WaterSurface.Mask"/>): the cells are copied into a native picture;
    /// the coverage is kept for the surface's CPU answers.
    /// </summary>
    /// <param name="coverage">The coverage.</param>
    /// <returns>The mask (dispose it).</returns>
    public unsafe WaterMask CreateWaterMask(WaterCoverage coverage)
    {
        ArgumentNullException.ThrowIfNull(coverage);
        ThrowIfClosed();
        ulong handle;
        fixed (byte* cells = coverage.Cells)
        {
            NativeCall.Check(NativeMethods.cbhmd_water_mask_create(Session.Native, cells, (uint)coverage.Columns, (uint)coverage.Rows, 0f, out handle), "Creating a water mask");
        }

        return new WaterMask(Session, handle, coverage);
    }
}
