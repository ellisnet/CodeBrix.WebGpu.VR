using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Numerics;
using System.Text;
using CodeBrix.Imaging;
using CodeBrix.Imaging.Formats.Png;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Tests.Cbds;
using CodeBrix.WebGpu.VR.Animation.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.NativeLinked;

/// <summary>
/// 2D drawings on panels in a VR session (headless, with the machine's GPU; each test passes without one, saying so):
/// the fixture drawings attached to a head-locked panel and captured in both eyes at their proof times, the native
/// clock (fixed and playback), cue events, a wipe, a live picture, the redraw statistics (0 for a frame in which
/// nothing changed) and the GPU cost of a redraw in both stereo modes. Captures and costs are written to
/// CODEBRIX_VR_CAPTURE_DIR when it is set (for a person to look at them); nothing is written otherwise.
/// </summary>
public class PanelDrawingTests
{
    // A 16:9 panel 1.1 m ahead, 1.2 m wide: about the view's middle half
    private static PanelPlacement Ahead => PanelPlacement.Head(1.1f, 0f, new Vector2(1.2f, 0.675f));

    private static VrSession OpenGpuSession(MultiviewMode multiview = MultiviewMode.Auto, bool timing = false)
    {
        try
        {
            return VrSession.OpenHeadless(new HeadlessOptions
            {
                Gpu = true,
                GpuTiming = timing,
                EyeSize = new System.Drawing.Size(1440, 1600),
                RenderScale = 1f,
                Base = new SessionOptions { Multiview = multiview },
            });
        }
        catch (VrException e) when (e.Status == VrStatus.Gpu)
        {
            Console.WriteLine("SKIPPED (no GPU): " + e.Message);
            return null;
        }
    }

    private static string CaptureFolder()
    {
        string named = Environment.GetEnvironmentVariable("CODEBRIX_VR_CAPTURE_DIR");
        if (String.IsNullOrEmpty(named)) { return null; }
        string folder = Path.Combine(named, "csharp-proofs-2d");
        Directory.CreateDirectory(folder);
        return folder;
    }

    private static void Save(RgbaImage image, string name)
    {
        string folder = CaptureFolder();
        if (folder == null) { return; }
        using Image<Rgba32> png = Image.LoadPixelData<Rgba32>(image.Pixels, image.Width, image.Height, null);
        png.SaveAsPng(Path.Combine(folder, name + ".png"));
    }

    // How many pixels of two pictures differ by more than a little
    private static int Differing(byte[] a, byte[] b)
    {
        int n = 0;
        for (int i = 0; i < a.Length; i += 4)
        {
            if (Math.Abs(a[i] - b[i]) > 8 || Math.Abs(a[i + 1] - b[i + 1]) > 8 || Math.Abs(a[i + 2] - b[i + 2]) > 8) { n++; }
        }
        return n;
    }

    private static readonly ScriptedFrame Still = new ScriptedFrame();

    [Fact]
    public void A_drawing_on_a_panel_is_drawn_once_shows_in_both_eyes_and_then_costs_nothing()
    {
        using VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        using Panel panel = vr.Panels.Create(Ahead);
        vr.Step(Still);
        RgbaImage empty = vr.CaptureEyes(EyeSelection.Left);
        using DrawingSession drawing = CbdsDrawings.Build("basic-shapes", CbdsFixtureTests.Fonts());

        panel.Attach(drawing);
        vr.Step(Still);
        SessionStatistics first = vr.Statistics;
        var idle = new List<uint>();
        for (int i = 0; i < 5; i++)
        {
            vr.Step(Still);
            idle.Add(vr.Statistics.DrawingsRendered);
        }
        RgbaImage left = vr.CaptureEyes(EyeSelection.Left);
        RgbaImage right = vr.CaptureEyes(EyeSelection.Right);
        Save(vr.CaptureEyes(EyeSelection.SideBySide), "basic-shapes-both-eyes");

        first.DrawingsRendered.Should().Be(1u);
        first.Drawings.Should().Be(1u);
        first.DrawingsAttached.Should().Be(1u);
        first.DrawingTextureBytes.Should().Be(1024UL * 576 * 4);
        (panel.DrawingPixelWidth, panel.DrawingPixelHeight).Should().Be((1024, 576));
        idle.Should().AllBeEquivalentTo(0u);
        vr.Statistics.DrawingsRedrawsTotal.Should().Be(1UL);
        Differing(left.Pixels, empty.Pixels).Should().BeGreaterThan(100_000);
        Differing(right.Pixels, empty.Pixels).Should().BeGreaterThan(100_000);
    }

