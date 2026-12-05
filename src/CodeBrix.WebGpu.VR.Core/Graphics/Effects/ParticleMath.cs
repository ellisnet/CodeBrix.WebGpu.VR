using System;
using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics.Effects;

/// <summary>One emitter's share of a step's spawn range: the emitter's index, its first order in the range (the counts of the emitters before it, a prefix sum) and its count (never 0).</summary>
/// <param name="Emitter">The emitter's index.</param>
/// <param name="First">Its first order in the step's spawn range.</param>
/// <param name="Count">Its count.</param>
internal readonly record struct SpawnRange(int Emitter, uint First, uint Count);

/// <summary>One step's spawned particles as the live-particle bound keeps them: when the step ended in simulated time, how many it spawned, and the longest life any of them can have.</summary>
/// <param name="End">The step's end in simulated seconds.</param>
/// <param name="Count">The particles it spawned.</param>
/// <param name="LongestLife">The longest life any of them can have.</param>
internal readonly record struct SpawnBatch(double End, uint Count, float LongestLife);

/// <summary>One particle as the step leaves it: position and age, velocity and lifetime (0: never born).</summary>
/// <param name="PositionAge">xyz: the position; w: the age in seconds.</param>
/// <param name="VelocityLife">xyz: the velocity; w: the lifetime in seconds.</param>
internal readonly record struct ParticleState(Vector4 PositionAge, Vector4 VelocityLife);

/// <summary>
/// The particle system's arithmetic on the CPU: the seeded random numbers, the emitter sampling, one integration step, the
/// spawn count of a step, its split across the emitters and the search of a spawned slot's emitter, and the look over a
/// particle's life - the same formulas as the particle step shader (the native compute pass; the
/// integer random bits exactly, the floating-point results to each GPU's own precision). Keep the two in step.
/// </summary>
internal static class ParticleMath
{
    /// <summary>The PCG hash (a permuted congruential step of one 32-bit word): integer only, so the GPU and the CPU give the same bits.</summary>
    /// <param name="value">The word.</param>
    /// <returns>The hash.</returns>
    public static uint Pcg(uint value)
    {
        unchecked
        {
            uint state = (value * 747_796_405u) + 2_891_336_453u;
            uint word = ((state >> (int)((state >> 28) + 4u)) ^ state) * 277_803_737u;
            return (word >> 22) ^ word;
        }
    }

    /// <summary>The random number in 0..1 of particle <paramref name="index" /> for draw <paramref name="dimension" />, under <paramref name="seed" />: a pure function of the three.</summary>
    /// <param name="seed">The seed.</param>
    /// <param name="index">The particle's number (the particles spawned before it).</param>
    /// <param name="dimension">The draw.</param>
    /// <returns>The number, 0 (inclusive) to 1 (exclusive).</returns>
    public static float Random(uint seed, uint index, uint dimension)
    {
        unchecked
        {
            uint h = Pcg(Pcg(index ^ Pcg(seed)) ^ (dimension * 0x9E37_79B9u));
            return (h >> 8) * (1f / 16_777_216f);
        }
    }

    /// <summary>Two unit vectors perpendicular to <paramref name="axis" /> (a unit vector) and to each other (Duff et al.'s branch-free basis).</summary>
    /// <param name="axis">The axis.</param>
    /// <returns>The two vectors.</returns>
    public static (Vector3 T, Vector3 B) Basis(Vector3 axis)
    {
        float sign = axis.Z >= 0f ? 1f : -1f;
        float a = -1f / (sign + axis.Z);
        float b = axis.X * axis.Y * a;
        return (new Vector3(1f + (sign * axis.X * axis.X * a), sign * b, -sign * axis.X), new Vector3(b, sign + (axis.Y * axis.Y * a), -axis.Y));
    }

    /// <summary>A direction within <paramref name="spread" /> radians of <paramref name="axis" /> (uniform over that cap of the sphere; pi = every direction) from two random numbers.</summary>
    /// <param name="axis">The unit axis.</param>
    /// <param name="spread">The spread in radians.</param>
    /// <param name="u">The first random number.</param>
    /// <param name="v">The second random number.</param>
    /// <returns>The direction.</returns>
    public static Vector3 DirectionInCone(Vector3 axis, float spread, float u, float v)
    {
        float cosTheta = 1f + ((MathF.Cos(Math.Clamp(spread, 0f, MathF.PI)) - 1f) * u);
        float sinTheta = MathF.Sqrt(MathF.Max(1f - (cosTheta * cosTheta), 0f));
        float phi = MathF.Tau * v;
        (Vector3 t, Vector3 b) = Basis(axis);
        return (t * (sinTheta * MathF.Cos(phi))) + (b * (sinTheta * MathF.Sin(phi))) + (axis * cosTheta);
    }

