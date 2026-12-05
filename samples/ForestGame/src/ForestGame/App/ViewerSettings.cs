using System;
using System.Collections.Generic;
using System.IO;
using System.Text.Json;
using CodeBrix.WebGpu.VR;

namespace ForestGame.App;

/// <summary>
/// The shared viewer settings file every headset program reads (<c>hmd/settings.json</c> in the
/// user's configuration folder): eye separation, head position tracking, render scale, late latch,
/// lens correction, reprojection, recentring when put on, controllers. Read here and applied to
/// the session's options; the library validates the values again.
/// </summary>
public sealed class ViewerSettings
{
    private static readonly HashSet<string> Keys = new HashSet<string>(StringComparer.Ordinal)
    {
        "eye_separation", "position", "render_scale", "late_latch_ms", "distortion", "reproject", "put_on_recentre", "controllers",
    };

    /// <summary>Eye separation (null: not set).</summary>
    public EyeSeparation? EyeSeparation { get; private set; }

    /// <summary>Head position tracking with the cameras.</summary>
    public bool? Position { get; private set; }

    /// <summary>A fixed render scale.</summary>
    public float? RenderScale { get; private set; }

    /// <summary>Late latch, milliseconds (0: off).</summary>
    public double? LateLatchMs { get; private set; }

    /// <summary>Lens correction.</summary>
    public LensCorrection? Distortion { get; private set; }

    /// <summary>Reprojection before presenting.</summary>
    public bool? Reproject { get; private set; }

    /// <summary>Recentre when the headset is put on.</summary>
    public bool? PutOnRecentre { get; private set; }

    /// <summary>Use the motion controllers.</summary>
    public bool? Controllers { get; private set; }

    /// <summary>The user's configuration folder for headset programs: <c>$XDG_CONFIG_HOME/hmd</c>, else <c>~/.config/hmd</c>.</summary>
    /// <returns>The folder.</returns>
    public static string ConfigFolder()
    {
        string config = Environment.GetEnvironmentVariable("XDG_CONFIG_HOME");
        if (string.IsNullOrWhiteSpace(config))
        {
            config = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".config");
        }
        return Path.Combine(config, "hmd");
    }

    /// <summary>Reads the settings file at <paramref name="path"/>; empty settings when there is none.</summary>
    /// <param name="path">The file.</param>
    /// <param name="warnings">Unknown keys, one line each.</param>
    /// <returns>The settings.</returns>
    /// <exception cref="InvalidDataException">The file is not a JSON object or a value is of the wrong kind or out of range.</exception>
    public static ViewerSettings Load(string path, out List<string> warnings)
    {
        warnings = new List<string>();
        var s = new ViewerSettings();
        if (!File.Exists(path))
        {
            return s;
        }
        JsonElement root;
        try
        {
            using JsonDocument doc = JsonDocument.Parse(File.ReadAllText(path));
            root = doc.RootElement.Clone();
        }
        catch (JsonException e)
        {
            throw new InvalidDataException($"settings file {path}: not valid JSON: {e.Message}");
        }
        if (root.ValueKind != JsonValueKind.Object)
        {
            throw new InvalidDataException($"settings file {path}: expected a JSON object {{ ... }} at the top level");
        }
        InvalidDataException Wrong(string key, string expected, JsonElement found) => new InvalidDataException($"settings file {path}: \"{key}\": expected {expected}, found {found.GetRawText()}");
        bool? Bool(string key) => root.TryGetProperty(key, out JsonElement v) ? v.ValueKind switch
        {
            JsonValueKind.True => true,
            JsonValueKind.False => false,
            _ => throw Wrong(key, "true or false", v),
        } : null;
        double? Number(string key) => root.TryGetProperty(key, out JsonElement v) ? v.ValueKind == JsonValueKind.Number ? v.GetDouble() : throw Wrong(key, "a number", v) : null;
        if (root.TryGetProperty("eye_separation", out JsonElement eye))
        {
            s.EyeSeparation = eye.ValueKind switch
            {
                JsonValueKind.String when eye.GetString() == "lenses" => CodeBrix.WebGpu.VR.EyeSeparation.FollowLenses,
                JsonValueKind.String when eye.GetString() == "calibration" => CodeBrix.WebGpu.VR.EyeSeparation.Calibration,
                JsonValueKind.Number when eye.GetDouble() is >= 50.0 and <= 80.0 => CodeBrix.WebGpu.VR.EyeSeparation.Fixed((float)eye.GetDouble()),
                JsonValueKind.Number => throw new InvalidDataException($"settings file {path}: \"eye_separation\": {eye.GetRawText()} mm is outside 50 to 80 mm"),
                _ => throw Wrong("eye_separation", "millimetres, \"lenses\" or \"calibration\"", eye),
            };
        }
        s.Position = Bool("position");
        s.RenderScale = (float?)Number("render_scale");
        if (s.RenderScale is float scale && (scale < 0.5f || scale > 2f))
        {
            throw new InvalidDataException($"settings file {path}: \"render_scale\": {scale} is outside 0.5 to 2");
        }
        s.LateLatchMs = Number("late_latch_ms");
        if (s.LateLatchMs is double ms && ms != 0.0 && (ms < 0.5 || ms > 11.0))
        {
            throw new InvalidDataException($"settings file {path}: \"late_latch_ms\": {ms} must be 0 (off) or between 0.5 and 11");
        }
        if (root.TryGetProperty("distortion", out JsonElement d))
        {
            s.Distortion = d.ValueKind == JsonValueKind.String && d.GetString() == "pixel" ? LensCorrection.PerPixel
                : d.ValueKind == JsonValueKind.String && d.GetString() == "mesh" ? LensCorrection.Mesh
                : throw Wrong("distortion", "\"pixel\" or \"mesh\"", d);
        }
        s.Reproject = Bool("reproject");
        s.PutOnRecentre = Bool("put_on_recentre");
        s.Controllers = Bool("controllers");
        foreach (JsonProperty p in root.EnumerateObject())
        {
            if (!Keys.Contains(p.Name))
            {
                warnings.Add($"settings file {path}: unknown key \"{p.Name}\" ignored");
            }
        }
        return s;
    }

    /// <summary>Applies the values that are set to <paramref name="options"/>.</summary>
    /// <param name="options">The session's options.</param>
    public void ApplyTo(SessionOptions options)
    {
        RuntimeSettings r = options.Settings;
        if (EyeSeparation is EyeSeparation e)
        {
            r.EyeSeparation = e;
        }
        if (RenderScale is float scale)
        {
            r.RenderScale = CodeBrix.WebGpu.VR.RenderScale.Fixed(scale);
        }
        if (LateLatchMs is double ms)
        {
            r.LateLatch = ms == 0.0 ? null : TimeSpan.FromMilliseconds(ms);
        }
        if (Distortion is LensCorrection lens)
        {
            r.LensCorrection = lens;
        }
        if (Reproject is bool reproject)
        {
            r.Reproject = reproject;
        }
        if (PutOnRecentre is bool putOn)
        {
            r.RecentreOnPutOn = putOn;
        }
        if (Position is bool position)
        {
            options.PositionTracking = position;
        }
        if (Controllers is bool controllers)
        {
            options.Controllers = controllers;
        }
    }
}
