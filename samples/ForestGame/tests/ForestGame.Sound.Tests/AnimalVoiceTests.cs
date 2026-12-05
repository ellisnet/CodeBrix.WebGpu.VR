using System;
using System.Collections.Generic;
using System.Linq;
using ForestGame.Rules.Sim;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Manifest;
using ForestGame.Sound.Mixing;
using ForestGame.Sound.Voices;
using SilverAssertions;
using Xunit;

namespace ForestGame.Sound.Tests;

public class AnimalVoiceTests
{
    private static void RenderSeconds(EmitterSource voice, float seconds)
    {
        var block = new float[4800];
        int total = (int)(seconds * DspMath.SR);
        for (int done = 0; done < total; done += block.Length)
        {
            voice.Render(block);
        }
    }

    /// <summary>
    /// The first call's time is drawn exactly as the Rust engine draws it (its generator seeded
    /// with the individual's seed x 31 + the species' number), so it starts at the same sample.
    /// </summary>
    [Fact]
    public void the_first_call_comes_when_the_rust_engine_makes_it()
    {
        foreach (Species s in SpeciesInfo.All)
        {
            //Arrange
            Variation v = Variation.FromSeed(1000 + (ulong)s);
            var rng = new AudioRng(unchecked(v.Seed * 31UL + (ulong)AnimalVoice.EngineSpeciesIndex(s)));
            int expected = (int)(rng.Range(0.2f, 1.6f) * DspMath.SR);
            var voice = new AnimalVoice(TestFiles.Bank, s, false, v);

            //Act
            RenderSeconds(voice, 2f);

            //Assert
            voice.CallLog.Should().NotBeEmpty();
            voice.CallLog[0].Frame.Should().Be(expected, s.ToString());
        }
    }

    [Fact]
    public void calls_follow_the_manifests_odds_timing_pitch_and_loudness()
    {
        foreach (Species s in SpeciesInfo.All)
        {
            //Arrange
            SoundBank bank = TestFiles.Bank;
            ScheduleRules r = bank.Rules;
            Variation v = Variation.FromSeed(4242 + (ulong)s);
            var voice = new AnimalVoice(bank, s, false, v);
            voice.SetIntensity(0.5f);
            IReadOnlyList<SoundClip> clips = bank.GroupClips(r.Species[s].CallGroup);

            //Act
            RenderSeconds(voice, 3600f);
            var log = voice.CallLog;

            //Assert
            log.Count.Should().BeGreaterThan(500, s.ToString());
            // The odds: each variant within 4 standard deviations of its weight.
            foreach (SoundClip c in clips)
            {
                double p = c.Entry.Variant.Weight;
                double expected = p * log.Count;
                double sd = Math.Sqrt(log.Count * p * (1 - p));
                Math.Abs(log.Count(e => e.Id == c.Entry.Id) - expected).Should().BeLessThan(4 * sd + 1, $"{c.Entry.Id}");
            }
            float pitch = DspMath.Semitones(v.PitchSemitones);
            float loud = DspMath.DbToGain(v.LevelDb) * (r.LoudBase + r.LoudSlope * 0.5f);
            double meanGap = 0;
            for (int i = 0; i < log.Count; i++)
            {
                float semis = 12f * MathF.Log2(log[i].Rate / pitch);
                (semis >= r.CallTranspose.Lo - 1e-3f && semis <= r.CallTranspose.Hi + 1e-3f).Should().BeTrue();
                MathF.Abs(log[i].Gain - loud).Should().BeLessThan(1e-6f);
                if (i > 0)
                {
                    // Calls never overlap, and the pause stays within its range.
                    SoundClip previous = bank.Clip(log[i - 1].Id);
                    double length = previous.Frames / (double)log[i - 1].Rate;
                    double pause = (log[i].Frame - log[i - 1].Frame - length) / DspMath.SR;
                    double divisor = Math.Clamp(v.Tempo, r.TempoClamp.Lo, r.TempoClamp.Hi) * (r.IntensityBase + r.IntensitySlope * 0.5);
                    pause.Should().BeGreaterThanOrEqualTo(r.Species[s].MeanPause * r.PauseFactor.Lo / divisor - 0.001);
                    pause.Should().BeLessThanOrEqualTo(r.Species[s].MeanPause * r.PauseFactor.Hi / divisor + 0.001);
                    meanGap += pause;
                }
            }
            meanGap /= log.Count - 1;
            double expectedMean = r.Species[s].MeanPause * (r.PauseFactor.Lo + r.PauseFactor.Hi) / 2
                / (Math.Clamp(v.Tempo, r.TempoClamp.Lo, r.TempoClamp.Hi) * (r.IntensityBase + r.IntensitySlope * 0.5));
            Math.Abs(meanGap - expectedMean).Should().BeLessThan(expectedMean * 0.05, s.ToString());
        }
    }

    [Fact]
    public void SetHeld_switches_to_the_calmer_calls_soon_with_longer_pauses()
    {
        //Arrange
        SoundBank bank = TestFiles.Bank;
        ScheduleRules r = bank.Rules;
        Variation v = Variation.FromSeed(1001);
        var voice = new AnimalVoice(bank, Species.Raccoon, false, v);
        RenderSeconds(voice, 10f);
        int before = voice.CallLog.Count;
        long switchedAt = (long)(10f * DspMath.SR) / 4800 * 4800;

        //Act
        voice.SetHeld(true);
        RenderSeconds(voice, 600f);

        //Assert
        var held = voice.CallLog.Skip(before).ToList();
        held.Should().NotBeEmpty();
        (held[0].Frame - switchedAt).Should().BeLessThanOrEqualTo((long)(r.HeldSwitch.Hi * DspMath.SR) + 1);
        held.All(e => e.Id.Contains("-held-")).Should().BeTrue();
        held.All(e => MathF.Abs(e.Gain - DspMath.DbToGain(v.LevelDb) * r.HeldLoud) < 1e-6f).Should().BeTrue();
        double divisor = Math.Clamp(v.Tempo, r.TempoClamp.Lo, r.TempoClamp.Hi) * (r.IntensityBase + r.IntensitySlope * 0.3);
        float mean = r.Species[Species.Raccoon].MeanPause;
        foreach ((var a, var b) in held.Zip(held.Skip(1)))
        {
            double length = bank.Clip(a.Id).Frames / (double)a.Rate;
            double pause = (b.Frame - a.Frame - length) / DspMath.SR;
            pause.Should().BeGreaterThanOrEqualTo(mean * r.PauseFactor.Lo * r.HeldPauseFactor / divisor - 0.001);
            pause.Should().BeLessThanOrEqualTo(mean * r.PauseFactor.Hi * r.HeldPauseFactor / divisor + 0.001);
        }
    }

    [Fact]
    public void FromSeed_spreads_individuals_within_the_designed_ranges()
    {
        //Assert
        for (ulong id = 1000; id < 1030; id++)
        {
            Variation v = Variation.FromSeed(id);
            (v.PitchSemitones >= -1.5f && v.PitchSemitones < 1.5f).Should().BeTrue();
            (v.Tempo >= 0.85f && v.Tempo < 1.15f).Should().BeTrue();
            (v.LevelDb >= -1.5f && v.LevelDb < 1.5f).Should().BeTrue();
        }
    }
}