    /// <summary>Where a particle starts, from the emitter's centre and axis and three random numbers.</summary>
    /// <param name="shape">The emitter's shape.</param>
    /// <param name="center">The centre.</param>
    /// <param name="axis">The unit axis.</param>
    /// <param name="r0">The first random number.</param>
    /// <param name="r1">The second random number.</param>
    /// <param name="r2">The third random number.</param>
    /// <returns>The start.</returns>
    public static Vector3 SamplePosition(EmitterShape shape, Vector3 center, Vector3 axis, float r0, float r1, float r2)
    {
        switch (shape.Kind)
        {
            case EmitterShapeKind.Sphere:
                return center + (DirectionInCone(Vector3.UnitY, MathF.PI, r0, r1) * (MathF.Max(shape.Radius, 0f) * MathF.Cbrt(r2)));
            case EmitterShapeKind.Box:
                return center + (new Vector3((2f * r0) - 1f, (2f * r1) - 1f, (2f * r2) - 1f) * Vector3.Max(shape.HalfExtents, Vector3.Zero));
            case EmitterShapeKind.Cone:
            {
                (Vector3 t, Vector3 b) = Basis(axis);
                float distance = MathF.Max(shape.Radius, 0f) * MathF.Sqrt(r0);
                float angle = MathF.Tau * r1;
                return center + (((t * MathF.Cos(angle)) + (b * MathF.Sin(angle))) * distance);
            }

            default:
                return center;
        }
    }

    /// <summary>The spread of the starting directions: the cone's angle for a cone emitter, the emitter's spread otherwise.</summary>
    /// <param name="shape">The shape.</param>
    /// <param name="spread">The emitter's spread.</param>
    /// <returns>The spread.</returns>
    public static float ShapeSpread(EmitterShape shape, float spread) => shape.Kind == EmitterShapeKind.Cone ? shape.Angle : spread;

    /// <summary>One integration step: constant acceleration, then drag (velocity times <c>exp(-drag dt)</c>, stable for any step), then the position moves by the new velocity.</summary>
    /// <param name="position">The position.</param>
    /// <param name="velocity">The velocity.</param>
    /// <param name="acceleration">The acceleration.</param>
    /// <param name="drag">The drag.</param>
    /// <param name="dt">The step in seconds.</param>
    /// <returns>The new position and velocity.</returns>
    public static (Vector3 Position, Vector3 Velocity) Integrate(Vector3 position, Vector3 velocity, Vector3 acceleration, float drag, float dt)
    {
        Vector3 moved = (velocity + (acceleration * dt)) * MathF.Exp(-MathF.Max(drag, 0f) * dt);
        return (position + (moved * dt), moved);
    }

    /// <summary>
    /// How many particles a step spawns: the rate's share of the step added to the carried fraction, plus a pending burst,
    /// at most the capacity. A step of 0 (a paused clock) spawns nothing and keeps the burst waiting.
    /// </summary>
    /// <param name="carried">The fraction carried from the last step.</param>
    /// <param name="rate">Particles per second.</param>
    /// <param name="dt">The step in seconds.</param>
    /// <param name="burst">The waiting burst.</param>
    /// <param name="capacity">The capacity.</param>
    /// <returns>The count, the fraction carried to the next step and the burst still waiting.</returns>
    public static (uint Count, double Carried, uint Burst) SpawnCount(double carried, float rate, float dt, uint burst, uint capacity)
    {
        if (!(dt > 0f)) return (0, carried, burst);
        double total = carried + ((double)MathF.Max(rate, 0f) * dt);
        double whole = Math.Floor(total);
        ulong count = Math.Min((ulong)whole + burst, capacity);
        return ((uint)count, total - whole, 0);
    }

