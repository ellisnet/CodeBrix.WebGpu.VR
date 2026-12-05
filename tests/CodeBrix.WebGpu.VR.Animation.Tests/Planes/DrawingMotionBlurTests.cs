using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Animation.Planes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Planes;

public class DrawingMotionBlurTests
{

    [Fact]
    public void GetSampleTimes_centres_samples_in_the_open_shutter()
    {
        //Arrange + Act
        double[] times = DrawingMotionBlur.GetSampleTimes(2.0, 0.04, 4, 0.5);

        //Assert - the shutter is open for 0.02 s; four slices of 0.005 s, sampled at their centres
        times.Should().Equal(2.0 + (0.5 / 4 * 0.02), 2.0 + (1.5 / 4 * 0.02), 2.0 + (2.5 / 4 * 0.02), 2.0 + (3.5 / 4 * 0.02));
    }
}
