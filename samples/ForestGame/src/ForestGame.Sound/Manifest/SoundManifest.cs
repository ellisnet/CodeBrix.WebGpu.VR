using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;

namespace ForestGame.Sound.Manifest;

/// <summary>A loop's description in the manifest.</summary>
/// <param name="LengthFrames">Loop length in frames (the whole file).</param>
/// <param name="Content">What one loop holds, in words.</param>
/// <param name="Seamless">Whether the join is seamless.</param>
public sealed record SoundLoop(int LengthFrames, string Content, bool Seamless);

/// <summary>A variant's description in the manifest.</summary>
/// <param name="Index">1-based index.</param>
/// <param name="Count">Variants of this sound.</param>
/// <param name="Weight">How often the game makes a sound like this one (a group's weights add up to 1).</param>
/// <param name="Structure">The variant's structure, in words.</param>
public sealed record SoundVariant(int Index, int Count, double Weight, string Structure);

/// <summary>One sound file of the manifest.</summary>
/// <param name="Id">Unique id (the file's name without extension).</param>
/// <param name="Group">The group it belongs to.</param>
/// <param name="File">Path under the sounds folder.</param>
/// <param name="Frames">Frames in the file.</param>
/// <param name="SampleRate">Frames per second.</param>
/// <param name="Channels">1 or 2.</param>
/// <param name="Format">"pcm16" or "float32".</param>
/// <param name="Peak">Largest absolute sample before storage.</param>
/// <param name="Rms">RMS before storage.</param>
/// <param name="Loop">Loop details, for loops.</param>
/// <param name="Variant">Variant details, for random variants.</param>
/// <param name="State">The game state this file is for, when the sound depends on state.</param>
/// <param name="Positioned">Whether the game positions it in the world (spatialised).</param>
public sealed record SoundFileEntry(string Id, string Group, string File, int Frames, int SampleRate, int Channels, string Format,
    double Peak, double Rms, SoundLoop Loop, SoundVariant Variant, string State, bool Positioned);

/// <summary>A group of sound files the game uses together.</summary>
/// <param name="Id">The group's id (for example "animal-raccoon-calling").</param>
/// <param name="Title">What it is.</param>
/// <param name="Trigger">What plays it.</param>
/// <param name="Positioned">Whether it is spatialised.</param>
/// <param name="Placement">Where it plays.</param>
/// <param name="Bus">"effects" or "ambience".</param>
/// <param name="GameGain">The gain the game gives it, in words and numbers.</param>
/// <param name="Variation">How it varies in the game.</param>
/// <param name="Approximation">How one fixed file approximates the game's sound.</param>
/// <param name="Scheduling">The timing rules, in words and numbers (null: none).</param>
/// <param name="FileIds">Its files' ids, in order.</param>
public sealed record SoundGroup(string Id, string Title, string Trigger, bool Positioned, string Placement, string Bus, string GameGain,
    string Variation, string Approximation, string Scheduling, IReadOnlyList<string> FileIds);

/// <summary>
/// The sounds manifest (<c>assets/sounds/sounds.json</c>), the source of truth for the game's
/// sounds: every file with its numbers, the groups with the game's use, weights, gains and
/// timing rules, and the engine's mixing, spatialisation and reverberation in words and numbers.
/// </summary>
public sealed class SoundManifest
{
    private SoundManifest(int sampleRate, IReadOnlyList<SoundGroup> groups, IReadOnlyList<SoundFileEntry> files,
        IReadOnlyDictionary<string, string> mixing, IReadOnlyDictionary<string, string> spatialisation,
        IReadOnlyDictionary<string, string> reverberation, IReadOnlyList<string> gameEvents)
    {
        SampleRate = sampleRate;
        Groups = groups;
        Files = files;
        Mixing = mixing;
        Spatialisation = spatialisation;
        Reverberation = reverberation;
        GameEvents = gameEvents;
    }

    /// <summary>The sample rate of every file.</summary>
    public int SampleRate { get; }

    /// <summary>The groups, in the manifest's order.</summary>
    public IReadOnlyList<SoundGroup> Groups { get; }

    /// <summary>The files, in the manifest's order.</summary>
    public IReadOnlyList<SoundFileEntry> Files { get; }

    /// <summary>The engine's mixing, in words and numbers (keys as in the manifest).</summary>
    public IReadOnlyDictionary<string, string> Mixing { get; }

    /// <summary>The engine's spatialisation, in words and numbers.</summary>
    public IReadOnlyDictionary<string, string> Spatialisation { get; }

    /// <summary>The engine's reverberation, in words and numbers.</summary>
    public IReadOnlyDictionary<string, string> Reverberation { get; }

    /// <summary>Which game event plays what.</summary>
    public IReadOnlyList<string> GameEvents { get; }

