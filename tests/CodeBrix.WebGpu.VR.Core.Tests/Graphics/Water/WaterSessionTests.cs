using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Water;

/// <summary>Wave fields, water masks and water surfaces simulated and drawn by the native side (headless GPU sessions).</summary>
public class WaterSessionTests
{
    private static Vector3 Head(VrSession vr) => vr.Step(GpuSession.Ahead()).Head.Position;

    private static void Steps(VrSession vr, int count)
    {
        for (int i = 0; i < count; i++)
        {
            vr.Step(GpuSession.Ahead());
        }
    }

    [Fact]
    public void A_wave_field_steps_on_the_session_clock_takes_every_disturbance_and_resets()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(64);
        WaveField field = vr.Graphics.CreateWaveField(new WaveFieldOptions { Columns = 64, Rows = 64, Size = new Vector2(6.4f), Edge = WaveEdge.Absorb(500) });

        //Act
        field.Drop(WaveDrop.At(new Vector2(3.2f, 3.2f)));
        field.SetWake(0, WaveWake.At(new Vector2(1f, 1f)));
        field.SetRain(new WaveRain { Rate = 20f, Area = (new Vector2(1f), new Vector2(5f)) });
        field.StirPress(4, new Vector2(2f, 2f));
        field.StirMove(4, new Vector2(2.5f, 2f));
        field.StirMove(5, new Vector2(9f, 9f));
        field.StirRelease(4);
        field.SetWaveSpeed(1.5f);
        field.SetDamping(0.8f);
        field.SetEdge(WaveEdge.Wrap);
        WaveMask mask = new WaveMask(64, 64);
        mask.AddDisc(new Vector2(1f, 5f), 0.5f, 1f);
        field.SetMask(mask);
        Steps(vr, 10);
        long steps = field.StepsTaken;
        double time = field.SimulatedTime;
        field.SetWake(0, null);
        field.SetRain(null);
        field.SetMask(null);
        field.Reset();
        Steps(vr, 1);

        //Assert
        field.StateFrame.Should().BeGreaterThan(0ul);
        steps.Should().BeGreaterThan(5L, "120 steps a second for about 0.1 s");
        time.Should().BeApproximately(steps / 120.0, 1e-6);
        field.LastStepCount.Should().BeGreaterThanOrEqualTo(0);
        field.StepsTaken.Should().BeLessThan(steps, "the reset started over");
        field.StirringPointer.Should().BeNull();
        field.Options.Edge.Should().Be(WaveEdge.Wrap);
        Action wrongMask = () => field.SetMask(new WaveMask(32, 32));
        wrongMask.Should().Throw<ArgumentException>();
        Action tooFast = () => field.SetWaveSpeed(1000f);
        tooFast.Should().Throw<ArgumentException>().WithMessage("*StepsPerSecond*");
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void A_water_surface_over_a_wave_field_is_drawn_with_and_without_screen_reflections(bool reflections)
    {
        //Arrange
        using VrSession vr = GpuSession.Open(256);
        Vector3 head = Head(vr);
        vr.Scene.CreateMeshInstance(vr.Graphics.CreateMesh(MeshShapes.Cube(0.6f)), vr.Graphics.CreateMaterial(new Color4(0.9f, 0.3f, 0.1f)), Matrix4x4.CreateTranslation(head + new Vector3(0.5f, -1.1f, -3f)));
        WaveField field = vr.Graphics.CreateWaveField(new WaveFieldOptions { Columns = 128, Rows = 128, Size = new Vector2(8f) });
        WaterMask mask = vr.Graphics.CreateWaterMask(WaterCoverage.Ellipse(64, 64, 4f));
        WaterSurface pond = new WaterSurface
        {
            Center = head + new Vector3(0f, -1.4f, -3f),
            Size = new Vector2(8f, 8f),
            Field = WaterField.Of(field),
            OpenWaves = OpenWaterWaves.FromWind(0.5f, 4f, 6, 3),
            Mask = mask,
            Look = new WaterLook { ScreenReflections = reflections },
        };

        //Act
        vr.Scene.Add(pond);
        field.Drop(new WaveDrop(new Vector2(4f, 4f), 0.3f, 0.1f));
        Steps(vr, 6);
        RgbaImage picture = vr.CaptureEyes(EyeSelection.Left);
        Captures.Save(vr, reflections ? "water-2-screen-reflections-on.png" : "water-1-screen-reflections-off.png");
        pond.Look.Caustics = null;
        pond.Commit();
        Steps(vr, 1);
        Action twice = () => vr.Scene.Add(pond);

        //Assert
        pond.IsInScene.Should().BeTrue();
        twice.Should().Throw<InvalidOperationException>();
        vr.Info.Multiview.Should().BeFalse("a frame with water is drawn in two passes");
        SessionStatistics statistics = vr.Statistics;
        statistics.WaterSurfaces.Should().Be(1u);
        statistics.WaterCaptures.Should().Be(2u, "one capture per eye");
        statistics.WaterVertices.Should().BeGreaterThan(0ul);
        statistics.WaterCaptureWidth.Should().Be((uint)picture.Width, "the capture is the eye pass's size");
        statistics.WaterCaptureHeight.Should().Be((uint)picture.Height);
        statistics.Water.CaptureWidth.Should().Be(picture.Width);
        pond.Dispose();
        pond.IsInScene.Should().BeFalse();
        Steps(vr, 1);
        RgbaImage dry = vr.CaptureEyes(EyeSelection.Left);
        vr.Statistics.WaterSurfaces.Should().Be(0u);
        vr.Statistics.WaterCaptures.Should().Be(0u);
        vr.Statistics.WaterCaptureWidth.Should().Be(0u);
        Captures.MaxDifference(picture, dry).Should().BeGreaterThan(20, "the water covered the ground below the horizon");
    }
}
