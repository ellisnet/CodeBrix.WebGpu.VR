using System;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Numerics;
using System.Runtime.InteropServices;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Animation;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.SamsungOdyssey;

namespace StereoPanels;

/// <summary>
/// Shows four panels side by side in the world - a MONO panel, and STEREO panels of the library's three forms (two
/// pictures; a pair of drawings; one drawing with depth from its layers' parallax) - with the same layered little scene,
/// so that the wearer can compare their depth and judge its comfort. Push a controller's thumbstick up or down to change
/// the separation (all three stereo panels together); click it to go back to the default.
/// </summary>
internal static class Program
{
    private static volatile bool _stop;

    /// <summary>
    /// A stop signal (Ctrl+C, SIGTERM, SIGHUP): the first asks the frame loop to end so the session closes cleanly (the
    /// controllers' LED rings released); should the program not have ended 10 s later (blocked somewhere), it
    /// ends at once with <paramref name="exitCode"/>; a second signal ends it at once. So a signal always ends the program.
    /// </summary>
    /// <param name="exitCode">The exit code of a forced end (128 + the signal number).</param>
    /// <returns>Whether the system's own termination is to be cancelled (true for the first signal only).</returns>
    private static bool RequestStop(int exitCode)
    {
        if (_stop)
        {
            return false;
        }
        _stop = true;
        _ = System.Threading.Tasks.Task.Delay(TimeSpan.FromSeconds(10)).ContinueWith(_ => Environment.Exit(exitCode), System.Threading.Tasks.TaskScheduler.Default);
        return true;
    }

    private static int Main(string[] args)
    {
        Options options;
        try
        {
            options = Options.Parse(args);
        }
        catch (ArgumentException e)
        {
            Console.Error.WriteLine("error: " + e.Message);
            Console.Error.WriteLine(Options.Usage);
            return 2;
        }
        if (options.Help)
        {
            Console.WriteLine(Options.Usage);
            return 0;
        }
        Console.CancelKeyPress += (_, e) => e.Cancel = RequestStop(130);
        using PosixSignalRegistration term = PosixSignalRegistration.Create(PosixSignal.SIGTERM, c => c.Cancel = RequestStop(143));
        // The program only reads a thumbstick: its controllers give their INPUTS only - no alignment, no tap, nothing
        //  parked or drawn (the library's ControllerUse: no alignment at all, or alignment WITH the ghosts shown -
        //  never alignment without them).
        var sessionOptions = new SessionOptions { Multiview = options.Multiview, ControllerUse = ControllerUse.InputsOnly };
        VrSession vr;
        try
        {
            vr = options.Headless
                ? VrSession.OpenHeadless(new HeadlessOptions { Gpu = true, EyeSize = new System.Drawing.Size(1440, 1600), RenderScale = 1f, Base = sessionOptions })
                : VrSession.Open(SamsungOdysseyProfile.Load(), sessionOptions);
        }
        catch (VrException e)
        {
            Console.Error.WriteLine("error: the session could not be opened: " + e.Message);
            Console.Error.WriteLine("(on Linux the headset's udev rules must be installed first; see the repository's README.md)");
            return 1;
        }
        try
        {
            Run(vr, options);
        }
        finally
        {
            vr.Close();
        }
        return 0;
    }

    private static FrameInput NextFrame(VrSession vr, Options options)
    {
        if (options.Headless)
        {
            return vr.Step(new ScriptedFrame());
        }
        while (!_stop)
        {
            if (vr.TryWaitFrame(TimeSpan.FromMilliseconds(250), out FrameInput input)) { return input; }
            if (vr.State is VrSessionState.Failed or VrSessionState.Closed) { throw new InvalidOperationException("the session ended: " + vr.FailureReason); }
        }
        return null;
    }