    [Theory]
    [InlineData("basic-shapes")]
    [InlineData("tracks-camera-timeline")]
    [InlineData("pictures-effects-transition")]
    [InlineData("text-trains-staggers")]
    [InlineData("background-clear")]
    [InlineData("svg-node-tree")]
    public void A_fixture_drawing_on_a_panel_follows_its_fixed_time(string name)
    {
        using VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        using Panel panel = vr.Panels.Create(Ahead);
        using DrawingSession drawing = CbdsDrawings.Build(name, CbdsFixtureTests.Fonts());
        panel.Attach(drawing);
        // The attach (description, clock and attachment in one batch) is applied whole in the next frame
        vr.Step(Still);
        vr.Statistics.DrawingsRendered.Should().Be(1u, "attached and drawn in the first frame");
        var frames = new List<byte[]>();
        double previous = drawing.Time;
        foreach (double t in CbdsDrawings.ProofTimes(name))
        {
            drawing.Time = t;
            vr.Step(Still);
            vr.Statistics.DrawingsRendered.Should().Be(t == previous ? 0u : 1u, "a new time draws once (the time it shows already: not at all)");
            previous = t;
            vr.Step(Still);
            vr.Statistics.DrawingsRendered.Should().Be(0u, "the same time again draws nothing");
            RgbaImage both = vr.CaptureEyes(EyeSelection.SideBySide);
            Save(both, $"{name}-t{t.ToString("0.00", CultureInfo.InvariantCulture)}");
            frames.Add(both.Pixels);
        }
        for (int i = 1; i < frames.Count; i++)
        {
            Differing(frames[i], frames[i - 1]).Should().BeGreaterThan(200, "the drawing moves with its time");
        }
    }

    [Fact]
    public void A_playback_runs_natively_redraws_while_it_plays_reports_its_cues_and_its_controller_follows()
    {
        using VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        using Panel panel = vr.Panels.Create(Ahead);
        using DrawingSession drawing = CbdsDrawings.Build("tracks-camera-timeline", CbdsFixtureTests.Fonts());
        var cues = new List<DrawingCueEventArgs>();
        panel.DrawingCue += (_, e) => cues.Add(e);
        var playback = new PlaybackController(3.0, 30);
        drawing.Playback = playback;
        panel.Attach(drawing, 640, 360);
        playback.Play();

        int redraws = 0;
        for (int i = 0; i < 300; i++)
        {
            vr.Step(Still);
            redraws += (int)vr.Statistics.DrawingsRendered;
            vr.DispatchEvents();
        }

        // 3 s at 90 frames a second: drawn in every playing frame, then not
        redraws.Should().BeInRange(268, 274);
        playback.IsPlaying.Should().BeFalse();
        playback.Time.Should().Be(3.0);
        panel.DrawingClock.IsAtEnd.Should().BeTrue();
        cues.Should().Contain(c => c.Kind == DrawingCueKind.Entered);
        cues.Should().Contain(c => c.Kind == DrawingCueKind.Left);
        cues.Count(c => c.Kind == DrawingCueKind.PlaybackEnded).Should().Be(1);

        // A seek of the paused controller draws once
        playback.Seek(1.0);
        vr.Step(Still);
        vr.Statistics.DrawingsRendered.Should().Be(1u);
        vr.Step(Still);
        vr.Statistics.DrawingsRendered.Should().Be(0u);
        vr.DispatchEvents();
        playback.Time.Should().Be(1.0);
    }

