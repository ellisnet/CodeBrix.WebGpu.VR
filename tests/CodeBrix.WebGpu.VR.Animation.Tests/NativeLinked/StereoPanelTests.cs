using System;
using System.Collections.Generic;
using System.IO;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.Imaging.Formats.Png;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Native.Linked;
using CodeBrix.WebGpu.VR.Interop;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.NativeLinked;

/// <summary>
/// STEREO PANELS through the C# API, headless with the machine's GPU (each test passes without one, saying so), in both
/// stereo rendering modes: two pictures (<see cref="Panel.SetStereoPixels"/>), a pair of drawings
/// (<see cref="Panel.AttachStereo"/>, <see cref="StereoPairPanel"/>, their clocks kept together), one drawing with depth
/// (<see cref="StereoDrawingOptions"/>), wipes, the refusals and the release of every native drawing. Captures are written
/// to CODEBRIX_VR_CAPTURE_DIR/csharp-proofs-stereo when it is set.
/// </summary>
public class StereoPanelTests
{
    private static PanelPlacement Ahead => PanelPlacement.Head(1.2f, 0f, new Vector2(0.8f, 0.4f));

    private static readonly ScriptedFrame Still = new ScriptedFrame();

    private static VrSession Open(MultiviewMode multiview)
    {
        try
        {
            return VrSession.OpenHeadless(new HeadlessOptions { Gpu = true, EyeSize = new System.Drawing.Size(800, 800), RenderScale = 1f, Base = new SessionOptions { Multiview = multiview } });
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
        string folder = Path.Combine(named, "csharp-proofs-stereo");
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

    private static int Largest(byte[] a, byte[] b)
    {
        int n = 0;
        for (int i = 0; i < a.Length; i++) { n = Math.Max(n, Math.Abs(a[i] - b[i])); }
        return n;
    }

    private static Rgba32 At(RgbaImage image, int x, int y)
    {
        int i = (y * image.Width + x) * 4;
        return new Rgba32(image.Pixels[i], image.Pixels[i + 1], image.Pixels[i + 2], image.Pixels[i + 3]);
    }

    // A picture of one colour
    private static byte[] Filled(int w, int h, byte r, byte g, byte b)
    {
        var p = new byte[w * h * 4];
        for (int i = 0; i < p.Length; i += 4) { p[i] = r; p[i + 1] = g; p[i + 2] = b; p[i + 3] = 255; }
        return p;
    }

    // A drawing of 400 x 200 units: a plate on the surface, marks at parallax 0, 1 and 2 (each in its own band)
    private static DrawingSession Layered(float shiftRightMark = 0f)
    {
        var s = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(400, 200), LayerOpacity = 255 });
        DrawingLayer plate = s.AddLayer("plate", Color.White);
        plate.Parallax = 0f;
        s.ActiveLayer = plate;
        s.DrawRectangle(0, 0, 400, 200, color: Color.FromRgba(20, 24, 40, 220), filled: true);
        (float Parallax, Color Color)[] marks = { (0f, Color.White), (1f, Color.Yellow), (2f, Color.Red) };
        for (int i = 0; i < marks.Length; i++)
        {
            DrawingLayer layer = s.AddLayer("parallax " + marks[i].Parallax, Color.White);
            layer.Parallax = marks[i].Parallax;
            // (A layer added is not the active one: the shapes must be drawn on THIS layer to get its depth - the
            //  first version of this test drew everything on the plate and so never saw depth.)
            s.ActiveLayer = layer;
            s.DrawRectangle(100 + 60 * i + shiftRightMark, 20 + 55 * i, 30, 40, color: marks[i].Color, filled: true);
        }
        return s;
    }

