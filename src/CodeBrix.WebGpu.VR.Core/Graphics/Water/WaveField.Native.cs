using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>The native half of the wave field: its handle, the commands and the published state.</summary>
public sealed partial class WaveField : GraphicsResource
{
    private ulong stateFrame;

    internal WaveField(VrSession session, ulong handle, WaveFieldOptions options)
        : base(session, handle, options?.Label ?? "wave field")
    {
        InitializeOptions(options);
    }

    /// <summary>The frame <see cref="SimulatedTime"/>, <see cref="StepsTaken"/> and <see cref="LastStepCount"/> were published in (0 before the field's first frame).</summary>
    public ulong StateFrame
    {
        get
        {
            ReadState();
            return stateFrame;
        }
    }

    private unsafe void ReadState()
    {
        if (IsDisposed)
        {
            return;
        }

        NEffectState n;
        ulong frame;
        int status = NativeMethods.cbhmd_effect_state_read(Session.Native, Handle, &n, &frame);
        if (status == (int)VrStatus.NotFound)
        {
            return;
        }

        NativeCall.Check(status, "Reading a wave field's state");
        simulatedTime = n.SimulatedTime;
        stepsTaken = (long)n.StepsTaken;
        lastStepCount = (int)n.LastStepCount;
        stateFrame = frame;
    }

    partial void OnSetWaveSpeed(float unitsPerSecond) => Configure(1, null, 0, 0);

    partial void OnSetDamping(float keptPerSecond) => Configure(2, null, 0, 0);

    partial void OnSetEdge(WaveEdge edge) => Configure(4, null, 0, 0);

    partial void OnSetMask(WaveMask waveMask)
    {
        if (waveMask == null)
        {
            Configure(8, null, 0, 0);
            return;
        }

        Configure(8, waveMask.Cells.ToArray(), waveMask.Columns, waveMask.Rows);
    }

    partial void OnDrop(WaveDrop drop)
    {
        NWaveDisturb d = new NWaveDisturb { Op = 0, Position = V(drop.Position), Radius = MathF.Max(drop.Radius, 0f), Depth = drop.Depth };
        Disturb(d);
    }

    partial void OnSetWake(int slot, WaveWake? wake)
    {
        NWaveDisturb d = new NWaveDisturb { Op = wake.HasValue ? 1u : 2u, SlotOrPointer = (uint)slot };
        if (wake.HasValue)
        {
            d.Position = V(wake.Value.Position);
            Wake(ref d, wake.Value);
        }

        Disturb(d);
    }

    partial void OnSetRain(WaveRain? rain)
    {
        NWaveDisturb d = new NWaveDisturb { Op = rain.HasValue ? 3u : 4u };
        if (rain.HasValue)
        {
            WaveRain r = rain.Value;
            d.RainRate = r.Rate;
            d.RadiusMin = r.Radius.Min;
            d.RadiusMax = r.Radius.Max;
            d.DepthMin = r.Depth.Min;
            d.DepthMax = r.Depth.Max;
            d.Seed = r.Seed;
            if (r.Area.HasValue)
            {
                d.HasArea = 1;
                d.AreaMin = V(r.Area.Value.Min);
                d.AreaMax = V(r.Area.Value.Max);
            }
        }

        Disturb(d);
    }

    partial void OnStirPress(int pointerId, Vector2? fieldPoint, WaveStir stir) => Disturb(Stir(5, pointerId, fieldPoint, stir));

    partial void OnStirMove(int pointerId, Vector2? fieldPoint, WaveStir stir) => Disturb(Stir(6, pointerId, fieldPoint, stir));

    partial void OnStirRelease(int pointerId) => Disturb(Stir(7, pointerId, null, new WaveStir()));

    partial void OnReset()
    {
        ThrowIfDisposed();
        NativeCall.Check(NativeMethods.cbhmd_wave_field_reset(Session.Native, Handle), "Resetting a wave field");
    }

    private static NWaveDisturb Stir(uint op, int pointerId, Vector2? point, WaveStir stir)
    {
        NWaveDisturb d = new NWaveDisturb
        {
            Op = op,
            SlotOrPointer = unchecked((uint)pointerId),
            HasPoint = Interop.Native.Flag(point.HasValue),
            Position = V(point ?? Vector2.Zero),
            Radius = MathF.Max(stir.Drop.Radius, 0f),
            Depth = stir.Drop.Depth,
        };
        Wake(ref d, stir.Wake);
        return d;
    }

    private static void Wake(ref NWaveDisturb d, WaveWake wake)
    {
        d.WakeRadius = MathF.Max(wake.Radius, 0f);
        d.Strength = wake.Strength;
        d.Bob = wake.Bob;
        d.BobRate = wake.BobRate;
    }

    private static NVec2 V(Vector2 v) => new NVec2 { X = v.X, Y = v.Y };

    private unsafe void Disturb(NWaveDisturb d)
    {
        ThrowIfDisposed();
        d.Size = (uint)sizeof(NWaveDisturb);
        NativeCall.Check(NativeMethods.cbhmd_wave_field_disturb(Session.Native, Handle, &d), "Disturbing a wave field");
    }

    private unsafe void Configure(uint what, float[] mask, int columns, int rows)
    {
        ThrowIfDisposed();
        WaveFieldOptions o = options;
        uint edgeKind = o.Edge.Kind switch { WaveEdgeKind.Absorb => 1u, WaveEdgeKind.Wrap => 2u, _ => 0u };
        fixed (float* m = mask)
        {
            NativeCall.Check(
                NativeMethods.cbhmd_wave_field_configure(Session.Native, Handle, what, o.WaveSpeed, o.Damping, edgeKind, (uint)Math.Max(o.Edge.Width, 0), mask != null ? m : null, (uint)columns, (uint)rows),
                "Configuring a wave field");
        }
    }
}
