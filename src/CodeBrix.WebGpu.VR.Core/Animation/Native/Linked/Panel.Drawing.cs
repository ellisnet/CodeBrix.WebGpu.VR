using System;
using System.Collections.Generic;
using System.Linq;
using System.Text;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation;
using CodeBrix.WebGpu.VR.Animation.Native.Linked;
using CodeBrix.WebGpu.VR.Animation.Water;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// 2D DRAWINGS ON A PANEL (compiled with the 2D contract): a <see cref="DrawingSession"/> shown on
/// the panel, drawn natively into a texture of the panel's chosen pixel size and shown in both eyes.
/// </summary>
/// <remarks>
/// <para>
/// WHAT CROSSES: the session's whole DESCRIPTION, sent when it is attached, by <see cref="DrawingSession.Commit"/>,
/// and - after the session changed (<see cref="DrawingSession.DrawingChanged"/>) - at the end of the outermost
/// <see cref="VrSession.Batch"/> of the thread, before a headless <see cref="VrSession.Step"/> and when
/// <see cref="VrSession.DispatchEvents"/> runs. Pictures, documents and stroke sets cross once each, by handle.
/// </para>
/// <para>
/// TIME: every track, binding and time window is evaluated natively at the drawing's CLOCK each frame: the session's
/// <see cref="DrawingSession.Time"/> (each change is sent, cheaply, without the description), or its
/// <see cref="DrawingSession.Playback"/> controller, whose play, pause, seek, speed and loop commands are sent as they
/// happen and whose <c>Time</c> follows the native clock at each <see cref="VrSession.DispatchEvents"/>. Cues are
/// raised by <see cref="DrawingCue"/>.
/// </para>
/// <para>
/// ONE FRAME: what a commit sends - the live pictures it names, the description, its clock and the attachment - goes in
/// ONE batch, and every drawing's waiting changes are sent together in one batch (at the end of the outermost
/// <see cref="VrSession.Batch"/>, before a headless <see cref="VrSession.Step"/>, in <see cref="VrSession.DispatchEvents"/>).
/// A batch is applied whole, in one frame: a description and everything after it in the same batch show in the same
/// frame. The price of a very large description (thousands of shapes, made into a drawing in more than the frame's
/// 1 ms command budget) is that frame's update taking longer - on the headset it can miss a refresh (the runtime shows
/// the previous frame again); batches committed after it wait for the next frame. Commit large drawings while a loading
/// display is up, or keep them smaller.
/// </para>
/// <para>
/// COST: the drawing is drawn into its texture ONLY in frames where its description, its time, its look or the size
/// changed and the panel is shown (a still or paused drawing costs nothing per frame; see
/// <see cref="SessionStatistics.DrawingsRendered"/>). A redraw costs GPU time on top of the scene's - on the
/// development laptop's integrated GPU, at 1024 x 1024, about 1.1 ms for a text panel, 1.2 ms for an animated SVG,
/// 3.2 ms for a Lottie animation and 10 ms for a big painted stroke set; at 2048 x 2048 three to four times that. The
/// default size is <see cref="DefaultDrawingPixels"/> on the panel's longer side; choose a smaller one for busy
/// animations.
/// </para>
/// </remarks>
public sealed partial class Panel
{
    /// <summary>The pixels of a drawing's texture on the panel's longer side when no size is given (1024).</summary>
    public const int DefaultDrawingPixels = 1024;

    private readonly object _drawingLocker = new object();
    private NativeSessionDrawings.Link _first;
    private NativeSessionDrawings.Link _second;
    private NativeSessionDrawings.Link _right;
    private NativeSessionDrawings.Link _rightSecond;
    private StereoDrawingOptions _stereoOptions;

    /// <summary>The drawing the panel shows (the wipe's first one), or null.</summary>
    public DrawingSession Drawing => _first?.Session;

    /// <summary>The second drawing of a wipe the panel shows, or null.</summary>
    public DrawingSession WipeDrawing => _second?.Session;