    [Theory]
    [InlineData(MultiviewMode.Off)]
    [InlineData(MultiviewMode.On)]
    public void Two_pictures_show_each_eye_its_own(MultiviewMode mode)
    {
        using VrSession vr = Open(mode);
        if (vr == null) { return; }
        using Panel panel = vr.Panels.Create(Ahead);

        panel.SetStereoPixels(Filled(64, 32, 200, 30, 30), Filled(64, 32, 30, 60, 200), 64, 32);
        vr.Step(Still);
        RgbaImage left = vr.CaptureEyes(EyeSelection.Left);
        RgbaImage right = vr.CaptureEyes(EyeSelection.Right);
        Save(vr.CaptureEyes(EyeSelection.SideBySide), "two-pictures-" + mode);

        panel.IsStereo.Should().BeTrue();
        panel.StereoContent.Should().Be(StereoContent.Pictures);
        Rgba32 l = At(left, left.Width / 2, left.Height / 2), r = At(right, right.Width / 2, right.Height / 2);
        (l.R > 120 && l.B < 90).Should().BeTrue($"the left eye sees red ({l})");
        (r.B > 120 && r.R < 90).Should().BeTrue($"the right eye sees blue ({r})");

        // One eye changes; then one picture makes it mono again
        panel.SetEyePixels(StereoEye.Right, Filled(64, 32, 30, 200, 30), 64, 32);
        vr.Step(Still);
        Rgba32 g = At(vr.CaptureEyes(EyeSelection.Right), right.Width / 2, right.Height / 2);
        (g.G > 120 && g.R < 90).Should().BeTrue($"the right eye's new picture ({g})");
        Largest(vr.CaptureEyes(EyeSelection.Left).Pixels, left.Pixels).Should().Be(0, "the left eye kept its picture");
        panel.SetPixels(Filled(64, 32, 200, 30, 30), 64, 32);
        vr.Step(Still);
        panel.IsStereo.Should().BeFalse();
        Rgba32 m = At(vr.CaptureEyes(EyeSelection.Right), right.Width / 2, right.Height / 2);
        (m.R > 120 && m.B < 90).Should().BeTrue($"mono again: the right eye sees the one picture ({m})");
    }

    [Theory]
    [InlineData(MultiviewMode.Off)]
    [InlineData(MultiviewMode.On)]
    public void A_pair_of_drawings_shows_each_eye_its_drawing_with_their_clocks_together(MultiviewMode mode)
    {
        using VrSession vr = Open(mode);
        if (vr == null) { return; }
        using DrawingSession left = Layered();
        using DrawingSession right = Layered(shiftRightMark: 8f);
        using StereoPairPanel pair = vr.Panels.CreateStereoPair(Ahead, left, right, 800, 400);
        vr.Step(Still);
        uint first = vr.Statistics.DrawingsRendered;
        vr.Step(Still);
        uint idle = vr.Statistics.DrawingsRendered;
        RgbaImage l = vr.CaptureEyes(EyeSelection.Left), r = vr.CaptureEyes(EyeSelection.Right);
        Save(vr.CaptureEyes(EyeSelection.SideBySide), "pair-" + mode);

        // Only the right eye's drawing changes: one redraw
        right.DrawRectangle(10, 150, 30, 30, color: Color.Cyan, filled: true);
        vr.Step(Still);
        uint oneEye = vr.Statistics.DrawingsRendered;

        // Clocks together: the left plays, the right follows
        left.Playback = new PlaybackController(2.0, 30) { IsLooping = true };
        right.Playback = new PlaybackController(2.0, 30) { IsLooping = true };
        pair.Play();
        var equal = new List<bool>();
        for (int i = 0; i < 20; i++)
        {
            vr.Step(Still);
            equal.Add(pair.Panel.DrawingClock.Time == pair.Panel.RightDrawingClock.Time);
        }
        pair.Seek(0.5);
        pair.Pause();
        vr.Step(Still);
        vr.DispatchEvents();

        first.Should().Be(2u, "both eyes drawn in the first frame");
        idle.Should().Be(0u, "an unchanged pair costs nothing");
        oneEye.Should().Be(1u, "only the eye whose drawing changed is drawn");
        Differing(l.Pixels, r.Pixels).Should().BeGreaterThan(100, "the eyes see different drawings");
        equal.Should().AllBeEquivalentTo(true);
        pair.Panel.DrawingClock.Time.Should().Be(0.5);
        pair.Panel.RightDrawingClock.Time.Should().Be(0.5);
        pair.Panel.StereoContent.Should().Be(StereoContent.DrawingPair);
        pair.Panel.RightDrawing.Should().BeSameAs(right);
    }

