using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using CodeBrix.WebGpu.VR;
using CodeBrix.Imaging.Fonts;
using CodeBrix.WebGpu.VR.Graphics.Text;
using Font = CodeBrix.WebGpu.VR.Graphics.Text.Font;
using ForestGame.Present;
using ForestGame.Rules.Present;

namespace ForestGame.App;

/// <summary>What a game session is made of besides the VR session (<see cref="GameSession.Create"/>).</summary>
public sealed record GameParts
{
    /// <summary>How the game is set up.</summary>
    public GameSetup Setup { get; init; } = new GameSetup();

    /// <summary>The asset folder (null: none; placeholder boxes and the dot font).</summary>
    public string Assets { get; init; }

    /// <summary>Draw placeholder boxes even with the asset folder.</summary>
    public bool Placeholder { get; init; }

    /// <summary>Visual quality.</summary>
    public Quality Quality { get; init; } = new Quality();

    /// <summary>The sounds (null: silent).</summary>
    public ISounds Sounds { get; init; }

    /// <summary>Where lines go (null: nowhere).</summary>
    public Action<string> Say { get; init; }

    /// <summary>Load the start under the library's loading display (default true; false only for the diagnostic
    /// <c>--diagnostic-no-loading-display</c>, which measures a start the old way: the world shown while it loads).</summary>
    public bool LoadingDisplay { get; init; } = true;
}

/// <summary>
/// The forest game on a VR session (live or headless): the visuals, the heads-up display, the
/// sounds and the rules, and the update that joins them to the session's frames. The caller owns
/// the session and calls <see cref="Update"/> once per snapshot.
/// </summary>
public sealed class GameSession : IDisposable
{
    private readonly Action<string> _say;
    private double _nextStatus = 1.0;

    private GameSession(VrSession vr, ForestApp app, Action<string> say)
    {
        Vr = vr;
        App = app;
        _say = say;
    }

    /// <summary>The VR session.</summary>
    public VrSession Vr { get; }

    /// <summary>The game.</summary>
    public ForestApp App { get; }

    /// <summary>The font the game's text uses (null: the library's dot font).</summary>
    public Font Font { get; private set; }

    /// <summary>
    /// Builds the game on <paramref name="vr"/> UNDER THE LIBRARY'S LOADING DISPLAY ("LOADING..." on
    /// a dark field; a live session is opened with it up, so its first frame is already the field):
    /// reads the Doto fonts and hands the library its own text's font, loads every model and texture
    /// of the forest (or the placeholder boxes), makes the heads-up display and sets the library up
    /// (menu, walking), then asks the library to end the display once all of it is ready. The library
    /// loads at full speed meanwhile, warms what would stall on first use, and fades into the forest;
    /// the controllers' activation flow starts then. The game's rules and clock start with the first
    /// update after the display has begun to fade (<see cref="Update"/>).
    /// </summary>
    /// <param name="vr">The session.</param>
    /// <param name="parts">What the game is made of.</param>
    /// <returns>The game session.</returns>
    public static GameSession Create(VrSession vr, GameParts parts)
    {
        ArgumentNullException.ThrowIfNull(vr);
        parts ??= new GameParts();
        Action<string> say = parts.Say ?? (_ => { });
        // (A session opened with the loading display has it already; this asks again with the same look.)
        if (parts.LoadingDisplay)
        {
            vr.Loading.Begin(new LoadingOptions { FadeIn = TimeSpan.Zero });
        }
        Font font = null;
        if (parts.Assets != null && File.Exists(Path.Combine(parts.Assets, GameAssets.FontFile)))
        {
            font = Font.FromFile(Path.Combine(parts.Assets, GameAssets.FontFile));
        }
        // The library's own text (activation plate, hints, connection messages, menu, loading line)
        // in Doto too: its variable font made at the game's weight.
        // (Given at the session's open when the program could: then its first frame was already in Doto.)
        Font interfaceFont = vr.InterfaceFont ?? GameAssets.InterfaceFont(parts.Assets);
        if (interfaceFont != null)
        {
            if (!ReferenceEquals(vr.InterfaceFont, interfaceFont)) { vr.InterfaceFont = interfaceFont; }
            say(string.Create(CultureInfo.InvariantCulture, $"the library's own text: {interfaceFont.FamilyName} at weight {GameAssets.InterfaceWeight:0} (axes {string.Join(", ", interfaceFont.VariationAxes)})"));
        }
        SceneVisuals visuals;
        if (parts.Assets != null && !parts.Placeholder)
        {
            var models = new ModelVisuals(vr, parts.Assets, parts.Quality);
            models.LoadAll();
            say(string.Create(CultureInfo.InvariantCulture, $"visuals: models read and sent in {models.LoadSeconds:0.0} s"));
            visuals = models;
        }
        else
        {
            visuals = new PlaceholderVisuals(vr);
        }
        var hud = new Hud(vr, parts.Setup.Settings.Hud, new HudText(font));
        var app = new ForestApp(vr, parts.Setup, visuals, parts.Sounds ?? new SilentSounds(), hud, say);
        using (vr.Batch())
        {
            app.Start();
        }
        if (parts.LoadingDisplay)
        {
            CollectLoadingGarbage();
            vr.Loading.EndWhenReady();
        }
        return new GameSession(vr, app, say) { Font = font };
    }