    /// <summary>A group by id.</summary>
    /// <param name="id">The group's id.</param>
    /// <returns>The group.</returns>
    /// <exception cref="KeyNotFoundException">No such group.</exception>
    public SoundGroup Group(string id) => Groups.FirstOrDefault(g => g.Id == id) ?? throw new KeyNotFoundException($"sounds.json has no group \"{id}\"");

    /// <summary>A file by id.</summary>
    /// <param name="id">The file's id.</param>
    /// <returns>The file.</returns>
    /// <exception cref="KeyNotFoundException">No such file.</exception>
    public SoundFileEntry File(string id) => Files.FirstOrDefault(f => f.Id == id) ?? throw new KeyNotFoundException($"sounds.json has no file \"{id}\"");

    /// <summary>The files of a group, in the group's order.</summary>
    /// <param name="groupId">The group's id.</param>
    /// <returns>Its files.</returns>
    public IReadOnlyList<SoundFileEntry> FilesOf(string groupId) => Group(groupId).FileIds.Select(File).ToList();

    /// <summary>Reads the manifest from a file.</summary>
    /// <param name="path">The path of sounds.json.</param>
    /// <returns>The manifest.</returns>
    public static SoundManifest Load(string path) => Parse(System.IO.File.ReadAllText(path));

    /// <summary>Parses the manifest's text.</summary>
    /// <param name="json">The JSON text.</param>
    /// <returns>The manifest.</returns>
    /// <exception cref="InvalidDataException">A required field is missing or of the wrong type.</exception>
    public static SoundManifest Parse(string json)
    {
        using JsonDocument doc = JsonDocument.Parse(json);
        JsonElement root = doc.RootElement;
        int rate = Required(root, "sample_rate").GetInt32();
        var groups = new List<SoundGroup>();
        foreach (JsonElement g in Required(root, "groups").EnumerateArray())
        {
            groups.Add(new SoundGroup(
                Str(g, "id"), Str(g, "title"), Str(g, "trigger"), Required(g, "positioned").GetBoolean(), Str(g, "placement"),
                Str(g, "bus"), Str(g, "game_gain"), Str(g, "variation"), Str(g, "approximation"), Str(g, "scheduling"),
                Required(g, "files").EnumerateArray().Select(f => f.ValueKind == JsonValueKind.Object ? Str(f, "id") : f.GetString()).ToList()));
        }
        var files = new List<SoundFileEntry>();
        foreach (JsonElement f in Required(root, "files").EnumerateArray())
        {
            SoundLoop loop = null;
            if (f.TryGetProperty("loop", out JsonElement l) && l.ValueKind == JsonValueKind.Object)
            {
                loop = new SoundLoop(Required(l, "length_frames").GetInt32(), Str(l, "content"), Required(l, "seamless").GetBoolean());
            }
            SoundVariant variant = null;
            if (f.TryGetProperty("variant", out JsonElement v) && v.ValueKind == JsonValueKind.Object)
            {
                variant = new SoundVariant(Required(v, "index").GetInt32(), Required(v, "count").GetInt32(), Required(v, "weight").GetDouble(), Str(v, "structure"));
            }
            bool positioned = f.TryGetProperty("placement", out JsonElement p) && p.ValueKind == JsonValueKind.Object
                && p.TryGetProperty("positioned", out JsonElement pp) && pp.GetBoolean();
            files.Add(new SoundFileEntry(
                Str(f, "id"), Str(f, "group"), Str(f, "file"), Required(f, "frames").GetInt32(), Required(f, "sample_rate").GetInt32(),
                Required(f, "channels").GetInt32(), Str(f, "format"), Required(f, "peak").GetDouble(), Required(f, "rms").GetDouble(),
                loop, variant, Str(f, "state"), positioned));
        }
        return new SoundManifest(rate, groups, files, Strings(root, "mixing"), Strings(root, "spatialisation"), Strings(root, "reverberation"),
            Required(root, "game_events").EnumerateArray().Select(e => e.GetString()).ToList());
    }

    private static JsonElement Required(JsonElement e, string key)
        => e.TryGetProperty(key, out JsonElement v) ? v : throw new InvalidDataException($"sounds.json: missing \"{key}\"");

    private static string Str(JsonElement e, string key)
        => e.TryGetProperty(key, out JsonElement v) && v.ValueKind == JsonValueKind.String ? v.GetString() : null;

    private static IReadOnlyDictionary<string, string> Strings(JsonElement root, string key)
    {
        var d = new Dictionary<string, string>(StringComparer.Ordinal);
        foreach (JsonProperty p in Required(root, key).EnumerateObject())
        {
            d[p.Name] = p.Value.ValueKind == JsonValueKind.String ? p.Value.GetString() : p.Value.GetRawText();
        }
        return d;
    }
}