    /// <summary>The RIGHT eye's drawing of a stereo pair the panel shows (<see cref="AttachStereo"/>; <see cref="Drawing"/>
    /// is then the left eye's), or null.</summary>
    public DrawingSession RightDrawing => _right?.Session;

    /// <summary>The right eye's second drawing of a stereo pair's wipe (<see cref="AttachStereoWipe"/>), or null.</summary>
    public DrawingSession RightWipeDrawing => _rightSecond?.Session;

    /// <summary>The options of the drawing drawn per eye with depth the panel shows (null otherwise).</summary>
    public StereoDrawingOptions StereoDrawing => _stereoOptions;

    /// <summary>
    /// What the panel's drawing WITH DEPTH was last drawn with, as the native frame loop applied it: the separation asked
    /// for and the one applied, the limits that scaled it down, the largest disparities in degrees (null: the panel shows
    /// no drawing with depth, or it has not been drawn yet).
    /// </summary>
    public unsafe StereoDrawingState StereoDrawingState
    {
        get
        {
            if (_stereoOptions == null) { return null; }
            var n = new NStereoState { Size = (uint)sizeof(NStereoState) };
            NativeCall.Check(NativeMethods.cbhmd_panel_stereo_state(session.Native, Handle, &n), "Reading a stereo panel's state");
            return n.Frame == 0 ? null : new StereoDrawingState(n.Frame, n.Requested, n.Applied, (StereoLimits)n.Limited, n.BehindDeg, n.FrontDeg, n.ViewingDistance, n.EyeSeparation, n.MetresPerUnit, n.MaxDisparityDeg);
        }
    }

    /// <summary>The width of the drawing's texture, pixels (0 while the panel shows no drawing).</summary>
    public int DrawingPixelWidth { get; private set; }

    /// <summary>The height of the drawing's texture, pixels (0 while the panel shows no drawing).</summary>
    public int DrawingPixelHeight { get; private set; }

    /// <summary>
    /// Raised (on the thread that calls <see cref="VrSession.DispatchEvents"/>) when the time of a drawing this panel
    /// shows enters or leaves a cue of its timeline, or its playback (not looping) reaches the end.
    /// </summary>
    public event EventHandler<DrawingCueEventArgs> DrawingCue;

    internal void RaiseDrawingCue(DrawingCueEventArgs e) => DrawingCue?.Invoke(this, e);

    /// <summary>The native clock of the drawing the panel shows as the last frame left it (null: no drawing, or no frame yet).</summary>
    public DrawingClockState DrawingClock => _first?.ReadClock();

    /// <summary>The native clock of the RIGHT eye's drawing of a stereo pair as the last frame left it (null: no pair, or
    /// no frame yet); with <see cref="StereoClocks.Together"/> it is always the left one's.</summary>
    public DrawingClockState RightDrawingClock => _right?.ReadClock();

    /// <summary>
    /// Shows a drawing on the panel: its description is sent now (with the resources it names), then drawn into a
    /// texture of <paramref name="pixelWidth"/> x <paramref name="pixelHeight"/> pixels (the session's calibrated
    /// space fitted in, aspect kept and centred) and shown in both eyes. 0 for either: <see cref="DefaultDrawingPixels"/>
    /// on the panel's longer side, the other side by the panel's aspect. Replaces what the panel showed.
    /// </summary>
    /// <param name="session">The drawing.</param>
    /// <param name="pixelWidth">The texture's width, pixels (0: default; at most 4096).</param>
    /// <param name="pixelHeight">The texture's height, pixels (0: default; at most 4096).</param>
    /// <param name="options">How it looks on this panel (paint, effects, blend, opacity), or null for as authored.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="session"/> is null.</exception>
    /// <exception cref="InvalidOperationException">Thrown when something in the drawing cannot cross (the message says what).</exception>
    public void Attach(DrawingSession session, int pixelWidth = 0, int pixelHeight = 0, SessionRenderOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(session);
        AttachDrawings(session, null, null, pixelWidth, pixelHeight, options, null, Mono);
    }

