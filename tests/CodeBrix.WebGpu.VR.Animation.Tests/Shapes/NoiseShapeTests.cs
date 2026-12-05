using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Shapes;

/// <summary>
/// NoiseShape: the reference renderer's on-screen noise computed per output pixel - its value at
/// each pixel centre in the shape's own coordinates, mapped through the ramp.
/// </summary>
public class NoiseShapeTests
{

    [Fact]
    public void Invalid_arguments_are_rejected()
    {
        //Act
        Action empty = () => new NoiseShape(new RectangleF(0, 0, 0, 10), DrawingNoiseKind.Value, 1, 0.1f);
        Action kind = () => new NoiseShape(new RectangleF(0, 0, 10, 10), (DrawingNoiseKind)9, 1, 0.1f);
        Action frequency = () => new NoiseShape(new RectangleF(0, 0, 10, 10), DrawingNoiseKind.Value, 1, 0f);
        Action octaves = () => new NoiseShapeOptions { Octaves = 31 };
        Action z = () => new NoiseShape(new RectangleF(0, 0, 10, 10), DrawingNoiseKind.Value, 1, 0.1f).Z = double.NaN;

        //Assert
        empty.Should().Throw<ArgumentOutOfRangeException>();
        kind.Should().Throw<ArgumentOutOfRangeException>();
        frequency.Should().Throw<ArgumentOutOfRangeException>();
        octaves.Should().Throw<ArgumentOutOfRangeException>();
        z.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void Evaluate_is_the_shader_noise_at_the_point()
    {
        //Arrange
        var options = new NoiseShapeOptions { Z = 0.75, Octaves = 3, Lacunarity = 1.9, Gain = 0.6, OffsetX = 3.0, OffsetY = -2.0 };
        var shape = new NoiseShape(new RectangleF(0, 0, 50, 50), DrawingNoiseKind.Gradient, (7L << 32) + 11, 0.13f, options);

        //Act
        float value = shape.Evaluate(12.25f, 30.5f);

        //Assert
        value.Should().Be(ShaderNoise.Value(DrawingNoiseKind.Gradient, 11u ^ 7u, 12.25f, 30.5f, 0.13f, true, 0.75f, 3, 1.9f, 0.6f, 3f, -2f));
    }

    [Fact]
    public void Evaluate_of_the_caustics_kind_is_the_planes_caustics_pattern()
    {
        //Arrange
        var shape = new NoiseShape(new RectangleF(0, 0, 50, 50), DrawingNoiseKind.Caustics, 4, 0.08f, new NoiseShapeOptions { Z = 1.25 });

        //Act + Assert
        for (int i = 0; i < 50; i++)
        {
            float x = (i * 0.9f) + 0.5f, y = (i * 0.7f) + 0.5f;
            shape.Evaluate(x, y).Should().Be((float)DrawingNoise.Caustics(x * 0.08f, y * 0.08f, 1.25, 4));
        }
    }

    [Fact]
    public void The_pattern_differs_from_the_planes_value_noise()
    {
        //Arrange
        var shape = new NoiseShape(new RectangleF(0, 0, 50, 50), DrawingNoiseKind.Value, 5, 1f);
        int differ = 0;

        //Act
        for (int i = 0; i < 100; i++)
        {
            float x = (i * 0.37f) + 0.1f, y = (i * 0.23f) + 0.2f;
            if (Math.Abs(shape.Evaluate(x, y) - DrawingNoise.Value(x, y, 5)) > 0.05) { differ++; }
        }

        //Assert
        differ.Should().BeGreaterThan(50);
    }

}
