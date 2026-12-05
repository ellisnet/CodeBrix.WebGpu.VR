using System;
using System.Collections.Generic;
using System.Globalization;
using System.Text.RegularExpressions;
using CodeBrix.WebGpu.VR;
using ForestGame.Present;
using ForestGame.Rules.Settings;
using ForestGame.Rules.Sim;
using RenderScale = CodeBrix.WebGpu.VR.RenderScale;

namespace ForestGame.App;

/// <summary>
/// The game's command line: the Rust game's options where they still make sense, and the
/// runtime's flags the library exposes through its session options.
/// </summary>
public sealed class CommandLine
{
    /// <summary>The usage text.</summary>
    public const string Usage = """
usage: ForestGame [--seconds N] [--seed S] [--placeholder-visuals] [--no-audio]
                  [--temple T05|T06|T07|T08] [--start-score N] [--seated | --standing]
                  [--speed M/S | --fast] [--snap DEG] [--vignette | --no-vignette] [--lean M]
                  [--eye-height M] [--quality K=V,...] [--audio-device D] [runtime flags]
       ForestGame --headless [--script playthrough|menu|measure|measure-forest|fly] [--gpu]
                  [--captures DIR] [--sound-out FILE.wav] [--seed S] [--start-score N]
                  [--temple T] [--scale S]

  --seed S            the forest (default: a new one each run; the seed is printed)
  --placeholder-visuals  draw with simple boxes instead of the models (quicker to start)
  --no-audio          no sound at all (default: positional sound in the headset's own
                      headphones; if they cannot be opened, sound cues are printed instead)
  --audio-device D    where the sound goes: headset (default), default, usb:VVVV:PPPP,
                      name:TEXT or id:ID
  --temple T          the temple reached on winning (default: one of the four at random)
  --start-score N     start with N points (0..=99), e.g. 90 to try the end quickly
  --seated/--standing  seated play: the floor is calibrated to a seated eye height and a
                      smaller lean picks up (settings file: "seated")
  --speed M/S, --fast  walking speed (default 1.4 m/s; --fast 2.5 m/s)
  --snap DEG          snap-turn angle (default 30)
  --vignette          darken the edges of the view while moving
  --lean M            how far to lower the head to pick up (default 0.3 m, seated 0.15 m)
  --eye-height M      the eye height the floor is calibrated to at each recentre
  --quality K=V,...   change single visual quality values (the keys of the quality line
                      printed at the start)
  --headless          run a scripted session without the headset (nothing of it is
                      opened): --script names it, --gpu renders it, --captures DIR saves
                      the scripted moments as PNG images there, --sound-out FILE renders
                      the session's sound (the game's own sound path, no device) to a WAV file
comfort settings file: ~/.config/hmd/forest-game.json (keys movement_speed, snap_angle,
vignette, seated, lean_threshold, handover_reach, standing_eye_height, seated_eye_height,
volume 0..10: the headset's volume buttons change it and it is kept there,
tap_heading_from_cameras, hold_to_straighten, straighten_on_return (default true each;
the controllers are always aligned by their menu taps with their camera ghosts shown), render_scale "auto" (default) or a number, render_scale_min,
render_scale_max, gpu_target_ms; the heads-up display: hud true/false, hud_size 0.5..3
(default 1), hud_right_degrees (default 28), hud_up_degrees (default 22), hud_distance in
metres (default 1.5); flying with the grip buttons: rise_speed and descend_speed in m/s
(default 2), drop_speed (default 15), ceiling in metres above the ground (default 40),
ground_tolerance in metres (default 0.2: within it the player is on the ground))

runtime flags (the settings file ~/.config/hmd/settings.json gives defaults):
  --profile FILE      a headset profile file instead of the Samsung HMD Odyssey's
  --seconds N         end after N seconds (default: no time limit)
  --scale S|auto      eye image size relative to the panel half: fixed (0.5..=2), or auto
  --scale-range MIN:MAX  the dynamic scale's range (default 0.7:1.4); implies --scale auto
  --gpu-target MS     the GPU time of the eye rendering the dynamic scale holds (default 4.6)
  --no-reproject      do not reproject the eye images just before presenting
  --distortion M      lens correction: pixel (default) or mesh
  --late-latch MS     submit the lens correction MS ms before vblank (default 5.5; 0 = off)
  --ipd MM|calibration|lenses  eye separation for the stereo views (50..=80 mm)
  --no-put-on-recentre  do not recentre when the headset is put on
  --position | --no-position  head position tracking with the cameras (default on)
  --no-controllers    do not look for the motion controllers
  --tap-heading-from-cameras | --no-tap-heading-from-cameras
  --hold-to-straighten | --no-hold-to-straighten
  --straighten-on-return | --no-straighten-on-return
  --record NAME       record the session (cameras, motion sensor, controllers) to the
                      captures folder as NAME, for the maintainer tools
  --record-minutes M  stop recording after M minutes (default 10)
  --stress-test       a diagnostic: from 20 s on, for 10 s, forced full garbage collections
                      and deliberately slow game updates (50 ms), with the late frames
                      before, during and after in the log
  --diagnostic-win-at S  a diagnostic: the game is won S seconds after it starts (as if the
                      last animal had been handed over: the win chime, the transport, the
                      temple loading on the white), for measuring the transport without
                      controllers; nothing else changes
  --diagnostic-no-loading-display  a diagnostic: start the old way, the forest shown while it
                      loads (no loading display), to measure what the loading display removes
""";

