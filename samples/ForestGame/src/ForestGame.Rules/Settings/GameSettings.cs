using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Json;
using ForestGame.Rules.Sim;

namespace ForestGame.Rules.Settings;

/// <summary>The dynamic eye-resolution range (the Rust runtime's <c>DynamicScale</c>).</summary>
/// <param name="Min">The smallest scale.</param>
/// <param name="Max">The largest scale (the eye textures are made this size).</param>
/// <param name="Start">The scale of the first frame.</param>
/// <param name="TargetMs">The GPU time of the eye rendering to hold, milliseconds.</param>
public readonly record struct DynamicScale(float Min, float Max, float Start, float TargetMs)
{
    /// <summary>The default: 0.7 to 1.4, starting at 1.0, holding 4.6 ms.</summary>
    public static DynamicScale Default => new DynamicScale(0.7f, 1.4f, 1f, 4.6f);
}

/// <summary>How the eye resolution is chosen: fixed, or following the GPU time.</summary>
/// <param name="IsFixed">True for a fixed scale.</param>
/// <param name="Fixed">The fixed scale.</param>
/// <param name="Dynamic">The dynamic range (when not fixed).</param>
public readonly record struct RenderScale(bool IsFixed, float Fixed, DynamicScale Dynamic)
{
    /// <summary>Always this scale.</summary>
    /// <param name="scale">Eye texture size relative to the panel half.</param>
    /// <returns>The setting.</returns>
    public static RenderScale FixedAt(float scale) => new RenderScale(true, scale, default);

    /// <summary>Following the GPU time within <paramref name="range"/>.</summary>
    /// <param name="range">The dynamic range.</param>
    /// <returns>The setting.</returns>
    public static RenderScale DynamicWithin(DynamicScale range) => new RenderScale(false, 0f, range);
}

/// <summary>The heads-up display's place and size.</summary>
/// <param name="Shown">Whether the score element is shown.</param>
/// <param name="Size">Letter size relative to the default (1: the score's letters about 1.2 degrees tall).</param>
/// <param name="RightDegrees">Direction of the score line right of straight ahead, degrees (negative: left).</param>
/// <param name="UpDegrees">Direction of the score line above straight ahead, degrees (negative: below).</param>
/// <param name="Distance">Distance in front of the eyes, metres.</param>
public readonly record struct HudSettings(bool Shown, float Size, float RightDegrees, float UpDegrees, float Distance)
{
    /// <summary>The score's letter height at size 1, degrees.</summary>
    public const float ScoreLetterDegrees = 1.2f;

    /// <summary>The default: shown, size 1, 28 degrees right and 22 up, 1.5 m away.</summary>
    public static HudSettings Default => new HudSettings(true, 1f, 28f, 22f, 1.5f);

    /// <summary>One line describing the heads-up display.</summary>
    /// <returns>The description.</returns>
    public string Describe()
    {
        if (!Shown)
        {
            return "off (messages still shown top right)";
        }
        return string.Create(CultureInfo.InvariantCulture,
            $"score top right, {RightDegrees:0} deg right and {UpDegrees:0} deg up at {Distance:0.0} m, letters {ScoreLetterDegrees * Size:0.0} deg tall");
    }
}

/// <summary>
/// The game's comfort settings: a JSON file of its own next to the shared headset settings
/// (<c>~/.config/hmd/forest-game.json</c>, or under <c>$XDG_CONFIG_HOME/hmd/</c>; every key
/// optional). Unknown keys give a warning; a value out of its range is an error. The keys,
/// ranges and defaults are the Rust game's.
/// </summary>
public sealed record GameSettings
{
    /// <summary>The settings file's name.</summary>
    public const string FileName = "forest-game.json";
    /// <summary>Walking pace, metres per second.</summary>
    public const float WalkSpeed = 1.4f;
    /// <summary>The <c>--fast</c> speed, metres per second.</summary>
    public const float FastSpeed = 2.5f;
    /// <summary>Volume steps: 0 silent to this (twice the designed level).</summary>
    public const byte VolumeSteps = 10;
    /// <summary>The designed level's step.</summary>
    public const byte DefaultVolume = 5;

    private static readonly string[] KnownKeys =
    {
        "movement_speed", "snap_angle", "vignette", "seated", "lean_threshold", "handover_reach", "standing_eye_height",
        "seated_eye_height", "volume", "controller_positions", "tap_heading_from_cameras", "ghost_controllers",
        "hold_to_straighten", "straighten_on_return", "render_scale", "render_scale_min", "render_scale_max", "gpu_target_ms",
        "hud", "hud_size", "hud_right_degrees", "hud_up_degrees", "hud_distance",
        "rise_speed", "descend_speed", "drop_speed", "ceiling", "ground_tolerance",
    };

