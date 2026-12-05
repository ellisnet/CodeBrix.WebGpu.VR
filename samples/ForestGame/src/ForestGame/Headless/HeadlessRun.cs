using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using CodeBrix.Imaging;
using CodeBrix.Imaging.Formats.Png;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR;
using ForestGame.App;

namespace ForestGame.Headless;

/// <summary>What a headless scripted session did.</summary>
public sealed class HeadlessReport
{
    /// <summary>Frames run.</summary>
    public int Frames { get; set; }

    /// <summary>Simulated seconds.</summary>
    public double Seconds { get; set; }

    /// <summary>The session ended by QUIT in the menu.</summary>
    public bool Quit { get; set; }

    /// <summary>The script finished.</summary>
    public bool Finished { get; set; }

    /// <summary>Why it failed (null: it did not).</summary>
    public string Failure { get; set; }

    /// <summary>Frames the game was held under the library's loading display (the start, the temple's white hold).</summary>
    public int HeldFrames { get; set; }

    /// <summary>The images saved: name, file, note.</summary>
    public List<(string Name, string File, string Note)> Captures { get; } = new List<(string, string, string)>();

    /// <summary>Per measured frame: time, situation, render scale, GPU ms of the eye passes, the game's update CPU ms.</summary>
    public List<(double Time, string Situation, float Scale, float GpuMs, double UpdateMs)> Records { get; } = new List<(double, string, float, float, double)>();

    /// <summary>Per situation, in the order first seen: frames, mean, p99 and largest GPU ms, mean scale, mean and largest game update ms.</summary>
    /// <returns>The table rows.</returns>
    public IEnumerable<(string Situation, int Frames, double MeanMs, double P99Ms, double MaxMs, double Scale, double UpdateMeanMs, double UpdateMaxMs)> Situations()
    {
        foreach (string name in Records.Where(r => r.Situation != null).Select(r => r.Situation).Distinct())
        {
            var rows = Records.Where(r => r.Situation == name && r.GpuMs > 0f).ToList();
            if (rows.Count == 0)
            {
                continue;
            }
            TimeStats g = TimeStats.Of(rows.Select(r => (double)r.GpuMs)).Value;
            TimeStats u = TimeStats.Of(rows.Select(r => r.UpdateMs)).Value;
            yield return (name, rows.Count, g.Mean, g.P99, g.Max, rows.Average(r => r.Scale), u.Mean, u.Max);
        }
    }
}

