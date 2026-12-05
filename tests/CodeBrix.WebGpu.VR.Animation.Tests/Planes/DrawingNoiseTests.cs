using System;
using CodeBrix.WebGpu.VR.Animation.Planes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Planes;

public class DrawingNoiseTests
{
    [Fact]
    public void Gradient_noise_is_zero_at_lattice_points()
    {
        //Arrange + Act + Assert
        for (int y = -3; y <= 3; y++)
        {
            for (int x = -3; x <= 3; x++)
            {
                DrawingNoise.Gradient(x, y, 11).Should().Be(0);
                DrawingNoise.Gradient(x, y, 2.0, 11).Should().Be(0);
            }
        }
    }

    [Fact]
    public void Value_noise_at_a_lattice_point_is_the_hashed_lattice_value()
    {
        //Arrange - h = Mix(Mix(Mix(seed) + ix) + iy), value = (h >> 11) * 2^-53 * 2 - 1
        ulong h = DrawingRandom.Mix(DrawingRandom.Mix(DrawingRandom.Mix(5UL) + 3UL) + unchecked((ulong)-2L));
        double expected = ((h >> 11) * (1.0 / 9007199254740992.0) * 2.0) - 1.0;

        //Act
        double value = DrawingNoise.Value(3, -2, 5);

        //Assert
        value.Should().Be(expected);
    }

    [Theory]
    [InlineData(DrawingNoiseKind.Value)]
    [InlineData(DrawingNoiseKind.Gradient)]
    public void Noise_stays_within_minus_one_to_one(DrawingNoiseKind kind)
    {
        //Arrange
        var random = new DrawingRandom(4);
        double low = 0, high = 0;

        //Act
        for (int i = 0; i < 20000; i++)
        {
            double x = random.Uniform(-50, 50), y = random.Uniform(-50, 50), z = random.Uniform(-50, 50);
            double a = DrawingNoise.Sample(kind, x, y, 9);
            double b = DrawingNoise.Sample(kind, x, y, z, 9);
            double c = DrawingNoise.Fractal(kind, x, y, z, 9, 5);
            low = Math.Min(low, Math.Min(a, Math.Min(b, c)));
            high = Math.Max(high, Math.Max(a, Math.Max(b, c)));
        }

        //Assert - bounded, and actually uses a good part of the range
        low.Should().BeGreaterThanOrEqualTo(-1);
        high.Should().BeLessThanOrEqualTo(1);
        low.Should().BeLessThan(-0.4);
        high.Should().BeGreaterThan(0.4);
    }

    [Theory]
    [InlineData(DrawingNoiseKind.Value)]
    [InlineData(DrawingNoiseKind.Gradient)]
    public void Noise_is_continuous(DrawingNoiseKind kind)
    {
        //Arrange
        var random = new DrawingRandom(6);

        //Act + Assert - a tiny step never makes a jump
        for (int i = 0; i < 2000; i++)
        {
            double x = random.Uniform(-20, 20), y = random.Uniform(-20, 20), t = random.Uniform(0, 10);
            double here = DrawingNoise.Sample(kind, x, y, t, 1);
            double near = DrawingNoise.Sample(kind, x + 1e-4, y - 1e-4, t + 1e-4, 1);
            Math.Abs(here - near).Should().BeLessThan(0.01);
        }
    }

    [Fact]
    public void Noise_is_deterministic_and_seed_dependent()
    {
        //Arrange + Act
        double a = DrawingNoise.Gradient(1.25, 7.5, 0.5, 100);
        double b = DrawingNoise.Gradient(1.25, 7.5, 0.5, 100);
        double c = DrawingNoise.Gradient(1.25, 7.5, 0.5, 101);

        //Assert
        a.Should().Be(b);
        a.Should().NotBe(c);
    }

    [Fact]
    public void Fractal_with_one_octave_equals_plain_noise()
    {
        //Arrange + Act + Assert
        DrawingNoise.Fractal(DrawingNoiseKind.Gradient, 3.3, 4.4, 8, octaves: 1)
            .Should().Be(DrawingNoise.Gradient(3.3, 4.4, 8));
        DrawingNoise.Fractal(DrawingNoiseKind.Value, 3.3, 4.4, 1.1, 8, octaves: 1)
            .Should().Be(DrawingNoise.Value(3.3, 4.4, 1.1, 8));
    }

    [Fact]
    public void Fractal_sums_octaves_with_documented_weights()
    {
        //Arrange
        const double x = 0.37, y = 1.91;
        double expected = (DrawingNoise.Value(x, y, 20) + (0.5 * DrawingNoise.Value(x * 2, y * 2, 21))) / 1.5;

        //Act
        double value = DrawingNoise.Fractal(DrawingNoiseKind.Value, x, y, 20, octaves: 2);

        //Assert
        value.Should().Be(expected);
    }

    [Fact]
    public void Fractal_rejects_bad_octave_counts()
    {
        //Arrange
        Action none = () => DrawingNoise.Fractal(DrawingNoiseKind.Value, 0, 0, 1, octaves: 0);
        Action many = () => DrawingNoise.Fractal(DrawingNoiseKind.Value, 0, 0, 1, octaves: 31);

        //Act + Assert
        none.Should().Throw<ArgumentOutOfRangeException>();
        many.Should().Throw<ArgumentOutOfRangeException>();
    }

    //---- the caustics kind (ported from the reference crate's planes/drawing_caustics.rs tests) ----

