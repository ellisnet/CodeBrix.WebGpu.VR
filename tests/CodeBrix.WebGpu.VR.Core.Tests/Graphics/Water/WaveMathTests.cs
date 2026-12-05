using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using System.Runtime.InteropServices;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Water;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Water;

/// <summary>
/// The wave field's CPU arithmetic (ported from the WebPlatform graphics crate's water/tests.rs): the wave equation's step
/// against hand-computed cells, energy and damping, ring speed, walls, absorbing edges, wrapping, masks, the fixed-rate
/// clock and interpolation, the disturbances, the picture, the uniform block, rain and stirring with plain values.
/// </summary>
public class WaveMathTests
{
    /// <summary>Options of a small test grid.</summary>
    internal static WaveFieldOptions Options(int columns, int rows, float cell, float speed) =>
        new WaveFieldOptions { Columns = columns, Rows = rows, Size = new Vector2(columns * cell, rows * cell), WaveSpeed = speed, Damping = 1f };

    /// <summary>A grid run by the test itself (two states, the mask, the numbers).</summary>
    private sealed class Grid
    {
        public Grid(WaveFieldOptions options)
        {
            WaveMath.CheckOptions(options);
            Columns = options.Columns;
            Rows = options.Rows;
            C = WaveMath.Coefficients(options);
            Size = options.Size;
            Current = new float[Columns * Rows];
            Previous = new float[Columns * Rows];
        }

        public int Columns { get; }

        public int Rows { get; }

        public WaveCoefficients C { get; }

        public Vector2 Size { get; }

        public float[] Current { get; private set; }

        public float[] Previous { get; private set; }

        public float[] Mask { get; set; }

        public void Drop(Vector2 position, float radius, float depth) =>
            WaveMath.DisturbGrid(Current, Previous, Mask, Columns, Rows, C, Size, new[] { new Vector4(position.X, position.Y, radius, depth) }, Array.Empty<(Vector4, Vector4)>());

        /// <summary>A plane pulse moving toward +x at the wave speed.</summary>
        public void PlanePulse(float x0, float width, float amplitude, float speed)
        {
            for (int j = 0; j < Rows; j++)
            {
                for (int i = 0; i < Columns; i++)
                {
                    float x = (i + 0.5f) * C.Cell.X;
                    int index = (j * Columns) + i;
                    Current[index] = amplitude * MathF.Exp(-MathF.Pow((x - x0) / width, 2));
                    Previous[index] = amplitude * MathF.Exp(-MathF.Pow((x + (speed * C.Dt) - x0) / width, 2));
                }
            }
        }

        public void Run(int steps)
        {
            for (int step = 0; step < steps; step++)
            {
                WaveMath.StepGrid(Current, Previous, Mask, Columns, Rows, C);
                (Current, Previous) = (Previous, Current);
            }
        }

        public float At(int i, int j) => Current[(j * Columns) + i];

        /// <summary>The discrete energy the undamped leapfrog keeps.</summary>
        public double Energy()
        {
            double kinetic = 0;
            double potential = 0;
            for (int j = 0; j < Rows; j++)
            {
                for (int i = 0; i < Columns; i++)
                {
                    int k = (j * Columns) + i;
                    kinetic += Math.Pow(Current[k] - Previous[k], 2);
                    if (i + 1 < Columns) potential += C.Wx * (double)(Current[k + 1] - Current[k]) * (Previous[k + 1] - Previous[k]);
                    if (j + 1 < Rows) potential += C.Wy * (double)(Current[k + Columns] - Current[k]) * (Previous[k + Columns] - Previous[k]);
                }
            }

            return kinetic + potential;
        }
    }