    [Fact]
    public void A_wipe_between_two_drawings_moves_with_its_progress()
    {
        using VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        using Panel panel = vr.Panels.Create(Ahead);
        FontRegistry fonts = CbdsFixtureTests.Fonts();
        using DrawingSession a = CbdsDrawings.Build("basic-shapes", fonts);
        using DrawingSession b = CbdsDrawings.Build("pictures-effects-transition", fonts);
        b.Time = 1.5;
        var frames = new List<byte[]>();
        foreach (float progress in new[] { 0f, 0.5f, 1f })
        {
            panel.AttachWipe(a, b, new SessionWipe(progress, WipeEdge.Line(30f), 24f));
            vr.Step(Still);
            vr.Statistics.DrawingsRendered.Should().Be(1u);
            RgbaImage image = vr.CaptureEyes(EyeSelection.SideBySide);
            Save(image, "wipe-" + progress.ToString("0.0", CultureInfo.InvariantCulture));
            frames.Add(image.Pixels);
        }
        panel.WipeDrawing.Should().BeSameAs(b);
        Differing(frames[0], frames[1]).Should().BeGreaterThan(1000);
        Differing(frames[1], frames[2]).Should().BeGreaterThan(1000);
    }

    [Fact]
    public void A_panel_draws_its_own_look_of_a_drawing_a_dashed_line_paint_included()
    {
        using VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        using Panel plain = vr.Panels.Create(PanelPlacement.Head(1.1f, 0.4f, new Vector2(1.2f, 0.675f)));
        using Panel lines = vr.Panels.Create(PanelPlacement.Head(1.1f, -0.4f, new Vector2(1.2f, 0.675f)));
        using DrawingSession drawing = CbdsDrawings.Build("basic-shapes", CbdsFixtureTests.Fonts());
        plain.Attach(drawing);
        vr.Step(Still);
        RgbaImage before = vr.CaptureEyes(EyeSelection.Left);
        var dashed = new CodeBrix.WebGpu.VR.Animation.Paths.PathStrokeStyle(3f, CodeBrix.WebGpu.VR.Animation.Paths.PathStrokeCap.Butt, CodeBrix.WebGpu.VR.Animation.Paths.PathStrokeJoin.Miter, 4f, new[] { 12f, 6f }, 0f, CodeBrix.WebGpu.VR.Animation.Paths.StrokeWidthMode.ScalesWithElement);
        lines.Attach(drawing, 512, 288, new SessionRenderOptions { Paint = SessionPaint.Line(new LinePaint(dashed, Color.White)) });
        vr.Step(Still);
        SessionStatistics s = vr.Statistics;
        RgbaImage after = vr.CaptureEyes(EyeSelection.Left);
        Save(vr.CaptureEyes(EyeSelection.SideBySide), "two-looks-dashed-line-paint");

        s.DrawingsAttached.Should().Be(2u);
        s.DrawingsRendered.Should().Be(1u, "only the new panel is drawn");
        s.Drawings.Should().Be(1u, "both panels show one native drawing");
        Differing(before.Pixels, after.Pixels).Should().BeGreaterThan(5000);
    }

    [Fact]
    public void A_panel_can_show_its_drawing_through_water()
    {
        using VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        using Panel panel = vr.Panels.Create(PanelPlacement.Head(1.1f, 0f, new Vector2(1.2f, 0.675f)));
        using DrawingSession drawing = CbdsDrawings.Build("basic-shapes", CbdsFixtureTests.Fonts());
        var ripples = new CodeBrix.WebGpu.VR.Animation.Water.RippleField(new RectangleF(0, 0, drawing.CalibrationSize.Width, drawing.CalibrationSize.Height)).WithSwell(CodeBrix.WebGpu.VR.Animation.Water.RippleSwell.Gentle(2, 60, 1.5f));
        var options = new SessionRenderOptions { Refraction = new CodeBrix.WebGpu.VR.Animation.Water.WaterRefraction(CodeBrix.WebGpu.VR.Animation.Water.WaterSource.Ripples(ripples)) { Strength = 30 } };
        panel.Attach(drawing, 1024, 576);
        vr.Step(Still);
        vr.Step(Still);
        RgbaImage clear = vr.CaptureEyes(EyeSelection.Left);

        panel.Attach(drawing, 1024, 576, options);
        vr.Step(Still);
        vr.Step(Still);
        RgbaImage refracted = vr.CaptureEyes(EyeSelection.Left);
        Save(vr.CaptureEyes(EyeSelection.SideBySide), "panel-through-water");

        // The same drawing on the same panel; the second time its lines are bent by the water
        vr.Statistics.DrawingsAttached.Should().Be(1u);
        Differing(clear.Pixels, refracted.Pixels).Should().BeGreaterThan(2000, "the refracted drawing differs from the clear one");
    }

