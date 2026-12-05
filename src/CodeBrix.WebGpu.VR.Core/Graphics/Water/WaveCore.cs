using System;
using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics.Water;

/// <summary>
/// THE CPU HALF of the CPU wave field (<see cref="CpuWaveField" />; the native <see cref="WaveField" /> keeps its own, the WebPlatform
/// graphics crate's WaveCore): the options and their numbers, the clock's accumulator, the drop queue, the wakes, the
/// rain, the pointer's stirring and the counters.
/// </summary>
internal sealed class WaveCore
{
    private readonly WaveFieldOptions options;
    private readonly Queue<WaveDrop> queue = new Queue<WaveDrop>();
    private readonly WakeSlot[] wakes = new WakeSlot[WaveField.MaxWakes];
    private RainState rainState = new RainState();
    private double accumulated;

    /// <summary>The CPU half of a calm field.</summary>
    /// <param name="options">The options (copied).</param>
    /// <exception cref="ArgumentException">An option is out of range.</exception>
    public WaveCore(WaveFieldOptions options)
    {
        ArgumentNullException.ThrowIfNull(options);
        WaveMath.CheckOptions(options);
        this.options = options.Clone();
        if (this.options.Edge.Kind == WaveEdgeKind.Absorb) this.options.Edge = WaveEdge.Absorb(WaveMath.BandWidth(this.options.Edge.Width, this.options.Columns, this.options.Rows));
        Coefficients = WaveMath.Coefficients(this.options);
    }

    /// <summary>The options as they are now (the core's own copy: never hand it out).</summary>
    public WaveFieldOptions Options => options;

    /// <summary>The step's numbers.</summary>
    public WaveCoefficients Coefficients { get; private set; }

    /// <summary>The mask's cells, or null.</summary>
    public float[] Mask { get; private set; }

    /// <summary>The rain, or null.</summary>
    public WaveRain? Rain { get; private set; }

    /// <summary>The pointer that stirs now, or null.</summary>
    public int? StirringPointer { get; private set; }

    /// <summary>The simulated seconds since creation or the last reset.</summary>
    public double SimulatedTime { get; private set; }

    /// <summary>The steps taken since creation or the last reset.</summary>
    public long StepsTaken { get; private set; }

    /// <summary>The steps the last update ran.</summary>
    public int LastStepCount { get; private set; }

    /// <summary>Changes how fast waves travel.</summary>
    /// <param name="speed">The speed.</param>
    public void SetWaveSpeed(float speed)
    {
        WaveMath.CheckSpeed(speed, options.StepsPerSecond, Coefficients.Cell);
        options.WaveSpeed = speed;
        Coefficients = WaveMath.Coefficients(options);
    }

    /// <summary>Changes the damping.</summary>
    /// <param name="damping">The damping.</param>
    public void SetDamping(float damping)
    {
        WaveMath.CheckDamping(damping);
        options.Damping = damping;
        Coefficients = WaveMath.Coefficients(options);
    }

    /// <summary>Changes the edge (an absorbing band's width kept in range).</summary>
    /// <param name="edge">The edge.</param>
    public void SetEdge(WaveEdge edge)
    {
        options.Edge = edge.Kind == WaveEdgeKind.Absorb ? WaveEdge.Absorb(WaveMath.BandWidth(edge.Width, options.Columns, options.Rows)) : edge;
        Coefficients = WaveMath.Coefficients(options);
    }

    /// <summary>Sets or removes the mask.</summary>
    /// <param name="mask">The mask, or null.</param>
    /// <exception cref="ArgumentException">The mask's grid is not the field's.</exception>
    public void SetMask(WaveMask mask)
    {
        if (mask != null && (mask.Columns != options.Columns || mask.Rows != options.Rows))
        {
            throw new ArgumentException("The mask is " + mask.Columns + " x " + mask.Rows + " cells but the wave field is " + options.Columns + " x " + options.Rows + ": make the mask for the field's grid (new WaveMask, WaveMask.FromFunction and WaveMask.FromPicture take the size).", nameof(mask));
        }

        Mask = mask?.Cells.ToArray();
    }

    /// <summary>Queues a drop (the queue holds at most <see cref="WaveMath.MaxQueue" />).</summary>
    /// <param name="drop">The drop.</param>
    public void Drop(WaveDrop drop)
    {
        if (queue.Count < WaveMath.MaxQueue) queue.Enqueue(drop);
    }

    /// <summary>Sets or stops a wake slot.</summary>
    /// <param name="slot">The slot.</param>
    /// <param name="wake">The wake, or null.</param>
    /// <exception cref="ArgumentOutOfRangeException">The slot is out of range.</exception>
    public void SetWake(int slot, WaveWake? wake)
    {
        if (slot < 0 || slot >= WaveField.MaxWakes)
        {
            throw new ArgumentOutOfRangeException(nameof(slot), "A wave field has wake slots 0 to " + (WaveField.MaxWakes - 1) + "; slot " + slot + " does not exist.");
        }

        WakeSlot entry = wakes[slot];
        wakes[slot] = wake.HasValue ? new WakeSlot(wake.Value, entry != null ? entry.Pressed : wake.Value.Position) : null;
    }

    /// <summary>The wake in a slot, or null.</summary>
    /// <param name="slot">The slot.</param>
    /// <returns>The wake.</returns>
    public WaveWake? GetWake(int slot) => slot >= 0 && slot < wakes.Length ? wakes[slot]?.Wake : null;