    [Fact]
    public void StepCell_matches_hand_computed_cells()
    {
        //Arrange - 8 x 8, cell 0.5, speed 24, 120 steps/s: wx = wy = 0.16
        Grid g = new Grid(Options(8, 8, 0.5f, 24f));
        g.Current[(3 * 8) + 3] = 1f;
        g.Previous[(3 * 8) + 3] = 1f;
        WaveCoefficients c = g.C;

        //Act
        g.Run(1);

        //Assert
        c.Wx.Should().BeApproximately(0.16f, 1e-6f);
        c.Wy.Should().BeApproximately(0.16f, 1e-6f);
        c.Kept.Should().Be(1f);
        c.Level.Should().Be(1f);
        g.At(3, 3).Should().BeApproximately(0.36f, 1e-6f);
        foreach ((int i, int j) in new[] { (2, 3), (4, 3), (3, 2), (3, 4) }) g.At(i, j).Should().BeApproximately(0.16f, 1e-6f);
        g.At(2, 2).Should().Be(0f);
        WaveMath.StepCell(1f, 0.5f, 1f, 0f, 1f, 0.2f, 0f, 0f, c).Should().BeApproximately(2f - 0.5f + (0.16f * (1f + 0f - 2f)) + (0.16f * (1f + 0.2f - 2f)), 1e-6f);
        WaveMath.StepCell(1f, 1f, 1f, 1f, 1f, 1f, 1f, 0f, c).Should().Be(0f);
        WaveMath.StepCell(1f, 0.5f, 1f, 1f, 1f, 1f, 0.5f, 0f, c).Should().BeApproximately(1f + (0.5f * (1f - (0.5f * c.Shore))), 1e-6f);
        WaveMath.StepCell(1f, 0.5f, 1f, 1f, 1f, 1f, 0f, 0.25f, c).Should().BeApproximately(1f + (0.5f * 0.75f), 1e-6f);
    }

    [Fact]
    public void Neighbour_follows_the_edge_and_the_mask()
    {
        //Arrange
        float[] values = { 1f, 2f, 3f, 4f };
        float Value(int i) => values[i];
        float[] mask = { 0f, 1f, 0.5f, 0f };

        //Act and Assert - outside a Reflect grid the centre stands in, a wrapping grid uses the opposite edge
        WaveMath.Neighbour(Value, null, 2, 2, false, -1, 0, 9f).Should().Be(9f);
        WaveMath.Neighbour(Value, null, 2, 2, true, -1, 0, 9f).Should().Be(2f);
        WaveMath.Neighbour(Value, null, 2, 2, true, 0, 2, 9f).Should().Be(1f);
        WaveMath.Neighbour(Value, mask, 2, 2, false, 1, 0, 9f).Should().Be(9f);
        WaveMath.Neighbour(Value, mask, 2, 2, false, 0, 1, 9f).Should().Be(3f);
    }

    [Fact]
    public void CheckOptions_refuses_a_speed_too_fast_for_the_rate_and_names_the_rate()
    {
        //Arrange
        WaveFieldOptions defaults = new WaveFieldOptions();
        WaveCoefficients c = WaveMath.Coefficients(defaults);
        WaveFieldOptions fast = defaults.Clone();
        fast.WaveSpeed = 3f;
        WaveCore core = new WaveCore(defaults);

        //Act
        Action check = () => WaveMath.CheckOptions(fast);
        Action tooFast = () => core.SetWaveSpeed(3f);

        //Assert - wx + wy = 0.82 > 0.5: the lowest rate is 3 * sqrt(2 * 1310.72) = 153.6 -> 154
        (c.Wx + c.Wy).Should().BeApproximately(0.091f, 0.001f);
        WaveMath.CheckOptions(defaults);
        check.Should().Throw<ArgumentException>().WithMessage("*at least 154*").WithMessage("*at most 2.344*");
        tooFast.Should().Throw<ArgumentException>();
        core.Options.WaveSpeed.Should().Be(1f);
        core.SetWaveSpeed(2.3f);
        core.Options.WaveSpeed.Should().Be(2.3f);
        foreach (Action<WaveFieldOptions> bad in new Action<WaveFieldOptions>[] { o => o.Columns = 4, o => o.Damping = 1.5f, o => o.MaxStepsPerFrame = 0, o => o.Size = new Vector2(0f, 1f), o => o.StepsPerSecond = 5000f })
        {
            WaveFieldOptions options = defaults.Clone();
            bad(options);
            Action refused = () => WaveMath.CheckOptions(options);
            refused.Should().Throw<ArgumentException>();
        }
    }

