using System;
using System.Drawing;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Text;
using SilverAssertions;
using Xunit;
using Font = CodeBrix.WebGpu.VR.Graphics.Text.Font;

namespace CodeBrix.WebGpu.VR.Core.Tests.Activation;

/// <summary>
/// The library's own text in the application's font (<see cref="VrSession.InterfaceFont"/>) on a GPU: the activation
/// plate, a refused tap's hint, a connection-lost message and the menu, each captured in the built-in dot font and in
/// Doto (Black, from its variable file) for comparing by eye (written when CODEBRIX_VR_CAPTURE_DIR names a folder).
/// </summary>
public class InterfaceFontTests
{
    private static VrSession Open(bool doto)
    {
        VrSession vr;
        try
        {
            vr = VrSession.OpenHeadless(new HeadlessOptions { Gpu = true, EyeSize = new Size(640, 640), RenderScale = 1f });
        }
        catch (VrException ex)
        {
            Assert.Skip("No GPU on this machine: " + ex.Message);
            return null;
        }

        if (doto)
        {
            vr.InterfaceFont = Font.FromFile(TextAssets.DotoVariablePath, CodeBrix.Imaging.Fonts.FontVariation.Weight(900));
        }

        return vr;
    }

    /// <summary>Pixels within 30 of the plate's yellow letters (255, 222, 40).</summary>
    private static int Yellow(RgbaImage image)
    {
        int n = 0;
        for (int i = 0; i < image.Pixels.Length; i += 4)
        {
            if (Math.Abs(image.Pixels[i] - 255) <= 30 && Math.Abs(image.Pixels[i + 1] - 222) <= 30 && image.Pixels[i + 2] <= 90)
            {
                n++;
            }
        }

        return n;
    }

    /// <summary>Steps <paramref name="frames"/> frames and keeps the capture with the most yellow (a flashing hint is
    /// caught while it shows).</summary>
    private static RgbaImage BestOf(VrSession vr, ScriptedFrame frame, int frames)
    {
        RgbaImage best = null;
        for (int i = 0; i < frames; i++)
        {
            vr.Step(frame);
            RgbaImage image = vr.CaptureEyes(EyeSelection.SideBySide);
            if (best == null || Yellow(image) > Yellow(best))
            {
                best = image;
            }
        }

        return best;
    }

    private static string Name(bool doto) => doto ? "doto" : "dot-font";

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void The_activation_plate_shows_in_the_font(bool doto)
    {
        using VrSession vr = Open(doto);
        var script = new ScriptedFrame { Right = Headless.Parked(Hand.Right) };
        Headless.Run(vr, script, 1.0);
        RgbaImage image = BestOf(vr, script, 3);
        Captures.Save(image, "interface-activation-plate-" + Name(doto) + ".png");
        Yellow(image).Should().BeGreaterThan(400);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void A_refused_taps_hint_shows_in_the_font(bool doto)
    {
        using VrSession vr = Open(doto);
        ScriptedHand left = Headless.Parked(Hand.Left);
        left.RefuseTap = "bring it closer";
        var script = new ScriptedFrame { Left = left };
        Headless.Run(vr, script, 1.0);
        Headless.TapMenu(vr, script, Hand.Left);
        RgbaImage image = BestOf(vr, script, 24);
        Captures.Save(image, "interface-refusal-hint-" + Name(doto) + ".png");
        Yellow(image).Should().BeGreaterThan(400);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void A_connection_lost_message_shows_in_the_font(bool doto)
    {
        using VrSession vr = Open(doto);
        var script = new ScriptedFrame { Left = Headless.ReadyPointingDown(Hand.Left), Right = Headless.ReadyPointingDown(Hand.Right) };
        Headless.Run(vr, script, 1.0);
        script.Left = new ScriptedHand { Status = HandStatus.Absent };
        Headless.Run(vr, script, 1.5);
        RgbaImage image = BestOf(vr, script, 3);
        Captures.Save(image, "interface-connection-lost-" + Name(doto) + ".png");
        Yellow(image).Should().BeGreaterThan(400);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void The_menu_shows_in_the_font(bool doto)
    {
        using VrSession vr = Open(doto);
        vr.Menu.SetEntries(MenuEntry.Resume, MenuEntry.Realign, MenuEntry.Recentre, new MenuEntry(0, "RESTART"), new MenuEntry(1, "QUIT"));
        vr.Menu.Title = "GAME MENU";
        var script = new ScriptedFrame { Left = Headless.ReadyPointingDown(Hand.Left), Right = Headless.ReadyPointingDown(Hand.Right) };
        Headless.Run(vr, script, 0.2);
        Headless.HoldMenu(vr, script, Hand.Right);
        FrameInput open = vr.Step(script);
        RgbaImage image = vr.CaptureEyes(EyeSelection.SideBySide);
        Captures.Save(image, "interface-menu-" + Name(doto) + ".png");
        open.MenuOpen.Should().BeTrue();
        Yellow(image).Should().BeGreaterThan(400, "the highlighted entry");
    }
}
