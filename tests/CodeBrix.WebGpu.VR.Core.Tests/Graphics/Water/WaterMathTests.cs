using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics.Water;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Water;

/// <summary>The water shader's formulas that a surface's CPU answers use: the mask's edge fade and the rotation about +Y.</summary>
public class WaterMathTests
{
    [Fact]
    public void MaskOpacity_fades_smoothly_from_the_threshold_and_draws_nothing_below_it()
    {
        //Act and Assert
        WaterMath.MaskOpacity(0f, 0f).Should().BeNull();
        WaterMath.MaskOpacity(0.3f, 0.3f).Should().BeNull();
        WaterMath.MaskOpacity(float.NaN, 0f).Should().BeNull();
        WaterMath.MaskOpacity(1f, 0f).Should().Be(1f);
        WaterMath.MaskOpacity(1f, 0.5f).Should().Be(1f);
        WaterMath.MaskOpacity(0.5f, 0f).Value.Should().BeApproximately(0.5f, 1e-6f);
        foreach (float threshold in new[] { 0f, 0.25f, 0.9f })
        {
            float previous = 0f;
            for (int i = 1; i <= 200; i++)
            {
                float c = threshold + ((1f - threshold) * i / 200f);
                float o = WaterMath.MaskOpacity(c, threshold).Value;
                o.Should().BeGreaterThanOrEqualTo(previous - 1e-6f);
                (o - previous).Should().BeLessThan(0.02f);
                previous = o;
            }

            WaterMath.MaskOpacity(threshold + 1e-4f, threshold).Value.Should().BeLessThan(1e-3f);
        }
    }

    [Fact]
    public void RotateY_turns_a_local_vector_about_the_up_axis()
    {
        //Act
        Vector3 quarter = WaterMath.RotateY(Vector3.UnitX, MathF.PI / 2f);
        Vector3 back = WaterMath.RotateY(quarter, -MathF.PI / 2f);

        //Assert - a quarter turn takes +X to -Z (glam's rotation about +Y); the opposite turn brings it back
        Vector3.Distance(quarter, -Vector3.UnitZ).Should().BeLessThan(1e-6f);
        Vector3.Distance(back, Vector3.UnitX).Should().BeLessThan(1e-6f);
        WaterMath.RotateY(new Vector3(0f, 2f, 0f), 1.3f).Should().Be(new Vector3(0f, 2f, 0f));
    }
}
