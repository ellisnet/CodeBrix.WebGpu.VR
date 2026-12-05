using System;
using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A GPU PARTICLE SYSTEM: a fixed number of particles simulated by the native side ONCE per frame (a compute pass on the
/// native scene time) and drawn in each eye as eye-facing sprites with the glow layer's drawing: round and soft. The
/// system is in the scene from its creation until it is disposed; <see cref="Visible" /> hides it.
/// </summary>
/// <remarks>
/// <list type="bullet">
/// <item>The EMITTER (<see cref="Emitter" />): a shape (<see cref="EmitterShape" />: point, sphere, box, cone), a rate per
/// second and bursts (<see cref="Burst" />), a lifetime range, a starting speed range and direction with a spread. It may
/// move every frame, and follow a node (<see cref="ParticleEmitter.Place" />): a changed emitter is sent when it is set
/// again or at <see cref="Commit" />.</item>
/// <item>MORE EMITTERS (<see cref="AddEmitter" />, up to <see cref="MaxEmitters" /> together): one system - one compute
/// step and one draw - for many sources of the same kind of particle. Each has its own place, shape, rate, bursts
/// (<see cref="BurstFrom" />), speeds and lives, and leaves its own trail when it moves; the forces, the look over life, the
/// capacity and the drawing are shared. When the emitters together spawn more than the capacity in a step, the later
/// emitters' share is cut.</item>
/// <item>FORCES and the LOOK OVER LIFE (<see cref="Settings" />): constant acceleration and drag; size, colour and opacity
/// at birth and death, and a fade-out at the end of the life.</item>
/// <item>DRAWING (<see cref="ParticleSystemOptions.Blend" />): additive (order-independent) or ordinary transparency;
/// depth-tested against solid things, never writing depth. Opt-in: LIT particles (<see cref="Lit" />) and sprites
/// STRETCHED along their motion (<see cref="Stretch" />).</item>
/// <item>THE CLOCK is the native scene time: a frame longer than <see cref="ParticleSystemOptions.MaxStep" /> is simulated
/// as MaxStep.</item>
/// <item>DETERMINISTIC: the random numbers are an integer hash of the seed and the particle's number, computed on the GPU,
/// so the same seed and the same steps, emitter changes and bursts give the same particles on one GPU.</item>
/// </list>
/// LIMITS: transparent particles are NOT sorted; there are NO COLLISIONS; spawns are spread along the emitter's path
/// through a step, so a burst right after moving the emitter is smeared along that path too; every frame draws the whole
/// capacity: choose the capacity to fit the rate times the longest life. Not thread-safe.
/// </remarks>
public sealed partial class ParticleSystem
{
    /// <summary>The most particles a system may hold.</summary>
    public const int MaxCapacity = 1 << 20;

    /// <summary>The most emitters a system may have, its first emitter included.</summary>
    public const int MaxEmitters = 256;

    private readonly List<ParticleEmitter> moreEmitters = new List<ParticleEmitter>();
    private ParticleSystemOptions options = new ParticleSystemOptions();
    private ParticleEmitter emitter = new ParticleEmitter();
    private ParticleSettings settings = new ParticleSettings();
    private ParticleStretch? stretch;
    private bool lit;
    private bool visible = true;
    private uint spawnedCount;
    private double simulatedTime;
    private int aliveAtMost;

    /// <summary>A copy of the options the system was made with.</summary>
    public ParticleSystemOptions Options => Copy(options);

    /// <summary>The most particles alive at once.</summary>
    public int Capacity => options.Capacity;

    /// <summary>How particles are drawn.</summary>
    public GlowBlend Blend => options.Blend;

    /// <summary>The particles spawned since creation or the last reset (wrapping at 2^32), from the last published frame.</summary>
    public uint SpawnedCount
    {
        get
        {
            ReadState();
            return spawnedCount;
        }

        internal set => spawnedCount = value;
    }

    /// <summary>The simulated seconds since creation or the last reset (the sum of the steps), from the last published frame.</summary>
    public double SimulatedTime
    {
        get
        {
            ReadState();
            return simulatedTime;
        }

        internal set => simulatedTime = value;
    }

    /// <summary>
    /// AT MOST how many particles are alive: those spawned by the steps whose particles may still live (a step's particles
    /// are counted until its end plus the longest life the emitter gave them), never more than the capacity - an UPPER
    /// BOUND, exact when LifetimeMin equals LifetimeMax. From the last published frame.
    /// </summary>
    public int AliveAtMost
    {
        get
        {
            ReadState();
            return aliveAtMost;
        }

        internal set => aliveAtMost = value;
    }

    /// <summary>True when the system is drawn (a command). Default true. A hidden system is not simulated either.</summary>
    public bool Visible
    {
        get => visible;
        set
        {
            visible = value;
            OnChanged();
        }
    }

    /// <summary>
    /// True for LIT particles (a command): each particle's colour times the scene's ambient plus its key light times a
    /// half-Lambert term (<c>(n.l / 2 + 1/2)^2</c>) on a normal facing the eye from the particle, scaled by the lighting's
    /// exposure (<see cref="Scene.Lighting" />). Additional lights, local lights and shadows are not applied. Default false.
    /// </summary>
    public bool Lit
    {
        get => lit;
        set
        {
            lit = value;
            OnChanged();
        }
    }

    /// <summary>The velocity stretch (null, the default: round sprites). A command.</summary>
    public ParticleStretch? Stretch
    {
        get => stretch;
        set
        {
            stretch = value;
            OnChanged();
        }
    }

    /// <summary>
    /// The first emitter (emitter 0 of <see cref="GetEmitter" />). Setting it sends it; changes made to the object later
    /// are sent by <see cref="Commit" />.
    /// </summary>
    /// <exception cref="ArgumentNullException">Set to null.</exception>
    public ParticleEmitter Emitter
    {
        get => emitter;
        set
        {
            emitter = value ?? throw new ArgumentNullException(nameof(value));
            OnChanged();
        }
    }

    /// <summary>
    /// The forces and the look over life. Setting them sends them; changes made to the object later are sent by
    /// <see cref="Commit" />.
    /// </summary>
    /// <exception cref="ArgumentNullException">Set to null.</exception>
    public ParticleSettings Settings
    {
        get => settings;
        set
        {
            settings = value ?? throw new ArgumentNullException(nameof(value));
            OnChanged();
        }
    }

    /// <summary>The emitters, the first one included: 1 or more.</summary>
    public int EmitterCount => 1 + moreEmitters.Count;

    /// <summary>Emits <paramref name="count" /> particles from the first emitter at the next native step (on top of the rate).</summary>
    /// <param name="count">The particles.</param>
    /// <exception cref="ArgumentOutOfRangeException">The count is negative.</exception>
    public void Burst(int count) => BurstFrom(0, count);

    /// <summary>Emits <paramref name="count" /> particles from the emitter at <paramref name="index" /> at the next native step (on top of its rate).</summary>
    /// <param name="index">The emitter's index.</param>
    /// <param name="count">The particles.</param>
    /// <exception cref="ArgumentOutOfRangeException">There is no such emitter, or the count is negative.</exception>
    public void BurstFrom(int index, int count)
    {
        if (index < 0 || index >= EmitterCount) throw new ArgumentOutOfRangeException(nameof(index), "A particle system's BurstFrom was given emitter " + index + "; the system has emitters 0 to " + (EmitterCount - 1) + ".");
        ArgumentOutOfRangeException.ThrowIfNegative(count);
        if (count > 0) OnBurst(index, count);
    }

    /// <summary>Adds an emitter and returns its index (a command): it spawns from the next native step (its first step's trail starts where it is), with the system's settings, capacity and drawing.</summary>
    /// <param name="added">The emitter (the system keeps this object: change it later and call <see cref="Commit" /> to move it).</param>
    /// <returns>Its index.</returns>
    /// <exception cref="InvalidOperationException">The system already has <see cref="MaxEmitters" />.</exception>
    public int AddEmitter(ParticleEmitter added)
    {
        ArgumentNullException.ThrowIfNull(added);
        if (EmitterCount >= MaxEmitters) throw new InvalidOperationException("A particle system has at most " + MaxEmitters + " emitters; remove one before adding another, or use a second system.");
        moreEmitters.Add(added);
        OnChanged();
        return EmitterCount - 1;
    }

    /// <summary>The emitter at <paramref name="index" /> (0 is <see cref="Emitter" />): the C#-side object the system keeps.</summary>
    /// <param name="index">The index.</param>
    /// <returns>The emitter.</returns>
    /// <exception cref="ArgumentOutOfRangeException">There is no such emitter.</exception>
    public ParticleEmitter GetEmitter(int index)
    {
        if (index == 0) return emitter;
        if (index < 0 || index >= EmitterCount) throw new ArgumentOutOfRangeException(nameof(index), "The particle system has emitters 0 to " + (EmitterCount - 1) + ".");
        return moreEmitters[index - 1];
    }

    /// <summary>Removes the emitter at <paramref name="index" /> and returns it (a command); the emitters after it move down one index. Its particles alive now live out their lives; its waiting burst is dropped.</summary>
    /// <param name="index">The index (not 0).</param>
    /// <returns>The emitter.</returns>
    /// <exception cref="ArgumentOutOfRangeException">The index is 0 (the first emitter stays: set its rate to 0 to quiet it) or past the last.</exception>
    public ParticleEmitter RemoveEmitter(int index)
    {
        if (index <= 0 || index >= EmitterCount) throw new ArgumentOutOfRangeException(nameof(index), "A particle system's emitter " + index + " cannot be removed: the system has emitters 0 to " + (EmitterCount - 1) + ", and emitter 0 always stays (set its rate to 0 to quiet it).");
        ParticleEmitter removed = moreEmitters[index - 1];
        moreEmitters.RemoveAt(index - 1);
        OnChanged();
        return removed;
    }

    /// <summary>Sends the emitters and the settings as they are now (after changing the objects in place: moving an emitter, changing a colour).</summary>
    public void Commit() => OnChanged();

    /// <summary>
    /// Kills every particle and starts over as if just created (a command; the same seed gives the same particles again;
    /// the emitters are kept, their waiting bursts dropped).
    /// </summary>
    public void Reset()
    {
        spawnedCount = 0;
        simulatedTime = 0;
        aliveAtMost = 0;
        OnReset();
    }

    /// <summary>
    /// Checks and keeps the options the system is made with (a copy; null for the defaults). Called once by the
    /// constructor.
    /// </summary>
    /// <param name="made">The options, or null.</param>
    /// <exception cref="ArgumentOutOfRangeException">The capacity is outside 1 to <see cref="MaxCapacity" />.</exception>
    internal void InitializeOptions(ParticleSystemOptions made)
    {
        made ??= new ParticleSystemOptions();
        CheckCapacity(made.Capacity);
        options = Copy(made);
    }

    /// <summary>The check of <see cref="ParticleSystemOptions.Capacity" />.</summary>
    /// <param name="capacity">The capacity.</param>
    /// <exception cref="ArgumentOutOfRangeException">Outside 1 to <see cref="MaxCapacity" />.</exception>
    internal static void CheckCapacity(int capacity)
    {
        if (capacity < 1 || capacity > MaxCapacity) throw new ArgumentOutOfRangeException(nameof(capacity), "A particle system holds 1 to " + MaxCapacity + " particles; ParticleSystemOptions.Capacity is " + capacity + ".");
    }

    private static ParticleSystemOptions Copy(ParticleSystemOptions source) => new ParticleSystemOptions
    {
        Capacity = source.Capacity,
        Seed = source.Seed,
        Blend = source.Blend,
        MaxStep = source.MaxStep,
        Label = source.Label,
    };

    /// <summary>Called whenever the emitters, the settings, <see cref="Stretch" />, <see cref="Lit" /> or <see cref="Visible" /> change, and by <see cref="Commit" />: sends the system's state.</summary>
    partial void OnChanged();

    /// <summary>Called by <see cref="BurstFrom" /> (and <see cref="Burst" />) with a count above 0: queues the burst.</summary>
    /// <param name="emitter">The emitter's index.</param>
    /// <param name="count">The particles.</param>
    partial void OnBurst(int emitter, int count);

    /// <summary>Called by <see cref="Reset" />: kills every particle natively.</summary>
    partial void OnReset();
}