    [Fact]
    public void undamped_energy_is_kept_over_two_thousand_steps()
    {
        //Arrange
        Grid g = new Grid(Options(48, 48, 0.1f, 5f));
        g.Drop(new Vector2(2f, 2.6f), 0.3f, 0.1f);
        double start = g.Energy();
        double worst = 0;

        //Act
        for (int round = 0; round < 20; round++)
        {
            g.Run(100);
            worst = Math.Max(worst, Math.Abs((g.Energy() / start) - 1));
        }

        //Assert
        start.Should().BeGreaterThan(0);
        worst.Should().BeLessThan(0.01);
    }

    [Fact]
    public void damping_leaves_the_stated_fraction_of_a_wave_after_each_second()
    {
        //Arrange
        WaveFieldOptions undamped = Options(64, 64, 0.1f, 1f);
        WaveFieldOptions damped = undamped.Clone();
        damped.Damping = 0.6f;
        Grid a = new Grid(undamped);
        Grid b = new Grid(damped);
        a.Drop(new Vector2(3.2f, 3.2f), 0.3f, 0.1f);
        b.Drop(new Vector2(3.2f, 3.2f), 0.3f, 0.1f);

        //Act and Assert - the wave's height from its energy
        for (int second = 1; second <= 3; second++)
        {
            a.Run(120);
            b.Run(120);
            double ratio = Math.Sqrt(b.Energy() / a.Energy());
            double expected = Math.Pow(0.6, second);
            Math.Abs((ratio / expected) - 1).Should().BeLessThan(0.02);
        }
    }

    [Fact]
    public void a_central_drop_makes_a_ring_at_the_wave_speed()
    {
        //Arrange
        Grid g = new Grid(Options(128, 128, 0.1f, 1f));
        g.Drop(new Vector2(6.45f, 6.45f), 0.2f, 0.1f);
        float elapsed = 0f;

        //Act and Assert - the leading trough of the ring along the row through the centre
        foreach (float t in new[] { 1f, 2f, 3f, 4f })
        {
            g.Run((int)((t - elapsed) * 120f));
            elapsed = t;
            int ring = Enumerable.Range(64 + 3, 128 - 67).OrderBy(i => g.At(i, 64)).ThenBy(i => i).First();
            float radius = ((ring + 0.5f) * 0.1f) - 6.45f;
            MathF.Abs(radius - t).Should().BeLessThanOrEqualTo(0.2f);
        }
    }

    [Fact]
    public void a_reflect_wall_sends_a_pulse_back_with_the_same_sign()
    {
        //Arrange
        Grid g = new Grid(Options(128, 8, 0.1f, 4f));
        g.PlanePulse(3.2f, 0.3f, 1f, 4f);

        //Act - to the wall at 12.8 and back to 3.2: 19.2 units at 4 per second = 4.8 s
        g.Run(576);
        int peak = Enumerable.Range(0, 128).OrderByDescending(i => MathF.Abs(g.At(i, 4))).First();
        float x = (peak + 0.5f) * 0.1f;

        //Assert
        MathF.Abs(x - 3.2f).Should().BeLessThan(0.3f);
        g.At(peak, 4).Should().BeGreaterThan(0.5f);
    }

