using System;
using System.Linq;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Game;
using ForestGame.Sound.Manifest;
using ForestGame.Sound.Mixing;
using ForestGame.Sound.Voices;
using SilverAssertions;
using Xunit;

namespace ForestGame.Sound.Tests;

public class AmbienceAndCueTests
{
    private static void RenderLayer(AmbienceLayer layer, float seconds)
    {
        var l = new float[32];
        var r = new float[32];
        var s = new float[32];
        int blocks = (int)(seconds * DspMath.SR / 32);
        for (int b = 0; b < blocks; b++)
        {
            layer.Render(1f, l, r, s);
        }
    }

    [Fact]
    public void birds_sing_first_after_four_seconds_then_at_the_manifests_intervals()
    {
        //Arrange
        ScheduleRules r = TestFiles.Bank.Rules;
        var forest = new ForestLayer(TestFiles.Bank);

        //Act
        RenderLayer(forest, r.BirdFirst - 0.01f);
        int early = forest.BirdLog.Count;
        RenderLayer(forest, 3600f);

        //Assert
        early.Should().Be(0);
        int n = forest.BirdLog.Count;
        double meanInterval = (3600.0 - 0.01) / n;
        Math.Abs(meanInterval - (r.BirdEvery.Lo + r.BirdEvery.Hi) / 2).Should().BeLessThan(0.5);
        forest.BirdLog.All(b => b.Pan >= r.BirdPan.Lo && b.Pan < r.BirdPan.Hi).Should().BeTrue();
        foreach (SoundClip c in TestFiles.Bank.GroupClips("ambience-forest-birds"))
        {
            double p = c.Entry.Variant.Weight;
            Math.Abs(forest.BirdLog.Count(b => b.Id == c.Entry.Id) - p * n).Should().BeLessThan(4 * Math.Sqrt(n * p * (1 - p)) + 1);
        }
    }

    [Fact]
    public void bells_ring_first_after_six_seconds_then_at_the_manifests_intervals()
    {
        //Arrange
        ScheduleRules r = TestFiles.Bank.Rules;
        var temple = new TempleLayer(TestFiles.Bank);

        //Act
        RenderLayer(temple, r.BellFirst - 0.01f);
        int early = temple.BellLog.Count;
        RenderLayer(temple, 3600f);

        //Assert
        early.Should().Be(0);
        double meanInterval = 3600.0 / temple.BellLog.Count;
        Math.Abs(meanInterval - (r.BellEvery.Lo + r.BellEvery.Hi) / 2).Should().BeLessThan(1.0);
        temple.BellLog.All(b => b.Pan >= r.BellPan.Lo && b.Pan < r.BellPan.Hi).Should().BeTrue();
        temple.BellLog.Select(b => b.Id).Distinct().Should().HaveCount(4);
    }

    /// <summary>
    /// The manifest says the pick-up file was rendered with seed 37969 because that seed's pitch
    /// variation is -0.00000 semitones: the port's generator draws the same number.
    /// </summary>
    [Fact]
    public void the_interface_pitch_draw_matches_the_rust_engine()
    {
        //Arrange
        var rng = new AudioRng(37969);

        //Act
        float semitones = rng.Range(-0.15f, 0.15f);

        //Assert
        MathF.Abs(semitones).Should().BeLessThan(5e-6f);
    }

    [Fact]
    public void Play_shifts_the_interface_sounds_a_little_and_not_the_tones()
    {
        //Arrange
        var engine = new ForestSoundEngine(TestFiles.Bank);
        ScheduleRules r = TestFiles.Bank.Rules;

        //Act
        for (int i = 0; i < 50; i++)
        {
            engine.Play(OneShotSound.PickUp, SoundPlacement.Centre);
            engine.Play(OneShotSound.ToneMenuMove, SoundPlacement.Centre);
            engine.Play(OneShotSound.Points, SoundPlacement.Centre, 12);
        }

        //Assert
        float first = DspMath.Semitones(new AudioRng(unchecked(1UL * 0x2545_F491_4F6C_DD1DUL)).Range(r.InterfaceTranspose.Lo, r.InterfaceTranspose.Hi));
        engine.PlayLog[0].Should().Be(("pick-up", first));
        engine.PlayLog.Where(p => p.Id.StartsWith("tone-")).All(p => p.Rate == 1f).Should().BeTrue();
        engine.PlayLog.Where(p => !p.Id.StartsWith("tone-"))
            .All(p => MathF.Abs(12f * MathF.Log2(p.Rate)) <= 0.15f + 1e-4f).Should().BeTrue();
        engine.PlayLog.Where(p => !p.Id.StartsWith("tone-")).Select(p => p.Rate).Distinct().Count().Should().BeGreaterThan(50);
        engine.PlayLog.Count(p => p.Id == "points-12").Should().Be(50);
    }

    /// <summary>The Rust engine's own check: at 1.4 m/s, 6 s of walking gives 11 footsteps.</summary>
    [Fact]
    public void footsteps_keep_the_engines_pace()
    {
        //Arrange
        var engine = new ForestSoundEngine(TestFiles.Bank);
        engine.Mixer.SetLocomotionSpeed(1.4f);

        //Act
        engine.RenderFrames((int)(6f * DspMath.SR) / 32 * 32);

        //Assert
        engine.StepsPlayed.Should().Be(11);
    }
}