    /// <summary>Movement speed at full stick, metres per second (0.5 to 4).</summary>
    public float MovementSpeed { get; init; } = WalkSpeed;
    /// <summary>Snap-turn angle, degrees (10 to 90).</summary>
    public float SnapAngle { get; init; } = 30f;
    /// <summary>Darken the edges of the view while moving.</summary>
    public bool Vignette { get; init; }
    /// <summary>Played seated: a seated eye height and a smaller lean.</summary>
    public bool Seated { get; init; }
    /// <summary>How far to lower the head to pick up, metres (null: 0.3 standing, 0.15 seated).</summary>
    public float? LeanThreshold { get; init; }
    /// <summary>How far the Avian may be for a hand-over without tracked hands, metres.</summary>
    public float HandoverReach { get; init; } = 2.2f;
    /// <summary>Eye height above the floor when standing, metres.</summary>
    public float StandingEyeHeight { get; init; } = 1.65f;
    /// <summary>Eye height above the floor when seated, metres.</summary>
    public float SeatedEyeHeight { get; init; } = 1.2f;
    /// <summary>Sound volume step, 0 to <see cref="VolumeSteps"/>.</summary>
    public byte Volume { get; init; } = DefaultVolume;
    /// <summary>At an accepted menu tap, take the heading from the cameras (on by default).</summary>
    public bool TapHeadingFromCameras { get; init; } = true;
    /// <summary>HOLD TO STRAIGHTEN (on by default).</summary>
    public bool HoldToStraighten { get; init; } = true;
    /// <summary>STRAIGHTEN ON RETURN (on by default).</summary>
    public bool StraightenOnReturn { get; init; } = true;
    /// <summary>The eye resolution: dynamic (default) or fixed.</summary>
    public RenderScale RenderScale { get; init; } = RenderScale.DynamicWithin(DynamicScale.Default);
    /// <summary>The heads-up display.</summary>
    public HudSettings Hud { get; init; } = HudSettings.Default;
    /// <summary>Flying: rising speed with the LEFT grip button held, metres per second (0.5 to 6).</summary>
    public float RiseSpeed { get; init; } = GameRules.DefaultRiseSpeed;
    /// <summary>Flying: descending speed with the RIGHT grip button held, metres per second (0.5 to 6).</summary>
    public float DescendSpeed { get; init; } = GameRules.DefaultDescendSpeed;
    /// <summary>Flying: the speed of a drop with BOTH grip buttons, metres per second (3 to 30).</summary>
    public float DropSpeed { get; init; } = GameRules.DefaultDropSpeed;
    /// <summary>Flying: the highest the player can rise, metres above the ground (5 to 100).</summary>
    public float Ceiling { get; init; } = GameRules.DefaultCeiling;
    /// <summary>Within this height of the ground the player counts as on it (animals can be picked up), metres (0 to 0.5).</summary>
    public float GroundTolerance { get; init; } = GameRules.DefaultGroundTolerance;

    /// <summary>The eye height the floor is calibrated to.</summary>
    public float EyeHeight => Seated ? SeatedEyeHeight : StandingEyeHeight;

    /// <summary>The lean needed to pick up, metres.</summary>
    public float Lean => LeanThreshold ?? (Seated ? 0.15f : 0.3f);

    /// <summary>The audio gain of a volume step.</summary>
    /// <param name="step">0 to <see cref="VolumeSteps"/>.</param>
    /// <returns>0 (silent) to 2 (twice the designed level).</returns>
    public static float VolumeGain(byte step) => Math.Min(step, VolumeSteps) * 2f / VolumeSteps;

    /// <summary>Reads the settings file (the defaults if there is none).</summary>
    /// <param name="path">The file.</param>
    /// <param name="warnings">Unknown keys, one line each.</param>
    /// <returns>The settings.</returns>
    /// <exception cref="FormatException">The file is not valid or a value is out of range.</exception>
    public static GameSettings Load(string path, out List<string> warnings)
    {
        if (!File.Exists(path))
        {
            warnings = new List<string>();
            return new GameSettings();
        }
        return Parse(File.ReadAllText(path), path, out warnings);
    }