    // The first column of the eye image where a mark of this colour shows (the mark's left edge)
    private static int LeftEdge(RgbaImage image, Func<Rgba32, bool> isMark)
    {
        int best = int.MaxValue;
        for (int y = 0; y < image.Height; y++)
        {
            for (int x = 0; x < image.Width && x < best; x++)
            {
                if (isMark(At(image, x, y))) { best = x; break; }
            }
        }
        return best;
    }

    private static readonly Func<Rgba32, bool> White = p => p.R > 235 && p.G > 235 && p.B > 235;
    private static readonly Func<Rgba32, bool> Yellow = p => p.R > 220 && p.G > 220 && p.B < 60;
    private static readonly Func<Rgba32, bool> Red = p => p.R > 220 && p.G < 60 && p.B < 60;

    // Each mark's disparity in eye pixels (right - left), parallax 0, 1, 2
    private static (int P0, int P1, int P2) Disparities(VrSession vr)
    {
        RgbaImage l = vr.CaptureEyes(EyeSelection.Left), r = vr.CaptureEyes(EyeSelection.Right);
        return (LeftEdge(r, White) - LeftEdge(l, White), LeftEdge(r, Yellow) - LeftEdge(l, Yellow), LeftEdge(r, Red) - LeftEdge(l, Red));
    }

    /// <summary>
    /// A LIVE-LIKE check of form 3 through the C# API (what the first live check on the headset showed missing): a session
    /// opened with the loading display up, a world panel 2 m ahead made and given a drawing with depth under it, the
    /// display ended; then each layer's disparity between the two eyes must grow with its parallax, the state must
    /// show the separation applied, and a separation change must show in the pictures and the state.
    /// </summary>
    [Theory]
    [InlineData(MultiviewMode.Off)]
    [InlineData(MultiviewMode.On)]
    public void A_drawing_with_depth_shows_each_layer_at_its_depth_and_follows_a_separation_change(MultiviewMode mode)
    {
        VrSession vr;
        try
        {
            vr = VrSession.OpenHeadless(new HeadlessOptions { Gpu = true, EyeSize = new System.Drawing.Size(1440, 1600), RenderScale = 1f, Base = new SessionOptions { Multiview = mode, Loading = new LoadingOptions() } });
        }
        catch (VrException e) when (e.Status == VrStatus.Gpu)
        {
            Console.WriteLine("SKIPPED (no GPU): " + e.Message);
            return;
        }
        using (vr)
        {
            FrameInput first = vr.Step(Still);
            Vector3 head = first.Head.Position;
            using Panel panel = vr.Panels.Create(PanelPlacement.WorldFacing(head + new Vector3(0f, 0f, -2f), head, new Vector2(1.0f, 0.5f)));
            using DrawingSession drawing = Layered();
            panel.Attach(drawing, new StereoDrawingOptions { EyeSeparation = 8f }, 800, 400);
            vr.Loading.EndWhenReady();
            for (int i = 0; i < 300 && vr.Loading.IsActive; i++) { vr.Step(Still); }
            vr.Loading.IsActive.Should().BeFalse("the loading display has gone");
            vr.Step(Still);
            (int P0, int P1, int P2) small = Disparities(vr);
            StereoDrawingState smallState = panel.StereoDrawingState;
            Save(vr.CaptureEyes(EyeSelection.SideBySide), "live-like-depth-8-" + mode);

            panel.Attach(drawing, new StereoDrawingOptions { EyeSeparation = 16f }, 800, 400);
            vr.Step(Still);
            (int P0, int P1, int P2) large = Disparities(vr);
            StereoDrawingState largeState = panel.StereoDrawingState;
            Save(vr.CaptureEyes(EyeSelection.SideBySide), "live-like-depth-16-" + mode);

            // 800 px for 400 units on a 1 m panel at 2 m: 2.5 mm a unit; 8 units at parallax 1 = 20 mm = 0.57 degrees
            small.P1.Should().BeGreaterThan(small.P0 + 3, $"parallax 1 behind the surface ({small})");
            small.P2.Should().BeGreaterThan(small.P1 + 3, $"parallax 2 further behind ({small})");
            (large.P2 - large.P0).Should().BeGreaterThan((small.P2 - small.P0) + 4, $"a larger separation, more depth ({small} -> {large})");
            large.P0.Should().BeInRange(small.P0 - 1, small.P0 + 1, "the surface stays where it is");
            smallState.Should().NotBeNull();
            smallState.RequestedSeparation.Should().Be(8f);
            smallState.AppliedSeparation.Should().Be(8f);
            smallState.Limited.Should().Be(StereoLimits.None);
            smallState.ViewingDistance.Should().BeInRange(1.9f, 2.1f);
            smallState.MetresPerUnit.Should().BeApproximately(1f / 400f, 1e-5f);
            smallState.BehindDegrees.Should().BeApproximately(MathF.Atan(2f * 8f * 0.0025f / smallState.ViewingDistance) * 180f / MathF.PI, 0.01f);
            // 16 units put the parallax-2 mark 80 mm behind: beyond the eye separation, so held at it
            largeState.Limited.Should().Be(StereoLimits.EyeSeparation);
            largeState.AppliedSeparation.Should().BeApproximately(largeState.EyeSeparation / (2f * 0.0025f), 0.01f);
        }
    }

