using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Fills;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Fills;

/// <summary>
/// ColorMix in every space: Srgb exactly the ramp and track channel rule, the ends kept and t
/// clamped, Oklab's and Oklch's colourful middles, linear light's lighter middle, Oklch's grey end
/// and the premultiplied transparent end.
/// </summary>
public class ColorMixTests
{
    private static readonly Color Blue = Color.FromRgb(0, 0, 255);
    private static readonly Color Yellow = Color.FromRgb(255, 255, 0);

    private static readonly ColorInterpolation[] Spaces =
        { ColorInterpolation.Srgb, ColorInterpolation.LinearRgb, ColorInterpolation.Oklab, ColorInterpolation.Oklch };

    private static List<Color> Samples()
    {
        var colors = new List<Color> { Color.Black, Color.White, Blue, Yellow, Color.FromRgb(255, 0, 0), Color.FromRgb(0, 255, 0) };
        for (uint i = 0; i < 40; i++)
        {
            colors.Add(Color.FromRgb((byte)((i * 53) % 256), (byte)(((i * 101) + 17) % 256), (byte)(((i * 197) + 99) % 256)));
        }
        return colors;
    }

    private static Rgba32 Px(Color c) => c.ToPixel<Rgba32>();

    private static float[] Lab(Color c)
    {
        Rgba32 p = Px(c);
        return ColorMix.SrgbToOklab(new[] { p.R / 255f, p.G / 255f, p.B / 255f });
    }

    private static float Chroma(Color c)
    {
        float[] lab = Lab(c);
        return MathF.Sqrt((lab[1] * lab[1]) + (lab[2] * lab[2]));
    }

    [Fact]
    public void Srgb_is_the_ramp_and_track_rule_exactly()
    {
        //Arrange
        List<Color> colors = Samples();

        //Act + Assert
        for (int k = 0; k + 1 < colors.Count; k++)
        {
            Color a = Color.FromRgba(Px(colors[k]).R, Px(colors[k]).G, Px(colors[k]).B, 30);
            Color b = colors[k + 1];
            var ramp = new ColorRamp(a, b);
            var track = new ColorTrack { { 0, a }, { 1, b } };
            for (int i = 0; i <= 20; i++)
            {
                float t = i / 20f;
                Rgba32 mixed = Px(ColorMix.Mix(a, b, t, ColorInterpolation.Srgb));
                mixed.Should().Be(Px(ramp.At(t)));
                mixed.Should().Be(Px(track.Evaluate(t)));
            }
        }
        default(ColorInterpolation).Should().Be(ColorInterpolation.Srgb);
    }

    [Fact]
    public void Every_space_keeps_its_ends_and_clamps_t()
    {
        //Arrange
        List<Color> colors = Samples();
        static bool Near(Rgba32 x, Rgba32 y) => Math.Abs(x.R - y.R) <= 1 && Math.Abs(x.G - y.G) <= 1 && Math.Abs(x.B - y.B) <= 1 && x.A == y.A;

        //Act + Assert
        foreach (ColorInterpolation space in Spaces)
        {
            for (int k = 0; k + 1 < colors.Count; k++)
            {
                Color a = colors[k], b = colors[k + 1];
                Near(Px(ColorMix.Mix(a, b, 0f, space)), Px(a)).Should().BeTrue();
                Near(Px(ColorMix.Mix(a, b, 1f, space)), Px(b)).Should().BeTrue();
                Px(ColorMix.Mix(a, b, -3f, space)).Should().Be(Px(ColorMix.Mix(a, b, 0f, space)));
                Px(ColorMix.Mix(a, b, 7f, space)).Should().Be(Px(ColorMix.Mix(a, b, 1f, space)));
                Px(ColorMix.Mix(a, b, Single.NaN, space)).Should().Be(Px(ColorMix.Mix(a, b, 0f, space)));
            }
        }
    }

    [Fact]
    public void Oklab_blue_to_yellow_does_not_pass_through_grey()
    {
        //Act
        Color srgb = ColorMix.Mix(Blue, Yellow, 0.5f, ColorInterpolation.Srgb);
        Color oklab = ColorMix.Mix(Blue, Yellow, 0.5f, ColorInterpolation.Oklab);
        Color oklch = ColorMix.Mix(Blue, Yellow, 0.5f, ColorInterpolation.Oklch);
        Color linear = ColorMix.Mix(Color.Black, Color.White, 0.5f, ColorInterpolation.LinearRgb);

        //Assert
        Px(srgb).Should().Be(new Rgba32(128, 128, 128, 255));
        Chroma(oklab).Should().BeGreaterThan(Chroma(srgb) + 0.01f);
        Chroma(oklch).Should().BeGreaterThan(Chroma(oklab));
        //Oklab's middle is perceptually half way in lightness
        Math.Abs(Lab(oklab)[0] - ((Lab(Blue)[0] + Lab(Yellow)[0]) / 2f)).Should().BeLessThan(0.01f);
        //Linear light: lighter than sRGB in the middle
        Px(linear).Should().Be(new Rgba32(188, 188, 188, 255));
    }

    [Fact]
    public void Oklch_grey_end_takes_the_other_hue_and_transparent_ends_keep_colour()
    {
        //Arrange
        Color grey = Color.FromRgb(128, 128, 128);
        static float Hue(float[] lab) => MathF.Atan2(lab[2], lab[1]) * 180f / MathF.PI;

        //Act
        Color mid = ColorMix.Mix(grey, Blue, 0.5f, ColorInterpolation.Oklch);

        //Assert
        Math.Abs(Hue(Lab(mid)) - Hue(Lab(Blue))).Should().BeLessThan(2f);
        foreach (ColorInterpolation space in new[] { ColorInterpolation.LinearRgb, ColorInterpolation.Oklab, ColorInterpolation.Oklch })
        {
            Rgba32 half = Px(ColorMix.Mix(Color.FromRgb(255, 0, 0), Color.Transparent, 0.5f, space));
            half.Should().Be(new Rgba32(255, 0, 0, 128));
        }
    }

    [Fact]
    public void The_oklab_conversion_round_trips_and_white_is_lightness_1()
    {
        //Act + Assert
        foreach (Color c in Samples())
        {
            Rgba32 p = Px(c);
            float[] back = ColorMix.OklabToSrgb(Lab(c));
            Math.Abs(back[0] - (p.R / 255f)).Should().BeLessThan(1e-4f);
            Math.Abs(back[1] - (p.G / 255f)).Should().BeLessThan(1e-4f);
            Math.Abs(back[2] - (p.B / 255f)).Should().BeLessThan(1e-4f);
        }
        Math.Abs(Lab(Color.White)[0] - 1f).Should().BeLessThan(1e-4f);
    }

    [Fact]
    public void Mix_rejects_an_undefined_space()
    {
        //Act
        Action wrong = () => ColorMix.Mix(Blue, Yellow, 0.5f, (ColorInterpolation)9);

        //Assert
        wrong.Should().Throw<ArgumentOutOfRangeException>();
    }
}