    private static void Run(VrSession vr, Options options)
    {
        VrSessionInfo info = vr.Info;
        Console.WriteLine(string.Create(CultureInfo.InvariantCulture, $"session: {(options.Headless ? "headless" : info.HeadsetName)}, {info.DisplayHz:0.##} Hz, multiview {options.Multiview}"));
        vr.Locomotion.Enabled = false;
        FrameInput first = NextFrame(vr, options);
        if (first == null) { return; }

        // Where the panels go: a 2 x 2 grid 2 m ahead of where the head is at the start, upright, facing it.
        Vector3 head = first.Head.Position;
        Vector3 forward = first.Head.Forward;
        forward = Vector3.Normalize(new Vector3(forward.X, 0f, forward.Z));
        Vector3 right = Vector3.Normalize(Vector3.Cross(forward, Vector3.UnitY));
        Vector3 centre = head + forward * 2f;
        var size = new Vector2(1.0f, 0.5625f);
        PanelPlacement At(float across, float up, Vector2 s) => PanelPlacement.WorldFacing(centre + right * across + Vector3.UnitY * up, head, s);

        var stereo = new StereoScene(options.SeparationScale, options.PixelWidth);
        using (vr.Batch())
        {
            bool Shows(string which) => options.Only == null || options.Only == which;
            if (Shows("mono"))
            {
                stereo.Mono = vr.Panels.Create(At(-0.56f, 0.33f, size));
                Label(vr, At(-0.56f, 0.70f, new Vector2(0.9f, 0.07f)), "MONO (ONE PICTURE)");
            }
            if (Shows("1"))
            {
                stereo.Pictures = vr.Panels.Create(At(0.56f, 0.33f, size));
                Label(vr, At(0.56f, 0.70f, new Vector2(0.9f, 0.07f)), "1  TWO PICTURES");
            }
            if (Shows("2"))
            {
                stereo.PairPanel = vr.Panels.Create(At(-0.56f, -0.33f, size));
                Label(vr, At(-0.56f, -0.70f, new Vector2(0.9f, 0.07f)), "2  A PAIR OF DRAWINGS");
            }
            if (Shows("3"))
            {
                stereo.Depth = vr.Panels.Create(At(0.56f, -0.33f, size));
                Label(vr, At(0.56f, -0.70f, new Vector2(0.9f, 0.07f)), "3  ONE DRAWING, LAYERS AT DEPTH");
            }
            stereo.Build(vr);
        }
        Console.WriteLine("showing, 2 m ahead, upper left: MONO - the layered scene flat on its panel (for comparison)");
        Console.WriteLine("                    upper right: FORM 1 - two RGBA pictures: dots far behind, a red disc behind, a frame on the surface, a cyan bar in front");
        Console.WriteLine("                    lower left : FORM 2 - a pair of drawings, each layer moved by hand per eye (a white mark names each eye's own drawing: left eye top left, right eye top right)");
        Console.WriteLine("                    lower right: FORM 3 - one drawing drawn per eye: stars (parallax 2) and hills (1.2) behind, the ball (0.6) just behind, the frame (0) on the surface, the diamond (-0.5) in front");
        Console.WriteLine("controls: switch a controller on and use its thumbstick at once (no alignment): up/down = more/less separation (0 = flat, negative = turned round); click = the default; without controllers it stays as given");
        Console.WriteLine("all three stereo panels show the same depths: forms 1 and 2 use the separation form 3 is drawn with (the library's limits applied to all three)");
        stereo.Report();

        double endAt = first.Time + options.Seconds;
        double lastReport = first.Time;
        ulong frames = 0, missedAtStart = vr.Statistics.MissedFrames;
        float lastGpu = 0f, maxGpu = 0f;
        var wall = Stopwatch.StartNew();
        FrameInput input = first;
        while (!_stop && (options.Seconds <= 0 || input.Time < endAt))
        {
            input = NextFrame(vr, options);
            if (input == null) { break; }
            frames++;
            SessionStatistics st = vr.Statistics;
            if (st.DrawingsRendered > 0)
            {
                lastGpu = st.DrawingsGpuMs;
                maxGpu = MathF.Max(maxGpu, st.DrawingsGpuMs);
            }
            // The thumbstick of any controller that is ready: up more separation, down less; a click the default.
            float push = 0f;
            bool reset = false;
            foreach (HandInput hand in input.Hands)
            {
                if (hand.Status != HandStatus.Ready) { continue; }
                if (MathF.Abs(hand.Thumbstick.Y) > 0.5f) { push = hand.Thumbstick.Y; }
                reset |= hand.Held(ControllerButtons.ThumbstickClick);
            }
            if (reset) { stereo.SetScale(vr, 1f); }
            else if (push != 0f) { stereo.Nudge(vr, push * input.Dt); }
            // The animation moves at 45 frames a second (every other display frame): half the redraws.
            if (frames % 2 == 0) { stereo.Tick(vr, input.Time - first.Time); }
            stereo.FollowAppliedSeparation(vr);
            vr.DispatchEvents();
            if (input.Time - lastReport >= 1.0)
            {
                lastReport = input.Time;
                Console.WriteLine(string.Create(CultureInfo.InvariantCulture, $"[{input.Time,6:0.0} s] frames {frames}, late frames {st.MissedFrames - missedAtStart}, 2D GPU {lastGpu:0.00} ms (max {maxGpu:0.00}), separation x{stereo.Scale:0.00}"));
                foreach (string line in stereo.DepthLines()) { Console.WriteLine("           " + line); }
            }
        }
        SessionStatistics end = vr.Statistics;
        Console.WriteLine(string.Create(CultureInfo.InvariantCulture, $"summary: {frames} frames in {wall.Elapsed.TotalSeconds:0.0} s, {end.MissedFrames - missedAtStart} late frames, 2D GPU {lastGpu:0.00} ms last / {maxGpu:0.00} ms max per frame with redraws"));
        if (options.Capture != null)
        {
            Directory.CreateDirectory(options.Capture);
            RgbaImage both = vr.CaptureEyes(EyeSelection.SideBySide);
            using Image<Rgba32> png = Image.LoadPixelData<Rgba32>(both.Pixels, both.Width, both.Height, null);
            string path = Path.Combine(options.Capture, "stereo-panels-both-eyes.png");
            png.SaveAsPng(path);
            Console.WriteLine("capture: " + path);
        }
    }

