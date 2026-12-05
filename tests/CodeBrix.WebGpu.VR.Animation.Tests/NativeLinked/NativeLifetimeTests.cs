using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Numerics;
using System.Threading;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Native.Linked;
using CodeBrix.WebGpu.VR.Animation.Svg;
using CodeBrix.WebGpu.VR.Animation.Tests.Cbds;
using CodeBrix.WebGpu.VR.Animation.Text;
using CodeBrix.WebGpu.VR.Animation.Water;
using CodeBrix.WebGpu.VR.Interop;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.NativeLinked;

/// <summary>
/// What the native library holds for 2D drawings, and when it lets go - read through the native object counts
/// (#121a), so this class runs alone (no other test makes or releases native 2D objects meanwhile): resources and
/// fonts released at once by Dispose / ReleaseNativeResources / ReleaseNativeFonts; a closed VR session holds no
/// drawing; a headless session stepped from new threads keeps one set of drawings; a description and what follows it
/// in one batch land in one frame however large it is; renders without a session share one GPU device and do not
/// disturb a running session; water seen through a live picture follows its writes. Captures go to
/// CODEBRIX_VR_CAPTURE_DIR/csharp-proofs-2d when it is set. The GPU cases pass without a GPU, saying so.
/// </summary>
[Collection(nameof(NativeLifetimeTests))]
[CollectionDefinition(nameof(NativeLifetimeTests), DisableParallelization = true)]
public class NativeLifetimeTests
{
    private static readonly ScriptedFrame Still = new ScriptedFrame();

    private static PanelPlacement Ahead => PanelPlacement.Head(1.1f, 0f, new Vector2(1.2f, 0.675f));

    private static NDrawingCounts Counts() => LinkedDrawingNative.DebugCounts();

    private static VrSession OpenGpuSession()
    {
        try
        {
            return VrSession.OpenHeadless(new HeadlessOptions { Gpu = true, EyeSize = new System.Drawing.Size(720, 800), RenderScale = 1f });
        }
        catch (VrException e) when (e.Status == VrStatus.Gpu)
        {
            Console.WriteLine("SKIPPED (no GPU): " + e.Message);
            return null;
        }
    }

    private static void Save(RgbaImage image, string name)
    {
        string named = Environment.GetEnvironmentVariable("CODEBRIX_VR_CAPTURE_DIR");
        if (String.IsNullOrEmpty(named)) { return; }
        string folder = Path.Combine(named, "csharp-proofs-2d");
        Directory.CreateDirectory(folder);
        using Image<Rgba32> png = Image.LoadPixelData<Rgba32>(image.Pixels, image.Width, image.Height, null);
        png.SaveAsPng(Path.Combine(folder, name + ".png"));
    }

    private static int Differing(byte[] a, byte[] b)
    {
        int n = 0;
        for (int i = 0; i < a.Length; i += 4)
        {
            if (Math.Abs(a[i] - b[i]) > 8 || Math.Abs(a[i + 1] - b[i + 1]) > 8 || Math.Abs(a[i + 2] - b[i + 2]) > 8) { n++; }
        }
        return n;
    }

