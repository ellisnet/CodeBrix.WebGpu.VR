using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Effects;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Effects;

/// <summary>The particle system's arithmetic on the CPU (ported from the crate's particle_math.rs): the same formulas as the particle step shader.</summary>
public class ParticleMathTests
{
    private static (float, float, float) R3(uint seed, uint index) => (ParticleMath.Random(seed, index, 0), ParticleMath.Random(seed, index, 1), ParticleMath.Random(seed, index, 2));

    [Fact]
    public void AliveAtMost_counts_what_may_still_live_and_never_passes_the_capacity()
    {
        //Arrange
        List<SpawnBatch> batches = new List<SpawnBatch> { new SpawnBatch(0.1, 10, 1f), new SpawnBatch(0.2, 5, 2f), new SpawnBatch(0.3, 7, 0.5f) };
        List<SpawnBatch> steady = new List<SpawnBatch>();
        double time = 0;
        double carried = 0;

        //Act / Assert
        ParticleMath.AliveAtMost(batches, 0.3, 1000).Should().Be(22u);
        ParticleMath.AliveAtMost(batches, 0.85, 1000).Should().Be(15u);
        ParticleMath.AliveAtMost(batches, 1.15, 1000).Should().Be(5u);
        ParticleMath.AliveAtMost(batches, 2.2, 1000).Should().Be(0u);
        ParticleMath.AliveAtMost(batches, 0.3, 12).Should().Be(12u);
        ParticleMath.PruneBatches(batches, 1.15);
        batches.Count.Should().Be(1);
        ParticleMath.AliveAtMost(batches, 1.15, 1000).Should().Be(5u);
        ParticleMath.PruneBatches(batches, 5.0);
        batches.Should().BeEmpty();
        for (int step = 0; step < 600; step++)
        {
            (uint count, double rest, _) = ParticleMath.SpawnCount(carried, 50f, 1f / 60f, 0, 4096);
            carried = rest;
            time += 1.0 / 60.0;
            steady.Add(new SpawnBatch(time, count, 2f));
            ParticleMath.PruneBatches(steady, time);
        }

        ParticleMath.AliveAtMost(steady, time, 4096).Should().BeInRange(99u, 101u);
    }

    [Fact]
    public void Random_is_a_pure_function_of_seed_index_and_dimension()
    {
        //Arrange
        float[] values = Enumerable.Range(0, 20_000).Select(index => ParticleMath.Random(42, (uint)index, 0)).ToArray();

        //Act
        float mean = values.Average();
        float low = values.Count(v => v < 0.1f) / (float)values.Length;

        //Assert
        ParticleMath.Random(7, 123, 4).Should().Be(ParticleMath.Random(7, 123, 4));
        ParticleMath.Random(7, 123, 4).Should().NotBe(ParticleMath.Random(8, 123, 4));
        ParticleMath.Random(7, 123, 4).Should().NotBe(ParticleMath.Random(7, 124, 4));
        ParticleMath.Random(7, 123, 4).Should().NotBe(ParticleMath.Random(7, 123, 5));
        ParticleMath.Pcg(0).Should().Be(129_708_002u);
        ParticleMath.Pcg(1).Should().Be(2_831_084_092u);
        values.All(v => v >= 0f && v < 1f).Should().BeTrue();
        MathF.Abs(mean - 0.5f).Should().BeLessThan(0.01f);
        MathF.Abs(low - 0.1f).Should().BeLessThan(0.01f);
    }

    [Fact]
    public void Basis_is_orthonormal_for_every_axis()
    {
        foreach (Vector3 axis in new[] { Vector3.UnitX, Vector3.UnitY, Vector3.UnitZ, -Vector3.UnitZ, Vector3.Normalize(new Vector3(1f, 2f, -3f)), new Vector3(0f, 0f, -1f) })
        {
            //Act
            (Vector3 t, Vector3 b) = ParticleMath.Basis(axis);

            //Assert
            (MathF.Abs(t.Length() - 1f) < 1e-5f && MathF.Abs(b.Length() - 1f) < 1e-5f).Should().BeTrue();
            (MathF.Abs(Vector3.Dot(t, b)) < 1e-5f && MathF.Abs(Vector3.Dot(t, axis)) < 1e-5f && MathF.Abs(Vector3.Dot(b, axis)) < 1e-5f).Should().BeTrue();
        }
    }

