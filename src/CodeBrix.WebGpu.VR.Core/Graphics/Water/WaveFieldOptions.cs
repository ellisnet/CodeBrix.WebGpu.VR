using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>The kinds of <see cref="WaveEdge" />.</summary>
public enum WaveEdgeKind
{
    /// <summary>A wall: waves bounce back with the same sign.</summary>
    Reflect,

    /// <summary>Open water: a band along every edge damps waves away (a sponge).</summary>
    Absorb,

    /// <summary>The field repeats: what leaves on one side comes in on the other.</summary>
    Wrap,
}

/// <summary>
/// What a <see cref="WaveField" />'s edges do: <see cref="Reflect" /> (the default), <see cref="Absorb" /> or
/// <see cref="Wrap" />.
/// </summary>
public readonly record struct WaveEdge
{
    /// <summary>The recommended width of an absorbing band, in cells.</summary>
    public const int DefaultAbsorbWidth = 12;

    private WaveEdge(WaveEdgeKind kind, int width)
    {
        Kind = kind;
        Width = width;
    }

    /// <summary>
    /// A wall: waves bounce back with the same sign (the missing neighbour of an edge cell is the cell itself). The
    /// default (also <c>default(WaveEdge)</c>).
    /// </summary>
    public static WaveEdge Reflect => default;

    /// <summary>The field repeats: what leaves on one side comes in on the other (a tile of open water).</summary>
    public static WaveEdge Wrap => new WaveEdge(WaveEdgeKind.Wrap, 0);

    /// <summary>What the edge does.</summary>
    public WaveEdgeKind Kind { get; }

    /// <summary>The absorbing band's width in cells (0 unless <see cref="Kind" /> is <see cref="WaveEdgeKind.Absorb" />).</summary>
    public int Width { get; }

    /// <summary>
    /// Open water: a band of <paramref name="width" /> cells along every edge damps waves away (a sponge), so little comes
    /// back (a few per cent of the energy). 12 is a good width; a field keeps it between 1 and half the smaller side of its
    /// grid.
    /// </summary>
    /// <param name="width">The band's width in cells.</param>
    /// <returns>The edge.</returns>
    public static WaveEdge Absorb(int width = DefaultAbsorbWidth) => new WaveEdge(WaveEdgeKind.Absorb, width);

    /// <inheritdoc />
    public override string ToString() => Kind == WaveEdgeKind.Absorb ? "Absorb(" + Width + ")" : Kind.ToString();
}

/// <summary>
/// The settings of a <see cref="WaveField" /> (and of a <see cref="CpuWaveField" />). The grid (<see cref="Columns" />,
/// <see cref="Rows" />), <see cref="Size" /> and the rates are fixed when the field is made (the field keeps a copy);
/// speed, damping and the edge may change later (<see cref="WaveField.SetWaveSpeed" />,
/// <see cref="WaveField.SetDamping" />, <see cref="WaveField.SetEdge" />).
/// </summary>
public sealed class WaveFieldOptions
{
    /// <summary>Cells across, 8 to 2048. Default 256.</summary>
    public int Columns { get; set; } = 256;

    /// <summary>Cells down, 8 to 2048. Default 256.</summary>
    public int Rows { get; set; } = 256;

    /// <summary>
    /// The field's extent in field units - the scene units of whatever shows it (x across, y down the rows; on a water
    /// surface y runs along +Z). Default (10, 10).
    /// </summary>
    public Vector2 Size { get; set; } = new Vector2(10f, 10f);

    /// <summary>How fast waves travel, field units per second. Default 1.</summary>
    public float WaveSpeed { get; set; } = 1f;

    /// <summary>The fraction of a wave's height left after ONE SECOND, 0 to 1 (1: no damping). Default 0.6.</summary>
    public float Damping { get; set; } = 0.6f;

    /// <summary>What the edges do. Default <see cref="WaveEdge.Reflect" />.</summary>
    public WaveEdge Edge { get; set; } = WaveEdge.Reflect;

    /// <summary>The simulation rate in CLOCK seconds (steps per second of the application's clock, whatever the display's rate): 1 to 2000. Default 120.</summary>
    public float StepsPerSecond { get; set; } = 120f;

    /// <summary>
    /// The most steps one update runs (1 to 64): the clock time of a longer frame beyond it is dropped, so an application
    /// brought back after a pause does not run a minute of water at once. Default 8.
    /// </summary>
    public int MaxStepsPerFrame { get; set; } = 8;