    /// <summary>
    /// Shows ONE drawing WITH DEPTH (form 3 of the stereo panels): drawn once per eye with the view stepped sideways, so
    /// each layer's parallax becomes how far behind (or in front of) the panel's surface it is seen - the convention, the
    /// default separation and the comfort limit are on <see cref="StereoDrawingOptions"/>. Otherwise as
    /// <see cref="Attach(DrawingSession, int, int, SessionRenderOptions)"/>; drawn twice only in frames where the drawing
    /// changed; a separation of 0 is a mono drawing (one redraw).
    /// </summary>
    /// <param name="session">The drawing.</param>
    /// <param name="stereo">The separation and viewing distance (a copy is taken).</param>
    /// <param name="pixelWidth">The texture's width, pixels (0: default; at most 4096).</param>
    /// <param name="pixelHeight">The texture's height, pixels (0: default; at most 4096).</param>
    /// <param name="options">How it looks on this panel (applied to both eyes), or null for as authored.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="session"/> or <paramref name="stereo"/> is null.</exception>
    /// <example>
    /// <code>
    /// panel.Attach(scene, new StereoDrawingOptions());                         // the default, modest depth
    /// panel.Attach(scene, new StereoDrawingOptions { EyeSeparation = 20f });   // deeper (held to the comfort limit)
    /// </code>
    /// </example>
    public void Attach(DrawingSession session, StereoDrawingOptions stereo, int pixelWidth = 0, int pixelHeight = 0, SessionRenderOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(session);
        ArgumentNullException.ThrowIfNull(stereo);
        AttachDrawings(session, null, null, pixelWidth, pixelHeight, options, null, Shift(stereo));
    }

    /// <summary>
    /// Shows a PAIR of drawings (form 2 of the stereo panels): <paramref name="left"/> to the left eye and
    /// <paramref name="right"/> to the right eye on the same rectangle - built by the application to differ (for example
    /// with some parts of an animated scene moved a little to the side in one of them), so what they show seems to lie in
    /// front of or behind the surface. Each eye is drawn again only when ITS drawing changed. With
    /// <see cref="StereoClocks.Together"/> (the default) the right drawing runs on the left one's clock: one call - the
    /// left drawing's <c>Time</c>, or a command of its <c>Playback</c> - sets, plays, pauses or seeks both in the same
    /// frame, so the eyes never show different times. <see cref="DrawingCue"/> is raised for each eye's drawing
    /// (<see cref="DrawingCueEventArgs.Session"/> says which).
    /// </summary>
    /// <param name="left">The left eye's drawing.</param>
    /// <param name="right">The right eye's drawing (another session of the same calibrated size).</param>
    /// <param name="pixelWidth">The textures' width, pixels (0: default).</param>
    /// <param name="pixelHeight">The textures' height, pixels (0: default).</param>
    /// <param name="options">How both look on this panel, or null for as authored.</param>
    /// <param name="clocks">Whether the eyes keep one time (the default) or each its own.</param>
    /// <exception cref="ArgumentNullException">Thrown when a drawing is null.</exception>
    /// <exception cref="ArgumentException">Thrown when both are the same session (that is a mono drawing: use
    /// <see cref="Attach(DrawingSession, int, int, SessionRenderOptions)"/>, or
    /// <see cref="Attach(DrawingSession, StereoDrawingOptions, int, int, SessionRenderOptions)"/> for depth from its layers),
    /// or their calibrated sizes differ (their pictures would not line up).</exception>
    /// <example>
    /// <code>
    /// panel.AttachStereo(leftScene, rightScene);
    /// leftScene.Playback = new PlaybackController(timeline);   // the right eye follows its clock
    /// leftScene.Playback.Play();
    /// </code>
    /// </example>
    public void AttachStereo(DrawingSession left, DrawingSession right, int pixelWidth = 0, int pixelHeight = 0, SessionRenderOptions options = null, StereoClocks clocks = StereoClocks.Together)
    {
        ArgumentNullException.ThrowIfNull(left);
        ArgumentNullException.ThrowIfNull(right);
        CheckPair(left, right, nameof(right));
        AttachDrawings(left, null, null, pixelWidth, pixelHeight, options, null, Pair(right, null, clocks));
    }

