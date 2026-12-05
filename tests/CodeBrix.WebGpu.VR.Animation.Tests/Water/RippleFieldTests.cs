using System;
using System.Collections.Generic;
using System.Linq;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Water;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Water;

/// <summary>
/// The ripple field - ports of the reference crate's host tests: rings, decay, superposition, the
/// swell, walls, rain as a function of time, the live-drop cap, seeking exactness, the packed
/// records and the checks.
/// </summary>
public class RippleFieldTests
{
    private static RectangleF Pool() => new RectangleF(0f, 0f, 800f, 600f);

    private static RippleField Field() => new RippleField(Pool());

    private static RippleField OneDrop(float x, float y, double time) => Field().WithDrop(new RippleDrop(new PointF(x, y), time));

    private static (long, float, float, float, float) Key(RippleDrop d) => (BitConverter.DoubleToInt64Bits(d.Time), d.Center.X, d.Center.Y, d.Strength, d.Size);

    [Fact]
    public void HeightAt_is_zero_before_a_drop_lands_and_after_its_life()
    {
        //Arrange
        RippleField f = OneDrop(400f, 300f, 2.0);
        double life = f.DropLife;
        float before = 0f, after = 0f, during = 0f;

        //Act
        for (int i = 0; i < 400; i++)
        {
            float x = 400f + i;
            before = MathF.Max(before, MathF.Abs(f.HeightAt(x, 300f, 1.999)));
            after = MathF.Max(after, MathF.Abs(f.HeightAt(x, 300f, 2.0 + life + 0.001)));
            during = MathF.Max(during, MathF.Abs(f.HeightAt(x, 300f, 3.0)));
        }

        //Assert
        before.Should().Be(0f);
        after.Should().Be(0f);
        during.Should().BeGreaterThan(0.1f);
        Math.Abs(life - (1.8f * Math.Log(100.0))).Should().BeLessThan(1e-12);
    }

    [Fact]
    public void RingRadius_is_speed_times_age_within_the_life()
    {
        //Arrange
        RippleField f = Field();
        var d = new RippleDrop(new PointF(10f, 10f), 1.0);

        //Act / Assert
        f.RingRadius(d, 0.99).Should().BeNull();
        f.RingRadius(d, 1.0).Should().Be(0f);
        f.RingRadius(d, 2.5).Should().Be(135f);
        f.RingRadius(d, 1.0 + f.DropLife).Should().BeNull();
    }

    [Fact]
    public void The_ring_front_trough_and_crest_found_numerically_match_RingRadius()
    {
        //Arrange
        RippleField f = OneDrop(0f, 0f, 0.0);
        double t = 1.5;
        float radius = f.RingRadius(f.Drops[0], t).Value;
        const float Lambda = 16f;
        float trough = 0f, troughH = Single.MaxValue, crest = 0f, crestH = Single.MinValue;
        float? zero = null;
        float previous = f.HeightAt(radius - (3f * Lambda), 0f, t);
        float x = radius - (3f * Lambda);

        //Act
        while (x < radius + (2f * Lambda))
        {
            x += 0.01f;
            float h = f.HeightAt(x, 0f, t);
            if (h < troughH) { (trough, troughH) = (x, h); }
            if (x > radius - (Lambda / 8f) && h > crestH) { (crest, crestH) = (x, h); }
            if (previous < 0f && h >= 0f && MathF.Abs(x - radius) < Lambda / 4f) { zero = x; }
            previous = h;
        }

        //Assert
        zero.HasValue.Should().BeTrue();
        MathF.Abs(zero.Value - radius).Should().BeLessThan(Lambda / 10f);
        MathF.Abs(trough - (radius - (Lambda / 4f))).Should().BeLessThan(Lambda / 10f);
        MathF.Abs(crest - (radius + (0.15f * Lambda))).Should().BeLessThan(Lambda / 10f);
    }

    [Fact]
    public void SlopeAt_is_the_derivative_of_the_height()
    {
        //Arrange
        RippleField f = OneDrop(300f, 260f, 0.0)
            .WithDrop(new RippleDrop(new PointF(420f, 330f), 0.4) { Strength = 0.7f, Size = 1.2f })
            .WithSwell(RippleSwell.Gentle(3, 120f, 0.6f));
        double t = 1.3;
        const float Step = 0.05f;
        float worst = 0f;

        //Act
        for (int j = 0; j < 40; j++)
        {
            for (int i = 0; i < 40; i++)
            {
                float x = 250f + (i * 6.3f), y = 200f + (j * 5.7f);
                PointF s = f.SlopeAt(x, y, t);
                float nx = (f.HeightAt(x + Step, y, t) - f.HeightAt(x - Step, y, t)) / (2f * Step);
                float ny = (f.HeightAt(x, y + Step, t) - f.HeightAt(x, y - Step, t)) / (2f * Step);
                worst = MathF.Max(worst, MathF.Max(MathF.Abs(s.X - nx), MathF.Abs(s.Y - ny)));
            }
        }

        //Assert
        worst.Should().BeLessThan(1e-3f);
    }