    /// <summary>
    /// Splits a step's spawn range across the emitters by their counts, in emitter order. The whole range is at most
    /// <paramref name="capacity" />: when the emitters together ask for more, the later emitters' counts are cut. Emitters
    /// with nothing to spawn get no range.
    /// </summary>
    /// <param name="counts">Each emitter's count.</param>
    /// <param name="capacity">The capacity.</param>
    /// <returns>The ranges.</returns>
    public static List<SpawnRange> SplitSpawns(ReadOnlySpan<uint> counts, uint capacity)
    {
        List<SpawnRange> ranges = new List<SpawnRange>();
        uint first = 0;
        for (int emitter = 0; emitter < counts.Length; emitter++)
        {
            uint count = Math.Min(counts[emitter], capacity - first);
            if (count > 0)
            {
                ranges.Add(new SpawnRange(emitter, first, count));
                first += count;
            }
        }

        return ranges;
    }

    /// <summary>The CPU twin of the shader's <c>find_emitter</c>: the index of the last range whose first order is at most <paramref name="order" /> (a binary search of the firsts).</summary>
    /// <param name="firsts">The ranges' first orders.</param>
    /// <param name="order">The order.</param>
    /// <returns>The range's index.</returns>
    public static int FindEmitter(ReadOnlySpan<uint> firsts, uint order)
    {
        int low = 0;
        int high = firsts.Length;
        while (low < high)
        {
            int middle = (low + high) / 2;
            if (firsts[middle] <= order) low = middle + 1;
            else high = middle;
        }

        return Math.Max(low, 1) - 1;
    }

    /// <summary>What the shader's spawn of the slot at <paramref name="order" /> of the step's range reads from its emitter's range: the emitter, the order within it and its count.</summary>
    /// <param name="ranges">The ranges.</param>
    /// <param name="order">The order.</param>
    /// <returns>The emitter, the order within its range and its count.</returns>
    public static (int Emitter, uint Within, uint Count) SpawnSlot(IReadOnlyList<SpawnRange> ranges, uint order)
    {
        uint[] firsts = new uint[ranges.Count];
        for (int index = 0; index < firsts.Length; index++) firsts[index] = ranges[index].First;
        SpawnRange range = ranges[FindEmitter(firsts, order)];
        return (range.Emitter, order - range.First, range.Count);
    }

    /// <summary>Drops the batches whose every particle has died by simulated time <paramref name="now" />.</summary>
    /// <param name="batches">The batches.</param>
    /// <param name="now">The simulated time.</param>
    public static void PruneBatches(List<SpawnBatch> batches, double now) => batches.RemoveAll(batch => !(batch.End + batch.LongestLife > now));

    /// <summary>
    /// AT MOST how many particles are alive at simulated time <paramref name="now" />: the particles of every batch that may
    /// still live, never more than the capacity (an upper bound, exact when every particle lives the longest life).
    /// </summary>
    /// <param name="batches">The batches.</param>
    /// <param name="now">The simulated time.</param>
    /// <param name="capacity">The capacity.</param>
    /// <returns>The bound.</returns>
    public static uint AliveAtMost(IEnumerable<SpawnBatch> batches, double now, uint capacity)
    {
        ulong alive = 0;
        foreach (SpawnBatch batch in batches)
        {
            if (batch.End + batch.LongestLife > now) alive += batch.Count;
        }

        return (uint)Math.Min(alive, capacity);
    }

    /// <summary>The step's seconds from the frame's delta: never negative, at most <paramref name="maxStep" />.</summary>
    /// <param name="delta">The frame's delta in seconds.</param>
    /// <param name="maxStep">The longest step.</param>
    /// <returns>The step.</returns>
    public static float StepSeconds(double delta, float maxStep)
    {
        float step = double.IsNaN(delta) || delta < 0 ? 0f : (float)delta;
        float most = float.IsNaN(maxStep) || maxStep < 0f ? 0f : maxStep;
        return MathF.Min(step, most);
    }