    [Fact]
    public void SamplePosition_fills_a_sphere_evenly()
    {
        //Arrange
        EmitterShape shape = EmitterShape.Sphere(2f);
        Vector3 center = new Vector3(1f, 0f, -1f);

        //Act
        Vector3[] points = Enumerable.Range(0, 20_000).Select(i =>
        {
            (float r0, float r1, float r2) = R3(3, (uint)i);
            return ParticleMath.SamplePosition(shape, center, Vector3.UnitY, r0, r1, r2);
        }).ToArray();
        Vector3 mean = points.Aggregate(Vector3.Zero, (sum, p) => sum + p) / points.Length;
        float inner = points.Count(p => Vector3.Distance(p, center) < 2f / MathF.Cbrt(2f)) / (float)points.Length;

        //Assert
        points.All(p => Vector3.Distance(p, center) <= 2f + 1e-4f).Should().BeTrue();
        Vector3.Distance(mean, center).Should().BeLessThan(0.05f);
        MathF.Abs(inner - 0.5f).Should().BeLessThan(0.02f);
    }

    [Fact]
    public void SamplePosition_keeps_box_point_and_cone_samples_in_their_shapes()
    {
        //Arrange
        Vector3 half = new Vector3(1f, 0.5f, 2f);
        Vector3 axis = Vector3.Normalize(new Vector3(0f, 1f, 1f));

        for (uint i = 0; i < 5_000; i++)
        {
            //Act
            (float r0, float r1, float r2) = R3(9, i);
            Vector3 p = ParticleMath.SamplePosition(EmitterShape.Box(half), Vector3.Zero, Vector3.UnitY, r0, r1, r2);
            Vector3 c = ParticleMath.SamplePosition(EmitterShape.Cone(0.5f, 0.3f), Vector3.Zero, axis, r0, r1, r2);

            //Assert
            (MathF.Abs(p.X) <= half.X && MathF.Abs(p.Y) <= half.Y && MathF.Abs(p.Z) <= half.Z).Should().BeTrue();
            ParticleMath.SamplePosition(EmitterShape.Point, Vector3.One, Vector3.UnitY, r0, r1, r2).Should().Be(Vector3.One);
            (c.Length() <= 0.5f + 1e-5f && MathF.Abs(Vector3.Dot(c, axis)) < 1e-5f).Should().BeTrue();
        }
    }

    [Fact]
    public void DirectionInCone_stays_within_the_spread_and_covers_it()
    {
        //Arrange
        Vector3 axis = Vector3.Normalize(new Vector3(1f, 1f, 0f));
        const float Spread = 0.4f;
        float widest = 0f;

        //Act / Assert
        for (uint i = 0; i < 10_000; i++)
        {
            Vector3 d = ParticleMath.DirectionInCone(axis, Spread, ParticleMath.Random(5, i, 3), ParticleMath.Random(5, i, 4));
            MathF.Abs(d.Length() - 1f).Should().BeLessThan(1e-4f);
            float angle = MathF.Acos(Math.Clamp(Vector3.Dot(d, axis), -1f, 1f));
            angle.Should().BeLessThanOrEqualTo(Spread + 1e-3f);
            widest = MathF.Max(widest, angle);
        }

        widest.Should().BeGreaterThan(Spread * 0.95f);
        ParticleMath.DirectionInCone(Vector3.UnitZ, 0f, 0.7f, 0.2f).Should().Be(Vector3.UnitZ);
        int down = Enumerable.Range(0, 10_000).Count(i => ParticleMath.DirectionInCone(Vector3.UnitY, MathF.PI, ParticleMath.Random(1, (uint)i, 3), ParticleMath.Random(1, (uint)i, 4)).Y < 0f);
        MathF.Abs((down / 10_000f) - 0.5f).Should().BeLessThan(0.02f);
        ParticleMath.ShapeSpread(EmitterShape.Cone(0f, 0.25f), 1f).Should().Be(0.25f);
        ParticleMath.ShapeSpread(EmitterShape.Point, 1f).Should().Be(1f);
    }

