using System;
using ForestGame.Rules.Maths;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Mixing;
using SilverAssertions;
using Xunit;

namespace ForestGame.Sound.Tests;

/// <summary>The Rust engine's own unit tests of its spatialiser, reverberator and filters, ported.</summary>
public class SpatializerTests
{
    [Fact]
    public void WoodworthItd_at_the_side_is_about_0_66_ms()
        => MathF.Abs(Spatializer.WoodworthItd(MathF.PI / 2f) * 1000f - 0.656f).Should().BeLessThan(0.005f);

    [Fact]
    public void DistanceGain_is_monotonic_and_has_the_designed_levels()
    {
        //Arrange
        float last = float.PositiveInfinity;
        float Db(float d) => 20f * MathF.Log10(Spatializer.DistanceGain(d));

        //Act & Assert
        for (int i = 1; i < 800; i++)
        {
            float g = Spatializer.DistanceGain(i * 0.1f);
            g.Should().BeLessThanOrEqualTo(last + 1e-6f);
            last = g;
        }
        MathF.Abs(Db(1f)).Should().BeLessThan(0.01f);
        MathF.Abs(Db(12f) + 21.58f).Should().BeLessThan(0.05f);
        MathF.Abs(Db(40f) + 26.81f).Should().BeLessThan(0.1f);
        Spatializer.DistanceGain(85f).Should().Be(0f);
    }

    [Fact]
    public void ShadowAlpha_matches_brown_and_duda()
    {
        //Assert
        MathF.Abs(Spatializer.ShadowAlpha(0f) - 2f).Should().BeLessThan(1e-5f);
        MathF.Abs(Spatializer.ShadowAlpha(Glam.ToRadians(150f)) - 0.1f).Should().BeLessThan(1e-5f);
    }

    private static float DecayTime(float rt60)
    {
        var rv = new Reverb(new ReverbSettings(rt60, 20_000f, 1f));
        int n = (int)(DspMath.SR * rt60 * 1.5f);
        var input = new float[n];
        input[0] = 1f;
        var l = new float[n];
        var r = new float[n];
        rv.Process(input, l, r);
        int w = (int)(DspMath.SR * 0.05f);
        int windows = (n + w - 1) / w;
        var e = new float[windows];
        for (int k = 0; k < n; k++)
        {
            e[k / w] += l[k] * l[k] + r[k] * r[k];
        }
        float e0 = 0f;
        foreach (float x in e)
        {
            e0 = MathF.Max(e0, x);
        }
        int t5 = Array.FindIndex(e, x => 10f * MathF.Log10(x / e0) < -5f);
        int t35 = Array.FindIndex(e, x => 10f * MathF.Log10(x / e0) < -35f);
        return (t35 - t5) * 0.05f * 2f;
    }

    [Fact]
    public void Reverb_decay_time_follows_the_setting()
    {
        //Assert
        foreach (float rt in new[] { 0.8f, 3f })
        {
            MathF.Abs(DecayTime(rt) - rt).Should().BeLessThan(rt * 0.2f, $"rt60 {rt}");
        }
    }

    private static float Response(BiquadKind kind, float gainDb, float centre, float q, float freq)
    {
        var b = Biquad.Identity;
        b.SetCoefficients(Biquad.Design(kind, gainDb, centre, q));
        float phase = 0f;
        float peak = 0f;
        for (int i = 0; i < 48_000; i++)
        {
            float y = b.Process(MathF.Sin(MathF.Tau * phase));
            phase += freq / DspMath.SR;
            phase -= MathF.Floor(phase);
            if (i > 24_000)
            {
                peak = MathF.Max(peak, MathF.Abs(y));
            }
        }
        return peak;
    }

    [Fact]
    public void Biquad_peak_has_its_gain_at_the_centre()
        => MathF.Abs(DspMath.GainToDb(Response(BiquadKind.Peak, 6f, 2_000f, 1f, 2_000f)) - 6f).Should().BeLessThan(0.2f);

    [Fact]
    public void Biquad_high_shelf_reaches_its_gain()
    {
        //Assert
        MathF.Abs(DspMath.GainToDb(Response(BiquadKind.HighShelf, -6f, 2_000f, 0.7f, 15_000f)) + 6f).Should().BeLessThan(0.5f);
        MathF.Abs(DspMath.GainToDb(Response(BiquadKind.HighShelf, -6f, 2_000f, 0.7f, 200f))).Should().BeLessThan(0.3f);
    }

    [Fact]
    public void DelayLine_interpolates_a_ramp_exactly()
    {
        //Arrange
        var d = new DelayLine(64);
        for (int i = 0; i < 40; i++)
        {
            d.Push(i);
        }

        //Assert
        // The last sample written is 39 (delay 0); delay 10.25 -> 28.75.
        MathF.Abs(d.Read(10.25f) - 28.75f).Should().BeLessThan(1e-4f);
    }

    [Fact]
    public void AudioRng_is_uniform_enough()
    {
        //Arrange
        var r = new AudioRng(7);
        double sum = 0;

        //Act
        for (int i = 0; i < 100_000; i++)
        {
            sum += r.Unit();
        }

        //Assert
        Math.Abs(sum / 100_000 - 0.5).Should().BeLessThan(0.01);
    }
}
