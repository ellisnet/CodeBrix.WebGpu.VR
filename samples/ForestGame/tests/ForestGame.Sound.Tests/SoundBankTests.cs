using System;
using System.Linq;
using ForestGame.Rules.Sim;
using ForestGame.Sound.Manifest;
using SilverAssertions;
using Xunit;

namespace ForestGame.Sound.Tests;

public class SoundBankTests
{
    [Fact]
    public void Load_reads_every_file_of_the_manifest_with_its_numbers()
    {
        //Arrange
        SoundBank bank = TestFiles.Bank;

        //Assert
        bank.Manifest.SampleRate.Should().Be(48_000);
        bank.Manifest.Files.Should().HaveCount(93);
        bank.Clips.Count.Should().Be(bank.Manifest.Files.Count);
        foreach (SoundClip c in bank.Clips.Values)
        {
            c.Frames.Should().Be(c.Entry.Frames, c.Entry.Id);
            // The stored samples reach the manifest's peak (16-bit storage and dither: within 1e-3).
            float peak = c.Samples.Max(MathF.Abs);
            Math.Abs(peak - c.Entry.Peak).Should().BeLessThan(1e-3, c.Entry.Id);
            double rms = Math.Sqrt(c.Samples.Sum(x => (double)x * x) / c.Samples.Length);
            Math.Abs(rms - c.Entry.Rms).Should().BeLessThan(Math.Max(1e-4, c.Entry.Rms * 0.01), c.Entry.Id);
        }
    }

    [Fact]
    public void every_group_lists_existing_files_and_its_weights_add_up_to_one()
    {
        //Arrange
        SoundManifest m = TestFiles.Bank.Manifest;

        //Assert
        m.Groups.Should().HaveCount(21);
        foreach (SoundGroup g in m.Groups)
        {
            var files = m.FilesOf(g.Id);
            files.Should().NotBeEmpty();
            files.All(f => f.Group == g.Id).Should().BeTrue(g.Id);
            // Random variants (not files per state, whose variant count is 1 each).
            if (files.Count > 1 && files.All(f => f.Variant != null && f.Variant.Count == files.Count))
            {
                Math.Abs(files.Sum(f => f.Variant.Weight) - 1.0).Should().BeLessThan(1e-3, g.Id);
            }
        }
        m.Files.Select(f => f.Id).Distinct().Count().Should().Be(m.Files.Count);
    }

    [Fact]
    public void ScheduleRules_read_the_numbers_the_manifest_states()
    {
        //Arrange
        ScheduleRules r = TestFiles.Bank.Rules;

        //Assert
        r.Species[Species.Raccoon].MeanPause.Should().Be(2f);
        r.Species[Species.Bunny].MeanPause.Should().Be(1.6f);
        r.Species[Species.Fox].MeanPause.Should().Be(2.3f);
        r.Species[Species.Deer].MeanPause.Should().Be(2.6f);
        r.Species[Species.Beaver].MeanPause.Should().Be(2.1f);
        r.FirstCall.Should().Be(new UniformRange(0.2f, 1.6f));
        r.PauseFactor.Should().Be(new UniformRange(0.55f, 1.5f));
        r.TempoClamp.Should().Be(new UniformRange(0.5f, 2f));
        (r.IntensityBase, r.IntensitySlope).Should().Be((0.8f, 0.6f));
        r.HeldPauseFactor.Should().Be(1.9f);
        r.HeldSwitch.Should().Be(new UniformRange(0.3f, 0.8f));
        (r.LoudBase, r.LoudSlope, r.HeldLoud).Should().Be((0.85f, 0.3f, 0.75f));
        r.CallTranspose.Should().Be(new UniformRange(-0.5f, 0.5f));
        r.InterfaceTranspose.Should().Be(new UniformRange(-0.15f, 0.15f));
        (r.BirdFirst, r.BirdEvery, r.BirdPan, r.BirdGain, r.BirdSend).Should().Be((4f, new UniformRange(5f, 14f), new UniformRange(-0.8f, 0.8f), 0.5f, 1.5f));
        (r.BellFirst, r.BellEvery, r.BellPan, r.BellSend).Should().Be((6f, new UniformRange(10f, 22f), new UniformRange(-0.6f, 0.6f), 2f));
        r.DroneSend.Should().Be(0.3f);
        (r.DuckSeconds, r.DuckAmbience, r.PointsDelay).Should().Be((3.5f, 0.35f, 0.8f));
        (r.WingCrossfade, r.WingCrossfadeHover).Should().Be((0.2f, 0.4f));
        r.StepPan.Should().Be(0.12f);
    }

    /// <summary>
    /// The engine constants the port carries in code (the spatialiser, reverberation, buses and
    /// limiter, proven against the Rust engine by the reference scenes) are the ones the manifest
    /// states, so a change on either side is noticed.
    /// </summary>
    [Fact]
    public void the_manifest_states_the_engine_numbers_the_port_uses()
    {
        //Arrange
        SoundManifest m = TestFiles.Bank.Manifest;
        string spatial = string.Join(" ", m.Spatialisation.Values);
        string reverb = string.Join(" ", m.Reverberation.Values);
        string mixing = string.Join(" ", m.Mixing.Values);

        //Assert
        foreach (string s in new[] { "a = 0.0875 m", "c = 343 m/s", "1/max(d, 0.5) up to 12 m", "between 70 and 80 m", "20000 x exp(-d / 35), 2500", "every 32 samples", "0.008 x 48000", "20 + ITD x 48000 / 2", "alpha(theta) = 1.05 + 0.95 cos", "7600 + 2400", "0.35 x x[n - D]", "peak +2.5 x front dB at 3500 Hz, Q 1.2", "peak +2 x back dB at 1100 Hz, Q 1.0", "at 2000 Hz", "peak +4 x up dB at 7500 Hz, Q 1.5", "default rear high cut 8 dB", "rear level 2 dB" })
        {
            spatial.Should().Contain(s);
        }
        foreach (string s in new[] { "1031, 1327, 1523, 1801, 2053, 2311, 2633, 2953", "9 kHz", "600-sample", "forest: 1.1 s, 3500 Hz, 0.6", "temple: 4.5 s, 6000 Hz, 0.9", "silent: rt60 0.6 s, damping 4000 Hz, wet 0", "0 silent, 0.15 forest, 0.35 temple" })
        {
            reverb.Should().Contain(s);
        }
        foreach (string s in new[] { "0.891", "0.001 x 48000", "0.15 x 48000", "+-0.99", "30 ms time constant", "at most 48 emitters", "at most 8 Avian voices", "at most 24 one-shots", "20 ms", "60 ms", "30 ms out, then 30 ms in" })
        {
            mixing.Should().Contain(s);
        }
        string steps = m.Group("footsteps").Scheduling + m.Group("footsteps").Trigger;
        steps.Should().Contain("min(0.6 + 0.85 x speed, 2.6)");
        steps.Should().Contain("starts at 0.9");
        steps.Should().Contain("at least 0.2 m/s");
    }
}
