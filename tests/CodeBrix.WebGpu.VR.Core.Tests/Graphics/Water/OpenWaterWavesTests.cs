using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Water;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Water;

/// <summary>The open-water (Gerstner) waves against their formulas (ported from the WebPlatform graphics crate's water/tests.rs).</summary>
public class OpenWaterWavesTests
{
    internal static OpenWaterWaves Sea() => new OpenWaterWaves(new[]
    {
        new GerstnerWave { Direction = 0.3f, Wavelength = 8f, Amplitude = 0.2f, Steepness = 0.6f, Phase = 0.4f },
        new GerstnerWave { Direction = 1.9f, Wavelength = 3f, Amplitude = 0.05f, Steepness = 0.8f, Phase = 2f },
        new GerstnerWave { Direction = -0.8f, Wavelength = 13f, Amplitude = 0.3f, Steepness = 0.4f, Phase = 5f, Speed = 3f },
    });

    private static IReadOnlyList<ResolvedWave> Resolve(OpenWaterWaves sea) => sea.Waves.Select(w => GerstnerMath.Resolve(w, 9.81f)).ToArray();

    [Fact]
    public void zero_amplitude_is_flat_water()
    {
        //Arrange
        OpenWaterWaves flat = new OpenWaterWaves(new[] { new GerstnerWave { Amplitude = 0f } });

        //Act and Assert
        flat.DisplacementAt(1f, 2f, 3.0).Should().Be(Vector3.Zero);
        flat.NormalAt(1f, 2f, 3.0).Should().Be(Vector3.UnitY);
        flat.HeightAt(1f, 2f, 3.0).Should().Be(0f);
        OpenWaterWaves.FromWind(0f, 0f, 8, 1).Waves.Should().BeEmpty();
    }

    [Fact]
    public void a_crest_travels_at_the_deep_water_speed()
    {
        //Arrange - the crest starts at x = 0 (phase 0) and is at x = speed * t a little later
        OpenWaterWaves wave = new OpenWaterWaves(new[] { new GerstnerWave { Steepness = 0f } });
        float speed = MathF.Sqrt(9.81f * 8f / MathF.Tau);

        //Act
        OpenWaterWaves slow = wave.WithGravity(4f);

        //Assert
        foreach (double t in new[] { 0.1, 0.5, 1.0 }) wave.DisplacementAt(speed * (float)t, 0f, t).Y.Should().BeApproximately(0.15f, 1e-4f);
        slow.DisplacementAt(MathF.Sqrt(4f * 8f / MathF.Tau), 0f, 1.0).Y.Should().BeApproximately(0.15f, 1e-4f);
        wave.WithGravity(-1f).Should().BeSameAs(wave);
    }

    [Fact]
    public void a_still_water_point_moves_on_an_ellipse()
    {
        //Arrange
        OpenWaterWaves wave = new OpenWaterWaves(new[] { new GerstnerWave { Amplitude = 0.3f, Steepness = 0.5f } });

        //Act and Assert
        for (int i = 0; i < 20; i++)
        {
            Vector3 d = wave.DisplacementAt(1.3f, 0.7f, i * 0.17);
            MathF.Abs(d.Z).Should().BeLessThan(1e-6f);
            ((d.X / 0.15f * (d.X / 0.15f)) + (d.Y / 0.3f * (d.Y / 0.3f))).Should().BeApproximately(1f, 1e-4f);
        }
    }

    [Fact]
    public void Normal_equals_the_numeric_tangents()
    {
        //Arrange
        IReadOnlyList<ResolvedWave> resolved = Resolve(Sea());
        float[] phases = GerstnerMath.Phases(resolved, 7.25);
        Vector3 Moved(Vector2 p) => new Vector3(p.X, 0f, p.Y) + GerstnerMath.Displacement(resolved, phases, p);

        //Act and Assert
        foreach ((float x, float z) in new[] { (0f, 0f), (1.7f, -2.3f), (5.5f, 4.1f), (-3f, 8f) })
        {
            Vector2 p = new Vector2(x, z);
            const float E = 1e-2f;
            Vector3 tx = (Moved(p + (Vector2.UnitX * E)) - Moved(p - (Vector2.UnitX * E))) / (2f * E);
            Vector3 tz = (Moved(p + (Vector2.UnitY * E)) - Moved(p - (Vector2.UnitY * E))) / (2f * E);
            Vector3 numeric = Vector3.Normalize(Vector3.Cross(tz, tx));
            (numeric - GerstnerMath.Normal(resolved, phases, p)).Length().Should().BeLessThan(1e-4f);
        }
    }

    [Fact]
    public void FromWind_seas_never_loop_and_stay_within_sixty_degrees()
    {
        //Arrange
        float sixty = 60f * (MathF.PI / 180f);

        //Act and Assert
        for (uint seed = 1; seed < 12; seed++)
        {
            foreach (float wind in new[] { 1.5f, 5f, 12f })
            {
                OpenWaterWaves sea = OpenWaterWaves.FromWind(0.5f, wind, 16, seed);
                sea.Should().Be(OpenWaterWaves.FromWind(0.5f, wind, 16, seed));
                sea.Waves.Should().HaveCount(16);
                foreach (GerstnerWave w in sea.Waves)
                {
                    MathF.Abs(w.Direction - 0.5f).Should().BeLessThanOrEqualTo(sixty + 1e-5f);
                    w.Amplitude.Should().BeGreaterThan(0f);
                    w.Wavelength.Should().BeGreaterThan(0f);
                }

                new OpenWaterWaves(sea.Waves).Waves.Should().HaveCount(16);
                IReadOnlyList<ResolvedWave> resolved = Resolve(sea);
                float span = 0.83f * wind * wind;
                foreach (double t in new[] { 0.0, 3.3 })
                {
                    float[] phases = GerstnerMath.Phases(resolved, t);
                    bool looped = false;
                    for (int i = 0; i < 40; i++)
                    {
                        for (int j = 0; j < 40; j++)
                        {
                            if (GerstnerMath.Jacobian(resolved, phases, new Vector2(i, j) * span / 20f) <= 0f) looped = true;
                        }
                    }

                    looped.Should().BeFalse();
                }
            }
        }

        OpenWaterWaves.FromWind(0.5f, 5f, 8, 1).Should().NotBe(OpenWaterWaves.FromWind(0.5f, 5f, 8, 2));
        float longest = OpenWaterWaves.FromWind(0f, 10f, 16, 3).Waves.Max(w => w.Wavelength);
        longest.Should().BeInRange(83.0001f, 139.9999f);
    }