    /// <summary>The forest's seed (null: a new one).</summary>
    public ulong? Seed { get; private set; }

    /// <summary>Draw placeholder boxes.</summary>
    public bool Placeholder { get; private set; }

    /// <summary>Play sound.</summary>
    public bool Audio { get; private set; } = true;

    /// <summary>Where the sound goes.</summary>
    public string AudioDevice { get; private set; } = "headset";

    /// <summary>The temple reached on winning (null: at random).</summary>
    public Temple? Temple { get; private set; }

    /// <summary>Starting score.</summary>
    public uint StartScore { get; private set; }

    /// <summary>Comfort settings (the file's, changed by the command line).</summary>
    public GameSettings Settings { get; private set; }

    /// <summary>Visual quality.</summary>
    public Quality Quality { get; private set; } = new Quality();

    /// <summary>End after this many seconds (null: no limit).</summary>
    public int? Seconds { get; private set; }

    /// <summary>A headset profile file (null: the Samsung HMD Odyssey's, from its package).</summary>
    public string ProfileFile { get; private set; }

    /// <summary>Run headless with a scripted player.</summary>
    public bool Headless { get; private set; }

    /// <summary>The headless session's script.</summary>
    public string Script { get; private set; } = "playthrough";

    /// <summary>Render the headless session on the GPU.</summary>
    public bool Gpu { get; private set; }

    /// <summary>Where the headless session's scripted moments are saved as images (null: not saved).</summary>
    public string Captures { get; private set; }

    /// <summary>Where a headless session's sound is rendered as a WAV file (null: no sound).</summary>
    public string SoundOut { get; private set; }

    /// <summary>The session's options (the runtime flags).</summary>
    public SessionOptions Session { get; } = new SessionOptions();

    /// <summary>Run the diagnostic of forced garbage collections and slow updates.</summary>
    public bool StressTest { get; private set; }

    /// <summary>A diagnostic: start without the loading display (the world shown while it loads).</summary>
    public bool NoLoadingDisplay { get; private set; }

    /// <summary>A diagnostic: win the game this many seconds after it starts (null: no).</summary>
    public double? DiagnosticWinAt { get; private set; }

    /// <summary>A fixed render scale given with <c>--scale</c> (headless sessions use it).</summary>
    public float? FixedScale { get; private set; }