    [Fact]
    public void an_absorbing_edge_returns_less_than_five_per_cent()
    {
        //Arrange
        WaveFieldOptions reflect = Options(128, 128, 0.1f, 2f);
        WaveFieldOptions absorb = reflect.Clone();
        absorb.Edge = WaveEdge.Absorb();
        Grid a = new Grid(reflect);
        Grid b = new Grid(absorb);
        a.Drop(new Vector2(6.4f, 6.4f), 0.25f, 0.1f);
        b.Drop(new Vector2(6.4f, 6.4f), 0.25f, 0.1f);
        double start = b.Energy();

        //Act - out to the edges and back past the centre
        a.Run(768);
        b.Run(768);

        //Assert
        Math.Abs((a.Energy() / start) - 1).Should().BeLessThan(0.01);
        (b.Energy() / start).Should().BeLessThan(0.05);
    }

    [Fact]
    public void a_wrapping_field_lets_a_pulse_leave_right_and_enter_left()
    {
        //Arrange
        WaveFieldOptions options = Options(128, 8, 0.1f, 4f);
        options.Edge = WaveEdge.Wrap;
        Grid g = new Grid(options);
        g.PlanePulse(10f, 0.3f, 1f, 4f);

        //Act
        g.Run(120);
        int peak = Enumerable.Range(0, 128).OrderByDescending(i => MathF.Abs(g.At(i, 4))).First();
        float x = (peak + 0.5f) * 0.1f;

        //Assert
        MathF.Abs(x - 1.2f).Should().BeLessThan(0.3f);
        g.At(peak, 4).Should().BeGreaterThan(0.8f);
    }

    [Fact]
    public void a_solid_disc_reflects_a_pulse_and_stays_dry()
    {
        //Arrange
        WaveFieldOptions options = Options(128, 128, 0.1f, 2f);
        WaveMask mask = WaveMask.FromFunction(128, 128, (u, v) => Vector2.Distance(new Vector2(u, v), new Vector2(0.5f)) < 1f / 12.8f ? 1f : 0f);
        Grid open = new Grid(options);
        Grid walled = new Grid(options) { Mask = mask.Cells.ToArray() };
        open.PlanePulse(2f, 0.3f, 1f, 2f);
        walled.PlanePulse(2f, 0.3f, 1f, 2f);
        bool dry = true;

        //Act
        for (int step = 0; step < 384; step++)
        {
            open.Run(1);
            walled.Run(1);
            for (int index = 0; index < walled.Current.Length; index++)
            {
                if (walled.Mask[index] >= 1f && MathF.Abs(walled.Current[index]) >= 1e-6f) dry = false;
            }
        }

        float InFront(Grid g) => Enumerable.Range(30, 22).Max(i => MathF.Abs(g.At(i, 64)));

        //Assert
        dry.Should().BeTrue();
        MathF.Abs(walled.At(84, 64)).Should().BeLessThan(0.5f * MathF.Abs(open.At(84, 64)));
        InFront(walled).Should().BeGreaterThan(0.1f);
        InFront(walled).Should().BeGreaterThan(3f * InFront(open));
    }

    [Fact]
    public void shallows_damp_waves()
    {
        //Arrange
        WaveFieldOptions options = Options(64, 64, 0.1f, 2f);
        WaveMask mask = WaveMask.FromFunction(64, 64, (u, _) => Math.Clamp((u - 0.75f) * 8f, 0f, 0.98f));
        Grid open = new Grid(options);
        Grid shore = new Grid(options) { Mask = mask.Cells.ToArray() };
        open.Drop(new Vector2(2f, 3.2f), 0.25f, 0.1f);
        shore.Drop(new Vector2(2f, 3.2f), 0.25f, 0.1f);

        //Act
        open.Run(1200);
        shore.Run(1200);

        //Assert
        shore.Energy().Should().BeLessThan(0.5 * open.Energy());
    }