    [Fact]
    public void constructor_refuses_looping_seas_and_bad_waves()
    {
        //Arrange
        Action steep = () => _ = new OpenWaterWaves(new[] { new GerstnerWave { Wavelength = 1f, Amplitude = 0.3f, Steepness = 1f } });
        Action[] bad =
        {
            () => _ = new OpenWaterWaves(Enumerable.Repeat(new GerstnerWave(), 17)),
            () => _ = new OpenWaterWaves(new[] { new GerstnerWave { Wavelength = 0f } }),
            () => _ = new OpenWaterWaves(new[] { new GerstnerWave { Steepness = 1.5f } }),
            () => _ = new OpenWaterWaves(new[] { new GerstnerWave { Speed = 0f } }),
            () => _ = new OpenWaterWaves(new[] { new GerstnerWave { Amplitude = -1f } }),
        };

        //Act and Assert
        steep.Should().Throw<ArgumentException>().WithMessage("*1.885*").WithMessage("*0.531*");
        foreach (Action action in bad) action.Should().Throw<ArgumentException>();
    }

    [Fact]
    public void HeightAt_matches_a_brute_force_search()
    {
        //Arrange
        OpenWaterWaves sea = Sea();
        IReadOnlyList<ResolvedWave> resolved = Resolve(sea);

        //Act and Assert
        foreach ((float x, float z, double t) in new[] { (0f, 0f, 0.0), (3.3f, -1.2f, 2.5), (-7f, 4.4f, 11.0), (12f, 9f, 100.0) })
        {
            float[] phases = GerstnerMath.Phases(resolved, t);
            Vector2 target = new Vector2(x, z);
            Vector2 best = target;
            float reach = 1f;
            for (int round = 0; round < 12; round++)
            {
                (float Error, Vector2 P) found = (float.MaxValue, best);
                for (int i = -10; i <= 10; i++)
                {
                    for (int j = -10; j <= 10; j++)
                    {
                        Vector2 p = best + (new Vector2(i, j) * reach / 10f);
                        Vector3 d = GerstnerMath.Displacement(resolved, phases, p);
                        float error = (p + new Vector2(d.X, d.Z) - target).Length();
                        if (error < found.Error) found = (error, p);
                    }
                }

                best = found.P;
                reach /= 4f;
            }

            float brute = GerstnerMath.Displacement(resolved, phases, best).Y;
            sea.HeightAt(x, z, t).Should().BeApproximately(brute, 1e-3f * 0.3f);
            Vector3 n = sea.NormalAt(x, z, t);
            n.Length().Should().BeApproximately(1f, 1e-5f);
            n.Y.Should().BeGreaterThan(0.5f);
        }

        sea.MaxHeight.Should().BeApproximately(0.55f, 1e-6f);
    }

    [Fact]
    public void GetRecords_computes_the_phase_in_double()
    {
        //Arrange
        OpenWaterWaves sea = Sea();
        const double T = 1.0e5;

        //Act
        GerstnerWaveRecord[] records = sea.GetRecords(T);

        //Assert
        records.Should().HaveCount(3);
        for (int index = 0; index < 3; index++)
        {
            GerstnerWave wave = sea.Waves[index];
            double k = Math.Tau / wave.Wavelength;
            double speed = wave.Speed.HasValue ? wave.Speed.Value : Math.Sqrt(9.81f / k);
            double expected = GerstnerMath.RemEuclid((speed * k * T) + wave.Phase, Math.Tau);
            ((double)records[index].Motion.Y).Should().BeApproximately(expected, 1e-5);
            ((double)records[index].Direction.Z).Should().BeApproximately(k, 1e-6);
            records[index].Motion.X.Should().Be(wave.Steepness * wave.Amplitude);
        }
    }

    [Fact]
    public void NormalFade_fades_short_waves_by_distance_and_DisplacesGrid_keeps_them_off_coarse_grids()
    {
        //Arrange
        float mid = OpenWaterWaves.NormalFade(1.5f, 0.5f);

        //Act and Assert
        OpenWaterWaves.NormalFade(1f, 0.5f).Should().Be(0f);
        OpenWaterWaves.NormalFade(2f, 0.5f).Should().Be(1f);
        mid.Should().BeGreaterThan(0f);
        mid.Should().BeLessThan(1f);
        OpenWaterWaves.NormalFade(1.2f, 0.5f).Should().BeLessThan(OpenWaterWaves.NormalFade(1.4f, 0.5f));
        OpenWaterWaves.DisplacesGrid(4f, 1f).Should().BeTrue();
        OpenWaterWaves.DisplacesGrid(3.9f, 1f).Should().BeFalse();
    }
}
