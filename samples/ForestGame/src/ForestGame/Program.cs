using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Profiles;
using CodeBrix.WebGpu.VR.SamsungOdyssey;
using ForestGame.App;
using ForestGame.Headless;
using ForestGame.Present;
using ForestGame.Rules.Present;
using ForestGame.Rules.Settings;
using ForestGame.Sound.Game;
using ForestGame.Sound.Manifest;
using ForestGame.Sound.Output;

namespace ForestGame;

/// <summary>
/// The forest game: an Oregon forest with animals to find by their sounds, pick up with both
/// hands and hand to the Avian, who flies above; 100 points take the player to one of four
/// temples. A port of the Rust game onto CodeBrix.WebGpu.VR: the rules and the sound in C#, the
/// headset, tracking and rendering in the VR library.
/// </summary>
public static class Program
{
    private static volatile bool _stop;

    /// <summary>
    /// A stop signal (Ctrl+C, SIGTERM, SIGHUP): the first asks the frame loop to end so the session closes cleanly (the
    /// controllers' LED rings released); should the program not have ended 120 s later (blocked somewhere; 120 s is the
    /// library's own limit for closing down, long enough for a recording to reach the disk), it ends at once with
    /// <paramref name="exitCode"/>; a second signal ends it at once. So a signal always ends the program.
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
        _ = System.Threading.Tasks.Task.Delay(TimeSpan.FromSeconds(120)).ContinueWith(_ => Environment.Exit(exitCode), System.Threading.Tasks.TaskScheduler.Default);
        return true;
    }

    /// <summary>Runs the game on the headset (or, with <c>--headless</c>, a scripted session without it).</summary>
    /// <param name="args">The command line (see <see cref="CommandLine.Usage"/>).</param>
    /// <returns>0 on success, 1 on a failure, 2 for a bad command line.</returns>
    public static int Main(string[] args)
    {
        string configFolder = ViewerSettings.ConfigFolder();
        string settingsFile = Path.Combine(configFolder, GameSettings.FileName);
        var warnings = new List<string>();
        CommandLine options;
        try
        {
            ViewerSettings viewer = ViewerSettings.Load(Path.Combine(configFolder, "settings.json"), out List<string> viewerWarnings);
            GameSettings settings = GameSettings.Load(settingsFile, out List<string> gameWarnings);
            warnings.AddRange(viewerWarnings);
            warnings.AddRange(gameWarnings);
            options = CommandLine.Parse(args, settings, viewer);
        }
        catch (ArgumentException e)
        {
            if (e.Message.Length > 0)
            {
                Console.Error.WriteLine("error: " + e.Message);
            }
            Console.Error.WriteLine(CommandLine.Usage);
            return 2;
        }
        catch (Exception e) when (e is IOException or InvalidDataException or UnauthorizedAccessException)
        {
            Console.Error.WriteLine("error: " + e.Message);
            return 2;
        }
        ulong seed = options.Seed ?? (ulong)(DateTime.UtcNow.Ticks / 100 % 1_000_000);
        string assets = GameAssets.FindFolder();
        var setup = new GameSetup
        {
            Seed = seed,
            StartScore = options.StartScore,
            Temple = options.Temple,
            Settings = options.Settings,
            SettingsFile = options.Headless ? null : settingsFile,
            DiagnosticWinAt = options.DiagnosticWinAt,
        };
        return options.Headless ? RunHeadless(options, setup, assets, warnings) : RunLive(options, setup, assets, warnings);
    }

    private static HeadsetProfile Profile(CommandLine options) => options.ProfileFile != null ? HeadsetProfile.FromFile(options.ProfileFile) : SamsungOdysseyProfile.Load();

    /// <summary>The sounds: positional sound in the headset's own headphones, printed cues when they cannot be opened, or none.</summary>
    private static (ISounds Sounds, AudioOutput Output) OpenSounds(CommandLine options, string assets, Action<string> say)
    {
        if (!options.Audio || assets == null)
        {
            return (new SilentSounds(), null);
        }
        try
        {
            SoundBank bank = SoundBank.Load(Path.Combine(assets, "sounds"));
            var engine = new ForestSoundEngine(bank);
            AudioOutput output = AudioOutput.Open(new OutputDeviceSetting(options.AudioDevice), engine);
            say($"sound: playing on {output.Device.Name} [{output.Device.OsDeviceId}]");
            return (new GameSounds(engine), output);
        }
        catch (Exception e) when (e is not OutOfMemoryException)
        {
            say($"sound: the headset's headphones could not be opened ({e.Message}); sound cues are printed here instead");
            return (new LogSounds(), null);
        }
    }

    private static int RunLive(CommandLine options, GameSetup setup, string assets, List<string> warnings)
    {
        using var log = new SessionLog(SessionLog.NewPath());
        log.Say("session log: everything printed goes to " + log.FilePath + " as well");
        foreach (string w in warnings)
        {
            log.Say("warning: " + w);
        }
        if (assets == null)
        {
            log.Say("visuals: the asset folder was not found (set " + GameAssets.EnvironmentVariable + "); placeholder boxes");
        }
        Console.CancelKeyPress += (_, e) => e.Cancel = RequestStop(130);
        using PosixSignalRegistration term = PosixSignalRegistration.Create(PosixSignal.SIGTERM, c => c.Cancel = RequestStop(143));
        //Closing the terminal window sends SIGHUP: end the game the same way, so the session is closed (and the
        //controllers' LED rings released) instead of the process ending without its finally blocks
        using PosixSignalRegistration hangUp = PosixSignalRegistration.Create(PosixSignal.SIGHUP, c => c.Cancel = RequestStop(129));
        VrSession vr;
        var opening = Stopwatch.StartNew();
        try
        {
            // The first frame is already the library's loading display: nothing of a forest that is
            // not loaded yet is ever seen; the game ends it once everything is ready.
            if (!options.NoLoadingDisplay)
            {
                options.Session.Loading ??= new LoadingOptions();
            }
            // The library's own text (the loading line included) in Doto from the very first frame.
            options.Session.InterfaceFont ??= GameAssets.InterfaceFont(assets);
            vr = VrSession.Open(Profile(options), options.Session);
        }
        catch (Exception e) when (e is VrException or IOException or InvalidDataException)
        {
            log.Say("error: the headset could not be opened: " + e.Message);
            log.Say("(on Linux the udev rules must be installed first; see README.md)");
            return 1;
        }
        int result = 0;
        AudioOutput output = null;
        GameSession game = null;
        try
        {
            log.Say(string.Create(CultureInfo.InvariantCulture, $"headset: {vr.Info.HeadsetName} ({vr.Info.ProfileName}), {vr.Info.DisplaySize.Width}x{vr.Info.DisplaySize.Height} at {vr.Info.DisplayHz:0.##} Hz, eye texture {vr.Info.EyeTextureSize.Width}x{vr.Info.EyeTextureSize.Height}; opened in {opening.Elapsed.TotalSeconds:0.0} s"));
            log.Say("render scale: " + options.Session.Settings.RenderScale);
            (ISounds sounds, output) = OpenSounds(options, assets, log.Say);
            game = GameSession.Create(vr, new GameParts { Setup = setup, Assets = assets, Placeholder = options.Placeholder, Quality = options.Quality, Sounds = sounds, Say = log.Say, LoadingDisplay = !options.NoLoadingDisplay });
            foreach (string line in game.App.StartLines())
            {
                log.Say(line);
            }
            Loop(vr, game, options, log);
        }
        catch (Exception e) when (e is VrException or InvalidOperationException or IOException or InvalidDataException)
        {
            log.Say("error: " + e.Message);
            result = 1;
        }
        finally
        {
            var lines = new List<string>();
            if (game != null)
            {
                lines.AddRange(game.SummaryLines());
            }
            var closing = Stopwatch.StartNew();
            vr.Close();
            log.SayClosingLines(vr.ClosingEvents.Where(e => e.Kind == VrEventKind.Log).Select(e => e.Text));
            output?.Dispose();
            game?.Dispose();
            log.Say("summary:");
            foreach (string line in lines)
            {
                log.Say("  " + line);
            }
            log.Say(string.Create(CultureInfo.InvariantCulture, $"  the session closed in {closing.Elapsed.TotalSeconds:0.00} s"));
            log.Say("session log: " + log.FilePath);
        }
        return result;
    }

    /// <summary>The frame loop: the newest snapshot, the game's update, until QUIT, a signal or <c>--seconds</c>.</summary>
    private static void Loop(VrSession vr, GameSession game, CommandLine options, SessionLog log)
    {
        double? endAt = options.Seconds;
        var stress = options.StressTest ? new StressTest(log) : null;
        while (!_stop && !game.App.QuitAsked)
        {
            if (!vr.TryWaitFrame(TimeSpan.FromMilliseconds(250), out FrameInput input))
            {
                if (vr.IsClosed())
                {
                    log.Say("the session ended: " + vr.FailureReason);
                    break;
                }
                continue;
            }
            game.Update(input);
            stress?.After(input, vr);
            if (endAt is double end && input.Time >= end)
            {
                log.Say(string.Create(CultureInfo.InvariantCulture, $"[{input.Time,7:0.0} s] {end:0} seconds are over"));
                break;
            }
        }
        if (_stop)
        {
            log.Say("stopped by a signal");
        }
        stress?.Report(vr);
    }

    private static int RunHeadless(CommandLine options, GameSetup setup, string assets, List<string> warnings)
    {
        var log = new SessionLog(null);
        foreach (string w in warnings)
        {
            log.Say("warning: " + w);
        }
        bool profileOptics = File.Exists(Path.Combine(options.Session.OutputFolder ?? SessionLog.CapturesFolder(), "samsung-hmd-odyssey-calibration.json"));
        var headless = new HeadlessOptions
        {
            Gpu = options.Gpu,
            GpuTiming = options.Gpu,
            RenderScale = options.FixedScale ?? 0.7f,
            Optics = profileOptics ? HeadlessOptics.Profile : HeadlessOptics.Synthetic,
            Base = options.Session,
        };
        options.Session.InterfaceFont ??= GameAssets.InterfaceFont(assets);
        using VrSession vr = VrSession.OpenHeadless(headless, Profile(options));
        log.Say($"headless session '{options.Script}': nothing of the headset is opened; {(options.Gpu ? "rendered on " + vr.Info.GpuName : "no GPU")}, optics {(profileOptics ? "from the stored calibration" : "synthetic")}");
        // The game's own sound path with no device: the sound engine renders one frame's worth
        // of sound after each update, the listener following the head.
        ForestSoundEngine engine = options.SoundOut != null && assets != null ? new ForestSoundEngine(SoundBank.Load(Path.Combine(assets, "sounds"))) : null;
        ISounds sounds = engine != null ? new GameSounds(engine) : new SilentSounds();
        var audio = new List<float>();
        double audioDue = 0.0;
        using GameSession game = GameSession.Create(vr, new GameParts { Setup = setup with { Verbose = true }, Assets = assets, Placeholder = options.Placeholder, Quality = options.Quality, Sounds = sounds, Say = log.Say });
        foreach (string line in game.App.StartLines())
        {
            log.Say(line);
        }
        var player = new ScriptedPlayer(ScriptedPlayer.Parse(options.Script), assets);
        void Render(FrameInput input)
        {
            if (engine != null)
            {
                audioDue += input.Dt * ForestGame.Sound.Dsp.DspMath.SR;
                int frames = (int)audioDue;
                audioDue -= frames;
                audio.AddRange(engine.RenderFrames(frames));
            }
        }
        HeadlessReport report = HeadlessRun.Play(game, player, options.Gpu ? options.Captures : null, waitForModels: options.Gpu, afterUpdate: Render);
        if (engine != null)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(Path.GetFullPath(options.SoundOut)));
            WavFiles.WriteFloat(options.SoundOut, audio.ToArray(), 2);
            float peak = audio.Count == 0 ? 0f : audio.Max(MathF.Abs);
            log.Say(string.Create(CultureInfo.InvariantCulture, $"sound: {audio.Count / 2} frames ({audio.Count / 2 / 48000.0:0.0} s), peak {peak:0.000}, {engine.PlayLog.Count} one-shots ({string.Join(", ", engine.PlayLog.Select(p => p.Id))}), {engine.StepsPlayed} footsteps, {engine.Temple.BellLog.Count} temple bells, {engine.Forest.BirdLog.Count} bird phrases; written to {options.SoundOut}"));
        }
        foreach (string line in player.Log)
        {
            log.Say(line);
        }
        log.Say("summary:");
        log.Say(string.Create(CultureInfo.InvariantCulture, $"  {report.Frames} frames over {report.Seconds:0.0} s of simulated time; {report.Captures.Count} captures; ended by {(report.Quit ? "QUIT in the menu" : report.Finished ? "the script" : "a failure: " + report.Failure)}"));
        foreach (string line in game.SummaryLines())
        {
            log.Say("  " + line);
        }
        if (options.Gpu)
        {
            log.Say($"GPU time of both eye passes per situation, render scale {headless.RenderScale:0.00}:");
            log.Say(string.Create(CultureInfo.InvariantCulture, $"  {"situation",-16} {"frames",6} {"mean ms",8} {"p99 ms",8} {"max ms",8} {"scale",6} {"update ms",10} {"max",6}"));
            foreach (var s in report.Situations())
            {
                log.Say(string.Create(CultureInfo.InvariantCulture, $"  {s.Situation,-16} {s.Frames,6} {s.MeanMs,8:0.00} {s.P99Ms,8:0.00} {s.MaxMs,8:0.00} {s.Scale,6:0.00} {s.UpdateMeanMs,10:0.000} {s.UpdateMaxMs,6:0.00}"));
            }
        }
        foreach ((string name, string file, string note) in report.Captures)
        {
            log.Say($"capture {name}: {note}");
        }
        return report.Failure == null ? 0 : 1;
    }
}
