using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Numerics;
using System.Text.Json;
using ForestGame.Rules.Maths;
using ForestGame.Sound.Manifest;
using ForestGame.Sound.Mixing;
using ForestGame.Sound.Voices;
using SilverAssertions;
using Xunit;

namespace ForestGame.Sound.Tests;

/// <summary>
/// The port's spatialiser and mixer against the Rust engine: each scene of
/// tests/reference-audio (rendered by the Rust workspace's sound-dump --spatial-reference through
/// hmd-audio's own offline engine) is rendered again here from the same dry signals and commands,
/// and the two outputs are compared sample for sample.
/// </summary>
public class ReferenceScenesTests
{
    private static readonly Lazy<JsonDocument> Scenes = new Lazy<JsonDocument>(
        () => JsonDocument.Parse(File.ReadAllText(Path.Combine(TestFiles.ReferenceFolder, "scenes.json"))));

    private static JsonElement Scene(string name)
        => Scenes.Value.RootElement.GetProperty("scenes").EnumerateArray().First(s => s.GetProperty("name").GetString() == name);

    private static float[] Wav(string file) => SoundBank.ReadWav(Path.Combine(TestFiles.ReferenceFolder, file)).Samples;

    private static float Bits(JsonElement e) => BitConverter.Int32BitsToSingle((int)e.GetInt64());

    private static Vector3 Position(JsonElement cmd, string key = "position_bits")
    {
        JsonElement[] b = cmd.GetProperty(key).EnumerateArray().ToArray();
        return new Vector3(Bits(b[0]), Bits(b[1]), Bits(b[2]));
    }

    /// <summary>Renders a scene through the port's mixer, as the tool rendered it through the engine.</summary>
    internal static float[] RenderScene(JsonElement scene)
    {
        int frames = scene.GetProperty("frames").GetInt32();
        int chunk = scene.GetProperty("chunk").GetInt32();
        float[][] drys = scene.GetProperty("dry_files").EnumerateArray().Select(f => Wav(f.GetString())).ToArray();
        JsonElement[] commands = scene.GetProperty("commands").EnumerateArray().ToArray();
        float[] emitterDry = null;
        var mixer = new SpatialMixer((voice, variation) => new RawSource(emitterDry), null, null, RearCue.Default);
        uint emitter = 0;
        var output = new float[frames * 2];
        int chunks = (frames + chunk - 1) / chunk;
        for (int c = 0; c < chunks; c++)
        {
            foreach (JsonElement cmd in commands.Where(k => k.GetProperty("chunk").GetInt32() == c))
            {
                switch (cmd.GetProperty("command").GetString())
                {
                    case "listener":
                    {
                        JsonElement l = cmd.GetProperty("listener");
                        Quaternion q = Glam.FromEulerYxz(Bits(l.GetProperty("yaw_bits")), Bits(l.GetProperty("pitch_bits")), 0f);
                        mixer.SetListenerPose(new Pose(q, Position(l)));
                        break;
                    }
                    case "one-shot":
                    {
                        float[] dry = drys[cmd.GetProperty("source").GetInt32()];
                        var shot = new RawShot(dry, cmd.GetProperty("busy_frames").GetInt32());
                        SoundPlacement placement = cmd.TryGetProperty("pan_bits", out JsonElement pan)
                            ? SoundPlacement.HeadLocked(Bits(pan))
                            : SoundPlacement.At(Position(cmd));
                        mixer.Play(shot, placement);
                        break;
                    }
                    case "emitter":
                        emitterDry = drys[cmd.GetProperty("source").GetInt32()];
                        emitter = mixer.CreateEmitter(EmitterVoice.Test, Position(cmd), Variation.None);
                        break;
                    case "move":
                        mixer.SetEmitterPosition(emitter, Position(cmd));
                        break;
                    case "remove":
                        mixer.RemoveEmitter(emitter);
                        break;
                    case "master":
                        mixer.SetVolume(Bus.Master, (float)cmd.GetProperty("gain").GetDouble());
                        break;
                    case "ambience":
                        mixer.SetAmbience(cmd.GetProperty("ambience").GetString() switch
                        {
                            "forest" => AmbienceKind.Forest,
                            "temple" => AmbienceKind.Temple,
                            _ => AmbienceKind.Silent,
                        });
                        break;
                }
            }
            int start = c * chunk;
            int end = Math.Min((c + 1) * chunk, frames);
            mixer.Render(output.AsSpan(start * 2, (end - start) * 2));
        }
        return output;
    }