    private static void Label(VrSession vr, PanelPlacement placement, string text)
    {
        Panel label = vr.Panels.Create(placement);
        label.SetText(new TextPanel(text) { LetterHeight = 28f, PlateColor = new Color4(0f, 0f, 0f, 0.6f) });
    }
}

/// <summary>The four panels and what they show; the separation they share.</summary>
internal sealed class StereoScene
{
    private const int PictureWidth = 512;
    private const int PictureHeight = 288;
    // The panels: 1 m wide, about 2 m away
    private const float PanelWidth = 1.0f;
    private const float NominalDistance = 2.0f;
    private DrawingSession _mono, _depth, _left, _right;
    // The separation forms 1 and 2 are drawn with (drawing units): form 3's applied one once known
    private float _handSeparation = float.NaN;

    public StereoScene(float scale, int pixelWidth)
    {
        Scale = scale;
        _width = pixelWidth;
        _height = Math.Max(1, pixelWidth * 9 / 16);
    }

    // The drawings' texture size on the panels (each redraw's GPU cost grows with it)
    private readonly int _width;
    private readonly int _height;

    public Panel Mono { get; set; }

    public Panel Pictures { get; set; }

    public Panel PairPanel { get; set; }

    public Panel Depth { get; set; }

    /// <summary>The separation as a multiple of the library's default (2 % of the drawing's width).</summary>
    public float Scale { get; private set; }

    /// <summary>The separation asked for, drawing units.</summary>
    private float Separation => Scale * StereoDrawingOptions.DefaultSeparationFraction * Scenes.Calibration.Width;

    public void Build(VrSession vr)
    {
        _mono = Scenes.Build();
        _depth = Scenes.Build();
        Mono?.Attach(_mono, _width, _height);
        Depth?.Attach(_depth, new StereoDrawingOptions { EyeSeparation = Separation }, _width, _height);
        ApplyHandMade(vr, Limited(Separation));
    }

    // The separation the library's limits allow (what form 3 is drawn with), worked out here for forms 1 and 2
    //  until form 3's applied value is read back (or when form 3 is not shown)
    private static float Limited(float separation)
    {
        float largest = StereoDrawingOptions.LargestSeparation(PanelWidth, Scenes.Calibration.Width, NominalDistance, 2f);
        return Math.Clamp(separation, -largest, largest);
    }

    /// <summary>The animation's time (all drawings at once; the pair's right eye follows its left natively).</summary>
    public void Tick(VrSession vr, double seconds)
    {
        using (vr.Batch())
        {
            _mono.Time = seconds;
            _depth.Time = seconds;
            if (_left != null) { _left.Time = seconds; }
        }
    }

    /// <summary>Forms 1 and 2 drawn with the separation form 3 was drawn with (so all three show the same depths).</summary>
    public void FollowAppliedSeparation(VrSession vr)
    {
        StereoDrawingState state = Depth?.StereoDrawingState;
        float applied = state?.AppliedSeparation ?? Limited(Separation);
        if (state != null && state.RequestedSeparation != Separation) { return; }
        if (MathF.Abs(applied - _handSeparation) > 1e-3f) { ApplyHandMade(vr, applied); }
    }