    [Fact]
    public void FocusAt_is_the_laplacian_of_the_height()
    {
        //Arrange
        RippleField f = OneDrop(300f, 260f, 0.0).WithSwell(RippleSwell.Gentle(8, 140f, 0.4f));
        double t = 1.1;
        const float Step = 0.25f;
        float worst = 0f, largest = 0f;

        //Act
        for (int j = 0; j < 30; j++)
        {
            for (int i = 0; i < 30; i++)
            {
                float x = 300f + (i * 4.9f), y = 260f + (j * 4.3f);
                float c = f.HeightAt(x, y, t);
                float numeric = (f.HeightAt(x + Step, y, t) + f.HeightAt(x - Step, y, t) + f.HeightAt(x, y + Step, t) + f.HeightAt(x, y - Step, t) - (4f * c)) / (Step * Step);
                float focus = f.FocusAt(x, y, t);
                worst = MathF.Max(worst, MathF.Abs(focus - numeric));
                largest = MathF.Max(largest, MathF.Abs(focus));
            }
        }

        //Assert
        largest.Should().BeGreaterThan(0.02f);
        worst.Should().BeLessThan((0.02f * largest) + 2e-3f);
    }

    [Fact]
    public void Amplitude_falls_to_1_over_e_every_decay_seconds_and_eases_in_over_one_period()
    {
        //Arrange
        RippleField f = OneDrop(100f, 100f, 0.0);
        RippleDrop d = f.Drops[0];

        //Act
        double a1 = f.Amplitude(d, 1.0);
        double a2 = f.Amplitude(d, 1.0 + 1.8f);

        //Assert
        Math.Abs((a2 / a1) - Math.Exp(-1.0)).Should().BeLessThan(1e-12);
        f.Amplitude(d, 0.0).Should().Be(0.0);
        f.Amplitude(d, 16.0 / 90.0 / 2.0).Should().BeLessThan(f.Amplitude(d, 16.0 / 90.0));
        Math.Abs(f.Amplitude(d, 16.0 / 90.0) - Math.Exp(-(16.0 / 90.0) / 1.8f)).Should().BeLessThan(1e-9);
        f.LiveDrops(0.0).Should().BeEmpty();
    }

    [Fact]
    public void Drops_superpose_linearly_and_are_kept_sorted_by_time()
    {
        //Arrange
        var a = new RippleDrop(new PointF(300f, 300f), 0.2);
        var b = new RippleDrop(new PointF(360f, 280f), 0.5) { Strength = 0.6f, Size = 0.8f };
        RippleField fa = Field().WithDrop(a);
        RippleField fb = Field().WithDrop(b);
        RippleField both = Field().WithDrops(new[] { b, a });

        //Act / Assert
        for (int i = 0; i < 200; i++)
        {
            float x = 250f + (i * 0.9f), y = 240f + (i * 0.4f);
            MathF.Abs(both.HeightAt(x, y, 1.2) - (fa.HeightAt(x, y, 1.2) + fb.HeightAt(x, y, 1.2))).Should().BeLessThan(1e-5f);
            PointF s1 = fa.SlopeAt(x, y, 1.2), s2 = fb.SlopeAt(x, y, 1.2), s = both.SlopeAt(x, y, 1.2);
            MathF.Abs(s.X - s1.X - s2.X).Should().BeLessThan(1e-5f);
            MathF.Abs(s.Y - s1.Y - s2.Y).Should().BeLessThan(1e-5f);
        }
        both.Drops[0].Should().Be(a);
    }

    [Fact]
    public void Swell_waves_travel_at_their_speed()
    {
        //Arrange
        var wave = new SwellWave { Angle = 30f, Wavelength = 100f, Height = 0.8f, Speed = 25f, Phase = 0.4f };
        RippleField f = Field().WithSwell(new RippleSwell(new[] { wave }));
        float dx = MathF.Cos(30f * MathF.PI / 180f), dy = MathF.Sin(30f * MathF.PI / 180f);
        const double Dt = 0.7;

        //Act / Assert
        for (int i = 0; i < 100; i++)
        {
            float x = 100f + (i * 3.1f), y = 120f + (i * 1.7f);
            float now = f.HeightAt(x, y, 5.0);
            float earlier = f.HeightAt(x - (25f * (float)Dt * dx), y - (25f * (float)Dt * dy), 5.0 - Dt);
            MathF.Abs(now - earlier).Should().BeLessThan(2e-4f);
        }
        float h0 = f.HeightAt(10f, 20f, 0.0);
        float k = 2f * MathF.PI / 100f;
        MathF.Abs(h0 - (0.8f * MathF.Sin((k * ((dx * 10f) + (dy * 20f))) + 0.4f))).Should().BeLessThan(1e-5f);
    }