    [Fact]
    public void StepCount_counts_steps_by_clock_time()
    {
        //Arrange
        WaveCore core = new WaveCore(new WaveFieldOptions());

        //Act
        (int twoSecondSteps, double twoSecondRest) = WaveMath.StepCount(2.0, 120f, 8);
        (int oneStep, double oneRest) = WaveMath.StepCount(0.0125, 120f, 8);
        WaveUpdatePlan none = core.Plan(0.0);
        int lastAfterNone = core.LastStepCount;
        WaveUpdatePlan first = core.Plan(1.0 / 240.0);
        WaveUpdatePlan second = core.Plan(1.0 / 240.0);
        WaveUpdatePlan capped = core.Plan(5.0);

        //Assert - delta 0 plans nothing; slow motion steps every other frame with a fraction
        WaveMath.StepCount(0.0, 120f, 8).Steps.Should().Be(0);
        WaveMath.StepCount(1.0 / 60.0, 120f, 8).Steps.Should().Be(2);
        WaveMath.StepCount(2.0 / 60.0, 120f, 8).Steps.Should().Be(4);
        twoSecondSteps.Should().Be(8);
        twoSecondRest.Should().BeLessThan(1.0 / 120.0);
        oneStep.Should().Be(1);
        oneRest.Should().BeApproximately(0.0125 - (1.0 / 120.0), 1e-12);
        none.Should().BeNull();
        lastAfterNone.Should().Be(0);
        first.Steps.Should().Be(0);
        second.Steps.Should().Be(1);
        first.Fraction.Should().BeApproximately(0.5f, 1e-4f);
        second.Fraction.Should().BeLessThan(1e-4f);
        capped.Steps.Should().Be(8);
        core.SimulatedTime.Should().BeApproximately(9.0 / 120.0, 1e-9);
        core.StepsTaken.Should().Be(9);
    }

    [Fact]
    public void every_frame_rate_gives_the_same_field_over_the_same_clock_time()
    {
        //Arrange
        WaveFieldOptions options = Options(48, 48, 0.1f, 1f);
        options.Damping = 0.6f;
        (long Steps, float[] Heights) Run(double rate)
        {
            CpuWaveField field = new CpuWaveField(options);
            field.Drop(new WaveDrop(new Vector2(2.4f, 2.4f), 0.3f, 0.1f));
            for (int frame = 0; frame < (int)rate; frame++) field.Update(1.0 / rate);
            return (field.StepsTaken, field.Heights.ToArray());
        }

        //Act
        (long s60, float[] h60) = Run(60.0);

        //Assert
        s60.Should().Be(120);
        foreach (double rate in new[] { 30.0, 75.0, 144.0 })
        {
            (long steps, float[] heights) = Run(rate);
            steps.Should().Be(s60);
            heights.Should().Equal(h60);
        }
    }

    [Fact]
    public void the_picture_is_interpolated_between_the_last_two_steps()
    {
        //Arrange
        WaveFieldOptions options = Options(16, 16, 0.1f, 1f);
        WaveCoefficients c = WaveMath.Coefficients(options);
        float[] current = Enumerable.Range(0, 256).Select(i => (float)i).ToArray();
        float[] previous = Enumerable.Range(0, 256).Select(i => 2f * i).ToArray();
        Vector4[] output = new Vector4[256];
        CpuWaveField field = new CpuWaveField(options);
        field.Drop(new WaveDrop(new Vector2(0.8f, 0.8f), 0.2f, 0.1f));

        //Act
        WaveMath.PublishGrid(current, previous, null, 16, 16, c, 0.25f, output);
        field.Update(1.0 / 60.0);
        float last = field.Surface[(8 * 16) + 9].X;
        List<float> slowMotion = new List<float>();
        for (int frame = 0; frame < 8; frame++)
        {
            field.Update(0.25 / 60.0);
            slowMotion.Add(field.Surface[(8 * 16) + 9].X);
        }

        //Assert - slow motion (a quarter of the speed at 60 Hz): the picture still changes every frame
        for (int i = 0; i < 256; i++) output[i].X.Should().BeApproximately(1.75f * i, 1e-4f);
        foreach (float now in slowMotion)
        {
            now.Should().NotBe(last);
            last = now;
        }
    }