    /// <summary>Sets or stops the rain.</summary>
    /// <param name="rain">The rain, or null.</param>
    public void SetRain(WaveRain? rain) => Rain = rain;

    /// <summary>
    /// A press of <paramref name="pointerId" /> (a primary press: a finger, a pen tip, the left mouse button) at
    /// <paramref name="point" /> (field units; null off the water): when no pointer stirs yet, it becomes the stirring
    /// pointer, presses the stir's drop and starts the last wake slot there. Another pointer's press is ignored.
    /// </summary>
    /// <param name="pointerId">The pointer.</param>
    /// <param name="point">The field point, or null.</param>
    /// <param name="stir">The stir.</param>
    public void StirPress(int pointerId, Vector2? point, in WaveStir stir)
    {
        if (StirringPointer.HasValue) return;
        int slot = WaveField.MaxWakes - 1;
        StirringPointer = pointerId;
        wakes[slot] = null;
        if (point.HasValue)
        {
            Drop(stir.Drop with { Position = point.Value });
            SetWake(slot, stir.Wake with { Position = point.Value });
        }
    }

    /// <summary>A move of the stirring pointer to <paramref name="point" /> (null off the water: the wake stops and starts again where the pointer comes back). Other pointers are ignored.</summary>
    /// <param name="pointerId">The pointer.</param>
    /// <param name="point">The field point, or null.</param>
    /// <param name="stir">The stir.</param>
    public void StirMove(int pointerId, Vector2? point, in WaveStir stir)
    {
        if (StirringPointer != pointerId) return;
        SetWake(WaveField.MaxWakes - 1, point.HasValue ? stir.Wake with { Position = point.Value } : null);
    }

    /// <summary>The stirring pointer goes up (or is cancelled): the wake stops. Other pointers are ignored.</summary>
    /// <param name="pointerId">The pointer.</param>
    public void StirRelease(int pointerId)
    {
        if (StirringPointer != pointerId) return;
        StirringPointer = null;
        wakes[WaveField.MaxWakes - 1] = null;
    }

    /// <summary>An update with a delta of 0: nothing happens but the read-out of the last step count.</summary>
    public void Idle() => LastStepCount = 0;

    /// <summary>
    /// The plan of an update of <paramref name="delta" /> clock seconds (null for a delta of 0 or less): the fixed rate's
    /// steps, the carried fraction and - when it steps - the rain's new drops, the queued drops (at most
    /// <see cref="WaveField.MaxDropsPerUpdate" />) and each wake's stretch since it was last pressed.
    /// </summary>
    /// <param name="delta">The clock seconds.</param>
    /// <returns>The plan, or null.</returns>
    public WaveUpdatePlan Plan(double delta)
    {
        if (double.IsNaN(delta) || delta <= 0)
        {
            Idle();
            return null;
        }

        (int steps, double rest) = WaveMath.StepCount(accumulated + delta, options.StepsPerSecond, options.MaxStepsPerFrame);
        accumulated = rest;
        float fraction = (float)Math.Clamp(rest * options.StepsPerSecond, 0.0, 1.0);
        LastStepCount = steps;
        if (steps == 0) return new WaveUpdatePlan { Steps = 0, Fraction = fraction };
        double seconds = steps / (double)options.StepsPerSecond;
        if (Rain.HasValue)
        {
            foreach (WaveDrop drop in rainState.Take(Rain.Value, seconds, options.Size)) Drop(drop);
        }

        int count = Math.Min(queue.Count, WaveField.MaxDropsPerUpdate);
        List<Vector4> drops = new List<Vector4>(count);
        for (int index = 0; index < count; index++)
        {
            WaveDrop d = queue.Dequeue();
            drops.Add(new Vector4(d.Position.X, d.Position.Y, MathF.Max(d.Radius, 0f), d.Depth));
        }

        double t0 = SimulatedTime;
        double t1 = SimulatedTime + seconds;
        List<(Vector4, Vector4)> stretches = new List<(Vector4, Vector4)>();
        foreach (WakeSlot slot in wakes)
        {
            if (slot == null) continue;
            WaveWake w = slot.Wake;
            double turn = Math.Tau * w.BobRate;
            float bob = -(float)(w.Bob * (Math.Sin(turn * t1) - Math.Sin(turn * t0)));
            if (slot.Pressed != w.Position || bob != 0f)
            {
                stretches.Add((new Vector4(slot.Pressed.X, slot.Pressed.Y, w.Position.X, w.Position.Y), new Vector4(MathF.Max(w.Radius, 0f), w.Strength, bob, 0f)));
            }

            slot.Pressed = w.Position;
        }

        SimulatedTime = t1;
        StepsTaken += steps;
        return new WaveUpdatePlan { Steps = steps, Fraction = fraction, Drops = drops, Wakes = stretches };
    }

    /// <summary>Calm water: the queue, the clock and the rain start over; wakes press nothing from where they were.</summary>
    public void Reset()
    {
        accumulated = 0;
        queue.Clear();
        rainState = new RainState();
        SimulatedTime = 0;
        StepsTaken = 0;
        LastStepCount = 0;
        foreach (WakeSlot slot in wakes)
        {
            if (slot != null) slot.Pressed = slot.Wake.Position;
        }
    }

    /// <summary>One wake slot: the wake and where its path was last pressed to.</summary>
    private sealed class WakeSlot
    {
        public WakeSlot(WaveWake wake, Vector2 pressed)
        {
            Wake = wake;
            Pressed = pressed;
        }

        public WaveWake Wake { get; }

        public Vector2 Pressed { get; set; }
    }
}
