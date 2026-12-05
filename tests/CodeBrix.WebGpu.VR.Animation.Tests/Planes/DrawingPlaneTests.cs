using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Planes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Planes;

public class DrawingPlaneTests
{

    [Theory]
    [InlineData(1f, 4)]
    [InlineData(3f, 12)]
    [InlineData(0.1f, 0)]
    [InlineData(0.625f, 3)]
    public void GaussianKernel_radius_is_four_sigma_rounded(float sigma, int expectedRadius)
    {
        //Arrange + Act
        float[] kernel = PlaneKernels.GaussianKernel(sigma, out int radius);

        //Assert
        radius.Should().Be(expectedRadius);
        kernel.Length.Should().Be((2 * expectedRadius) + 1);
    }

    [Fact]
    public void GaussianKernel_weights_are_double_gaussians_normalised_in_double_then_rounded_once()
    {
        //Arrange
        const double sigma = 1.5;
        double sum = 0;
        for (int i = -6; i <= 6; i++) { sum += Math.Exp(-0.5 * i * i / (sigma * sigma)); }

        //Act
        float[] kernel = PlaneKernels.GaussianKernel(1.5f, out int radius);

        //Assert
        radius.Should().Be(6);
        for (int i = -6; i <= 6; i++)
        {
            kernel[i + 6].Should().Be((float)(Math.Exp(-0.5 * i * i / (sigma * sigma)) / sum));
        }
    }

    [Fact]
    public void GaussianKernel_small_case_matches_the_hand_derived_weights()
    {
        //Arrange - sigma 0.35: radius (int)(1.4 + 0.5) = 1; side weight exp(-0.5 / 0.35^2) = 0.0168798818,
        //  sum 1.0337597636, so side 0.0168798818 / 1.0337597636 and centre 1 / 1.0337597636. Rounding the
        //  side weight to float BEFORE dividing would give the next float up, 0.0163286328.
        const float side = 0.016328630968928337f;
        const float centre = 0.967342734336853f;

        //Act
        float[] kernel = PlaneKernels.GaussianKernel(0.35f, out int radius);

        //Assert
        radius.Should().Be(1);
        kernel.Should().Equal(side, centre, side);
        kernel[0].Should().NotBe(0.016328632831573486f);
    }

}