    // A small drawing that names a picture (a resource) and uses the test fonts
    private static DrawingSession PictureDrawing(ImageSource picture, FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(320, 180), Fonts = fonts, LayerOpacity = 255, BackgroundFillColor = Color.FromRgb(20, 24, 32) });
        session.AddLayer("a", Color.White);
        session.DrawImage(picture, new RectangleF(20, 20, 120, 120));
        session.DrawText("released", 160, 100, 24, Color.White);
        return session;
    }

    private static ImageSource Checker(int size)
    {
        var rgba = new byte[size * size * 4];
        for (int i = 0; i < size * size; i++)
        {
            byte v = ((i % size) / 4 + (i / size) / 4) % 2 == 0 ? (byte)230 : (byte)40;
            rgba[i * 4] = v; rgba[i * 4 + 1] = (byte)(255 - v); rgba[i * 4 + 2] = 120; rgba[i * 4 + 3] = 255;
        }
        return ImageSource.FromRgba(rgba, size, size);
    }

    [Fact]
    public void Disposing_a_picture_or_a_document_releases_its_native_copy_at_once()
    {
        //Arrange - a render uploads the picture and the document once each
        FontRegistry fonts = CbdsFixtureTests.Fonts();
        ImageSource picture = Checker(32);
        var svg = new DrawingSvg();
        svg.FromSvg(@"<svg xmlns=""http://www.w3.org/2000/svg"" width=""40"" height=""40""><circle cx=""20"" cy=""20"" r=""15"" fill=""teal""/></svg>").Should().BeTrue();
        using DrawingSession session = PictureDrawing(picture, fonts);
        session.DrawSvg(svg, new RectangleF(200, 20, 80, 80));
        ulong before = Counts().Resources;
        session.ExportPng(new Size(320, 180), true);
        ulong uploaded = Counts().Resources;

        //Act
        picture.Dispose();
        ulong afterPicture = Counts().Resources;
        svg.Dispose();
        ulong afterDocument = Counts().Resources;

        //Assert - at once, without a garbage collection
        uploaded.Should().Be(before + 2);
        afterPicture.Should().Be(before + 1);
        afterDocument.Should().Be(before);
    }

    [Fact]
    public void The_explicit_release_members_release_at_once_and_a_later_use_uploads_again()
    {
        //Arrange - water from a picture (a resource) and the session's fonts (native drawing fonts)
        FontRegistry fonts = CbdsFixtureTests.Fonts();
        ImageSource heights = Checker(16);
        var water = WaterSource.Picture(heights, new RectangleF(0, 0, 320, 180), 4f);
        using DrawingSession session = PictureDrawing(Checker(8), fonts);
        session.GetLayer("a").Refraction = new WaterRefraction(water) { Strength = 10 };
        session.ExportPng(new Size(160, 90), true);
        NDrawingCounts held = Counts();

        //Act
        water.ReleaseNativeResources();
        NDrawingCounts afterWater = Counts();
        fonts.ReleaseNativeFonts();
        NDrawingCounts afterFonts = Counts();
        session.ExportPng(new Size(160, 90), true);
        NDrawingCounts again = Counts();

        //Assert
        afterWater.Resources.Should().Be(held.Resources - 1);
        afterFonts.DrawingFonts.Should().Be(held.DrawingFonts - 2);
        again.Resources.Should().Be(held.Resources);
        again.DrawingFonts.Should().Be(held.DrawingFonts);
        fonts.ReleaseNativeFonts();
    }

    [Fact]
    public void A_closed_VR_session_holds_no_drawing_natively()
    {
        ulong start = Counts().DrawingsAlive;
        VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        FontRegistry fonts = CbdsFixtureTests.Fonts();
        using DrawingSession first = CbdsDrawings.Build("basic-shapes", fonts);
        using DrawingSession second = CbdsDrawings.Build("text-trains-staggers", fonts);
        using var live = new LivePicture(16, 16);
        using var third = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(64, 64), LayerOpacity = 255 });
        third.AddLayer("live", Color.White);
        third.DrawImage(live.ImageSource, new RectangleF(0, 0, 64, 64));
        Panel a = vr.Panels.Create(Ahead);
        Panel b = vr.Panels.Create(PanelPlacement.Head(1.3f, 0.5f, new Vector2(0.6f, 0.4f)));
        Panel c = vr.Panels.Create(PanelPlacement.Head(1.3f, -0.5f, new Vector2(0.4f, 0.4f)));
        a.Attach(first, 512, 288);
        b.Attach(second, 512, 288);
        c.Attach(third, 64, 64);
        vr.Step(Still);
        NDrawingCounts open = Counts();

        vr.Close();
        NDrawingCounts closed = Counts();

        open.DrawingsAlive.Should().Be(start + 3);
        open.BoundPartsAlive.Should().BeGreaterThanOrEqualTo(1UL);
        closed.DrawingsAlive.Should().Be(start);
        closed.BoundPartsAlive.Should().Be(open.BoundPartsAlive - 1);
        closed.BoundPartsLeaked.Should().Be(0UL);
    }

    [Fact]
    public void A_headless_session_stepped_from_new_threads_keeps_one_set_of_drawings()
    {
        VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        try
        {
            using DrawingSession drawing = CbdsDrawings.Build("tracks-camera-timeline", CbdsFixtureTests.Fonts());
            Panel panel = vr.Panels.Create(Ahead);
            panel.Attach(drawing, 512, 288);
            vr.Step(Still);
            NDrawingCounts first = Counts();
            var rendered = new List<uint>();
            for (int t = 0; t < 6; t++)
            {
                var thread = new Thread(() =>
                {
                    for (int i = 0; i < 3; i++)
                    {
                        drawing.Time = (t * 3 + i + 1) * 0.1;
                        vr.Step(Still);
                        lock (rendered) { rendered.Add(vr.Statistics.DrawingsRendered); }
                    }
                });
                thread.Start();
                thread.Join();
            }
            NDrawingCounts after = Counts();
            IReadOnlyList<VrEvent> events = vr.DispatchEvents();

            rendered.Should().HaveCount(18);
            rendered.Should().AllBeEquivalentTo(1u);
            after.DrawingsAlive.Should().Be(first.DrawingsAlive);
            after.BoundPartsAlive.Should().Be(first.BoundPartsAlive);
            after.BoundPartsLeaked.Should().Be(0UL);
            events.Count(e => e.Kind == VrEventKind.ResourceFailed).Should().Be(0);
        }
        finally
        {
            vr.Close();
        }
    }

    [Fact]
    public void A_large_description_and_what_follows_it_in_one_batch_land_in_the_same_frame()
    {
        VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        try
        {
            //Arrange - a description large enough that making it takes more than the 1 ms command budget
            using var big = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), LayerOpacity = 255, BackgroundFillColor = Color.FromRgb(10, 10, 20) });
            big.AddLayer("dots", Color.White);
            for (int i = 0; i < 6000; i++)
            {
                big.DrawCircle(20 + (i % 100) * 12.4f, 20 + (i / 100) * 11.5f, 4, 2, Color.FromRgb((byte)(i % 255), 160, 220), filled: true);
            }
            using DrawingSession small = CbdsDrawings.Build("basic-shapes", CbdsFixtureTests.Fonts());
            Panel one = vr.Panels.Create(Ahead);
            Panel two = vr.Panels.Create(PanelPlacement.Head(1.3f, 0.6f, new Vector2(0.5f, 0.3f)));

            //Act - in ONE batch: the big description, its clock and attachment, then a second drawing's
            using (vr.Batch())
            {
                one.Attach(big, 1024, 576);
                two.Attach(small, 256, 144);
            }
            vr.Step(Still);
            SessionStatistics first = vr.Statistics;
            RgbaImage eyes = vr.CaptureEyes(EyeSelection.Left);
            Save(eyes, "large-batch-first-frame");

            //Assert - both drawings were drawn in the first frame, though applying the batch overran the budget
            first.DrawingsRendered.Should().Be(2u);
            first.DrawingsAttached.Should().Be(2u);
            first.BatchesWaiting.Should().Be(0u);
            first.CpuApplyMs.Should().BeGreaterThan(1f);
        }
        finally
        {
            vr.Close();
        }
    }

    [Fact]
    public void Renders_without_a_session_share_one_device_and_do_not_disturb_a_running_session()
    {
        VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        try
        {
            FontRegistry fonts = CbdsFixtureTests.Fonts();
            using DrawingSession shown = CbdsDrawings.Build("tracks-camera-timeline", fonts);
            Panel panel = vr.Panels.Create(Ahead);
            panel.Attach(shown, 512, 288);
            vr.Step(Still);
            using DrawingSession exported = CbdsDrawings.Build("basic-shapes", fonts);
            exported.ExportPng(new Size(64, 36), true);
            NDrawingCounts before = Counts();

            //Act - 40 exports on another thread while this one steps the session 90 times
            var failures = new List<Exception>();
            int exports = 0;
            var worker = new Thread(() =>
            {
                try
                {
                    for (int i = 0; i < 40; i++)
                    {
                        byte[] png = exported.ExportPng(new Size(320, 180), true);
                        if (png.Length > 100) { Interlocked.Increment(ref exports); }
                    }
                }
                catch (Exception e)
                {
                    lock (failures) { failures.Add(e); }
                }
            });
            worker.Start();
            var rendered = new List<uint>();
            for (int i = 0; i < 90; i++)
            {
                shown.Time = (i + 1) / 30.0;
                vr.Step(Still);
                rendered.Add(vr.Statistics.DrawingsRendered);
            }
            worker.Join();
            NDrawingCounts after = Counts();
            IReadOnlyList<VrEvent> events = vr.DispatchEvents();

            //Assert
            failures.Should().BeEmpty();
            exports.Should().Be(40);
            rendered.Should().AllBeEquivalentTo(1u);
            events.Count(e => e.Kind == VrEventKind.GraphicsError || e.Kind == VrEventKind.ResourceFailed).Should().Be(0);
            before.ServiceGpu.Should().Be((byte)1);
            after.ServiceGpu.Should().Be((byte)1);
            after.DrawingsAlive.Should().Be(before.DrawingsAlive, "every export's drawing is gone when it returns");
            after.Resources.Should().Be(before.Resources);
        }
        finally
        {
            vr.Close();
        }
    }

    [Fact]
    public void Water_seen_through_a_live_picture_follows_its_writes()
    {
        VrSession vr = OpenGpuSession();
        if (vr == null) { return; }
        try
        {
            //Arrange - the panel's look sees the drawing through water whose heights are a live picture
            using DrawingSession drawing = CbdsDrawings.Build("basic-shapes", CbdsFixtureTests.Fonts());
            using var heights = new LivePicture(64, 36);
            byte[] Flat() => Enumerable.Range(0, 64 * 36).SelectMany(_ => new byte[] { 128, 128, 128, 255 }).ToArray();
            byte[] Waves() => Enumerable.Range(0, 64 * 36).SelectMany(i => { byte v = (byte)(128 + 120 * Math.Sin((i % 64) * 0.6) * Math.Cos((i / 64) * 0.5)); return new[] { v, v, v, (byte)255 }; }).ToArray();
            heights.Write(Flat());
            var look = new SessionRenderOptions { Refraction = new WaterRefraction(WaterSource.Picture(heights.ImageSource, new RectangleF(0, 0, 1280, 720), 6f)) { Strength = 40 } };
            Panel panel = vr.Panels.Create(Ahead);
            panel.Attach(drawing, 1024, 576, look);
            vr.Step(Still);
            vr.Step(Still);
            RgbaImage flat = vr.CaptureEyes(EyeSelection.Left);
            Save(flat, "water-live-picture-flat");

            //Act - only the picture changes (no new description, no new attach)
            heights.Write(Waves());
            vr.Step(Still);
            uint drawn = vr.Statistics.DrawingsRendered;
            RgbaImage waves = vr.CaptureEyes(EyeSelection.Left);
            Save(waves, "water-live-picture-written");

            //Assert - drawn again, and bent by the new heights
            drawn.Should().Be(1u);
            Differing(flat.Pixels, waves.Pixels).Should().BeGreaterThan(2000);
        }
        finally
        {
            vr.Close();
        }
    }
}
