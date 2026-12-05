using System;
using CodeBrix.WebGpu.VR.Animation.Planes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Planes;

/// <summary>
/// The reference renderer's on-screen noise transcribed from its shader: the 32-bit hash, the
/// caustics cell points and nearest-two search (ported from the reference crate's caustics tests),
/// and the fractal octave loop.
/// </summary>
public class ShaderNoiseTests
{
    [Fact]
    public void Hash_is_the_shader_hash()
        => ShaderNoise.Hash(0, 0, 0, 0).Should().Be(3_680_091_388u);

    [Fact]
    public void Hash_differs_by_seed_and_by_each_coordinate()
    {
        //Arrange
        uint h = ShaderNoise.Hash(5, 1, 2, 3);

        //Assert
        ShaderNoise.Hash(6, 1, 2, 3).Should().NotBe(h);
        ShaderNoise.Hash(5, 2, 2, 3).Should().NotBe(h);
        ShaderNoise.Hash(5, 1, 3, 3).Should().NotBe(h);
        ShaderNoise.Hash(5, 1, 2, 4).Should().NotBe(h);
        ShaderNoise.Hash(5, 1, 2, 3).Should().Be(h);
    }

    [Fact]
    public void CellPoint_follows_the_hash_and_stays_inside_its_cell()
    {
        //Arrange
        uint h = ShaderNoise.Hash(0, 0, 0, 0);
        float restX = 0.35f + (0.3f * (h & 255u) / 255f);
        float restY = 0.35f + (0.3f * ((h >> 8) & 255u) / 255f);
        float start = ((h >> 16) & 1023u) / 1024f * MathF.Tau;

        //Act
        ShaderNoise.CellPoint(0, 0, 0, 0f, out float x, out float y);

        //Assert
        x.Should().Be(restX + (0.15f * MathF.Cos(start)));
        y.Should().Be(restY + (0.15f * MathF.Sin(start)));
        for (int cell = 0; cell < 2000; cell++)
        {
            foreach (float z in new[] { 0f, 1.7f, 40f })
            {
                ShaderNoise.CellPoint(77, cell, -cell * 3, z, out float px, out float py);
                px.Should().BeInRange(0.2f - 1e-6f, 0.8f + 1e-6f);
                py.Should().BeInRange(0.2f - 1e-6f, 0.8f + 1e-6f);
            }
        }
    }

    [Fact]
    public void NearestTwo_three_by_three_cells_find_the_same_two_points_as_five_by_five()
    {
        for (int j = 0; j < 150; j++)
        {
            for (int i = 0; i < 150; i++)
            {
                float x = (i * 0.071f) - 3f, y = (j * 0.067f) - 2f, z = (i + j) * 0.013f;
                ShaderNoise.NearestTwo(11, x, y, z, 1, out float a1, out float a2);
                ShaderNoise.NearestTwo(11, x, y, z, 2, out float b1, out float b2);
                a1.Should().Be(b1);
                a2.Should().Be(b2);
            }
        }
    }

    [Theory]
    [InlineData(DrawingNoiseKind.Value)]
    [InlineData(DrawingNoiseKind.Gradient)]
    [InlineData(DrawingNoiseKind.Caustics)]
    public void Value_stays_in_range_and_reaches_both_signs(DrawingNoiseKind kind)
    {
        //Arrange
        float low = 1f, high = -1f;

        //Act
        for (int j = 0; j < 80; j++)
        {
            for (int i = 0; i < 80; i++)
            {
                float v = ShaderNoise.Value(kind, 7, i * 1.7f, j * 1.3f, 0.11f, true, 0.4f, 3, 2f, 0.5f, 0f, 0f);
                low = MathF.Min(low, v);
                high = MathF.Max(high, v);
            }
        }

        //Assert
        low.Should().BeGreaterThanOrEqualTo(-1f);
        high.Should().BeLessThanOrEqualTo(1f);
        low.Should().BeLessThan(-0.2f);
        high.Should().BeGreaterThan(0.2f);
    }

    [Fact]
    public void Value_gradient_noise_is_zero_at_lattice_points_in_2D()
    {
        for (int y = -3; y <= 3; y++)
        {
            for (int x = -3; x <= 3; x++)
            {
                ShaderNoise.Once(9, x, y, 0f, true, false).Should().Be(0f);
            }
        }
    }

    [Fact]
    public void Value_one_octave_is_the_noise_at_the_scaled_and_offset_point()
    {
        //Arrange
        float expected = ShaderNoise.Once(3, (12.5f + 4f) * 0.05f, (7f + 2f) * 0.05f, 1.25f, false, true);

        //Act
        float value = ShaderNoise.Value(DrawingNoiseKind.Value, 3, 12.5f, 7f, 0.05f, true, 1.25f, 1, 2f, 0.5f, 4f, 2f);

        //Assert
        value.Should().Be(expected);
    }

    [Fact]
    public void Value_fractal_advances_the_seed_and_scales_z_only_in_3D()
    {
        //Arrange - the shader's octave loop written out for two octaves
        float x = 3.3f, y = -1.7f, z = 0.9f;
        float expected3 = ((1f * ShaderNoise.Once(10, x, y, z, true, true)) + (0.5f * ShaderNoise.Once(11, x * 2f, y * 2f, z * 2f, true, true))) / 1.5f;
        float expected2 = ((1f * ShaderNoise.Once(10, x, y, 0f, true, false)) + (0.5f * ShaderNoise.Once(11, x * 2f, y * 2f, 0f, true, false))) / 1.5f;

        //Act
        float v3 = ShaderNoise.Value(DrawingNoiseKind.Gradient, 10, x, y, 1f, true, z, 2, 2f, 0.5f, 0f, 0f);
        float v2 = ShaderNoise.Value(DrawingNoiseKind.Gradient, 10, x, y, 1f, false, 0f, 2, 2f, 0.5f, 0f, 0f);

        //Assert
        v3.Should().Be(Math.Clamp(expected3, -1f, 1f));
        v2.Should().Be(Math.Clamp(expected2, -1f, 1f));
    }

    [Fact]
    public void FoldSeed_folds_64_bits_and_takes_the_low_32_for_caustics()
    {
        //Arrange
        long seed = (5L << 32) + 7;

        //Assert
        ShaderNoise.FoldSeed(DrawingNoiseKind.Value, seed).Should().Be(7u ^ 5u);
        ShaderNoise.FoldSeed(DrawingNoiseKind.Caustics, seed).Should().Be(7u);
        ShaderNoise.FoldSeed(DrawingNoiseKind.Caustics, -1).Should().Be(UInt32.MaxValue);
    }
}