    /// <summary>
    /// Shows a WIPE between two STEREO PAIRS of drawings: the left eye sees the wipe from <paramref name="firstLeft"/> to
    /// <paramref name="secondLeft"/>, the right eye from <paramref name="firstRight"/> to <paramref name="secondRight"/>,
    /// with the same edge (on the surface). Otherwise as <see cref="AttachWipe(DrawingSession, DrawingSession, SessionWipe, int, int, SessionRenderOptions, SessionRenderOptions)"/>
    /// and <see cref="AttachStereo"/>.
    /// </summary>
    /// <param name="firstLeft">The left eye's drawing before the wipe.</param>
    /// <param name="firstRight">The right eye's drawing before the wipe.</param>
    /// <param name="secondLeft">The left eye's drawing the wipe reveals.</param>
    /// <param name="secondRight">The right eye's drawing the wipe reveals.</param>
    /// <param name="wipe">The wipe.</param>
    /// <param name="pixelWidth">The textures' width, pixels (0: default).</param>
    /// <param name="pixelHeight">The textures' height, pixels (0: default).</param>
    /// <param name="firstOptions">How the first pair looks, or null.</param>
    /// <param name="secondOptions">How the second pair looks, or null.</param>
    /// <param name="clocks">Whether each right drawing keeps its left drawing's time (the default) or its own.</param>
    /// <exception cref="ArgumentNullException">Thrown when a drawing or the wipe is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the four drawings are not four different sessions, or a pair's
    /// calibrated sizes differ.</exception>
    public void AttachStereoWipe(DrawingSession firstLeft, DrawingSession firstRight, DrawingSession secondLeft, DrawingSession secondRight, SessionWipe wipe,
        int pixelWidth = 0, int pixelHeight = 0, SessionRenderOptions firstOptions = null, SessionRenderOptions secondOptions = null, StereoClocks clocks = StereoClocks.Together)
    {
        ArgumentNullException.ThrowIfNull(firstLeft);
        ArgumentNullException.ThrowIfNull(firstRight);
        ArgumentNullException.ThrowIfNull(secondLeft);
        ArgumentNullException.ThrowIfNull(secondRight);
        ArgumentNullException.ThrowIfNull(wipe);
        var all = new HashSet<DrawingSession>(ReferenceEqualityComparer.Instance) { firstLeft, firstRight, secondLeft, secondRight };
        if (all.Count != 4) { throw new ArgumentException("A wipe between two stereo pairs needs four different drawings (each eye's first and second).", nameof(secondRight)); }
        CheckPair(firstLeft, firstRight, nameof(firstRight));
        CheckPair(secondLeft, secondRight, nameof(secondRight));
        AttachDrawings(firstLeft, secondLeft, wipe, pixelWidth, pixelHeight, firstOptions, secondOptions, Pair(firstRight, secondRight, clocks));
    }

    // A stereo pair's two drawings: different sessions whose calibrated spaces line up
    private static void CheckPair(DrawingSession left, DrawingSession right, string name)
    {
        if (ReferenceEquals(left, right))
        {
            throw new ArgumentException("A stereo pair needs a different drawing for each eye: one drawing for both is a mono drawing (Attach), and depth from one drawing's layers is Attach with StereoDrawingOptions.", name);
        }
        if (left.CalibrationSize != right.CalibrationSize)
        {
            throw new ArgumentException($"The two eyes' drawings must have the same calibrated size so their pictures line up (left {left.CalibrationSize.Width} x {left.CalibrationSize.Height}, right {right.CalibrationSize.Width} x {right.CalibrationSize.Height}).", name);
        }
    }