    [Fact]
    public void a_drop_presses_its_volume()
    {
        //Arrange
        Grid g = new Grid(Options(64, 64, 0.05f, 1f));

        //Act
        g.Drop(new Vector2(1.6f, 1.6f), 0.3f, 0.02f);
        float volume = g.Current.Sum() * 0.05f * 0.05f;

        //Assert
        ((volume / (-0.02f * MathF.PI * 0.09f)) - 1f).Should().BeInRange(-0.01f, 0.01f);
        g.Current.Should().Equal(g.Previous);
    }

    [Fact]
    public void PathProfile_presses_a_wake_whatever_the_frame_rate()
    {
        //Arrange - a long path presses 1 along its middle; consecutive stretches add up to the whole
        Vector2 a = Vector2.Zero;
        Vector2 b = new Vector2(0.4f, 0f);
        Vector2 c = new Vector2(1f, 0f);
        WaveFieldOptions options = Options(64, 32, 0.05f, 1f);
        WaveCore still = new WaveCore(options);
        still.SetWake(0, new WaveWake { Position = new Vector2(1f, 0.8f), Radius = 0.1f });
        float[] Press(int pieces)
        {
            WaveCore core = new WaveCore(options);
            Grid g = new Grid(options);
            for (int k = 0; k <= pieces; k++)
            {
                float x = 1f + (k / (float)pieces);
                core.SetWake(0, new WaveWake { Position = new Vector2(x, 0.8f), Radius = 0.1f, Strength = 0.05f });
                WaveUpdatePlan plan = core.Plan(1.0 / 60.0);
                WaveMath.DisturbGrid(g.Current, g.Previous, null, 64, 32, g.C, g.Size, plan.Drops, plan.Wakes);
            }

            return g.Current;
        }

        //Act
        float[] once = Press(1);
        float[] tenfold = Press(10);
        int middle = (15 * 64) + 29; // x = 1.475, y = 0.775

        //Assert
        WaveMath.PathProfile(new Vector2(0.5f, 0f), a, c, 0.05f).Should().BeApproximately(1f, 1e-5f);
        foreach (Vector2 p in new[] { new Vector2(0.3f, 0.02f), new Vector2(0.4f, 0f), new Vector2(0.9f, -0.05f) })
        {
            float whole = WaveMath.PathProfile(p, a, c, 0.15f);
            (WaveMath.PathProfile(p, a, b, 0.15f) + WaveMath.PathProfile(p, b, c, 0.15f)).Should().BeApproximately(whole, 1e-5f);
        }

        WaveMath.PathProfile(new Vector2(0.1f, 0f), a, a, 0.15f).Should().Be(0f);
        still.Plan(1.0 / 60.0).IsCalm.Should().BeTrue();
        once[middle].Should().BeApproximately(-0.05f * MathF.Exp(-MathF.Pow(0.025f / 0.1f, 2)), 1e-3f);
        for (int i = 0; i < once.Length; i++) once[i].Should().BeApproximately(tenfold[i], 1e-5f);
    }

