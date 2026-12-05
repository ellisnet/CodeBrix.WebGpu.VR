using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Effects;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Effects;

/// <summary>The glows: the records, the axes, the flat facings, the near fade's terms and the shader's curves on the CPU (ported from the crate's glow_layer.rs).</summary>
public class GlowTests
{
    [Fact]
    public void ToInstance_packs_a_glow_into_the_shaders_record()
    {
        //Arrange
        Glow glow = new Glow(new Vector3(1f, 2f, 3f), 0.5f, new Vector3(1f, 0.5f, -0.2f), 4f).WithPulse(new GlowPulse(2f, 1.5f, 0.25f));

        //Act
        GlowInstance record = glow.ToInstance();
        GlowInstance steady = new Glow(Vector3.Zero, 1f, Vector3.One, 1f).ToInstance();

        //Assert
        record.PositionSize.Should().Be(new Vector4(1f, 2f, 3f, 0.5f));
        record.Color.Should().Be(new Vector4(1f, 0.5f, 0f, 1f));
        record.Pulse.Should().Be(new Vector4(4f, 2f, 1f, 0.25f));
        steady.Pulse.Should().Be(new Vector4(1f, 0f, 0f, 0f));
        new GlowPulse().Should().Be(new GlowPulse(1f, 0.5f, 0f));
    }

    [Fact]
    public void an_oriented_glow_packs_its_axes_into_the_second_stream()
    {
        //Arrange
        GlowFacing facing = GlowFacing.Fixed(new Vector3(2f, 0f, 0f), new Vector3(0f, 0.5f, 0f));

        //Act
        GlowAxes axes = facing.Axes;
        Vector3 corner = new Vector3(1f, 0f, 0f) + ((axes.Right + axes.Up) * (2f * 0.5f));

        //Assert
        default(GlowFacing).Should().Be(GlowFacing.Camera);
        GlowFacing.Camera.IsFixed.Should().BeFalse();
        axes.Should().Be(new GlowAxes(new Vector3(2f, 0f, 0f), new Vector3(0f, 0.5f, 0f)));
        corner.Should().Be(new Vector3(3f, 0.5f, 0f));
    }

    [Fact]
    public void Flat_lies_on_the_ground_or_stands_up_with_its_aspect()
    {
        //Arrange
        static bool Close(Vector3 a, Vector3 b) => (a - b).Length() < 1e-5f;
        GlowFacing ground = GlowFacing.Flat(Vector3.UnitY, 1f);
        GlowFacing upright = GlowFacing.Flat(Vector3.UnitZ, 3f);

        //Act / Assert
        (Close(ground.Right, Vector3.UnitX) && Close(ground.Up, -Vector3.UnitZ)).Should().BeTrue();
        Close(Vector3.Cross(ground.Right, ground.Up), Vector3.UnitY).Should().BeTrue();
        (Close(upright.Right, Vector3.UnitX) && Close(upright.Up, new Vector3(0f, 3f, 0f))).Should().BeTrue();
        foreach (Vector3 normal in new[] { new Vector3(1f, 0f, 1f), new Vector3(-0.3f, 0.2f, 0.9f), -Vector3.UnitY, new Vector3(0f, -1f, 0.0001f) })
        {
            GlowFacing facing = GlowFacing.Flat(normal, 2f);
            MathF.Abs(facing.Right.Length() - 1f).Should().BeLessThan(1e-5f);
            MathF.Abs(facing.Up.Length() - 2f).Should().BeLessThan(1e-5f);
            MathF.Abs(Vector3.Dot(facing.Right, facing.Up)).Should().BeLessThan(1e-5f);
            Close(Vector3.Cross(facing.Right, facing.Up / 2f), Vector3.Normalize(normal)).Should().BeTrue(normal.ToString());
        }

        GlowFacing.Flat(Vector3.Zero, -1f).Up.Should().Be(Vector3.Zero);
    }

    [Fact]
    public void the_near_fade_is_off_by_default_and_its_terms_are_kept_in_order()
    {
        //Act
        Vector2 flipped = new GlowNearFade(2f, 1f).ShaderTerms;
        Vector2 zero = new GlowNearFade(0f, 0f).ShaderTerms;
        Vector2 odd = new GlowNearFade(float.NaN, float.PositiveInfinity).ShaderTerms;

        //Assert
        new GlowNearFade().Should().Be(new GlowNearFade(0.5f, 2f));
        new GlowNearFade().ShaderTerms.Should().Be(new Vector2(0.5f, 2f));
        new GlowNearFade(-1f, 1f).ShaderTerms.Should().Be(new Vector2(0f, 1f));
        (flipped.X == 2f && flipped.Y > 2f).Should().BeTrue();
        zero.Y.Should().BeGreaterThan(0f);
        (odd.X == 0f && float.IsFinite(odd.Y) && odd.Y > 0f).Should().BeTrue();
    }

    [Fact]
    public void Falloff_is_round_brightest_at_the_centre_and_smoothly_zero_at_the_edge()
    {
        //Arrange
        float previous = 1f;

        //Act / Assert
        GlowMath.Falloff(0f).Should().Be(1f);
        GlowMath.Falloff(1f).Should().Be(0f);
        GlowMath.Falloff(1.5f).Should().Be(0f);
        MathF.Abs(GlowMath.Falloff(0.5f) - 0.421875f).Should().BeLessThan(1e-6f);
        for (int step = 1; step <= 100; step++)
        {
            float value = GlowMath.Falloff(step / 100f);
            value.Should().BeLessThanOrEqualTo(previous);
            previous = value;
        }

        GlowMath.Falloff(0.99f).Should().BeLessThan(1e-5f);
    }

    [Fact]
    public void PulseFactor_dips_by_its_depth_once_per_cycle()
    {
        //Act / Assert
        MathF.Abs(GlowMath.PulseFactor(2f, 0.6f, 0f, 0f) - 1f).Should().BeLessThan(1e-6f);
        MathF.Abs(GlowMath.PulseFactor(2f, 0.6f, 0f, 0.25f) - 0.4f).Should().BeLessThan(1e-5f);
        MathF.Abs(GlowMath.PulseFactor(2f, 0.6f, 0f, 0.5f) - 1f).Should().BeLessThan(1e-5f);
        MathF.Abs(GlowMath.PulseFactor(1f, 1f, 0.5f, 0f)).Should().BeLessThan(1e-6f);
        GlowMath.PulseFactor(3f, 0f, 0.2f, 7.3f).Should().Be(1f);
        MathF.Abs(GlowMath.PulseFactor(1f, 5f, 0.5f, 0f)).Should().BeLessThan(1e-6f);
    }

    [Fact]
    public void NearFade_fades_a_glow_the_eye_comes_close_to()
    {
        //Act / Assert
        GlowMath.NearFade(0f, 0.5f, 2f).Should().Be(0f);
        GlowMath.NearFade(0.5f, 0.5f, 2f).Should().Be(0f);
        GlowMath.NearFade(1.25f, 0.5f, 2f).Should().Be(0.5f);
        GlowMath.NearFade(2f, 0.5f, 2f).Should().Be(1f);
        GlowMath.NearFade(9f, 0.5f, 2f).Should().Be(1f);
    }
}