    /// <summary>Parses settings text (<paramref name="path"/> names it in messages); unknown keys give warnings.</summary>
    /// <param name="text">The JSON text.</param>
    /// <param name="path">The file's name, for messages.</param>
    /// <param name="warnings">Unknown keys, one line each.</param>
    /// <returns>The settings.</returns>
    /// <exception cref="FormatException">The text is not a JSON object or a value is wrong.</exception>
    public static GameSettings Parse(string text, string path, out List<string> warnings)
    {
        JsonElement root;
        try
        {
            using JsonDocument doc = JsonDocument.Parse(text);
            root = doc.RootElement.Clone();
        }
        catch (JsonException e)
        {
            throw new FormatException($"{path}: not valid JSON: {e.Message}");
        }
        if (root.ValueKind != JsonValueKind.Object)
        {
            throw new FormatException($"{path}: expected a JSON object");
        }
        var map = new Dictionary<string, JsonElement>(StringComparer.Ordinal);
        foreach (JsonProperty p in root.EnumerateObject())
        {
            map[p.Name] = p.Value;
        }
        float? Number(string key, float lo, float hi)
        {
            if (!map.TryGetValue(key, out JsonElement v))
            {
                return null;
            }
            if (v.ValueKind != JsonValueKind.Number)
            {
                throw new FormatException($"{path}: \"{key}\": expected a number, found {v.GetRawText()}");
            }
            float f = (float)v.GetDouble();
            if (f >= lo && f <= hi)
            {
                return f;
            }
            throw new FormatException(string.Create(CultureInfo.InvariantCulture, $"{path}: \"{key}\": {f} is outside {lo} to {hi}"));
        }
        bool? Boolean(string key)
        {
            if (!map.TryGetValue(key, out JsonElement v))
            {
                return null;
            }
            return v.ValueKind switch
            {
                JsonValueKind.True => true,
                JsonValueKind.False => false,
                _ => throw new FormatException($"{path}: \"{key}\": expected true or false, found {v.GetRawText()}"),
            };
        }
        var s = new GameSettings();
        if (Number("movement_speed", 0.5f, 4f) is float ms) s = s with { MovementSpeed = ms };
        if (Number("snap_angle", 10f, 90f) is float sa) s = s with { SnapAngle = sa };
        if (Boolean("vignette") is bool vg) s = s with { Vignette = vg };
        if (Boolean("seated") is bool st) s = s with { Seated = st };
        s = s with { LeanThreshold = Number("lean_threshold", 0.05f, 0.8f) };
        if (Number("handover_reach", 1f, 4f) is float hr) s = s with { HandoverReach = hr };
        if (Number("standing_eye_height", 1f, 2.1f) is float se) s = s with { StandingEyeHeight = se };
        if (Number("seated_eye_height", 0.8f, 1.6f) is float si) s = s with { SeatedEyeHeight = si };
        // ("controller_positions" and "ghost_controllers" are no longer read: the game always aligns its
        //  controllers by their menu taps with the ghosts shown - the library's ControllerUse.Tracked.)
        if (Boolean("tap_heading_from_cameras") is bool th) s = s with { TapHeadingFromCameras = th };
        if (Boolean("hold_to_straighten") is bool hs) s = s with { HoldToStraighten = hs };
        if (Boolean("straighten_on_return") is bool sr) s = s with { StraightenOnReturn = sr };
        if (Number("volume", 0f, VolumeSteps) is float vol) s = s with { Volume = (byte)MathF.Round(vol, MidpointRounding.AwayFromZero) };
        DynamicScale dynamic = DynamicScale.Default;
        if (Number("render_scale_min", 0.5f, 2f) is float rmin) dynamic = dynamic with { Min = rmin };
        if (Number("render_scale_max", 0.5f, 2f) is float rmax) dynamic = dynamic with { Max = rmax };
        if (dynamic.Min > dynamic.Max)
        {
            throw new FormatException($"{path}: \"render_scale_min\" is above \"render_scale_max\"");
        }
        dynamic = dynamic with { Start = Math.Clamp(dynamic.Start, dynamic.Min, dynamic.Max) };
        if (Number("gpu_target_ms", 1f, 20f) is float gt) dynamic = dynamic with { TargetMs = gt };
        if (!map.TryGetValue("render_scale", out JsonElement rs))
        {
            s = s with { RenderScale = RenderScale.DynamicWithin(dynamic) };
        }
        else if (rs.ValueKind == JsonValueKind.String && rs.GetString() == "auto")
        {
            s = s with { RenderScale = RenderScale.DynamicWithin(dynamic) };
        }
        else if (rs.ValueKind == JsonValueKind.Number)
        {
            s = s with { RenderScale = RenderScale.FixedAt(Number("render_scale", 0.5f, 2f) ?? 1f) };
        }
        else
        {
            throw new FormatException($"{path}: \"render_scale\": expected \"auto\" or a number, found {rs.GetRawText()}");
        }
        HudSettings hud = s.Hud;
        if (Boolean("hud") is bool hb) hud = hud with { Shown = hb };
        if (Number("hud_size", 0.5f, 3f) is float hz) hud = hud with { Size = hz };
        if (Number("hud_right_degrees", -40f, 40f) is float hrd) hud = hud with { RightDegrees = hrd };
        if (Number("hud_up_degrees", -30f, 30f) is float hud2) hud = hud with { UpDegrees = hud2 };
        if (Number("hud_distance", 1f, 4f) is float hd) hud = hud with { Distance = hd };
        s = s with { Hud = hud };
        if (Number("rise_speed", 0.5f, 6f) is float rise) s = s with { RiseSpeed = rise };
        if (Number("descend_speed", 0.5f, 6f) is float descend) s = s with { DescendSpeed = descend };
        if (Number("drop_speed", 3f, 30f) is float drop) s = s with { DropSpeed = drop };
        if (Number("ceiling", 5f, 100f) is float ceiling) s = s with { Ceiling = ceiling };
        if (Number("ground_tolerance", 0f, 0.5f) is float tolerance) s = s with { GroundTolerance = tolerance };
        warnings = map.Keys.Where(k => !KnownKeys.Contains(k)).OrderBy(k => k, StringComparer.Ordinal)
            .Select(k => $"{path}: unknown key \"{k}\" ignored").ToList();
        return s;
    }

