using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>The native half of the particle system: its handle, the commands and the published state.</summary>
/// <remarks>COST: four systems of 5632 particles about 0.5 ms on the development GPU (the compute step included).</remarks>
public sealed partial class ParticleSystem : GraphicsResource
{
    private GpuTexture texture;
    private ulong stateFrame;

    internal ParticleSystem(VrSession session, ulong handle, ParticleSystemOptions options)
        : base(session, handle, options?.Label ?? "particles")
    {
        InitializeOptions(options);
    }

    /// <summary>
    /// The shape texture of the particles (null, the default: the round soft dot); an ordinary, animated or text texture.
    /// A command. Not owned by the system.
    /// </summary>
    public GpuTexture Texture
    {
        get => texture;
        set
        {
            texture = value;
            OnChanged();
        }
    }

    /// <summary>The frame <see cref="SpawnedCount"/>, <see cref="SimulatedTime"/> and <see cref="AliveAtMost"/> were published in (0 before the system's first frame).</summary>
    public ulong StateFrame
    {
        get
        {
            ReadState();
            return stateFrame;
        }
    }

    /// <summary>Reads the published state (each read of a state property does).</summary>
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

        NativeCall.Check(status, "Reading a particle system's state");
        spawnedCount = n.Spawned;
        simulatedTime = n.SimulatedTime;
        aliveAtMost = (int)n.AliveAtMost;
        stateFrame = frame;
    }

    /// <summary>Called by the constructor once the native system exists: sends the default emitter and settings.</summary>
    internal void SendInitial() => OnChanged();

    partial void OnChanged()
    {
        if (Handle == 0)
        {
            return;
        }

        ThrowIfDisposed();
        texture?.ThrowIfDisposed();
        ParticleSettings s = Settings;
        ParticleStretch? stretchValue = Stretch;
        Vector2 terms = stretchValue?.ShaderTerms ?? Vector2.Zero;
        NParticleSettings n = new NParticleSettings
        {
            Acceleration = Interop.Native.FromVector3(s.Acceleration),
            Drag = MathF.Max(s.Drag, 0f),
            SizeBirth = MathF.Max(s.SizeAtBirth, 0f),
            SizeDeath = MathF.Max(s.SizeAtDeath, 0f),
            ColorBirth = Interop.Native.FromVector3(Vector3.Max(s.ColorAtBirth, Vector3.Zero)),
            ColorDeath = Interop.Native.FromVector3(Vector3.Max(s.ColorAtDeath, Vector3.Zero)),
            OpacityBirth = Math.Clamp(s.OpacityAtBirth, 0f, 1f),
            OpacityDeath = Math.Clamp(s.OpacityAtDeath, 0f, 1f),
            Intensity = MathF.Max(s.Intensity, 0f),
            FadeOut = Math.Clamp(s.FadeOut, 0f, 1f),
            StretchFactor = terms.X,
            StretchMax = terms.Y,
            HasStretch = Interop.Native.Flag(stretchValue.HasValue),
            Lit = Interop.Native.Flag(Lit),
            Visible = Interop.Native.Flag(Visible),
            Texture = texture?.Handle ?? 0,
        };
        NParticleEmitter[] emitters = new NParticleEmitter[EmitterCount];
        for (int index = 0; index < emitters.Length; index++)
        {
            emitters[index] = ToNative(GetEmitter(index));
        }

        Send(n, emitters);
    }

    partial void OnBurst(int emitter, int count)
    {
        ThrowIfDisposed();
        NativeCall.Check(NativeMethods.cbhmd_particles_burst(Session.Native, Handle, emitter, (uint)count), "Bursting particles");
    }

    partial void OnReset()
    {
        ThrowIfDisposed();
        NativeCall.Check(NativeMethods.cbhmd_particles_reset(Session.Native, Handle), "Resetting a particle system");
    }

    private static NParticleEmitter ToNative(ParticleEmitter e)
    {
        EmitterShape shape = e.Shape;
        return new NParticleEmitter
        {
            Shape = (uint)shape.Kind,
            Radius = MathF.Max(shape.Radius, 0f),
            HalfExtents = Interop.Native.FromVector3(Vector3.Max(shape.HalfExtents, Vector3.Zero)),
            Angle = shape.Angle,
            Position = Interop.Native.FromVector3(e.Position),
            Direction = Interop.Native.FromVector3(e.Axis),
            Spread = Math.Clamp(e.Spread, 0f, MathF.PI),
            Rate = MathF.Max(e.Rate, 0f),
            SpeedMin = e.SpeedMin,
            SpeedMax = MathF.Max(e.SpeedMax, e.SpeedMin),
            LifeMin = MathF.Max(e.LifetimeMin, 1e-3f),
            LifeMax = MathF.Max(MathF.Max(e.LifetimeMax, e.LifetimeMin), 1e-3f),
        };
    }

    private unsafe void Send(NParticleSettings settings, NParticleEmitter[] emitters)
    {
        settings.Size = (uint)sizeof(NParticleSettings);
        fixed (NParticleEmitter* p = emitters)
        {
            NativeCall.Check(NativeMethods.cbhmd_particles_configure(Session.Native, Handle, &settings, p, (uint)emitters.Length), "Configuring a particle system");
        }
    }
}