    [Fact]
    public void Gentle_is_four_seeded_waves_within_the_height()
    {
        //Arrange / Act
        IReadOnlyList<SwellWave> a = RippleSwell.Gentle(42, 120f, 0.9f).Waves;
        IReadOnlyList<SwellWave> b = RippleSwell.Gentle(42, 120f, 0.9f).Waves;
        IReadOnlyList<SwellWave> c = RippleSwell.Gentle(43, 120f, 0.9f).Waves;
        static string Text(IReadOnlyList<SwellWave> w) => string.Join(";", w.Select(v => $"{v.Angle:R},{v.Wavelength:R},{v.Height:R},{v.Speed:R},{v.Phase:R}"));

        //Assert
        Text(a).Should().Be(Text(b));
        Text(a).Should().NotBe(Text(c));
        a.Count.Should().Be(4);
        a[0].Wavelength.Should().Be(120f);
        MathF.Abs(a.Sum(w => w.Height) - 0.9f).Should().BeLessThan(1e-5f);
        a.All(w => w.Speed > 0f && w.Angle >= 0f && w.Angle < 360f).Should().BeTrue();
    }

    [Fact]
    public void Walls_reflect_so_the_normal_slope_at_a_wall_is_zero()
    {
        //Arrange: a drop near the left wall; at 1 s its ring has crossed the wall
        RippleField walled = new RippleField(Pool(), new RippleOptions { Walls = true }).WithDrop(new RippleDrop(new PointF(40f, 300f), 0.0));
        RippleField open = OneDrop(40f, 300f, 0.0);
        float normal = 0f, along = 0f, openNormal = 0f;

        //Act
        for (int j = 0; j < 300; j++)
        {
            float y = 150f + j;
            PointF s = walled.SlopeAt(0f, y, 1.0);
            normal = MathF.Max(normal, MathF.Abs(s.X));
            along = MathF.Max(along, MathF.Abs(s.Y));
            openNormal = MathF.Max(openNormal, MathF.Abs(open.SlopeAt(0f, y, 1.0).X));
        }
        var images = new List<RippleDrop>();
        foreach (float x in new[] { -40f, 40f, 1560f })
        {
            foreach (float y in new[] { -300f, 300f, 900f }) { images.Add(new RippleDrop(new PointF(x, y), 0.0)); }
        }
        RippleField mirrored = Field().WithDrops(images);

        //Assert
        openNormal.Should().BeGreaterThan(0.01f);
        along.Should().BeGreaterThan(0.01f);
        normal.Should().BeLessThan((1e-4f * MathF.Max(openNormal, 1f)) + 1e-5f);
        for (int i = 0; i < 100; i++)
        {
            float x = i * 2f, y = 200f + i;
            MathF.Abs(walled.HeightAt(x, y, 1.0) - mirrored.HeightAt(x, y, 1.0)).Should().BeLessThan(1e-5f);
        }
    }

    [Fact]
    public void Rain_found_directly_equals_rain_found_by_stepping()
    {
        //Arrange
        RippleField f = Field().WithRain(new RippleRain(6f, 17));
        double life = f.DropLife;
        var seen = new HashSet<(long, float, float, float, float)>();
        var seenDrops = new List<RippleDrop>();

        //Act
        for (int n = 0; n <= 720; n++)
        {
            foreach (RippleDrop d in f.LiveDrops(n / 60.0))
            {
                if (seen.Add(Key(d))) { seenDrops.Add(d); }
            }
        }
        var stepped = new HashSet<(long, float, float, float, float)>(seenDrops.Where(d => 12.0 - d.Time < life && d.Time <= 12.0).Select(Key));
        var direct = new HashSet<(long, float, float, float, float)>(f.LiveDrops(12.0).Select(Key));

        //Assert
        direct.Count.Should().BeGreaterThan(20);
        direct.SetEquals(stepped).Should().BeTrue();
    }

