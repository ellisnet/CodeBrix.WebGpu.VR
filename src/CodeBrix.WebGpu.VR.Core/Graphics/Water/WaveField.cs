using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics.Water;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A WAVE FIELD: a 2D grid of water heights stepped by the native side on the GPU by the wave equation (one leapfrog step
/// per simulation tick, at a fixed rate on the native scene time), disturbed by drops (<see cref="Drop" />), moving wakes
/// (<see cref="SetWake" />), seeded rain (<see cref="SetRain" />) and a pointer (<see cref="StirPress" /> /
/// <see cref="StirMove" /> / <see cref="StirRelease" />), optionally walled by a mask of shores and islands
/// (<see cref="SetMask" />). A water surface shows it (<see cref="WaterField.Of" />). Every method that changes it is a
/// command.
/// </summary>
/// <remarks>
/// <list type="bullet">
/// <item>THE CLOCK: the native side steps the field every frame at a FIXED RATE
/// (<see cref="WaveFieldOptions.StepsPerSecond" />); a long frame runs at most
/// <see cref="WaveFieldOptions.MaxStepsPerFrame" /> steps and the time beyond is dropped. The picture is INTERPOLATED
/// between the last two steps by the time left over.</item>
/// <item>IT CANNOT BE REWOUND. An application that wants water as an exact function of time uses
/// <see cref="OpenWaterWaves" />.</item>
/// <item>DETERMINISTIC for the same options, rain seed, sequence of steps and inputs, ON ONE GPU.
/// <see cref="CpuWaveField" /> runs the same arithmetic on the CPU, for game logic that must read heights.</item>
/// <item>STIRRING TAKES PLAIN VALUES: the application feeds pointer presses, moves and releases with a point in FIELD
/// UNITS (null off the water) - for example from a controller's ray:
/// <c>surface.FieldPoint(new Ray(pose.Position, pose.Forward))</c> (<see cref="WaterSurface.FieldPoint" />).</item>
/// </list>
/// LIMITS: a height field - no splashes, breaking waves, spray or flow (nothing streams around objects); the waves are
/// non-dispersive (a drop makes one clean ring, not a train of rings); one height per cell; the grid is fixed in place.
/// Not thread-safe.
/// </remarks>
public sealed partial class WaveField
{
    /// <summary>The most drops pressed by one step (queued drops and rain together); more wait for the next. The queue holds at most twice as many; drops beyond it are discarded.</summary>
    public const int MaxDropsPerUpdate = 32;

    /// <summary>The number of wake slots (<see cref="SetWake" />); stirring uses the last.</summary>
    public const int MaxWakes = 8;

    /// <summary>The fewest cells on a side.</summary>
    public const int MinGridSize = 8;

    /// <summary>The most cells on a side.</summary>
    public const int MaxGridSize = 2048;

    private WaveFieldOptions options = new WaveFieldOptions();
    private WaveCoefficients coefficients = WaveMath.Coefficients(new WaveFieldOptions());
    private WaveRain? rain;
    private int? stirringPointer;
    private double simulatedTime;
    private long stepsTaken;
    private int lastStepCount;

    /// <summary>A copy of the options as they are now (speed, damping and edge as last set).</summary>
    public WaveFieldOptions Options => options.Clone();

    /// <summary>The field's extent in field units.</summary>
    public Vector2 Size => options.Size;

    /// <summary>The cells across.</summary>
    public int Columns => options.Columns;

    /// <summary>The cells down.</summary>
    public int Rows => options.Rows;

    /// <summary>The size of one cell in field units (size / (columns, rows)).</summary>
    public Vector2 CellSize => coefficients.Cell;

    /// <summary>The rain as set, or null.</summary>
    public WaveRain? Rain => rain;

    /// <summary>The pointer that stirs now (between its <see cref="StirPress" /> and <see cref="StirRelease" />), or null.</summary>
    public int? StirringPointer => stirringPointer;

    /// <summary>The simulated seconds since creation or the last reset (the steps taken times the step), from the last published frame.</summary>
    public double SimulatedTime
    {
        get
        {
            ReadState();
            return simulatedTime;
        }

        internal set => simulatedTime = value;
    }

    /// <summary>The steps taken since creation or the last reset, from the last published frame.</summary>
    public long StepsTaken
    {
        get
        {
            ReadState();
            return stepsTaken;
        }

        internal set => stepsTaken = value;
    }

    /// <summary>The steps the last frame ran (0 for a frame that did not step), from the last published frame.</summary>
    public int LastStepCount
    {
        get
        {
            ReadState();
            return lastStepCount;
        }

        internal set => lastStepCount = value;
    }

    /// <summary>Changes how fast waves travel (a command). Nothing changes when it throws.</summary>
    /// <param name="unitsPerSecond">The speed.</param>
    /// <exception cref="ArgumentException">
    /// The speed is negative or too fast for the rate: the message gives the highest speed the rate allows and the lowest
    /// StepsPerSecond that would hold this one.
    /// </exception>
    public void SetWaveSpeed(float unitsPerSecond)
    {
        WaveMath.CheckSpeed(unitsPerSecond, options.StepsPerSecond, coefficients.Cell);
        options.WaveSpeed = unitsPerSecond;
        coefficients = WaveMath.Coefficients(options);
        OnSetWaveSpeed(unitsPerSecond);
    }

    /// <summary>Changes the fraction of a wave's height left after one second, 0 to 1 (a command).</summary>
    /// <param name="keptPerSecond">The damping.</param>
    /// <exception cref="ArgumentException">Outside 0 to 1.</exception>
    public void SetDamping(float keptPerSecond)
    {
        WaveMath.CheckDamping(keptPerSecond);
        options.Damping = keptPerSecond;
        coefficients = WaveMath.Coefficients(options);
        OnSetDamping(keptPerSecond);
    }

    /// <summary>Changes what the edges do (a command; an absorbing band's width is kept between 1 and half the smaller side).</summary>
    /// <param name="edge">The edge.</param>
    public void SetEdge(WaveEdge edge)
    {
        options.Edge = edge.Kind == WaveEdgeKind.Absorb ? WaveEdge.Absorb(WaveMath.BandWidth(edge.Width, options.Columns, options.Rows)) : edge;
        coefficients = WaveMath.Coefficients(options);
        OnSetEdge(options.Edge);
    }

    /// <summary>
    /// Shores and islands (<see cref="WaveMask" />): solid cells (1) hold the water at 0 and reflect waves exactly like a
    /// wall; values between 0 and 1 are shallows that damp waves (absorbing shores). Null removes the mask. Sent once per
    /// call (a command).
    /// </summary>
    /// <param name="waveMask">The mask, or null.</param>
    /// <exception cref="ArgumentException">The mask's grid is not the field's.</exception>
    public void SetMask(WaveMask waveMask)
    {
        if (waveMask != null && (waveMask.Columns != options.Columns || waveMask.Rows != options.Rows))
        {
            throw new ArgumentException("The mask is " + waveMask.Columns + " x " + waveMask.Rows + " cells but the wave field is " + options.Columns + " x " + options.Rows + ": make the mask for the field's grid (new WaveMask, WaveMask.FromFunction and WaveMask.FromPicture take the size).", nameof(waveMask));
        }

        OnSetMask(waveMask);
    }

    /// <summary>Queues a drop, pressed at the next step (at most <see cref="MaxDropsPerUpdate" /> per step; the rest wait). A command.</summary>
    /// <param name="drop">The drop.</param>
    public void Drop(WaveDrop drop) => OnDrop(drop);

    /// <summary>
    /// Wake <paramref name="slot" /> (0 to <see cref="MaxWakes" /> - 1) follows <paramref name="wake" />; null stops it (a
    /// command). Call it every game update with the moving thing's position. A wake that starts does not press a trough
    /// from where it last was.
    /// </summary>
    /// <param name="slot">The slot.</param>
    /// <param name="wake">The wake, or null.</param>
    /// <exception cref="ArgumentOutOfRangeException">The slot is out of range.</exception>
    public void SetWake(int slot, WaveWake? wake)
    {
        if (slot < 0 || slot >= MaxWakes)
        {
            throw new ArgumentOutOfRangeException(nameof(slot), "A wave field has wake slots 0 to " + (MaxWakes - 1) + "; slot " + slot + " does not exist.");
        }

        OnSetWake(slot, wake);
    }

    /// <summary>
    /// Rain: <see cref="WaveRain.Rate" /> drops per simulated second at seeded places, sizes and depths; null stops it (a
    /// command). The drops are numbered from the last reset, so the same seed and the same sequence of steps give the same
    /// rain.
    /// </summary>
    /// <param name="rain">The rain, or null.</param>
    public void SetRain(WaveRain? rain)
    {
        this.rain = rain;
        OnSetRain(rain);
    }

    /// <summary>
    /// A pointer goes down to stir the water (a command; call it for a PRIMARY press only - a trigger, a finger): when no
    /// pointer stirs yet, it presses <see cref="WaveStir.Drop" /> at <paramref name="fieldPoint" /> and starts wake slot
    /// <see cref="MaxWakes" /> - 1 there. One pointer stirs at a time; another pointer's press is ignored.
    /// <paramref name="fieldPoint" /> is in field units, null when the press is off the water (the wake then starts where
    /// the pointer comes onto the water).
    /// </summary>
    /// <param name="pointerId">The pointer's id (any number the application uses to tell pointers apart).</param>
    /// <param name="fieldPoint">Where, in field units, or null off the water.</param>
    /// <param name="stir">How it stirs, or null for the defaults.</param>
    public void StirPress(int pointerId, Vector2? fieldPoint, WaveStir? stir = null)
    {
        if (stirringPointer.HasValue) return;
        stirringPointer = pointerId;
        OnStirPress(pointerId, fieldPoint, stir ?? new WaveStir());
    }

    /// <summary>
    /// The stirring pointer moved (a command): the wake follows it to <paramref name="fieldPoint" /> (null off the water:
    /// the wake stops and starts again where the pointer comes back). Moves of other pointers are ignored.
    /// </summary>
    /// <param name="pointerId">The pointer's id.</param>
    /// <param name="fieldPoint">Where, in field units, or null off the water.</param>
    /// <param name="stir">How it stirs, or null for the defaults.</param>
    public void StirMove(int pointerId, Vector2? fieldPoint, WaveStir? stir = null)
    {
        if (stirringPointer != pointerId) return;
        OnStirMove(pointerId, fieldPoint, stir ?? new WaveStir());
    }

    /// <summary>The stirring pointer went up (or was cancelled): its wake stops (a command). Releases of other pointers are ignored.</summary>
    /// <param name="pointerId">The pointer's id.</param>
    public void StirRelease(int pointerId)
    {
        if (stirringPointer != pointerId) return;
        stirringPointer = null;
        OnStirRelease(pointerId);
    }

    /// <summary>
    /// Calm water again (a command): the heights are cleared; queued drops are discarded, wakes keep following but press
    /// nothing from where they were, and the rain starts over from its seed.
    /// </summary>
    public void Reset()
    {
        simulatedTime = 0;
        stepsTaken = 0;
        lastStepCount = 0;
        OnReset();
    }

    /// <summary>
    /// Checks and keeps the options the field is made with (a copy; null for the defaults). Called once by the
    /// constructor, before the native field is made.
    /// </summary>
    /// <param name="made">The options, or null.</param>
    /// <exception cref="ArgumentException">
    /// A grid outside <see cref="MinGridSize" /> to <see cref="MaxGridSize" />, a size that is not positive, a rate or step
    /// cap out of range, or a wave speed too fast for the rate (the message names the lowest StepsPerSecond that holds it).
    /// </exception>
    internal void InitializeOptions(WaveFieldOptions made)
    {
        made ??= new WaveFieldOptions();
        WaveMath.CheckOptions(made);
        WaveFieldOptions copy = made.Clone();
        if (copy.Edge.Kind == WaveEdgeKind.Absorb) copy.Edge = WaveEdge.Absorb(WaveMath.BandWidth(copy.Edge.Width, copy.Columns, copy.Rows));
        options = copy;
        coefficients = WaveMath.Coefficients(copy);
    }

    /// <summary>Sends a new wave speed (already checked).</summary>
    /// <param name="unitsPerSecond">The speed.</param>
    partial void OnSetWaveSpeed(float unitsPerSecond);

    /// <summary>Sends a new damping (already checked).</summary>
    /// <param name="keptPerSecond">The damping.</param>
    partial void OnSetDamping(float keptPerSecond);

    /// <summary>Sends a new edge (an absorbing band's width already kept in range).</summary>
    /// <param name="edge">The edge.</param>
    partial void OnSetEdge(WaveEdge edge);

    /// <summary>Sends a mask (already checked against the grid), or null to remove it.</summary>
    /// <param name="waveMask">The mask, or null.</param>
    partial void OnSetMask(WaveMask waveMask);

    /// <summary>Queues a drop.</summary>
    /// <param name="drop">The drop.</param>
    partial void OnDrop(WaveDrop drop);

    /// <summary>Sets or stops a wake slot (the slot already checked).</summary>
    /// <param name="slot">The slot.</param>
    /// <param name="wake">The wake, or null.</param>
    partial void OnSetWake(int slot, WaveWake? wake);

    /// <summary>Sets or stops the rain.</summary>
    /// <param name="rain">The rain, or null.</param>
    partial void OnSetRain(WaveRain? rain);

    /// <summary>A press of the pointer that now stirs (only called when no pointer stirred).</summary>
    /// <param name="pointerId">The pointer.</param>
    /// <param name="fieldPoint">The field point, or null.</param>
    /// <param name="stir">The stir.</param>
    partial void OnStirPress(int pointerId, Vector2? fieldPoint, WaveStir stir);

    /// <summary>A move of the stirring pointer.</summary>
    /// <param name="pointerId">The pointer.</param>
    /// <param name="fieldPoint">The field point, or null.</param>
    /// <param name="stir">The stir.</param>
    partial void OnStirMove(int pointerId, Vector2? fieldPoint, WaveStir stir);

    /// <summary>The stirring pointer was released.</summary>
    /// <param name="pointerId">The pointer.</param>
    partial void OnStirRelease(int pointerId);

    /// <summary>Calm water again.</summary>
    partial void OnReset();
}