    [Theory]
    [InlineData(MultiviewMode.Off)]
    [InlineData(MultiviewMode.On)]
    public void One_drawing_with_depth_is_drawn_twice_only_when_it_changed(MultiviewMode mode)
    {
        using VrSession vr = Open(mode);
        if (vr == null) { return; }
        using Panel panel = vr.Panels.Create(Ahead);
        using DrawingSession drawing = Layered();

        panel.Attach(drawing, new StereoDrawingOptions { EyeSeparation = 8f }, 800, 400);
        vr.Step(Still);
        uint first = vr.Statistics.DrawingsRendered;
        vr.Step(Still);
        uint idle = vr.Statistics.DrawingsRendered;
        RgbaImage l = vr.CaptureEyes(EyeSelection.Left), r = vr.CaptureEyes(EyeSelection.Right);
        Save(vr.CaptureEyes(EyeSelection.SideBySide), "depth-" + mode);
        drawing.Time = 0.25;
        vr.Step(Still);
        uint changed = vr.Statistics.DrawingsRendered;
        panel.Attach(drawing, new StereoDrawingOptions { EyeSeparation = 0f }, 800, 400);
        vr.Step(Still);
        uint mono = vr.Statistics.DrawingsRendered;
        bool monoStereo = panel.IsStereo;
        panel.Attach(drawing, new StereoDrawingOptions(), 800, 400);
        vr.Step(Still);

        first.Should().Be(2u);
        idle.Should().Be(0u);
        changed.Should().Be(2u, "a change draws both eyes");
        mono.Should().Be(1u, "separation 0 is one picture");
        monoStereo.Should().BeFalse();
        panel.StereoContent.Should().Be(StereoContent.DrawingWithDepth);
        panel.StereoDrawing.EyeSeparation.Should().BeNull("the default separation");
        Differing(l.Pixels, r.Pixels).Should().BeGreaterThan(100);
    }

    [Fact]
    public void Wipes_between_stereo_drawings_work()
    {
        using VrSession vr = Open(MultiviewMode.Auto);
        if (vr == null) { return; }
        using Panel panel = vr.Panels.Create(Ahead);
        using DrawingSession a = Layered(), b = Layered(4f), c = Layered(12f), d = Layered(16f);

        panel.AttachWipe(a, b, new SessionWipe(0.5f, WipeEdge.Line(0f), 8f), new StereoDrawingOptions { EyeSeparation = 6f }, 800, 400);
        vr.Step(Still);
        uint shifted = vr.Statistics.DrawingsRendered;
        panel.AttachStereoWipe(a, b, c, d, new SessionWipe(0.5f, WipeEdge.Line(0f), 8f), 800, 400);
        vr.Step(Still);
        uint pair = vr.Statistics.DrawingsRendered;
        Save(vr.CaptureEyes(EyeSelection.SideBySide), "pair-wipe");

        shifted.Should().Be(2u);
        pair.Should().Be(2u);
        panel.WipeDrawing.Should().BeSameAs(c);
        panel.RightWipeDrawing.Should().BeSameAs(d);
    }