    /// <summary>The look of a particle at <paramref name="t" /> (age / lifetime, 0..1): size, linear colour times intensity, and opacity (with the fade-out over the last part of the life).</summary>
    /// <param name="settings">The settings.</param>
    /// <param name="t">The share of the life lived.</param>
    /// <returns>Size, colour and opacity.</returns>
    public static (float Size, Vector3 Color, float Opacity) OverLife(ParticleSettings settings, float t)
    {
        t = Math.Clamp(t, 0f, 1f);
        float size = settings.SizeAtBirth + ((settings.SizeAtDeath - settings.SizeAtBirth) * t);
        Vector3 color = Vector3.Lerp(settings.ColorAtBirth, settings.ColorAtDeath, t) * MathF.Max(settings.Intensity, 0f);
        float opacity = settings.OpacityAtBirth + ((settings.OpacityAtDeath - settings.OpacityAtBirth) * t);
        float fade = Math.Clamp(settings.FadeOut, 0f, 1f);
        float x = fade > 0f ? Math.Clamp((1f - t) / fade, 0f, 1f) : 1f;
        return (MathF.Max(size, 0f), Vector3.Max(color, Vector3.Zero), Math.Clamp(opacity, 0f, 1f) * x * x * (3f - (2f * x)));
    }

    /// <summary>
    /// The CPU twin of the glow-instance record the step writes for a slot: a live particle's position and size, its colour
    /// and opacity over its life, and intensity 1 with its VELOCITY in the pulse's yzw; a dead or never-born slot all zeros.
    /// </summary>
    /// <param name="particle">The particle.</param>
    /// <param name="settings">The settings.</param>
    /// <returns>The record.</returns>
    public static GlowInstance InstanceRecord(ParticleState particle, ParticleSettings settings)
    {
        bool alive = particle.VelocityLife.W > 0f && particle.PositionAge.W < particle.VelocityLife.W;
        if (!alive) return default;
        (float size, Vector3 color, float opacity) = OverLife(settings, particle.PositionAge.W / particle.VelocityLife.W);
        Vector4 p = particle.PositionAge;
        Vector4 v = particle.VelocityLife;
        return new GlowInstance(new Vector4(p.X, p.Y, p.Z, size), new Vector4(color, opacity), new Vector4(1f, v.X, v.Y, v.Z));
    }

    /// <summary>
    /// The CPU twin of the shader's spawn of particle <paramref name="index" />, the <paramref name="order" />-th of
    /// <paramref name="count" /> spawned in a step of <paramref name="dt" />: born at its share of the step, between the
    /// emitter's previous and current centre, then integrated for the rest of the step.
    /// </summary>
    /// <param name="seed">The seed.</param>
    /// <param name="index">The particle's number.</param>
    /// <param name="order">Its order in its emitter's range.</param>
    /// <param name="count">Its emitter's count.</param>
    /// <param name="dt">The step.</param>
    /// <param name="shape">The emitter's shape.</param>
    /// <param name="previous">The emitter's previous centre.</param>
    /// <param name="current">The emitter's current centre.</param>
    /// <param name="axis">The emitter's unit axis.</param>
    /// <param name="spread">The emitter's spread.</param>
    /// <param name="speedMin">The slowest speed.</param>
    /// <param name="speedMax">The fastest speed.</param>
    /// <param name="lifeMin">The shortest life.</param>
    /// <param name="lifeMax">The longest life.</param>
    /// <param name="settings">The settings.</param>
    /// <returns>The particle.</returns>
    public static ParticleState Spawn(uint seed, uint index, uint order, uint count, float dt, EmitterShape shape, Vector3 previous, Vector3 current, Vector3 axis, float spread, float speedMin, float speedMax, float lifeMin, float lifeMax, ParticleSettings settings)
    {
        float R(uint dimension) => Random(seed, index, dimension);
        float birth = (order + 0.5f) / Math.Max(count, 1u);
        Vector3 center = Vector3.Lerp(previous, current, birth);
        Vector3 position = SamplePosition(shape, center, axis, R(0), R(1), R(2));
        Vector3 direction = DirectionInCone(axis, ShapeSpread(shape, spread), R(3), R(4));
        Vector3 velocity = direction * (speedMin + ((speedMax - speedMin) * R(5)));
        float lifetime = MathF.Max(lifeMin + ((lifeMax - lifeMin) * R(6)), 1e-3f);
        float remaining = dt * (1f - birth);
        (Vector3 moved, Vector3 movedVelocity) = Integrate(position, velocity, settings.Acceleration, settings.Drag, remaining);
        return new ParticleState(new Vector4(moved, remaining), new Vector4(movedVelocity, lifetime));
    }
}