    [Fact]
    public void Integrate_applies_acceleration_then_drag_then_moves()
    {
        //Act
        (Vector3 p, Vector3 v) = ParticleMath.Integrate(Vector3.Zero, Vector3.UnitX, new Vector3(0f, -10f, 0f), 0f, 0.1f);
        (_, Vector3 slowed) = ParticleMath.Integrate(Vector3.Zero, new Vector3(4f, 0f, 0f), Vector3.Zero, 2f, 0.5f);

        //Assert
        (v - new Vector3(1f, -1f, 0f)).Length().Should().BeLessThan(1e-6f);
        (p - new Vector3(0.1f, -0.1f, 0f)).Length().Should().BeLessThan(1e-6f);
        MathF.Abs(slowed.X - (4f * MathF.Exp(-1f))).Should().BeLessThan(1e-5f);
        ParticleMath.Integrate(Vector3.One, Vector3.UnitX, Vector3.UnitY, 1f, 0f).Should().Be((Vector3.One, Vector3.UnitX));
    }

    [Fact]
    public void SpawnCount_follows_the_rate_and_carries_the_fraction()
    {
        //Arrange
        double carried = 0;
        uint total = 0;

        //Act
        for (int step = 0; step < 6; step++)
        {
            (uint count, double next, _) = ParticleMath.SpawnCount(carried, 30f, 1f / 60f, 0, 100);
            total += count;
            carried = next;
        }

        //Assert
        total.Should().Be(3u);
        ParticleMath.SpawnCount(0, 10f, 0.1f, 5, 100).Count.Should().Be(6u);
        ParticleMath.SpawnCount(0, 1000f, 1f, 50, 64).Count.Should().Be(64u);
        ParticleMath.SpawnCount(0.25, 30f, 0f, 7, 100).Should().Be((0u, 0.25, 7u));
    }

    [Fact]
    public void SplitSpawns_splits_a_steps_spawns_across_the_emitters_by_a_prefix_sum()
    {
        //Act / Assert
        ParticleMath.SplitSpawns(new uint[] { 3, 0, 2, 0, 0, 5 }, 100).Should().Equal(new SpawnRange(0, 0, 3), new SpawnRange(2, 3, 2), new SpawnRange(5, 5, 5));
        ParticleMath.SplitSpawns(new uint[] { 7 }, 100).Should().Equal(new SpawnRange(0, 0, 7));
        ParticleMath.SplitSpawns(new uint[] { 0, 0 }, 100).Should().BeEmpty();
        ParticleMath.SplitSpawns(new uint[] { 6, 6, 6 }, 10).Should().Equal(new SpawnRange(0, 0, 6), new SpawnRange(1, 6, 4));
        ParticleMath.SplitSpawns(new uint[] { 20, 3 }, 10).Should().Equal(new SpawnRange(0, 0, 10));
    }

    [Fact]
    public void FindEmitter_finds_every_spawned_slots_emitter_from_the_prefix()
    {
        //Arrange
        uint[] counts = Enumerable.Range(0, 48).Select(i => (uint)(i * 7 % 5)).ToArray();
        List<SpawnRange> ranges = ParticleMath.SplitSpawns(counts, 4096);
        uint total = (uint)ranges.Sum(range => range.Count);
        uint[] firsts = ranges.Select(range => range.First).ToArray();
        List<SpawnRange> single = ParticleMath.SplitSpawns(new uint[] { 5 }, 100);

        //Act / Assert
        total.Should().Be((uint)counts.Sum(c => c));
        for (uint order = 0; order < total; order++)
        {
            int plain = ranges.FindIndex(range => range.First <= order && order < range.First + range.Count);
            ParticleMath.FindEmitter(firsts, order).Should().Be(plain);
            (int emitter, uint within, uint count) = ParticleMath.SpawnSlot(ranges, order);
            emitter.Should().Be(ranges[plain].Emitter);
            (within < count && count == counts[emitter]).Should().BeTrue();
        }

        ParticleMath.FindEmitter(new uint[] { 0 }, 0).Should().Be(0);
        ParticleMath.FindEmitter(new uint[] { 0 }, 9).Should().Be(0);
        for (uint order = 0; order < 5; order++) ParticleMath.SpawnSlot(single, order).Should().Be((0, order, 5u));
    }

