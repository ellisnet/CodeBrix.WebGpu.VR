using System.Diagnostics;
using System.Linq;
using CodeBrix.WebGpu.VR;
using ForestGame.App;
using ForestGame.Present;
using SilverAssertions;
using Xunit;

namespace ForestGame.Tests;

/// <summary>The game drawn by the library on a GPU (skipped on a machine without one); the full comparison with the Rust game's frames is by eye (see README.md).</summary>
public class CaptureTests
{
    private static byte[] Pixel(RgbaImage image, float fx, float fy)
    {
        int x = (int)(fx * image.Width);
        int y = (int)(fy * image.Height);
        int i = (y * image.Width + x) * 4;
        return image.Pixels.Skip(i).Take(4).ToArray();
    }

    [Fact]
    public void the_forest_at_the_start_shows_sky_trees_and_ground()
    {
        //Arrange
        using VrSession vr = TestGame.OpenGpu(512);
        using GameSession game = TestGame.Create(vr, seed: 7, models: true);
        var models = (ModelVisuals)game.App.Visuals;
        var rest = new ScriptedFrame { HeadRoom = Pose.Identity };
        var wait = Stopwatch.StartNew();
        while (!models.AllReady && wait.Elapsed.TotalSeconds < 120)
        {
            vr.Step(rest);
            System.Threading.Thread.Sleep(5);
        }

        //Act
        for (int i = 0; i < 90; i++)
        {
            game.Update(vr.Step(rest));
        }
        RgbaImage image = vr.CaptureEyes(EyeSelection.Left);
        SessionStatistics stats = vr.Statistics;

        //Assert
        models.AllReady.Should().BeTrue("every model arrived");
        byte[] ground = Pixel(image, 0.5f, 0.85f);
        (ground[0] > ground[2] && ground[1] > ground[2]).Should().BeTrue($"brown forest floor below: {string.Join(",", ground)}");
        byte[] sky = Pixel(image, 0.5f, 0.08f);
        (sky[0] + sky[1] + sky[2]).Should().BeGreaterThan(150, "a light sky, fog or canopy above");
        stats.ModelsDrawn.Should().BeGreaterThan(10u, "trees in view");
        stats.GpuMsLast.Should().BeGreaterThan(0f, "the GPU time is measured");
        game.App.Hud.ScorePanel.Shown.Should().BeTrue();
    }

    /// <summary>The share of pixels of an image within 6 of a colour.</summary>
    private static double Share(RgbaImage image, byte r, byte g, byte b)
    {
        int hits = 0;
        for (int i = 0; i < image.Pixels.Length; i += 4)
        {
            if (System.Math.Abs(image.Pixels[i] - r) <= 6 && System.Math.Abs(image.Pixels[i + 1] - g) <= 6 && System.Math.Abs(image.Pixels[i + 2] - b) <= 6)
            {
                hits++;
            }
        }
        return hits / (image.Pixels.Length / 4.0);
    }

    [Fact]
    public void the_start_is_built_under_the_loading_display_and_the_temple_loads_on_the_transports_white()
    {
        //Arrange
        using VrSession vr = TestGame.OpenGpu(256);
        using GameSession game = TestGame.Create(vr, seed: 7, temple: ForestGame.Rules.Sim.Temple.T06, models: true, winAt: 1.0);
        var rest = new ScriptedFrame { HeadRoom = Pose.Identity };
        var models = (ModelVisuals)game.App.Visuals;
        FrameInput first = vr.Step(rest);
        RgbaImage covered = vr.CaptureEyes(EyeSelection.Left);
        int heldAtStart = 0;
        var wait = Stopwatch.StartNew();
        while (!game.Update(vr.LatestFrame) && wait.Elapsed.TotalSeconds < 120)
        {
            heldAtStart++;
            vr.Step(rest);
            System.Threading.Thread.Sleep(2);
        }
        uint drawnAtFirstUpdate = vr.Statistics.ModelsDrawn;

        //Act: play on until the temple (the diagnostic win at 1 s, the transport, the white hold).
        int heldOnWhite = 0;
        double whitest = 0;
        while (game.App.Game.Phase.Kind != ForestGame.Rules.Sim.PhaseKind.Temple && wait.Elapsed.TotalSeconds < 240)
        {
            FrameInput input = vr.Step(rest);
            if (!game.Update(input))
            {
                heldOnWhite++;
                if (heldOnWhite == 2)
                {
                    whitest = Share(vr.CaptureEyes(EyeSelection.Left), 255, 245, 225);
                }
            }
            System.Threading.Thread.Sleep(1);
        }
        LoadingState loading = vr.Loading.State;

        //Assert
        first.LoadingDisplayUp.Should().BeTrue("the session's first frame is the loading display");
        Share(covered, 28, 31, 38).Should().BeGreaterThan(0.9, "a calm dark field and its line, nothing of the forest");
        heldAtStart.Should().BeGreaterThan(0);
        drawnAtFirstUpdate.Should().BeGreaterThan(10u, "the forest was built and drawn before the display went");
        heldOnWhite.Should().BeGreaterThan(0, "the game held on the transport's white while the temple loaded");
        whitest.Should().BeGreaterThan(0.95, "the white hold is the transport's warm white, field and fade alike");
        loading.Completed.Should().Be(2, "the start and the temple");
        models.TempleModel(ForestGame.Rules.Sim.Temple.T06).Should().NotBeNull();
        models.TempleLoads.Should().ContainSingle();
    }
}