    /// <summary>
    /// Shows a WIPE between two drawings on the panel: the first where the wipe's edge has not passed, the second where
    /// it has (each at its own clock). Change the wipe's progress by calling this again (each call is a command and
    /// draws once).
    /// </summary>
    /// <param name="first">The drawing shown before the wipe.</param>
    /// <param name="second">The drawing the wipe reveals.</param>
    /// <param name="wipe">The wipe: progress, edge, softness.</param>
    /// <param name="pixelWidth">The texture's width, pixels (0: default).</param>
    /// <param name="pixelHeight">The texture's height, pixels (0: default).</param>
    /// <param name="firstOptions">How the first looks, or null.</param>
    /// <param name="secondOptions">How the second looks, or null.</param>
    /// <exception cref="ArgumentNullException">Thrown when a drawing or the wipe is null.</exception>
    /// <exception cref="ArgumentException">Thrown when both drawings are the same.</exception>
    public void AttachWipe(DrawingSession first, DrawingSession second, SessionWipe wipe, int pixelWidth = 0, int pixelHeight = 0,
        SessionRenderOptions firstOptions = null, SessionRenderOptions secondOptions = null)
    {
        ArgumentNullException.ThrowIfNull(first);
        ArgumentNullException.ThrowIfNull(second);
        ArgumentNullException.ThrowIfNull(wipe);
        if (ReferenceEquals(first, second)) { throw new ArgumentException("A wipe needs two different drawings.", nameof(second)); }
        AttachDrawings(first, second, wipe, pixelWidth, pixelHeight, firstOptions, secondOptions, Mono);
    }

    /// <summary>
    /// A WIPE between two drawings, each drawn WITH DEPTH (form 3 of the stereo panels; see
    /// <see cref="StereoDrawingOptions"/>): both drawings are drawn once per eye with the view stepped sideways, each
    /// layer by its parallax; the wipe's edge lies on the surface. Otherwise as
    /// <see cref="AttachWipe(DrawingSession, DrawingSession, SessionWipe, int, int, SessionRenderOptions, SessionRenderOptions)"/>.
    /// </summary>
    /// <param name="first">The drawing shown before the wipe.</param>
    /// <param name="second">The drawing the wipe reveals.</param>
    /// <param name="wipe">The wipe: progress, edge, softness.</param>
    /// <param name="stereo">The separation and viewing distance (a copy is taken).</param>
    /// <param name="pixelWidth">The texture's width, pixels (0: default).</param>
    /// <param name="pixelHeight">The texture's height, pixels (0: default).</param>
    /// <param name="firstOptions">How the first looks, or null.</param>
    /// <param name="secondOptions">How the second looks, or null.</param>
    /// <exception cref="ArgumentNullException">Thrown when a drawing, the wipe or <paramref name="stereo"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when both drawings are the same.</exception>
    public void AttachWipe(DrawingSession first, DrawingSession second, SessionWipe wipe, StereoDrawingOptions stereo, int pixelWidth = 0, int pixelHeight = 0,
        SessionRenderOptions firstOptions = null, SessionRenderOptions secondOptions = null)
    {
        ArgumentNullException.ThrowIfNull(first);
        ArgumentNullException.ThrowIfNull(second);
        ArgumentNullException.ThrowIfNull(wipe);
        ArgumentNullException.ThrowIfNull(stereo);
        if (ReferenceEquals(first, second)) { throw new ArgumentException("A wipe needs two different drawings.", nameof(second)); }
        AttachDrawings(first, second, wipe, pixelWidth, pixelHeight, firstOptions, secondOptions, Shift(stereo));
    }

    // What a panel shows of drawings per eye: mono, a pair (the right eye's drawings and whether they keep the left
    //  ones' clocks) or one drawing shifted per eye (a copy of the options)
    private readonly record struct StereoRequest(StereoContent Kind, DrawingSession Right, DrawingSession RightSecond, StereoClocks Clocks, StereoDrawingOptions Options);

    private static readonly StereoRequest Mono = new StereoRequest(StereoContent.None, null, null, StereoClocks.Together, null);