    /// <summary>Parses <paramref name="args"/> over the saved settings.</summary>
    /// <param name="args">The command line.</param>
    /// <param name="settings">The game's settings file.</param>
    /// <param name="viewer">The shared viewer settings.</param>
    /// <returns>The options.</returns>
    /// <exception cref="ArgumentException">An argument is unknown, misses its value or is out of range (empty message: help asked for).</exception>
    public static CommandLine Parse(IReadOnlyList<string> args, GameSettings settings, ViewerSettings viewer)
    {
        var o = new CommandLine { Settings = settings ?? new GameSettings() };
        viewer?.ApplyTo(o.Session);
        GameSettings s = o.Settings;
        o.Session.TapHeadingFromCameras = s.TapHeadingFromCameras;
        o.Session.Settings.HoldToStraighten = s.HoldToStraighten;
        o.Session.Settings.StraightenOnReturn = s.StraightenOnReturn;
        o.Session.Settings.RenderScale = s.RenderScale.IsFixed
            ? RenderScale.Fixed(s.RenderScale.Fixed)
            : RenderScale.Dynamic(s.RenderScale.Dynamic.Min, s.RenderScale.Dynamic.Max, s.RenderScale.Dynamic.Start, s.RenderScale.Dynamic.TargetMs);
        o.Session.MaxAnisotropy = o.Quality.Anisotropy;
        float? rangeMin = null;
        float? rangeMax = null;
        float? target = null;
        bool dynamic = !s.RenderScale.IsFixed;
        for (int i = 0; i < args.Count; i++)
        {
            string arg = args[i];
            string Value()
            {
                if (i + 1 >= args.Count)
                {
                    throw new ArgumentException(arg + " needs a value");
                }
                return args[++i];
            }
            float Number(float lo, float hi, string what)
            {
                string v = Value();
                if (!float.TryParse(v, NumberStyles.Float, CultureInfo.InvariantCulture, out float n))
                {
                    throw new ArgumentException(arg + " needs a number");
                }
                if (n < lo || n > hi)
                {
                    throw new ArgumentException(string.Create(CultureInfo.InvariantCulture, $"{arg} must be between {lo} and {hi}{what}"));
                }
                return n;
            }
            switch (arg)
            {
                case "--seed":
                    o.Seed = ulong.TryParse(Value(), NumberStyles.None, CultureInfo.InvariantCulture, out ulong seed) ? seed : throw new ArgumentException("--seed needs a whole number");
                    break;
                case "--placeholder-visuals":
                    o.Placeholder = true;
                    break;
                case "--no-audio":
                    o.Audio = false;
                    break;
                case "--audio-device":
                    o.AudioDevice = Value();
                    break;
                case "--temple":
                    string t = Value();
                    o.Temple = TempleInfo.FromCode(t) ?? throw new ArgumentException($"--temple: {t} is not T05, T06, T07 or T08");
                    break;
                case "--start-score":
                    o.StartScore = uint.TryParse(Value(), NumberStyles.None, CultureInfo.InvariantCulture, out uint score) && score <= 99 ? score : throw new ArgumentException("--start-score must be a whole number between 0 and 99");
                    break;
                case "--quality":
                    try
                    {
                        o.Quality = o.Quality.With(Value());
                    }
                    catch (FormatException e)
                    {
                        throw new ArgumentException(e.Message);
                    }
                    o.Session.MaxAnisotropy = o.Quality.Anisotropy;
                    break;
                case "--seated":
                    s = s with { Seated = true };
                    break;
                case "--standing":
                    s = s with { Seated = false };
                    break;
                case "--speed":
                    s = s with { MovementSpeed = Number(0.5f, 4f, " m/s") };
                    break;
                case "--fast":
                    s = s with { MovementSpeed = GameSettings.FastSpeed };
                    break;
                case "--snap":
                    s = s with { SnapAngle = Number(10f, 90f, " degrees") };
                    break;
                case "--vignette":
                    s = s with { Vignette = true };
                    break;
                case "--no-vignette":
                    s = s with { Vignette = false };
                    break;
                case "--lean":
                    s = s with { LeanThreshold = Number(0.05f, 0.8f, " m") };
                    break;
                case "--eye-height":
                    float h = Number(0.8f, 2.1f, " m");
                    s = s.Seated ? s with { SeatedEyeHeight = h } : s with { StandingEyeHeight = h };
                    break;
                case "--headless":
                    o.Headless = true;
                    break;
                case "--script":
                    o.Script = Value();
                    if (o.Script is not ("playthrough" or "menu" or "measure" or "measure-forest" or "fly"))
                    {
                        throw new ArgumentException($"unknown script '{o.Script}' (playthrough, menu, measure, measure-forest or fly)");
                    }
                    break;
                case "--gpu":
                    o.Gpu = true;
                    break;
                case "--captures":
                    o.Captures = Value();
                    break;
                case "--sound-out":
                    o.SoundOut = Value();
                    break;
                case "--profile":
                    o.ProfileFile = Value();
                    break;
                case "--seconds":
                    o.Seconds = int.TryParse(Value(), NumberStyles.None, CultureInfo.InvariantCulture, out int seconds) && seconds is >= 1 and <= 4 * 3600 ? seconds : throw new ArgumentException("--seconds must be a whole number between 1 and 14400");
                    break;
                case "--scale":
                    string sc = Value();
                    if (sc == "auto")
                    {
                        dynamic = true;
                    }
                    else
                    {
                        o.FixedScale = float.TryParse(sc, NumberStyles.Float, CultureInfo.InvariantCulture, out float f) && f is >= 0.5f and <= 2f ? f : throw new ArgumentException("--scale: a render scale between 0.5 and 2, or auto");
                        dynamic = false;
                    }
                    break;
                case "--scale-range":
                    Match m = Regex.Match(Value(), @"^([0-9.]+):([0-9.]+)$");
                    if (!m.Success || !float.TryParse(m.Groups[1].Value, NumberStyles.Float, CultureInfo.InvariantCulture, out float lo) || !float.TryParse(m.Groups[2].Value, NumberStyles.Float, CultureInfo.InvariantCulture, out float hi) || lo < 0.5f || hi > 2f || lo > hi)
                    {
                        throw new ArgumentException("--scale-range needs MIN:MAX, render scales between 0.5 and 2, for example 0.7:1.4");
                    }
                    (rangeMin, rangeMax, dynamic) = (lo, hi, true);
                    break;
                case "--gpu-target":
                    target = Number(1f, 20f, " ms");
                    break;
                case "--no-reproject":
                    o.Session.Settings.Reproject = false;
                    break;
                case "--distortion":
                    o.Session.Settings.LensCorrection = Value() switch
                    {
                        "pixel" => LensCorrection.PerPixel,
                        "mesh" => LensCorrection.Mesh,
                        _ => throw new ArgumentException("--distortion: pixel or mesh"),
                    };
                    break;
                case "--late-latch":
                    float ms = Number(0f, 11f, " ms");
                    if (ms != 0f && ms < 0.5f)
                    {
                        throw new ArgumentException("--late-latch must be 0 (off) or between 0.5 and 11 ms");
                    }
                    o.Session.Settings.LateLatch = ms == 0f ? null : TimeSpan.FromMilliseconds(ms);
                    break;
                case "--ipd":
                    string ipd = Value();
                    o.Session.Settings.EyeSeparation = ipd switch
                    {
                        "calibration" => EyeSeparation.Calibration,
                        "lenses" => EyeSeparation.FollowLenses,
                        _ => float.TryParse(ipd, NumberStyles.Float, CultureInfo.InvariantCulture, out float mm) && mm is >= 50f and <= 80f
                            ? EyeSeparation.Fixed(mm)
                            : throw new ArgumentException("--ipd needs millimetres between 50 and 80, 'calibration' or 'lenses'"),
                    };
                    break;
                case "--no-put-on-recentre":
                    o.Session.Settings.RecentreOnPutOn = false;
                    break;
                case "--position":
                case "--no-position":
                    o.Session.PositionTracking = arg == "--position";
                    break;
                case "--controllers":
                case "--no-controllers":
                    o.Session.Controllers = arg == "--controllers";
                    break;
                case "--tap-heading-from-cameras":
                case "--no-tap-heading-from-cameras":
                    o.Session.TapHeadingFromCameras = arg == "--tap-heading-from-cameras";
                    break;
                case "--hold-to-straighten":
                case "--no-hold-to-straighten":
                    o.Session.Settings.HoldToStraighten = arg == "--hold-to-straighten";
                    break;
                case "--straighten-on-return":
                case "--no-straighten-on-return":
                    o.Session.Settings.StraightenOnReturn = arg == "--straighten-on-return";
                    break;
                case "--record":
                    string name = Value();
                    if (!Regex.IsMatch(name, @"^[A-Za-z0-9_-][A-Za-z0-9_.-]*$"))
                    {
                        throw new ArgumentException("--record: use letters, digits, '-', '_' and '.' only (not first)");
                    }
                    o.Session.Record = name;
                    break;
                case "--record-minutes":
                    o.Session.RecordMinutes = Number(0.1f, 600f, " minutes");
                    break;
                case "--stress-test":
                    o.StressTest = true;
                    break;
                case "--diagnostic-no-loading-display":
                    o.NoLoadingDisplay = true;
                    break;
                case "--diagnostic-win-at":
                    o.DiagnosticWinAt = Number(0.5f, 3600f, " seconds");
                    break;
                case "-h":
                case "--help":
                    throw new ArgumentException(string.Empty);
                default:
                    throw new ArgumentException($"unknown argument '{arg}'");
            }
        }
        o.Settings = s;
        RenderScale current = o.Session.Settings.RenderScale;
        if (o.FixedScale is float fixedScale && !dynamic)
        {
            o.Session.Settings.RenderScale = RenderScale.Fixed(fixedScale);
        }
        else if (dynamic)
        {
            float min = rangeMin ?? (current.IsDynamic ? current.Min : 0.7f);
            float max = rangeMax ?? (current.IsDynamic ? current.Max : 1.4f);
            o.Session.Settings.RenderScale = RenderScale.Dynamic(min, max, Math.Clamp(current.IsDynamic ? current.Scale : 1f, min, max), target ?? (current.IsDynamic ? current.TargetMs : 4.6f));
        }
        o.Session.CalibratedEyeHeight = s.EyeHeight;
        return o;
    }
}