    [Fact]
    public void Caustics_stays_in_range_and_reaches_both_ends()
    {
        //Arrange
        double low = double.MaxValue, high = double.MinValue;

        //Act
        for (int j = 0; j < 200; j++)
        {
            for (int i = 0; i < 200; i++)
            {
                double v = DrawingNoise.Caustics(i * 0.037, j * 0.041, 0.7, 5);
                low = Math.Min(low, v);
                high = Math.Max(high, v);
            }
        }

        //Assert
        low.Should().BeGreaterThanOrEqualTo(-1.0);
        high.Should().BeLessThanOrEqualTo(1.0);
        low.Should().Be(-1.0);
        high.Should().BeGreaterThan(0.95);
    }

    [Fact]
    public void Caustics_has_no_seams_across_cell_borders()
    {
        //Arrange - the steepest possible slope bounds the change between samples 0.002 apart
        double step = 0.002;
        double bound = 4.0 * 1.5 / 0.22 * 2.0 * (1.0 + (0.3 * 1.4)) * step * 1.05;
        int crossings = 0;

        //Act + Assert
        for (int j = 0; j < 60; j++)
        {
            double y = j * 0.113;
            double previous = DrawingNoise.Caustics(0.0, y, 0.4, 3);
            for (int i = 1; i < 2500; i++)
            {
                double x = i * step;
                double v = DrawingNoise.Caustics(x, y, 0.4, 3);
                double warp = 0.3 * Math.Sin((0.73 * y) + (0.61 * 0.4));
                if (Math.Floor(x - step + warp) != Math.Floor(x + warp)) { crossings++; }
                Math.Abs(v - previous).Should().BeLessThanOrEqualTo(bound);
                previous = v;
            }
        }
        crossings.Should().BeGreaterThan(100);
    }

    [Fact]
    public void Caustics_changes_a_little_for_a_small_step_in_z_and_a_lot_for_a_large_one()
    {
        //Arrange
        double small = 0.0, large = 0.0;

        //Act
        for (int j = 0; j < 80; j++)
        {
            for (int i = 0; i < 80; i++)
            {
                double x = i * 0.05, y = j * 0.05;
                double v = DrawingNoise.Caustics(x, y, 2.0, 9);
                small = Math.Max(small, Math.Abs(DrawingNoise.Caustics(x, y, 2.001, 9) - v));
                large += Math.Abs(DrawingNoise.Caustics(x, y, 4.0, 9) - v);
            }
        }

        //Assert
        small.Should().BeLessThan(0.05);
        (large / 6400.0).Should().BeGreaterThan(0.1);
    }

    [Fact]
    public void Caustics_differs_by_seed_and_repeats_for_the_same_inputs()
    {
        //Arrange
        int differ = 0;

        //Act
        for (int i = 0; i < 400; i++)
        {
            double x = i * 0.173, y = i * 0.091;
            double a = DrawingNoise.Caustics(x, y, 1.5, 1);
            BitConverter.DoubleToInt64Bits(DrawingNoise.Caustics(x, y, 1.5, 1)).Should().Be(BitConverter.DoubleToInt64Bits(a));
            if (Math.Abs(a - DrawingNoise.Caustics(x, y, 1.5, 2)) > 0.01) { differ++; }
        }

        //Assert
        differ.Should().BeGreaterThan(150);
    }

    [Fact]
    public void Caustics_seed_is_the_low_32_bits()
    {
        DrawingNoise.Caustics(1.3, 2.7, 0.5, 7).Should().Be(DrawingNoise.Caustics(1.3, 2.7, 0.5, 7 + (5L << 32)));
        DrawingNoise.Caustics(1.3, 2.7, 0.5, -1).Should().Be(ShaderNoise.Caustics(UInt32.MaxValue, 1.3f, 2.7f, 0.5f));
    }

    [Fact]
    public void Caustics_kind_samples_and_fractal_sums_follow_the_planes_rules()
    {
        //Arrange
        long[] seeds = { 7, -3, (1L << 33) + 5, Int64.MinValue + 1 };

        //Act + Assert
        foreach (long seed in seeds)
        {
            for (int i = 0; i < 300; i++)
            {
                double x = (i * 0.137) - 9.0, y = (i * 0.071) + 2.0, z = i * 0.01;
                DrawingNoise.Sample(DrawingNoiseKind.Caustics, x, y, seed).Should().Be(DrawingNoise.Caustics(x, y, 0.0, seed));
                DrawingNoise.Sample(DrawingNoiseKind.Caustics, x, y, z, seed).Should().Be(DrawingNoise.Caustics(x, y, z, seed));
                double expected = ((1.0 * DrawingNoise.Caustics(x, y, z, seed)) + (0.6 * DrawingNoise.Caustics(x * 1.7, y * 1.7, z * 1.7, unchecked(seed + 1)))) / 1.6;
                DrawingNoise.Fractal(DrawingNoiseKind.Caustics, x, y, z, seed, 2, 1.7, 0.6).Should().Be(Math.Clamp(expected, -1.0, 1.0));
                //The shader's octave loop (single precision) agrees within float rounding
                float shader = ShaderNoise.Value(DrawingNoiseKind.Caustics, unchecked((uint)seed), (float)x, (float)y, 1f, true, (float)z, 2, 1.7f, 0.6f, 0f, 0f);
                Math.Abs(DrawingNoise.Fractal(DrawingNoiseKind.Caustics, x, y, z, seed, 2, 1.7, 0.6) - shader).Should().BeLessThan(1e-3);
            }
        }
    }

    [Fact]
    public void Value_and_gradient_kinds_are_unchanged_by_the_caustics_kind()
    {
        //A pinned value of each original kind (computed before the caustics kind existed)
        DrawingNoise.Sample(DrawingNoiseKind.Value, 1.25, 2.5, 3).Should().Be(DrawingNoise.Value(1.25, 2.5, 3));
        DrawingNoise.Sample(DrawingNoiseKind.Gradient, 1.25, 2.5, 0.75, 3).Should().Be(DrawingNoise.Gradient(1.25, 2.5, 0.75, 3));
    }
}