    [Fact]
    public void Combinations_without_meaning_are_refused_by_name()
    {
        using VrSession vr = Open(MultiviewMode.Auto);
        if (vr == null) { return; }
        using Panel panel = vr.Panels.Create(Ahead);
        using DrawingSession a = Layered(), b = Layered();
        using var other = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(100, 100) });

        Action same = () => panel.AttachStereo(a, a);
        Action sizes = () => panel.AttachStereo(a, other);
        Action four = () => panel.AttachStereoWipe(a, b, a, other, new SessionWipe(0.5f, WipeEdge.Line(0f), 0f));
        Action nan = () => new StereoDrawingOptions { EyeSeparation = float.NaN };
        Action far = () => new StereoDrawingOptions { ViewingDistance = -1f };
        Action zeroLimit = () => new StereoDrawingOptions { MaximumDisparityDegrees = 0f };

        same.Should().Throw<ArgumentException>().Which.Message.Should().Contain("a different drawing for each eye");
        sizes.Should().Throw<ArgumentException>().Which.Message.Should().Contain("same calibrated size");
        four.Should().Throw<ArgumentException>().Which.Message.Should().Contain("four different drawings");
        nan.Should().Throw<ArgumentOutOfRangeException>();
        far.Should().Throw<ArgumentOutOfRangeException>();
        zeroLimit.Should().Throw<ArgumentOutOfRangeException>();
        // 0.8 m, 400 units (2 mm a unit), 1.2 m: 2 degrees is 41.9 mm, more than the 63 mm eye separation? no: less - it rules
        StereoDrawingOptions.LargestSeparation(0.8f, 400, 1.2f, 2f).Should().BeApproximately(1.2f * MathF.Tan(2f * MathF.PI / 180f) / (2f * 0.002f), 1e-3f);
        // Without the setting only the eye separation behind: 63 mm
        StereoDrawingOptions.LargestSeparation(0.8f, 400, 1.2f, 2f, 0.063f, 0f).Should().BeApproximately(0.063f / (2f * 0.002f), 1e-3f);
    }

    [Fact]
    public void The_attach_struct_has_the_headers_stereo_layout()
    {
        System.Runtime.InteropServices.Marshal.SizeOf<NDrawingAttach>().Should().Be(224);
        System.Runtime.InteropServices.Marshal.OffsetOf<NDrawingAttach>(nameof(NDrawingAttach.MaxDisparityDeg)).ToInt32().Should().Be(216);
        System.Runtime.InteropServices.Marshal.SizeOf<NStereoState>().Should().Be(48);
        System.Runtime.InteropServices.Marshal.OffsetOf<NStereoState>(nameof(NStereoState.Requested)).ToInt32().Should().Be(16);
        System.Runtime.InteropServices.Marshal.OffsetOf<NDrawingAttach>(nameof(NDrawingAttach.Right)).ToInt32().Should().Be(184);
        System.Runtime.InteropServices.Marshal.OffsetOf<NDrawingAttach>(nameof(NDrawingAttach.Stereo)).ToInt32().Should().Be(200);
        System.Runtime.InteropServices.Marshal.OffsetOf<NDrawingAttach>(nameof(NDrawingAttach.EyeSeparation)).ToInt32().Should().Be(208);
        System.Runtime.InteropServices.Marshal.OffsetOf<NDrawingAttach>(nameof(NDrawingAttach.ViewingDistance)).ToInt32().Should().Be(212);
    }

    [Fact]
    public void A_stereo_panel_releases_its_native_drawings()
    {
        ulong start = LinkedDrawingNative.DebugCounts().DrawingsAlive;
        using VrSession vr = Open(MultiviewMode.Auto);
        if (vr == null) { return; }
        using DrawingSession a = Layered(), b = Layered(4f), c = Layered();
        Panel p = vr.Panels.Create(Ahead);
        Panel q = vr.Panels.Create(PanelPlacement.Head(1.5f, 0.4f, new Vector2(0.4f, 0.2f)));
        p.AttachStereo(a, b, 400, 200);
        q.Attach(c, new StereoDrawingOptions(), 400, 200);
        vr.Step(Still);
        ulong held = LinkedDrawingNative.DebugCounts().DrawingsAlive;

        p.Dispose();
        q.SetPixels(Filled(8, 8, 1, 2, 3), 8, 8);
        vr.Step(Still);
        ulong after = LinkedDrawingNative.DebugCounts().DrawingsAlive;

        held.Should().Be(start + 3);
        after.Should().Be(start);
    }
}