    private static StereoRequest Pair(DrawingSession right, DrawingSession rightSecond, StereoClocks clocks)
    {
        if (!Enum.IsDefined(clocks)) { throw new ArgumentOutOfRangeException(nameof(clocks)); }
        return new StereoRequest(StereoContent.DrawingPair, right, rightSecond, clocks, null);
    }

    private static StereoRequest Shift(StereoDrawingOptions o)
    {
        var copy = new StereoDrawingOptions { EyeSeparation = o.EyeSeparation, ViewingDistance = o.ViewingDistance, MaximumDisparityDegrees = o.MaximumDisparityDegrees, LimitDisparity = o.LimitDisparity };
        // A separation of 0 is a mono drawing.
        return copy.EyeSeparation == 0f ? Mono : new StereoRequest(StereoContent.DrawingWithDepth, null, null, StereoClocks.Together, copy);
    }

    /// <summary>Shows no drawing any more (the panel is hidden until it gets other content).</summary>
    public unsafe void Detach()
    {
        bool had;
        lock (_drawingLocker) { had = _first != null; }
        if (!had) { return; }
        NativeCall.Check(NativeMethods.cbhmd_panel_drawing_attach(session.Native, Handle, null, null, 0, null, 0, null, 0), "Taking a drawing off a panel");
        ForgetDrawings();
    }

    // Shows something else now, or goes away: the drawings are let go (the native side already let go of them)
    partial void OnOtherContent() => ForgetDrawings();

    private void ForgetDrawings()
    {
        NativeSessionDrawings.Link first, second, right, rightSecond;
        lock (_drawingLocker)
        {
            first = _first;
            second = _second;
            right = _right;
            rightSecond = _rightSecond;
            _first = null;
            _second = null;
            _right = null;
            _rightSecond = null;
            _stereoOptions = null;
            _stereoContent = StereoContent.None;
            DrawingPixelWidth = 0;
            DrawingPixelHeight = 0;
        }
        first?.RemovePanel(this);
        second?.RemovePanel(this);
        right?.RemovePanel(this);
        rightSecond?.RemovePanel(this);
    }

