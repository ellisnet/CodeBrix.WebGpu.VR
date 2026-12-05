using System;
using System.Linq;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Voices;
using SilverAssertions;
using Xunit;

namespace ForestGame.Sound.Tests;

public class AvianWingsVoiceTests
{
    /// <summary>The Rust engine's phase-locked loop test: after a second at 3 beats per second the phase is back at 0.4.</summary>
    [Fact]
    public void SetWing_locks_the_phase_to_the_games_phase()
    {
        //Arrange
        var a = new AvianWingsVoice(TestFiles.Bank);
        a.SetWing(0.4f, 3f);
        var buf = new float[48_000];

        //Act
        a.Render(buf);

        //Assert
        float e = MathF.Abs(a.Phase - 0.4f);
        MathF.Min(e, 1f - e).Should().BeLessThan(0.01f);
    }

    [Fact]
    public void the_loop_of_the_beat_rate_plays_and_the_whooshes_follow_the_downstroke()
    {
        //Arrange
        var a = new AvianWingsVoice(TestFiles.Bank);
        a.SetWing(0f, 2f);
        var buf = new float[48_000 * 3];

        //Act
        a.Render(buf);

        //Assert
        a.Current.Clip.Entry.Id.Should().Be("avian-wings-carry");
        // Energy in the middle of the downstroke (phase 0.2-0.3) against the start of the upstroke
        // (phase 0.5-0.6), over the last two beats (the Rust engine's test of its synthesis).
        const int beat = 24_000;
        double down = 0, up = 0;
        for (int b = 4; b < 6; b++)
        {
            int s = b * beat;
            down += buf.Skip(s + beat / 5).Take(beat / 10).Sum(x => (double)x * x);
            up += buf.Skip(s + beat / 2).Take(beat / 10).Sum(x => (double)x * x);
        }
        down.Should().BeGreaterThan(5 * up);
    }

    [Fact]
    public void a_new_beat_rate_switches_loops_at_the_top_of_the_stroke()
    {
        //Arrange
        var a = new AvianWingsVoice(TestFiles.Bank);
        a.SetWing(0f, 1.1f);
        var buf = new float[24_000];
        a.Render(buf);
        a.Render(buf);
        string roaming = a.Current.Clip.Entry.Id;

        //Act
        a.SetWing(a.Phase, 2.4f);
        a.Render(buf);
        a.Render(buf);

        //Assert
        roaming.Should().Be("avian-wings-roam");
        a.Current.Clip.Entry.Id.Should().Be("avian-wings-hover");
        buf.All(float.IsFinite).Should().BeTrue();
    }
}