    internal static (int Differing, float MaxAbs) Compare(float[] a, float[] b)
    {
        int differing = 0;
        float max = 0f;
        for (int i = 0; i < Math.Max(a.Length, b.Length); i++)
        {
            float x = i < a.Length ? a[i] : float.NaN;
            float y = i < b.Length ? b[i] : float.NaN;
            if (BitConverter.SingleToInt32Bits(x) != BitConverter.SingleToInt32Bits(y) && x != y)
            {
                differing++;
                max = MathF.Max(max, MathF.Abs(x - y));
            }
        }
        return (differing, max);
    }

    public static TheoryData<string> ExactScenes => new TheoryData<string>
    {
        "front", "left", "right", "behind", "above", "near", "far", "head-turned", "moving", "two-sources", "head-locked",
    };

    /// <summary>
    /// Deterministic single-precision arithmetic in the same order as the Rust engine, so the
    /// port's output must equal the engine's to the bit.
    /// </summary>
    [Theory]
    [MemberData(nameof(ExactScenes))]
    public void RenderScene_equals_the_rust_engine_sample_for_sample(string name)
    {
        //Arrange
        JsonElement scene = Scene(name);
        float[] reference = Wav(scene.GetProperty("engine_file").GetString());

        //Act
        float[] ours = RenderScene(scene);
        (int differing, float maxAbs) = Compare(ours, reference);

        //Assert
        TestContext.Current.TestOutputHelper?.WriteLine($"{name}: {differing} of {reference.Length} samples differ, largest difference {maxAbs:e3}");
        reference.Length.Should().Be(ours.Length);
        differing.Should().Be(0, $"largest difference {maxAbs:e3}");
    }

    /// <summary>
    /// The forest-reverb reference is the engine's output with the burst minus its output without
    /// it (the forest bed itself is synthesised there and recorded here), so it carries the
    /// rounding of that subtraction: the port's rendering of the burst alone through the same
    /// gliding send and reverberation must match within 1e-7 (-140 dBFS; the subtraction's own rounding
    /// is at most half a unit in the last place of the larger rendering, about 3e-8 here).
    /// </summary>
    [Fact]
    public void RenderScene_with_the_forest_reverberation_matches_the_rust_engine()
    {
        //Arrange
        JsonElement scene = Scene("forest-reverb");
        float[] reference = Wav(scene.GetProperty("engine_file").GetString());

        //Act
        float[] ours = RenderScene(scene);
        (int differing, float maxAbs) = Compare(ours, reference);
        double energy = reference.Sum(x => (double)x * x);

        //Assert
        TestContext.Current.TestOutputHelper?.WriteLine($"forest-reverb: {differing} of {reference.Length} samples differ, largest difference {maxAbs:e3}");
        energy.Should().BeGreaterThan(1.0);
        maxAbs.Should().BeLessThan(1e-7f);
    }

    public static TheoryData<string, bool> ReverbScenes => new TheoryData<string, bool> { { "reverb-forest", false }, { "reverb-glide", true } };

    [Theory]
    [MemberData(nameof(ReverbScenes))]
    public void Reverb_equals_the_rust_reverberator_sample_for_sample(string name, bool glide)
    {
        //Arrange
        JsonElement scene = Scene(name);
        float[] reference = Wav(scene.GetProperty("engine_file").GetString());
        float[] input = Wav(scene.GetProperty("input_file").GetString());
        int frames = scene.GetProperty("frames").GetInt32();
        var x = new float[frames];
        Array.Copy(input, x, Math.Min(input.Length, frames));
        var reverb = new Reverb(SpatialMixer.ReverbSettingsFor(AmbienceKind.Forest));
        var l = new float[frames];
        var r = new float[frames];

        //Act
        for (int b = 0; b < frames / 32; b++)
        {
            if (glide && b * 32 == 24_000)
            {
                reverb.Set(SpatialMixer.ReverbSettingsFor(AmbienceKind.Temple));
            }
            reverb.Process(x.AsSpan(b * 32, 32), l.AsSpan(b * 32, 32), r.AsSpan(b * 32, 32));
        }
        float[] ours = l.Zip(r).SelectMany(p => new[] { p.First, p.Second }).ToArray();
        (int differing, float maxAbs) = Compare(ours, reference);

        //Assert
        TestContext.Current.TestOutputHelper?.WriteLine($"{name}: {differing} of {reference.Length} samples differ, largest difference {maxAbs:e3}");
        differing.Should().Be(0);
    }
}