    private unsafe void AttachDrawings(DrawingSession first, DrawingSession second, SessionWipe wipe, int pixelWidth, int pixelHeight,
        SessionRenderOptions firstOptions, SessionRenderOptions secondOptions, StereoRequest stereo)
    {
        if (pixelWidth < 0 || pixelHeight < 0 || pixelWidth > 4096 || pixelHeight > 4096)
        {
            throw new ArgumentOutOfRangeException(nameof(pixelWidth), "A drawing's texture is 1 to 4096 pixels a side (0 for the default).");
        }
        (int width, int height) = DrawingSize(pixelWidth, pixelHeight);
        NativeSessionDrawings drawings = NativeSessionDrawings.Of(session);
        NativeSessionDrawings.Link a = drawings.LinkOf(first);
        NativeSessionDrawings.Link b = second == null ? null : drawings.LinkOf(second);
        NativeSessionDrawings.Link rightLink = stereo.Right == null ? null : drawings.LinkOf(stereo.Right);
        NativeSessionDrawings.Link rightSecondLink = stereo.RightSecond == null ? null : drawings.LinkOf(stereo.RightSecond);
        NativeSessionDrawings.Link[] links = { a, b, rightLink, rightSecondLink };
        foreach (NativeSessionDrawings.Link link in links) { link?.AddPanel(this); }
        var names = new StringBuilder();
        var dashes = new List<float>();
        var refractions = new List<WaterRefraction>();
        var n = new NDrawingAttach
        {
            Size = (uint)sizeof(NDrawingAttach),
            Width = (uint)width,
            Height = (uint)height,
            Drawing = a.Handle,
            Second = b?.Handle ?? 0,
            Look = Look(firstOptions, names, dashes, refractions),
            SecondLook = Look(secondOptions, names, dashes, refractions),
            Right = rightLink?.Handle ?? 0,
            RightSecond = rightSecondLink?.Handle ?? 0,
            Stereo = stereo.Kind switch { StereoContent.DrawingPair => 1u, StereoContent.DrawingWithDepth => 2u, _ => 0u },
            Flags = (stereo.Kind == StereoContent.DrawingPair && stereo.Clocks == StereoClocks.Together ? 1u : 0u)
                | (stereo.Kind == StereoContent.DrawingWithDepth && !stereo.Options.EyeSeparation.HasValue ? 2u : 0u)
                | (stereo.Kind == StereoContent.DrawingWithDepth && !stereo.Options.LimitDisparity ? 4u : 0u),
            EyeSeparation = stereo.Options?.EyeSeparation ?? 0f,
            ViewingDistance = stereo.Options?.ViewingDistance ?? 0f,
            MaxDisparityDeg = stereo.Options?.MaximumDisparityDegrees ?? 0f,
        };
        if (wipe != null)
        {
            n.WipeProgress = wipe.Progress;
            n.WipeEdge = (uint)wipe.Edge.Kind;
            n.WipeAngle = wipe.Edge.AngleDegrees;
            n.WipeCenter = new NVec2 { X = wipe.Edge.Center.X, Y = wipe.Edge.Center.Y };
            n.WipeSoftness = wipe.Softness;
        }
        byte[] pool = Encoding.UTF8.GetBytes(names.ToString());
        float[] dashArray = dashes.ToArray();
        CodeBrix.WebGpu.VR.Animation.Cbds.DrawingDescription refractionDescription = RefractionDescription(refractions, a.Session.CalibrationSize);
        byte[] refractionBlob = refractionDescription?.Blob ?? Array.Empty<byte>();
        try
        {
            using (session.Batch())
            {
                foreach (NativeSessionDrawings.Link link in links) { link?.Flush(); }
                // Water seen through a LIVE picture follows its writes: the picture goes to this session (once) and
                //  the native side reads the refraction description again with it at each redraw
                if (refractionDescription != null) { drawings.SendLivePictures(refractionDescription.Slots); }
                fixed (byte* p = pool)
                fixed (float* d = dashArray)
                fixed (byte* r = refractionBlob)
                {
                    NativeCall.Check(NativeMethods.cbhmd_panel_drawing_attach(session.Native, Handle, &n, p, (uint)pool.Length, d, (uint)dashArray.Length, r, (ulong)refractionBlob.Length), "Showing a drawing on a panel");
                }
            }
        }
        catch
        {
            // Let go of a drawing this call brought (one the panel showed already stays)
            NativeSessionDrawings.Link[] shown = { _first, _second, _right, _rightSecond };
            foreach (NativeSessionDrawings.Link link in new HashSet<NativeSessionDrawings.Link>(links.Where(l => l != null)))
            {
                if (Array.IndexOf(shown, link) < 0) { link.RemovePanel(this); }
            }
            throw;
        }
        NativeSessionDrawings.Link[] old;
        lock (_drawingLocker)
        {
            old = new[] { _first, _second, _right, _rightSecond };
            _first = a;
            _second = b;
            _right = rightLink;
            _rightSecond = rightSecondLink;
            _stereoOptions = stereo.Options;
            _stereoContent = stereo.Kind;
            DrawingPixelWidth = width;
            DrawingPixelHeight = height;
        }
        foreach (NativeSessionDrawings.Link link in new HashSet<NativeSessionDrawings.Link>(old.Where(l => l != null)))
        {
            if (Array.IndexOf(links, link) < 0) { link.RemovePanel(this); }
        }
    }

