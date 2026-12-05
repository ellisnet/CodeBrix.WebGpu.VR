using System;
using System.Drawing;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Text;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;

/// <summary>
/// The loading display drawn on a GPU (captures of the field and its line, in the dot font and in Doto) and the per-stage
/// GPU times.
/// </summary>
public class LoadingDisplayTests
{
    private static VrSession Open(bool timing = false, LoadingOptions loading = null)
    {
        try
        {
            return VrSession.OpenHeadless(new HeadlessOptions { Gpu = true, GpuTiming = timing, EyeSize = new Size(512, 512), RenderScale = 1f, Base = new SessionOptions { Loading = loading } });
        }
        catch (VrException ex)
        {
            Assert.Skip("No GPU on this machine: " + ex.Message);
            return null;
        }
    }

    /// <summary>The share of pixels of <paramref name="image"/> within 3 of an sRGB colour.</summary>
    private static double Share(RgbaImage image, byte r, byte g, byte b)
    {
        int hits = 0;
        for (int i = 0; i < image.Pixels.Length; i += 4)
        {
            if (Math.Abs(image.Pixels[i] - r) <= 3 && Math.Abs(image.Pixels[i + 1] - g) <= 3 && Math.Abs(image.Pixels[i + 2] - b) <= 3)
            {
                hits++;
            }
        }

        return hits / (image.Pixels.Length / 4.0);
    }

    /// <summary>The share of clearly red pixels (the wall behind the field).</summary>
    private static double Red(RgbaImage image)
    {
        int hits = 0;
        for (int i = 0; i < image.Pixels.Length; i += 4)
        {
            if (image.Pixels[i] > 110 && image.Pixels[i + 1] < 70 && image.Pixels[i + 2] < 70)
            {
                hits++;
            }
        }

        return hits / (image.Pixels.Length / 4.0);
    }

    private static byte Srgb(float linear) => (byte)Math.Round(Math.Clamp(linear <= 0.0031308f ? linear * 12.92f : (1.055f * MathF.Pow(linear, 1f / 2.4f)) - 0.055f, 0f, 1f) * 255f);

    [Theory]
    [InlineData(false, "loading-display-dot-font.png")]
    [InlineData(true, "loading-display-doto.png")]
    public void The_loading_display_is_a_uniform_field_with_one_line_in_the_middle(bool doto, string capture)
    {
        //Arrange
        var options = new LoadingOptions();
        using VrSession vr = Open(loading: options);
        if (doto)
        {
            vr.InterfaceFont = Font.FromFile(TextAssets.DotoVariablePath, CodeBrix.Imaging.Fonts.FontVariation.Weight(900));
        }

        // A world behind it that must not show: a bright red wall straight ahead.
        Mesh wall = vr.Graphics.CreateMesh(MeshShapes.Cube(1f));
        vr.Scene.CreateMeshInstance(wall, vr.Graphics.CreateMaterial(new Color4(1f, 0f, 0f)), Matrix4x4.CreateScale(6f, 6f, 0.2f) * Matrix4x4.CreateTranslation(0f, 0f, -3f));

        //Act
        for (int i = 0; i < 6; i++)
        {
            vr.Step(GpuSession.Ahead());
        }

        RgbaImage image = vr.CaptureEyes(EyeSelection.SideBySide);
        Captures.Save(image, capture);

        //Assert
        byte r = Srgb(options.Color.R), g = Srgb(options.Color.G), b = Srgb(options.Color.B);
        double field = Share(image, r, g, b);
        field.Should().BeGreaterThan(0.9, "the field covers the view (" + field + ")");
        (1.0 - field).Should().BeGreaterThan(100.0 / (image.Width * image.Height), "and a line is drawn on it");
        Red(image).Should().Be(0.0, "nothing of the world shows");
        // The line sits in the middle of each eye: lighter pixels in the central band.
        Captures.Mean(image, 0.15f, 0.42f, 0.35f, 0.58f).Should().BeGreaterThan(Captures.Mean(image, 0.15f, 0.05f, 0.35f, 0.2f) + 1.0);
    }

    [Fact]
    public void After_the_loading_display_the_world_is_drawn_and_its_stages_are_timed()
    {
        //Arrange
        using VrSession vr = Open(timing: true, loading: new LoadingOptions { FadeOut = TimeSpan.FromSeconds(0.1) });
        Mesh wall = vr.Graphics.CreateMesh(MeshShapes.Cube(1f));
        vr.Scene.CreateMeshInstance(wall, vr.Graphics.CreateMaterial(new Color4(1f, 0f, 0f)), Matrix4x4.CreateScale(6f, 6f, 0.2f) * Matrix4x4.CreateTranslation(0f, 0f, -3f));
        vr.Loading.EndWhenReady();

        //Act
        bool ended = GpuSession.StepUntil(vr, () => !vr.Loading.IsActive && vr.Loading.State.Completed == 1);
        // (A headless session times one frame in 30.)
        for (int i = 0; i < 70; i++)
        {
            vr.Step(GpuSession.Ahead());
            System.Threading.Thread.Sleep(2);
        }

        RgbaImage image = vr.CaptureEyes(EyeSelection.SideBySide);
        SessionStatistics s = vr.Statistics;

        //Assert
        ended.Should().BeTrue();
        Red(image).Should().BeGreaterThan(0.2, "the wall shows now");
        vr.Loading.State.WarmFrames.Should().BeGreaterThanOrEqualTo(3);
        if (!s.PassTimesMeasured)
        {
            Assert.Skip("This GPU writes no timestamps.");
        }

        s.LeftEyeMs.Should().BeGreaterThan(0f);
        (s.EyesInOnePass ? s.RightEyeMs == 0f : s.RightEyeMs > 0f).Should().BeTrue();
        s.PassFrame.Should().BeGreaterThan(0UL);
        s.PassMs.Should().HaveCount(8);
    }
}