    [Fact]
    public void A_rain_drop_from_one_window_is_still_alive_in_the_next()
    {
        //Arrange
        RippleField f = Field().WithRain(new RippleRain(3f, 5));
        RippleDrop late = f.LiveDrops(4.999).Where(d => d.Time >= 4.0 && d.Time < 4.999).OrderBy(d => d.Time).Last();

        //Act
        IReadOnlyList<RippleDrop> at5 = f.LiveDrops(5.001);
        IReadOnlyList<RippleDrop> at12 = f.LiveDrops(4.0 + f.DropLife + 1.0);

        //Assert
        at5.Any(d => Key(d) == Key(late)).Should().BeTrue();
        at12.All(d => Key(d) != Key(late)).Should().BeTrue();
        float r = f.RingRadius(late, 5.3).Value;
        MathF.Abs(f.HeightAt(late.Center.X + r - 4f, late.Center.Y, 5.3)).Should().BeGreaterThan(0f);
    }

    [Fact]
    public void Rain_mean_count_per_window_approaches_the_rate_within_its_ranges()
    {
        //Arrange
        var rain = new RippleRain(2.5f, 99);
        var output = new List<RippleDrop>();

        //Act
        for (int k = 0; k < 4000; k++) { rain.Window(k, Pool(), output); }

        //Assert
        Math.Abs((output.Count / 4000.0) - 2.5).Should().BeLessThan(0.1);
        output.All(d => d.Center.X >= 0f && d.Center.X < 800f && d.Center.Y >= 0f && d.Center.Y < 600f).Should().BeTrue();
        output.All(d => d.Strength >= 0.4f && d.Strength <= 1f && d.Size >= 0.7f && d.Size <= 1.3f).Should().BeTrue();
    }

    [Fact]
    public void Rain_with_the_same_seed_rains_alike_and_start_and_end_leave_the_others_in_place()
    {
        //Arrange
        var basic = new RippleRain(4f, 3);
        var windowed = new RippleRain(4f, 3) { Start = 2.5, End = 6.25 };
        var other = new RippleRain(4f, 4);
        List<RippleDrop> a = new(), b = new(), c = new(), w = new();

        //Act
        for (int k = -2; k < 10; k++)
        {
            basic.Window(k, Pool(), a);
            basic.Window(k, Pool(), b);
            other.Window(k, Pool(), c);
            windowed.Window(k, Pool(), w);
        }

        //Assert
        a.Should().Equal(b);
        a.Should().NotEqual(c);
        a.All(d => d.Time >= 0.0).Should().BeTrue();
        w.Should().Equal(a.Where(d => d.Time >= 2.5 && d.Time < 6.25));
    }

    [Fact]
    public void Rain_falls_in_its_area()
    {
        //Arrange
        var rain = new RippleRain(10f, 1) { Area = new RectangleF(100f, 50f, 20f, 10f) };
        var output = new List<RippleDrop>();

        //Act
        for (int k = 0; k < 50; k++) { rain.Window(k, Pool(), output); }

        //Assert
        output.Should().NotBeEmpty();
        output.All(d => d.Center.X >= 100f && d.Center.X < 120f && d.Center.Y >= 50f && d.Center.Y < 60f).Should().BeTrue();
    }

    [Fact]
    public void LiveDrops_are_capped_at_the_strongest()
    {
        //Arrange: 300 drops, strengths rising with the index, all landed at 0
        RippleField f = Field().WithDrops(Enumerable.Range(0, 300).Select(i => new RippleDrop(new PointF(i, 10f), 0.0) { Strength = 0.001f * (i + 1) }));

        //Act
        List<RippleDrop> live = f.SelectLive(1.0, out int skipped);

        //Assert
        live.Count.Should().Be(RippleField.MaxLiveDrops);
        skipped.Should().Be(300 - RippleField.MaxLiveDrops);
        live.All(d => d.Strength > 0.001f * 44.5f).Should().BeTrue();
        live.Zip(live.Skip(1), (p, q) => p.Center.X < q.Center.X).All(v => v).Should().BeTrue();
        f.Pack(1.0).Skipped.Should().Be(44);
    }

