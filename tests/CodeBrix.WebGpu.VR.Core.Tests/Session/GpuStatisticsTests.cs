using System.Drawing;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Session;

public class GpuStatisticsTests
{
    [Fact]
    public void Statistics_report_the_eye_passes_gpu_time_of_a_timed_headless_session()
    {
        //Arrange
        VrSession vr;
        try
        {
            vr = VrSession.OpenHeadless(new HeadlessOptions { Gpu = true, GpuTiming = true, EyeSize = new Size(256, 256), RenderScale = 1f });
        }
        catch (VrException ex)
        {
            Assert.Skip("No GPU on this machine: " + ex.Message);
            return;
        }

        using (vr)
        {
            //Act
            for (int i = 0; i < 20; i++)
            {
                vr.Step(GpuSession.Ahead());
            }

            SessionStatistics s = vr.Statistics;

            //Assert
            s.GpuMsLast.Should().BeGreaterThan(0f);
            (s.GpuMsMean > 0f && s.GpuMsMax >= s.GpuMsMean).Should().BeTrue();
            s.MissedFrames.Should().Be(0ul, "a headless session never misses a refresh");
        }
    }

    [Fact]
    public void Statistics_report_no_gpu_time_without_timing()
    {
        //Arrange
        using VrSession vr = VrSession.OpenHeadless(new HeadlessOptions());

        //Act
        for (int i = 0; i < 5; i++)
        {
            vr.Step(new ScriptedFrame());
        }

        //Assert
        vr.Statistics.GpuMsLast.Should().Be(0f);
    }
}