    // Forms 1 and 2 at a separation (drawing units)
    private void ApplyHandMade(VrSession vr, float separation)
    {
        _handSeparation = separation;
        using (vr.Batch())
        {
            float shiftPixels = separation * 0.5f * PictureWidth / Scenes.Calibration.Width;
            Pictures?.SetStereoPixels(Scenes.Picture(PictureWidth, PictureHeight, -shiftPixels), Scenes.Picture(PictureWidth, PictureHeight, shiftPixels), PictureWidth, PictureHeight);
            if (PairPanel == null) { return; }
            // The pair: the same scene with each layer moved by hand per eye (what form 3 does natively).
            DrawingSession left = Scenes.Build(-separation * 0.5f, "L"), right = Scenes.Build(separation * 0.5f, "R");
            left.Time = _mono.Time;
            PairPanel.AttachStereo(left, right, _width, _height);
            _left?.Dispose();
            _right?.Dispose();
            (_left, _right) = (left, right);
        }
    }

    public void Nudge(VrSession vr, float amount) => SetScale(vr, Scale + amount);

    public void SetScale(VrSession vr, float scale)
    {
        // Steps of a quarter: at most a few changes a second while the stick is held.
        float stepped = MathF.Round(Math.Clamp(scale, -3f, 3f) * 4f) / 4f;
        if (stepped == MathF.Round(Scale * 4f) / 4f)
        {
            Scale = Math.Clamp(scale, -3f, 3f);
            return;
        }
        Scale = stepped;
        Depth?.Attach(_depth, new StereoDrawingOptions { EyeSeparation = Separation }, _width, _height);
        if (Depth == null) { ApplyHandMade(vr, Limited(Separation)); }
        Report();
    }

    public void Report()
    {
        float limit = StereoDrawingOptions.LargestSeparation(PanelWidth, Scenes.Calibration.Width, NominalDistance, 2f);
        Console.WriteLine(string.Create(CultureInfo.InvariantCulture, $"separation x{Scale:0.00} of the default = {Separation:0.0} drawing units asked for ({Separation / Scenes.Calibration.Width * 100f:0.0} % of the width); the library's limits for the stars (parallax 2) at {NominalDistance:0} m: {limit:0.0} units (x{limit / (StereoDrawingOptions.DefaultSeparationFraction * Scenes.Calibration.Width):0.00})"));
    }

    /// <summary>What each stereo panel shows now: the separation in use and the largest disparities in degrees.</summary>
    public string[] DepthLines()
    {
        var lines = new System.Collections.Generic.List<string>();
        StereoDrawingState state = Depth?.StereoDrawingState;
        float distance = state?.ViewingDistance ?? NominalDistance;
        float Degrees(float metres) => MathF.Atan(metres / distance) * 180f / MathF.PI;
        if (state != null)
        {
            lines.Add(string.Create(CultureInfo.InvariantCulture, $"form 3: requested {state.RequestedSeparation:0.0} units, APPLIED {state.AppliedSeparation:0.0} (native), behind {state.BehindDegrees:0.00} deg, in front {state.FrontDegrees:0.00} deg at {state.ViewingDistance:0.00} m, eyes {state.EyeSeparation * 1000f:0} mm, limited: {state.Limited}"));
        }
        if (!float.IsNaN(_handSeparation))
        {
            // Each layer's disparity is its depth times the separation: positive behind the surface, negative in front.
            float mpu = PanelWidth / Scenes.Calibration.Width;
            if (PairPanel != null)
            {
                float far = 2f * _handSeparation * mpu, near = -0.5f * _handSeparation * mpu;
                lines.Add(string.Create(CultureInfo.InvariantCulture, $"form 2: {_handSeparation:0.0} units by hand: behind {Degrees(MathF.Max(0f, MathF.Max(far, near))):0.00} deg, in front {Degrees(MathF.Max(0f, -MathF.Min(far, near))):0.00} deg"));
            }
            if (Pictures != null)
            {
                float shift = _handSeparation * 0.5f * PictureWidth / Scenes.Calibration.Width;
                float px = PanelWidth / PictureWidth;
                float dots = 2f * MathF.Round(shift * 2f) * px, bar = -2f * MathF.Round(shift * 0.5f) * px;
                lines.Add(string.Create(CultureInfo.InvariantCulture, $"form 1: dots {2f * MathF.Round(shift * 2f):0} px, bar {-2f * MathF.Round(shift * 0.5f):0} px (right - left): behind {Degrees(MathF.Max(0f, MathF.Max(dots, bar))):0.00} deg, in front {Degrees(MathF.Max(0f, -MathF.Min(dots, bar))):0.00} deg"));
            }
        }
        return lines.ToArray();
    }
}
