using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using CodeBrix.Audio.Wave;

namespace ForestGame.Sound.Manifest;

/// <summary>A sound file's samples, decoded to floats.</summary>
/// <param name="Entry">The file's manifest entry.</param>
/// <param name="Samples">Interleaved samples (-1 to 1).</param>
public sealed record SoundClip(SoundFileEntry Entry, float[] Samples)
{
    /// <summary>Frames in the clip.</summary>
    public int Frames => Samples.Length / Entry.Channels;
}

/// <summary>
/// The game's sounds, loaded from the WAV assets by the manifest (the files are read with
/// CodeBrix.Audio's WAV reader); each file's frame count, channels and sample rate are checked
/// against the manifest.
/// </summary>
public sealed class SoundBank
{
    private readonly Dictionary<string, SoundClip> _clips;

    private SoundBank(SoundManifest manifest, Dictionary<string, SoundClip> clips, ScheduleRules rules)
    {
        Manifest = manifest;
        _clips = clips;
        Rules = rules;
    }

    /// <summary>The manifest.</summary>
    public SoundManifest Manifest { get; }

    /// <summary>The game's timing and gain rules, read from the manifest.</summary>
    public ScheduleRules Rules { get; }

    /// <summary>Every clip, by file id.</summary>
    public IReadOnlyDictionary<string, SoundClip> Clips => _clips;

    /// <summary>A clip by file id.</summary>
    /// <param name="id">The file's id.</param>
    /// <returns>The clip.</returns>
    public SoundClip Clip(string id) => _clips.TryGetValue(id, out SoundClip c) ? c : throw new KeyNotFoundException($"no sound \"{id}\"");

    /// <summary>A group's clips, in the manifest's order.</summary>
    /// <param name="groupId">The group's id.</param>
    /// <returns>The clips.</returns>
    public IReadOnlyList<SoundClip> GroupClips(string groupId) => Manifest.Group(groupId).FileIds.Select(Clip).ToList();

    /// <summary>The sounds folder of the sample's assets, found upwards from the running program.</summary>
    /// <returns>The folder holding sounds.json.</returns>
    /// <exception cref="DirectoryNotFoundException">No assets/sounds folder above the program.</exception>
    public static string FindSoundsFolder()
    {
        for (DirectoryInfo d = new DirectoryInfo(AppContext.BaseDirectory); d != null; d = d.Parent)
        {
            string candidate = Path.Combine(d.FullName, "assets", "sounds");
            if (File.Exists(Path.Combine(candidate, "sounds.json")))
            {
                return candidate;
            }
        }
        throw new DirectoryNotFoundException("assets/sounds/sounds.json not found above " + AppContext.BaseDirectory);
    }

    /// <summary>Loads the manifest and every file it lists.</summary>
    /// <param name="soundsFolder">The folder holding sounds.json.</param>
    /// <returns>The bank.</returns>
    /// <exception cref="InvalidDataException">A file does not match its manifest entry.</exception>
    public static SoundBank Load(string soundsFolder)
    {
        SoundManifest manifest = SoundManifest.Load(Path.Combine(soundsFolder, "sounds.json"));
        var clips = new Dictionary<string, SoundClip>(StringComparer.Ordinal);
        foreach (SoundFileEntry e in manifest.Files)
        {
            string path = Path.Combine(soundsFolder, e.File);
            (float[] samples, int channels, int rate) = ReadWav(path);
            int frames = samples.Length / channels;
            if (channels != e.Channels || rate != e.SampleRate || frames != e.Frames)
            {
                throw new InvalidDataException($"{e.File}: {frames} frames, {channels} channels, {rate} Hz; sounds.json says {e.Frames}, {e.Channels}, {e.SampleRate}");
            }
            clips[e.Id] = new SoundClip(e, samples);
        }
        return new SoundBank(manifest, clips, ScheduleRules.From(manifest));
    }

    /// <summary>Reads a WAV file's samples as floats with CodeBrix.Audio (16-bit PCM as s / 32768, 32-bit float as is).</summary>
    /// <param name="path">The file.</param>
    /// <returns>Interleaved samples, channels and sample rate.</returns>
    public static (float[] Samples, int Channels, int SampleRate) ReadWav(string path)
    {
        using var reader = new WaveFileReader(path);
        int channels = reader.WaveFormat.Channels;
        ISampleProvider provider = reader.ToSampleProvider();
        var data = new float[reader.SampleCount * channels];
        int filled = 0;
        while (filled < data.Length)
        {
            int got = provider.Read(data.AsSpan(filled, Math.Min(65_536, data.Length - filled)));
            if (got == 0)
            {
                break;
            }
            filled += got;
        }
        Array.Resize(ref data, filled);
        return (data, channels, reader.WaveFormat.SampleRate);
    }
}