    // The texture's size: as given, else the default on the panel's longer side and the other by its aspect
    private (int Width, int Height) DrawingSize(int pixelWidth, int pixelHeight)
    {
        float w = Math.Max(1e-6f, Placement.Size.X), h = Math.Max(1e-6f, Placement.Size.Y);
        if (pixelWidth > 0 && pixelHeight > 0) { return (pixelWidth, pixelHeight); }
        if (pixelWidth > 0) { return (pixelWidth, Math.Clamp((int)MathF.Round(pixelWidth * h / w), 1, 4096)); }
        if (pixelHeight > 0) { return (Math.Clamp((int)MathF.Round(pixelHeight * w / h), 1, 4096), pixelHeight); }
        return w >= h
            ? (DefaultDrawingPixels, Math.Clamp((int)MathF.Round(DefaultDrawingPixels * h / w), 1, DefaultDrawingPixels))
            : (Math.Clamp((int)MathF.Round(DefaultDrawingPixels * w / h), 1, DefaultDrawingPixels), DefaultDrawingPixels);
    }

    private static uint Packed(Color c)
    {
        Rgba32 p = c.ToRgba32();
        return p.R | ((uint)p.G << 8) | ((uint)p.B << 16) | ((uint)p.A << 24);
    }

    // The looks' refractions as a description of their own (a layer per refraction; its uploaded resources sent once,
    //  its LIVE pictures - water made from a picture the application keeps writing - left to the session, which
    //  follows their writes): the native side reads each layer's refraction from it; null when no look has one
    private static CodeBrix.WebGpu.VR.Animation.Cbds.DrawingDescription RefractionDescription(List<WaterRefraction> refractions, Size calibration)
    {
        if (refractions.Count == 0) { return null; }
        using var holder = new DrawingSession(new DrawingSessionOptions { CalibrationSize = calibration });
        for (int i = 0; i < refractions.Count; i++)
        {
            holder.AddLayer("refraction " + i, default(DrawingColor)).Refraction = refractions[i];
        }
        CodeBrix.WebGpu.VR.Animation.Cbds.DrawingDescription d = CodeBrix.WebGpu.VR.Animation.Cbds.DrawingDescription.Capture(holder);
        NativeDrawingResources.Upload(d.Slots, liveSnapshots: false);
        return d;
    }

    // A look as the native side takes it; its authored layers' names appended to the call's pool, its line paint's
    //  dash pattern to the call's dash array, its refraction to the call's refraction description (one layer each)
    private static NDrawingLook Look(SessionRenderOptions o, StringBuilder names, List<float> dashes, List<WaterRefraction> refractions)
    {
        var look = new NDrawingLook { IncludeBackground = 1, Effects = 1, Opacity = 1f };
        if (o == null) { return look; }
        if (o.RefractionValue != null)
        {
            refractions.Add(o.RefractionValue);
            look.RefractionLayer = (byte)refractions.Count;
        }
        look.Effects = o.Effects ? (byte)1 : (byte)0;
        look.Blend = (uint)o.BlendMode;
        look.Opacity = o.Opacity;
        look.Paint = (uint)o.Paint.Kind;
        if (o.Paint.Kind == SessionPaintKind.Line)
        {
            LinePaint line = o.Paint.LinePaint;
            float[] pattern = line.Stroke.GetDashPattern();
            look.LineDashFirst = (uint)dashes.Count;
            look.LineDashCount = (uint)pattern.Length;
            look.LineDashOffset = line.Stroke.DashOffset;
            dashes.AddRange(pattern);
            look.LineWidth = line.Stroke.Width;
            look.LineCap = (uint)line.Stroke.Cap;
            look.LineJoin = (uint)line.Stroke.Join;
            look.LineMiterLimit = line.Stroke.MiterLimit;
            look.LineWidthMode = (uint)line.Stroke.WidthMode;
            look.LineColor = Packed(line.Color);
            look.HasLineFill = line.Fill.HasValue ? (byte)1 : (byte)0;
            look.LineFill = line.Fill.HasValue ? Packed(line.Fill.Value) : 0;
        }
        int start = Encoding.UTF8.GetByteCount(names.ToString());
        foreach (string layer in o.AuthoredLayers)
        {
            names.Append(layer).Append('\0');
        }
        look.AuthoredOffset = (uint)start;
        look.AuthoredLen = (uint)(Encoding.UTF8.GetByteCount(names.ToString()) - start);
        return look;
    }
}