    [Fact]
    public void The_field_at_a_time_is_the_same_however_it_is_reached()
    {
        //Arrange
        RippleField f = OneDrop(200f, 200f, 1.0).WithDrop(new RippleDrop(new PointF(500f, 350f), 9.5)).WithRain(new RippleRain(5f, 8))
            .WithSwell(RippleSwell.Gentle(1, 150f, 0.5f));
        var points = Enumerable.Range(0, 50).Select(i => (X: 120f + (i * 11f), Y: 90f + (i * 8f))).ToArray();
        int[] direct = points.Select(p => BitConverter.SingleToInt32Bits(f.HeightAt(p.X, p.Y, 12.0))).ToArray();

        //Act
        for (int n = 0; n <= 144; n++) { f.HeightAt(300f, 300f, n / 12.0); }
        int[] played = points.Select(p => BitConverter.SingleToInt32Bits(f.HeightAt(p.X, p.Y, 12.0))).ToArray();
        f.HeightAt(1f, 1f, 30.0);
        int[] sought = points.Select(p => BitConverter.SingleToInt32Bits(f.HeightAt(p.X, p.Y, 12.0))).ToArray();

        //Assert
        played.Should().Equal(direct);
        sought.Should().Equal(direct);
        direct.Any(b => BitConverter.Int32BitsToSingle(b) != 0f).Should().BeTrue();
    }

    [Fact]
    public void Pack_writes_the_drop_and_swell_records()
    {
        //Arrange
        var swell = new RippleSwell(new[] { new SwellWave { Angle = 90f, Wavelength = 50f, Height = 0.3f, Speed = 10f, Phase = 1f } });
        RippleField f = new RippleField(new RectangleF(10f, 20f, 300f, 200f), new RippleOptions { Walls = true })
            .WithDrop(new RippleDrop(new PointF(50f, 60f), 1.0) { Strength = 0.5f, Size = 2f }).WithSwell(swell);

        //Act
        RippleMath packed = f.Pack(2.0);

        //Assert
        (packed.Left, packed.Top, packed.Right, packed.Bottom).Should().Be((10f, 20f, 310f, 220f));
        (packed.Drops, packed.Waves, packed.Walls).Should().Be((1, 1, true));
        packed.Records.Length.Should().Be(12);
        float amplitude = (float)(0.5 * Math.Exp(-1.0 / 1.8f));
        packed.Records.Take(8).Should().Equal(50f, 60f, 90f, amplitude, 32f, 3f * 32f / 2f, 1f, 0f);
        double k = 2.0 * Math.PI / 50.0;
        double phase = (1.0 - (k * 10.0 * 2.0)) % (2.0 * Math.PI);
        if (phase < 0.0) { phase += 2.0 * Math.PI; }
        MathF.Abs(packed.Records[8]).Should().BeLessThan(1e-6f);
        MathF.Abs(packed.Records[9] - (float)k).Should().BeLessThan(1e-6f);
        (packed.Records[10], packed.Records[11]).Should().Be((0.3f, (float)phase));
        packed.Evaluate(120f, 80f).Height.Should().Be(f.HeightAt(120f, 80f, 2.0));
    }

    [Fact]
    public void The_checks_say_what_is_wrong()
    {
        //Arrange
        Action place = () => new RippleField(new RectangleF(0f, 0f, 0f, 10f));
        Action speed = () => new RippleField(Pool(), new RippleOptions { Speed = 0f });
        Action decay = () => new RippleField(Pool(), new RippleOptions { Decay = Single.NaN });
        Action size = () => Field().WithDrop(new RippleDrop(default, 0.0) { Size = 0f });
        Action second = () => Field().WithDrops(new[] { new RippleDrop(default, 0.0), new RippleDrop(default, 0.0) { Strength = -1f } });
        Action rate = () => Field().WithRain(new RippleRain(500f, 0));
        Action end = () => Field().WithRain(new RippleRain { End = -1.0 });
        Action rainSize = () => Field().WithRain(new RippleRain { MinSize = 0f });
        Action nine = () => new RippleSwell(Enumerable.Range(0, 9).Select(_ => new SwellWave()));
        Action wave = () => new RippleSwell(new[] { new SwellWave { Wavelength = -1f } });

        //Act / Assert
        place.Should().Throw<ArgumentException>().Which.Message.Should().Contain("place");
        speed.Should().Throw<ArgumentException>().Which.Message.Should().Contain("Speed");
        decay.Should().Throw<ArgumentException>().Which.Message.Should().Contain("Decay");
        size.Should().Throw<ArgumentException>().Which.Message.Should().Contain("size");
        second.Should().Throw<ArgumentException>().Which.Message.Should().StartWith("Drop 1");
        rate.Should().Throw<ArgumentException>().Which.Message.Should().Contain("rate");
        end.Should().Throw<ArgumentException>().Which.Message.Should().Contain("end");
        rainSize.Should().Throw<ArgumentException>().Which.Message.Should().Contain("size");
        nine.Should().Throw<ArgumentException>().Which.Message.Should().Contain("at most 8");
        wave.Should().Throw<ArgumentException>().Which.Message.Should().StartWith("Swell wave 0");
    }
}
