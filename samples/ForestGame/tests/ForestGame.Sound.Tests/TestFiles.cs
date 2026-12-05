using System;
using System.IO;
using ForestGame.Sound.Manifest;
using ForestGame.Sound.Mixing;

namespace ForestGame.Sound.Tests;

/// <summary>Finds the sample's folders from the test's output folder.</summary>
internal static class TestFiles
{
    private static readonly Lazy<SoundBank> SharedBank = new Lazy<SoundBank>(() => SoundBank.Load(SoundBank.FindSoundsFolder()));

    /// <summary>The bank of the real assets, loaded once for all tests.</summary>
    public static SoundBank Bank => SharedBank.Value;

    /// <summary>tests/reference-audio.</summary>
    public static string ReferenceFolder
    {
        get
        {
            for (DirectoryInfo d = new DirectoryInfo(AppContext.BaseDirectory); d != null; d = d.Parent)
            {
                string candidate = Path.Combine(d.FullName, "tests", "reference-audio");
                if (File.Exists(Path.Combine(candidate, "scenes.json")))
                {
                    return candidate;
                }
            }
            throw new DirectoryNotFoundException("tests/reference-audio/scenes.json not found");
        }
    }
}

/// <summary>A one-shot that plays a dry signal and stays busy exactly as long as the Rust engine kept it.</summary>
internal sealed class RawShot : ShotSource
{
    private readonly float[] _samples;
    private readonly int _busyFrames;
    private int _position;

    public RawShot(float[] samples, int busyFrames)
    {
        _samples = samples;
        _busyFrames = busyFrames;
    }

    public override bool Busy => _position < _busyFrames;

    public override void RenderAdd(Span<float> output)
    {
        for (int i = 0; i < output.Length; i++)
        {
            if (_position < _samples.Length)
            {
                output[i] += _samples[_position];
            }
            _position++;
        }
    }
}