    /// <summary>
    /// Collects the garbage a load leaves (the decoded pictures and glTF buffers: hundreds of megabytes) while the
    /// loading display still covers the world, so that the collection does not come seconds later while the world is
    /// shown. A full, compacting collection takes every core for a moment, and the library's render thread then loses its
    /// CPU (MEASURED on the headset on 2026-12-03: after a temple's load, seconds of missed refreshes with the render
    /// thread's update taking up to 0.4 ms on average where it takes 0.01 ms).
    /// </summary>
    public static void CollectLoadingGarbage()
    {
        System.Runtime.GCSettings.LargeObjectHeapCompactionMode = System.Runtime.GCLargeObjectHeapCompactionMode.CompactOnce;
        GC.Collect(2, GCCollectionMode.Forced, blocking: true, compacting: true);
        GC.WaitForPendingFinalizers();
    }

    /// <summary>
    /// Whether the game is held: the library's loading display covers the world and is not yet fading
    /// out (at the start, and while the transport's white holds for a temple to load). The rules, the
    /// game's clock and the heads-up display wait meanwhile; the sounds go on.
    /// </summary>
    public bool Held { get; private set; }

    /// <summary>
    /// One update for <paramref name="input"/>: the library's events are taken (and their
    /// callbacks raised), the game updates, and everything it changed goes to the library in
    /// one batch. Once a second the status lines are written.
    /// </summary>
    /// <param name="input">The newest snapshot.</param>
    /// <returns>False when the game is held under the loading display (<see cref="Held"/>; only the
    /// library's events were taken).</returns>
    public bool Update(FrameInput input)
    {
        IReadOnlyList<VrEvent> events = Vr.DispatchEvents();
        LoadingPhase phase = Vr.Loading.State.Phase;
        Held = phase is LoadingPhase.FadingIn or LoadingPhase.Loading or LoadingPhase.Warming;
        if (Held)
        {
            App.UpdateHeld(input, events);
            return false;
        }
        using (Vr.Batch())
        {
            App.Update(input, events);
        }
        if (App.GameTime >= _nextStatus)
        {
            _nextStatus = Math.Floor(App.GameTime) + 1.0;
            foreach (string line in StatusLines(input))
            {
                _say(line);
            }
        }
        return true;
    }

    /// <summary>The once-a-second status lines: the frame rate, late frames, GPU and CPU times, render scale, then the game's lines.</summary>
    /// <param name="input">The newest snapshot.</param>
    /// <returns>The lines.</returns>
    public IEnumerable<string> StatusLines(FrameInput input)
    {
        SessionStatistics s = Vr.Statistics;
        yield return string.Create(CultureInfo.InvariantCulture,
            $"[{App.GameTime,6:0.0} s] frames {s.Frames}, late frames {s.MissedFrames}, GPU scene {s.GpuMsMean:0.00} ms (max {s.GpuMsMax:0.00}) at render scale {s.RenderScale:0.00} (lowest {s.RenderScaleLowest:0.00}), library update {s.CpuUpdateMs:0.00} ms record {s.CpuRecordMs:0.00} ms, {s.ModelsDrawn} of {s.ModelInstances} models drawn, {s.ModelTrianglesPerEye} triangles per eye");
        if (s.PassTimesMeasured)
        {
            yield return string.Create(CultureInfo.InvariantCulture,
                $"           GPU ms by stage (frame {s.PassFrame}): {(s.EyesInOnePass ? $"both eyes in one pass {s.LeftEyeMs:0.00}" : $"left eye {s.LeftEyeMs:0.00}, right eye {s.RightEyeMs:0.00}")}, before the eyes {s.BeforeEyesMs:0.00}, panels {s.PanelsMs:0.00}, tone and bloom {s.ToneAndBloomMs:0.00}, water capture {s.WaterCaptureMs:0.00}, interface {s.InterfaceMs:0.00}, lens correction {s.LensCorrectionMs:0.00}");
        }
        foreach (string line in App.StatusLines())
        {
            yield return "           " + line;
        }
    }

    /// <summary>The summary lines at the end: the session's statistics and the game's.</summary>
    /// <returns>The lines.</returns>
    public IEnumerable<string> SummaryLines()
    {
        if (!Vr.IsClosed())
        {
            SessionStatistics s = Vr.Statistics;
            LoadingState l = Vr.Loading.State;
            yield return string.Create(CultureInfo.InvariantCulture,
                $"session: {s.Frames} frames, {s.MissedFrames} frame(s) a refresh or more late after the warm-up ({s.MissedFramesLoading} of them while the loading display was up, {s.MissedFrames - s.MissedFramesLoading} with the world shown), render scale lowest {s.RenderScaleLowest:0.00}; {l.Completed} loading display(s), the last {l.LastDuration.TotalSeconds:0.00} s");
        }
        foreach (string line in App.SummaryLines())
        {
            yield return line;
        }
    }

    /// <inheritdoc />
    public void Dispose()
    {
        App.Visuals.Dispose();
        if (App.Sounds is IDisposable d)
        {
            d.Dispose();
        }
    }
}

/// <summary>Helpers on the session.</summary>
internal static class VrSessionExtensions
{
    /// <summary>Whether the session is closed (its members would throw).</summary>
    /// <param name="vr">The session.</param>
    /// <returns>True when closed.</returns>
    public static bool IsClosed(this VrSession vr)
    {
        try
        {
            return vr.State is VrSessionState.Closed or VrSessionState.Failed;
        }
        catch (ObjectDisposedException)
        {
            return true;
        }
    }
}