    [Fact]
    public void Writing_a_live_picture_draws_the_drawing_again_without_a_new_description()
    {
        using VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        using Panel panel = vr.Panels.Create(Ahead);
        using var live = new LivePicture(64, 64);
        using var drawing = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(640, 360), BackgroundFillColor = Color.FromRgb(20, 20, 30), LayerOpacity = 255 });
        drawing.AddLayer("picture", Color.White);
        drawing.DrawImage(live.ImageSource, new RectangleF(120, 20, 400, 320));
        panel.Attach(drawing, 640, 360);
        byte[] Fill(byte r, byte g, byte b) => Enumerable.Range(0, 64 * 64).SelectMany(_ => new[] { r, g, b, (byte)255 }).ToArray();

        live.Write(Fill(255, 0, 0));
        vr.Step(Still);
        vr.Step(Still);
        RgbaImage red = vr.CaptureEyes(EyeSelection.Left);
        live.Write(Fill(0, 0, 255));
        vr.Step(Still);
        uint drawn = vr.Statistics.DrawingsRendered;
        RgbaImage blue = vr.CaptureEyes(EyeSelection.Left);
        Save(blue, "live-picture-blue");

        drawn.Should().Be(1u);
        Differing(red.Pixels, blue.Pixels).Should().BeGreaterThan(20_000);
    }

    [Fact]
    public void A_text_panel_and_an_animated_drawing_cost_this_much_per_redraw_in_both_stereo_modes()
    {
        var lines = new StringBuilder("drawing\tpixels\tmultiview\tredraw GPU ms (median)\tframe GPU ms (median)\tredraw CPU ms (median)\n");
        foreach (MultiviewMode mode in new[] { MultiviewMode.Off, MultiviewMode.On })
        {
            foreach ((string name, int width, int height) in new[] { ("text-trains-staggers", 1024, 576), ("text-trains-staggers", 2048, 1152), ("tracks-camera-timeline", 1024, 576) })
            {
                using VrSession vr = OpenGpuSession(mode, timing: true);
                if (vr == null) { return; }
                using Panel panel = vr.Panels.Create(Ahead);
                using DrawingSession drawing = CbdsDrawings.Build(name, CbdsFixtureTests.Fonts());
                var playback = new PlaybackController(3.0, 90) { IsLooping = true };
                drawing.Playback = playback;
                panel.Attach(drawing, width, height);
                playback.Play();
                var gpu = new List<float>();
                var frame = new List<float>();
                var cpu = new List<float>();
                for (int i = 0; i < 240; i++)
                {
                    vr.Step(Still);
                    SessionStatistics s = vr.Statistics;
                    if (i < 60) { continue; }
                    s.DrawingsRendered.Should().Be(1u, "a playing drawing is drawn every frame");
                    if (s.DrawingsGpuMs > 0f) { gpu.Add(s.DrawingsGpuMs); }
                    if (s.GpuMsLast > 0f) { frame.Add(s.GpuMsLast); }
                    cpu.Add(s.DrawingsCpuMs);
                }
                float Median(List<float> v) => v.Count == 0 ? 0f : v.OrderBy(x => x).ElementAt(v.Count / 2);
                lines.Append(CultureInfo.InvariantCulture, $"{name}\t{width}x{height}\t{mode}\t{Median(gpu):0.00}\t{Median(frame):0.00}\t{Median(cpu):0.00}\n");
            }
        }
        Console.WriteLine(lines.ToString());
        string folder = CaptureFolder();
        if (folder != null) { File.WriteAllText(Path.Combine(folder, "costs.tsv"), lines.ToString()); }
    }
}