    /// <summary>
    /// Writes <paramref name="step"/> as the <c>volume</c> of the settings file at
    /// <paramref name="path"/>, keeping its other keys (creating the file and its directory if
    /// needed; written to a temporary file first and renamed over the old one).
    /// </summary>
    /// <param name="path">The settings file.</param>
    /// <param name="step">The volume step.</param>
    /// <exception cref="IOException">The file could not be read or written, or is not a JSON object.</exception>
    public static void SaveVolume(string path, byte step)
    {
        var map = new SortedDictionary<string, JsonElement>(StringComparer.Ordinal);
        if (File.Exists(path))
        {
            JsonElement root;
            try
            {
                using JsonDocument doc = JsonDocument.Parse(File.ReadAllText(path));
                root = doc.RootElement.Clone();
            }
            catch (JsonException)
            {
                throw new IOException($"{path}: not a JSON object; the volume is not saved");
            }
            if (root.ValueKind != JsonValueKind.Object)
            {
                throw new IOException($"{path}: not a JSON object; the volume is not saved");
            }
            foreach (JsonProperty p in root.EnumerateObject())
            {
                map[p.Name] = p.Value;
            }
        }
        using (JsonDocument number = JsonDocument.Parse(step.ToString(CultureInfo.InvariantCulture)))
        {
            map["volume"] = number.RootElement.Clone();
        }
        var buffer = new MemoryStream();
        using (var writer = new Utf8JsonWriter(buffer, new JsonWriterOptions { Indented = true }))
        {
            writer.WriteStartObject();
            foreach (KeyValuePair<string, JsonElement> kv in map)
            {
                writer.WritePropertyName(kv.Key);
                kv.Value.WriteTo(writer);
            }
            writer.WriteEndObject();
        }
        string text = Encoding.UTF8.GetString(buffer.ToArray()) + "\n";
        string dir = Path.GetDirectoryName(Path.GetFullPath(path));
        Directory.CreateDirectory(dir);
        string temporary = Path.Combine(dir, $".{FileName}.tmp-{Environment.ProcessId}");
        try
        {
            File.WriteAllText(temporary, text);
            File.Move(temporary, path, true);
        }
        catch (Exception)
        {
            try { File.Delete(temporary); } catch (IOException) { }
            throw;
        }
    }

    /// <summary>One line describing the settings.</summary>
    /// <returns>The description.</returns>
    public string Describe() => string.Create(CultureInfo.InvariantCulture,
        $"{(Seated ? "seated" : "standing")}, eye height {EyeHeight:0.00} m, speed {MovementSpeed:0.0} m/s, snap turns {SnapAngle:0} deg, vignette {(Vignette ? "on" : "off")}, lean {Lean:0.00} m, hand-over reach {HandoverReach:0.0} m");

    /// <summary>One line describing the flying settings.</summary>
    /// <returns>The description.</returns>
    public string DescribeFlight() => string.Create(CultureInfo.InvariantCulture,
        $"left grip button rises at {RiseSpeed:0.0} m/s up to {Ceiling:0} m, right grip button descends at {DescendSpeed:0.0} m/s, both drop at {DropSpeed:0} m/s; on the ground within {GroundTolerance:0.00} m");

    /// <summary>The game's rules with these settings: the seated or standing lean, the hand-over reach, the flight.</summary>
    /// <returns>The rules.</returns>
    public GameRules Rules()
    {
        GameRules rules = GameRules.Create(Seated);
        rules.Lean = Lean;
        rules.HandoverReach = HandoverReach;
        rules.RiseSpeed = RiseSpeed;
        rules.DescendSpeed = DescendSpeed;
        rules.DropSpeed = DropSpeed;
        rules.Ceiling = Ceiling;
        rules.GroundTolerance = GroundTolerance;
        return rules;
    }
}