    [Fact]
    public void InstanceRecord_carries_the_velocity_in_the_pulse()
    {
        //Arrange
        ParticleSettings settings = new ParticleSettings();
        ParticleState particle = new ParticleState(new Vector4(1f, 2f, 3f, 0.5f), new Vector4(-1f, 4f, 0.25f, 2f));
        ParticleState dead = new ParticleState(new Vector4(1f, 2f, 3f, 2.5f), new Vector4(-1f, 4f, 0.25f, 2f));

        //Act
        GlowInstance record = ParticleMath.InstanceRecord(particle, settings);
        (float size, Vector3 color, float opacity) = ParticleMath.OverLife(settings, 0.25f);

        //Assert
        record.PositionSize.Should().Be(new Vector4(1f, 2f, 3f, size));
        record.Color.Should().Be(new Vector4(color, opacity));
        record.Pulse.Should().Be(new Vector4(1f, -1f, 4f, 0.25f));
        ParticleMath.InstanceRecord(dead, settings).Should().Be(default(GlowInstance));
        ParticleMath.InstanceRecord(default, settings).Should().Be(default(GlowInstance));
    }

    [Fact]
    public void StepSeconds_follows_the_clock_but_never_jumps_far()
    {
        //Act / Assert
        ParticleMath.StepSeconds(0.016, 0.1f).Should().Be(0.016f);
        ParticleMath.StepSeconds(0.0, 0.1f).Should().Be(0f);
        ParticleMath.StepSeconds(-1.0, 0.1f).Should().Be(0f);
        ParticleMath.StepSeconds(120.0, 0.1f).Should().Be(0.1f);
    }

    [Fact]
    public void OverLife_moves_from_birth_to_death_and_fades_out_at_the_end()
    {
        //Arrange
        ParticleSettings settings = new ParticleSettings { SizeAtBirth = 1f, SizeAtDeath = 3f, ColorAtBirth = new Vector3(1f, 0f, 0f), ColorAtDeath = new Vector3(0f, 0f, 1f), OpacityAtBirth = 1f, OpacityAtDeath = 1f, Intensity = 2f, FadeOut = 0.25f };

        //Act / Assert
        ParticleMath.OverLife(settings, 0f).Should().Be((1f, new Vector3(2f, 0f, 0f), 1f));
        ParticleMath.OverLife(settings, 0.5f).Should().Be((2f, new Vector3(1f, 0f, 1f), 1f));
        MathF.Abs(ParticleMath.OverLife(settings, 0.875f).Opacity - 0.5f).Should().BeLessThan(1e-5f);
        ParticleMath.OverLife(settings, 1f).Opacity.Should().Be(0f);
    }

    [Fact]
    public void Spawn_gives_the_same_particle_for_the_same_seed_and_deltas()
    {
        //Arrange
        ParticleSettings settings = new ParticleSettings { Acceleration = new Vector3(0f, -9.81f, 0f), Drag = 0.5f };
        ParticleState Make(uint seed, float dt) => ParticleMath.Spawn(seed, 17, 2, 4, dt, EmitterShape.Sphere(0.5f), Vector3.Zero, Vector3.UnitX, Vector3.UnitY, 0.3f, 1f, 2f, 1f, 3f, settings);

        //Act
        ParticleState particle = Make(11, 0.1f);

        //Assert
        Make(11, 1f / 60f).Should().Be(Make(11, 1f / 60f));
        Make(11, 1f / 60f).Should().NotBe(Make(12, 1f / 60f));
        MathF.Abs(particle.PositionAge.W - 0.0375f).Should().BeLessThan(1e-6f);
        particle.VelocityLife.W.Should().BeInRange(1f, 3f);
        Vector3.Distance(new Vector3(particle.PositionAge.X, particle.PositionAge.Y, particle.PositionAge.Z), new Vector3(0.625f, 0f, 0f)).Should().BeLessThan(0.5f + (2f * 0.0375f) + 1e-3f);
    }
}