/// <summary>
/// Runs the game on a headless session with the scripted player: each step applies the scripted
/// head and controllers, runs one frame (simulated time, 1/90 s a step), and the game updates as
/// it does live. With a GPU the scripted moments are saved as images of both eyes.
/// </summary>
public static class HeadlessRun
{
    /// <summary>
    /// Plays <paramref name="player"/>'s script on <paramref name="session"/> until it quits,
    /// finishes, fails, or <paramref name="maxSeconds"/> of simulated time pass.
    /// </summary>
    /// <param name="session">The game on a headless session.</param>
    /// <param name="player">The scripted player.</param>
    /// <param name="captures">Where to save the scripted moments' images (null: not saved; needs a GPU).</param>
    /// <param name="maxSeconds">The longest simulated run.</param>
    /// <param name="waitForModels">Before starting, wait until every start-up model is on the GPU (images of a loaded scene).</param>
    /// <param name="afterUpdate">Called after each update (the offline sound renders a frame's worth of sound there).</param>
    /// <returns>The report.</returns>
    public static HeadlessReport Play(GameSession session, ScriptedPlayer player, string captures = null, double maxSeconds = 900.0, bool waitForModels = false, Action<FrameInput> afterUpdate = null)
    {
        VrSession vr = session.Vr;
        var report = new HeadlessReport();
        if (captures != null)
        {
            Directory.CreateDirectory(captures);
        }
        if (waitForModels && session.App.Visuals is ForestGame.Present.ModelVisuals models)
        {
            // The library applies the models' commands and uploads them (in real time) only while
            // frames run, under its loading display: step with the head at rest, without the game,
            // until the scene is complete and the display has gone; the game's clock starts at its
            // first update.
            var wait = Stopwatch.StartNew();
            var rest = new ScriptedFrame { HeadRoom = Pose.Identity };
            while ((!models.AllReady || vr.Loading.IsActive) && wait.Elapsed.TotalSeconds < 300)
            {
                FrameInput waiting = vr.Step(rest);
                session.App.UpdateHeld(waiting, vr.DispatchEvents());
                System.Threading.Thread.Sleep(5);
            }
        }
        FrameInput input = null;
        var pending = new List<ScriptStep>();
        ScriptedFrame last = null;
        while (true)
        {
            // A frame that shows a capture asked for keeps the head and the controllers where
            // they were in the frame it was asked after, so that the picture shows that moment
            // (as the Rust game's captures did within their frame); the buttons, sticks and
            // triggers are the script's as usual. Not while the menu is open: a controller's ray
            // moved back onto the menu would move its highlight; there the triggers stay as they
            // were instead.
            ScriptedFrame frame = player.Frame(input?.PlaySpace ?? vr.PlaySpace.Current);
            if (pending.Count > 0 && last != null && !session.App.Game.Paused)
            {
                frame.HeadRoom = last.HeadRoom;
                frame.Left.PoseRoom = last.Left.PoseRoom;
                frame.Right.PoseRoom = last.Right.PoseRoom;
            }
            else if (pending.Count > 0 && last != null)
            {
                // In the menu a trigger pulled after the decision would choose before the picture.
                frame.Left.Trigger = last.Left.Trigger;
                frame.Right.Trigger = last.Right.Trigger;
            }
            last = frame;
            input = vr.Step(frame);
            report.Frames++;
            report.Seconds = session.App.GameTime;
            // The pictures asked for after the last frame show its commands applied.
            foreach (ScriptStep c in pending)
            {
                string file = Path.Combine(captures, c.Name + ".png");
                SavePng(vr.CaptureEyes(EyeSelection.SideBySide), file);
                report.Captures.Add((c.Name, file, c.Note));
            }
            pending.Clear();
            if (!session.Update(input))
            {
                // Held under the loading display (the start, a temple loading on the transport's
                // white): nothing of the game moves; the frames still run (the loading thread
                // works in real time, so a little sleep lets it).
                report.HeldFrames++;
                System.Threading.Thread.Sleep(1);
                continue;
            }
            afterUpdate?.Invoke(input);
            SessionStatistics stats = vr.Statistics;
            report.Records.Add((session.App.GameTime, player.Situation, input.RenderScale, stats.GpuMsLast, session.App.UpdateMicros[^1] / 1000.0));
            if (session.App.QuitAsked)
            {
                report.Quit = true;
                break;
            }
            List<ScriptStep> steps = player.After(session.App.GameTime, session.App);
            if (steps.FirstOrDefault(s => s.Kind == StepKind.Fail) is ScriptStep f && f.Kind == StepKind.Fail)
            {
                report.Failure = string.Create(CultureInfo.InvariantCulture, $"at {session.App.GameTime:0.00} s: {f.Name}");
                break;
            }
            if (captures != null)
            {
                pending.AddRange(steps.Where(s => s.Kind == StepKind.Capture));
            }
            if (steps.Any(s => s.Kind == StepKind.Finish))
            {
                report.Finished = true;
                break;
            }
            if (session.App.GameTime > maxSeconds)
            {
                report.Failure = string.Create(CultureInfo.InvariantCulture, $"not done after {maxSeconds:0} s");
                break;
            }
        }
        return report;
    }

    /// <summary>Saves an eye image as a PNG file.</summary>
    /// <param name="image">The image.</param>
    /// <param name="path">The file.</param>
    public static void SavePng(RgbaImage image, string path)
    {
        using Image<Rgba32> png = Image.LoadPixelData<Rgba32>(image.Pixels, image.Width, image.Height, PngFormat.Instance);
        png.SaveAsPng(path);
    }
}