    [Fact]
    public void a_bobbing_wake_rocks_the_water_under_it()
    {
        //Arrange
        WaveCore core = new WaveCore(Options(32, 32, 0.1f, 1f));
        core.SetWake(1, new WaveWake { Position = new Vector2(1.6f), Bob = 0.02f, BobRate = 1f });
        Action badSlot = () => core.SetWake(8, null);

        //Act - 8 steps of 1/120 s: the bob rose, so the water under it rises
        WaveUpdatePlan plan = core.Plan(0.25);

        //Assert
        plan.Wakes.Should().HaveCount(1);
        plan.Wakes[0].Look.Z.Should().BeApproximately(-(0.02f * MathF.Sin(MathF.Tau * 8f / 120f)), 1e-6f);
        badSlot.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void drops_wait_beyond_the_per_update_limit_and_the_queue_is_capped()
    {
        //Arrange
        WaveCore core = new WaveCore(new WaveFieldOptions());
        for (int i = 0; i < 100; i++) core.Drop(WaveDrop.At(new Vector2(i * 0.01f)));

        //Act
        int first = core.Plan(1.0 / 60.0).Drops.Count;
        int second = core.Plan(1.0 / 60.0).Drops.Count;
        int third = core.Plan(1.0 / 60.0).Drops.Count;
        core.Drop(new WaveDrop());
        int notStepping = core.Plan(1.0 / 1000.0).Drops.Count;
        int stepping = core.Plan(1.0 / 60.0).Drops.Count;

        //Assert - a non-stepping update keeps them waiting
        first.Should().Be(32);
        second.Should().Be(32);
        third.Should().Be(0);
        notStepping.Should().Be(0);
        stepping.Should().Be(1);
    }

    [Fact]
    public void PublishGrid_has_the_slopes_of_a_plane_and_the_laplacian_of_a_bowl()
    {
        //Arrange
        WaveCoefficients c = WaveMath.Coefficients(Options(16, 16, 0.25f, 1f));
        float Centre(int i) => (i + 0.5f) * 0.25f;
        float[] plane = Enumerable.Range(0, 256).Select(k => (0.3f * Centre(k % 16)) - (0.7f * Centre(k / 16))).ToArray();
        float[] bowl = Enumerable.Range(0, 256).Select(k => (Centre(k % 16) * Centre(k % 16)) + (Centre(k / 16) * Centre(k / 16))).ToArray();
        float[] mask = new float[256];
        mask[3] = 1f;
        Vector4[] planeOut = new Vector4[256];
        Vector4[] bowlOut = new Vector4[256];
        Vector4[] maskedOut = new Vector4[256];

        //Act
        WaveMath.PublishGrid(plane, plane, null, 16, 16, c, 0f, planeOut);
        WaveMath.PublishGrid(bowl, bowl, null, 16, 16, c, 1f, bowlOut);
        WaveMath.PublishGrid(bowl, bowl, mask, 16, 16, c, 1f, maskedOut);

        //Assert
        Vector4 t = planeOut[(5 * 16) + 7];
        t.Y.Should().BeApproximately(0.3f, 1e-4f);
        t.Z.Should().BeApproximately(-0.7f, 1e-4f);
        MathF.Abs(t.W).Should().BeLessThan(1e-3f);
        bowlOut[(8 * 16) + 4].W.Should().BeApproximately(4f, 1e-3f);
        maskedOut[3].Should().Be(Vector4.Zero);
    }

    [Fact]
    public void HalfToSingle_decodes_halves_read_back_from_the_gpu()
    {
        //Arrange
        CpuWaveField field = new CpuWaveField(Options(8, 8, 0.1f, 1f));

        //Act
        Action wrongSize = () => field.HeightDifference(new byte[8]);

        //Assert
        WaveMath.HalfToSingle(0x3C00).Should().Be(1f);
        WaveMath.HalfToSingle(0xC000).Should().Be(-2f);
        WaveMath.HalfToSingle(0x0001).Should().Be(MathF.Pow(2f, -24f));
        field.HeightDifference(new byte[8 * 64]).Should().Be(0f);
        wrongSize.Should().Throw<ArgumentException>();
    }

    [Fact]
    public void rain_is_the_same_for_a_seed()
    {
        //Arrange
        WaveRain rain = new WaveRain { Rate = 20f };
        Vector2 size = new Vector2(10f);
        List<WaveDrop> Run(WaveRain r)
        {
            RainState state = new RainState();
            List<WaveDrop> drops = new List<WaveDrop>();
            for (int frame = 0; frame < 600; frame++) drops.AddRange(state.Take(r, 1.0 / 60.0, size));
            return drops;
        }

        //Act
        List<WaveDrop> a = Run(rain);
        List<WaveDrop> b = Run(rain);
        List<WaveDrop> other = Run(rain with { Seed = 2 });
        WaveDrop inArea = WaveRainMath.RainDrop(rain with { Area = (new Vector2(2f, 3f), new Vector2(4f, 5f)) }, 17, size);

        //Assert
        a.Should().Equal(b);
        Math.Abs(a.Count - 200).Should().BeLessThanOrEqualTo(1);
        a.SequenceEqual(other).Should().BeFalse();
        foreach (WaveDrop d in a)
        {
            d.Position.X.Should().BeInRange(0f, 10f);
            d.Position.Y.Should().BeInRange(0f, 10f);
            d.Radius.Should().BeInRange(0.04f, 0.08f);
            d.Depth.Should().BeInRange(0.01f, 0.03f);
        }

        inArea.Position.X.Should().BeInRange(2f, 4f);
        inArea.Position.Y.Should().BeInRange(3f, 5f);
        new RainState().Take(rain, 60.0, size).Count.Should().BeLessThanOrEqualTo(20);
    }

    [Fact]
    public void rain_on_the_core_starts_over_after_a_reset()
    {
        //Arrange
        WaveCore core = new WaveCore(new WaveFieldOptions());
        core.SetRain(new WaveRain { Rate = 60f });
        List<Vector4> Ten()
        {
            List<Vector4> drops = new List<Vector4>();
            for (int frame = 0; frame < 10; frame++) drops.AddRange(core.Plan(1.0 / 60.0).Drops);
            return drops;
        }

        //Act
        List<Vector4> first = Ten();
        core.Reset();
        List<Vector4> again = Ten();

        //Assert
        first.Should().Equal(again);
        first.Should().HaveCount(10);
    }

    [Fact]
    public void stirring_with_plain_values_drops_and_drags_a_wake()
    {
        //Arrange - 100 pixels per field unit; nothing beyond x = 1000
        WaveCore core = new WaveCore(new WaveFieldOptions());
        WaveStir stir = new WaveStir();
        Vector2? ToField(float x) => x <= 1000f ? new Vector2(x / 100f, 5f) : null;

        //Act
        WaveUpdatePlan beforePress = core.Plan(1.0 / 60.0);
        core.StirPress(2, ToField(100f), stir);
        core.StirPress(3, ToField(300f), stir); // a second pointer: ignored
        core.StirMove(3, ToField(600f), stir); // its moves too
        core.StirMove(2, ToField(200f), stir);
        WaveUpdatePlan dragged = core.Plan(1.0 / 60.0);
        core.StirMove(2, ToField(2000f), stir); // off the water: the wake stops
        core.StirMove(2, ToField(500f), stir); // back on: it starts where the pointer is
        WaveUpdatePlan backOn = core.Plan(1.0 / 60.0);
        core.StirRelease(3); // not the stirring pointer: ignored
        int? stillStirring = core.StirringPointer;
        core.StirRelease(2);
        core.StirMove(2, ToField(800f), stir);
        WaveUpdatePlan released = core.Plan(1.0 / 60.0);

        //Assert
        beforePress.IsCalm.Should().BeTrue();
        dragged.Drops.Should().Equal(new Vector4(1f, 5f, 0.1f, 0.04f));
        dragged.Wakes.Should().HaveCount(1);
        dragged.Wakes[0].Ends.Should().Be(new Vector4(1f, 5f, 2f, 5f));
        dragged.Wakes[0].Look.Y.Should().Be(0.08f);
        backOn.IsCalm.Should().BeTrue();
        stillStirring.Should().Be(2);
        core.StirringPointer.Should().BeNull();
        released.IsCalm.Should().BeTrue();
    }
}