    /// <summary>The label of the field's buffers and texture, or null ("wave field").</summary>
    public string Label { get; set; }

    /// <summary>A copy of these options.</summary>
    /// <returns>The copy.</returns>
    public WaveFieldOptions Clone() => (WaveFieldOptions)MemberwiseClone();
}

/// <summary>
/// A drop pressed into a wave field once, at the next update that steps: a Gaussian dent
/// <c>Depth * exp(-(d / Radius)^2)</c> at <see cref="Position" />, whose volume is <c>Depth * pi * Radius^2</c>.
/// <c>new WaveDrop()</c> has the defaults.
/// </summary>
public readonly record struct WaveDrop
{
    /// <summary>A drop at the field's first corner with the default radius and depth.</summary>
    public WaveDrop()
    {
    }

    /// <summary>A drop.</summary>
    /// <param name="position">Where, in field units.</param>
    /// <param name="radius">The Gaussian's radius, field units.</param>
    /// <param name="depth">How far it presses down, field units; negative raises.</param>
    public WaveDrop(Vector2 position, float radius, float depth)
    {
        Position = position;
        Radius = radius;
        Depth = depth;
    }

    /// <summary>Where, in field units, (0, 0) at the field's first corner (column 0, row 0).</summary>
    public Vector2 Position { get; init; }

    /// <summary>The Gaussian's radius, field units. Default 0.08.</summary>
    public float Radius { get; init; } = 0.08f;

    /// <summary>How far it presses down, field (height) units; negative raises. Default 0.02.</summary>
    public float Depth { get; init; } = 0.02f;

    /// <summary>The default drop at <paramref name="position" /> (field units).</summary>
    /// <param name="position">The position.</param>
    /// <returns>The drop.</returns>
    public static WaveDrop At(Vector2 position) => new WaveDrop { Position = position };
}

/// <summary>
/// Something MOVING through the water: every update that steps presses a trough along the path it travelled since the
/// last one, so a moving point leaves a continuous wake; optionally it bobs, rocking the water under it. The trough is
/// <see cref="Strength" /> deep with a Gaussian cross-section of <see cref="Radius" />, the same whatever the frame rate
/// (the path is pressed piece by piece, and the pieces add up exactly); the faster it moves, the more water it pushes per
/// second. A wake that does not move (and does not bob) presses nothing. <c>new WaveWake()</c> has the defaults.
/// </summary>
public readonly record struct WaveWake
{
    /// <summary>A wake at the field's first corner with the defaults.</summary>
    public WaveWake()
    {
    }

    /// <summary>Where it is now, field units.</summary>
    public Vector2 Position { get; init; }

    /// <summary>The trough's radius, field units. Default 0.15.</summary>
    public float Radius { get; init; } = 0.15f;

    /// <summary>The trough's depth along the path, field units. Default 0.05.</summary>
    public float Strength { get; init; } = 0.05f;

    /// <summary>The height of its own up-and-down, field units (0: none). Default 0.</summary>
    public float Bob { get; init; }

    /// <summary>Bobs per second (of the field's simulated time, so a paused clock stops it). Default 1.2.</summary>
    public float BobRate { get; init; } = 1.2f;

    /// <summary>The default wake at <paramref name="position" /> (field units).</summary>
    /// <param name="position">The position.</param>
    /// <returns>The wake.</returns>
    public static WaveWake At(Vector2 position) => new WaveWake { Position = position };
}

/// <summary>
/// How a pointer stirs a wave field through <see cref="WaveField.StirPress" />, <see cref="WaveField.StirMove" /> and
/// <see cref="WaveField.StirRelease" />. <c>new WaveStir()</c> has the defaults.
/// </summary>
public readonly record struct WaveStir
{
    /// <summary>The default stir.</summary>
    public WaveStir()
    {
    }

    /// <summary>Pressed where the pointer goes down (its position is the pointer's). Default radius 0.1, depth 0.04.</summary>
    public WaveDrop Drop { get; init; } = new WaveDrop { Radius = 0.1f, Depth = 0.04f };

    /// <summary>Follows the pointer while it is down (its position is the pointer's). Default strength 0.08.</summary>
    public WaveWake Wake { get; init; } = new WaveWake { Strength = 0.08f };
}
