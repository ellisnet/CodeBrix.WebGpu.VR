using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Fills;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Planes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Painting;

/// <summary>
/// ColorRules: palettes (nearest, mix of two, snap), broken colour, the hash bit for bit and the
/// checks (the reference crate's painting/tests_color.rs).
/// </summary>
public class ColorRulesTests
{
    private static readonly Color Blue = Color.FromRgb(0, 0, 255);

    private static List<Color> Samples()
    {
        var colors = new List<Color> { Color.Black, Color.White, Blue, Color.FromRgb(255, 255, 0), Color.FromRgb(255, 0, 0), Color.FromRgb(0, 255, 0) };
        for (int i = 0; i < 40; i++) { colors.Add(Color.FromRgb((byte)((i * 53) % 256), (byte)(((i * 101) + 17) % 256), (byte)(((i * 197) + 99) % 256))); }
        return colors;
    }

    private static float[] Lab(Color c) => ColorRules.PigmentOklab(c);

    [Fact]
    public void A_pigment_snaps_to_itself_and_snap_zero_changes_nothing()
    {
        //Arrange
        var pigments = new[] { Color.FromRgb(200, 40, 30), Color.FromRgb(30, 60, 160), Color.FromRgb(240, 220, 120) };

        foreach (PaletteMode mode in new[] { PaletteMode.Nearest, PaletteMode.MixOfTwo })
        {
            var rules = new ColorRules { Palette = new PaintPalette(pigments) { Mode = mode } };
            var off = new ColorRules { Palette = new PaintPalette(pigments) { Snap = 0f, Mode = mode } };

            //Act + Assert
            foreach (Color p in pigments) { rules.Apply(p, 9).Should().Be(p); }
            foreach (Color c in Samples()) { off.Apply(c, 3).Should().Be(c); }
        }
        new ColorRules().Apply(Color.FromRgba(0, 0, 255, 77), 1).Should().Be(Color.FromRgba(0, 0, 255, 77));
    }

    [Fact]
    public void Nearest_takes_the_closest_pigment_and_half_snap_goes_half_way()
    {
        //Arrange
        var pigments = new[] { Color.FromRgb(200, 40, 30), Color.FromRgb(30, 60, 160) };
        var rules = new ColorRules { Palette = new PaintPalette(pigments) };
        var half = new ColorRules { Palette = new PaintPalette(pigments) { Snap = 0.5f } };
        Color c = Color.FromRgb(220, 120, 60);

        //Act
        Vector4 got = half.ApplyFloat(new Vector4(220 / 255f, 120 / 255f, 60 / 255f, 1f), 0);

        //Assert
        rules.Apply(Color.FromRgb(220, 60, 60), 0).Should().Be(pigments[0]);
        rules.Apply(Color.FromRgba(20, 40, 200, 9), 0).Should().Be(Color.FromRgba(30, 60, 160, 9));
        float[] a = Lab(c), p = Lab(pigments[0]);
        float[] expected = ColorMix.OklabToSrgb(new[] { (a[0] + p[0]) / 2f, (a[1] + p[1]) / 2f, (a[2] + p[2]) / 2f });
        got.X.Should().BeApproximately(Math.Clamp(expected[0], 0f, 1f), 1e-5f);
        got.Y.Should().BeApproximately(Math.Clamp(expected[1], 0f, 1f), 1e-5f);
        got.Z.Should().BeApproximately(Math.Clamp(expected[2], 0f, 1f), 1e-5f);
    }

    [Fact]
    public void Mix_of_two_puts_a_mix_on_its_segment()
    {
        //Arrange
        Color a = Color.FromRgb(200, 40, 30), b = Color.FromRgb(30, 60, 160), far = Color.FromRgb(250, 250, 250), off = Color.FromRgb(140, 30, 120);
        float[] la = Lab(a), lb = Lab(b);
        float[] middle = { (la[0] + lb[0]) / 2f, (la[1] + lb[1]) / 2f, (la[2] + lb[2]) / 2f };
        float[] rgb = ColorMix.OklabToSrgb(middle);
        var rules = new ColorRules { Palette = new PaintPalette(new[] { a, far, b }) { Mode = PaletteMode.MixOfTwo } };
        var nearest = new ColorRules { Palette = new PaintPalette(new[] { a, b }) };
        var mixed = new ColorRules { Palette = new PaintPalette(new[] { a, b }) { Mode = PaletteMode.MixOfTwo } };
        float Distance(Color x)
        {
            float[] p = Lab(x), q = Lab(off);
            return MathF.Sqrt(((p[0] - q[0]) * (p[0] - q[0])) + ((p[1] - q[1]) * (p[1] - q[1])) + ((p[2] - q[2]) * (p[2] - q[2])));
        }

        //Act
        Vector4 got = rules.ApplyFloat(new Vector4(rgb[0], rgb[1], rgb[2], 0.5f), 0);
        float[] lab = ColorMix.SrgbToOklab(new[] { got.X, got.Y, got.Z });

        //Assert
        for (int k = 0; k < 3; k++) { lab[k].Should().BeApproximately(middle[k], 1e-4f); }
        got.W.Should().Be(0.5f);
        Distance(mixed.Apply(off, 0)).Should().BeLessThan(Distance(nearest.Apply(off, 0)));
    }

    [Fact]
    public void Broken_colour_keeps_the_lightness_and_stays_inside_its_hue_range()
    {
        //Arrange
        var rules = new ColorRules { Broken = new BrokenColor { Hue = 12f, Chroma = 0.1f, Lightness = 0f, Seed = 5 } };
        var light = new ColorRules { Broken = new BrokenColor { Lightness = 0.05f } };
        var basis = new Vector4(0.55f, 0.45f, 0.35f, 1f);
        float[] lab0 = ColorMix.SrgbToOklab(new[] { basis.X, basis.Y, basis.Z });
        float h0 = MathF.Atan2(lab0[2], lab0[1]) * (180f / MathF.PI), c0 = MathF.Sqrt((lab0[1] * lab0[1]) + (lab0[2] * lab0[2]));
        int differing = 0;
        bool moved = false;

        for (uint seed = 0; seed < 200; seed++)
        {
            //Act
            Vector4 got = rules.ApplyFloat(basis, seed);
            float[] lab = ColorMix.SrgbToOklab(new[] { got.X, got.Y, got.Z });

            //Assert
            lab[0].Should().BeApproximately(lab0[0], 1e-4f);
            (MathF.Atan2(lab[2], lab[1]) * (180f / MathF.PI) - h0).Should().BeInRange(-12.01f, 12.01f);
            MathF.Sqrt((lab[1] * lab[1]) + (lab[2] * lab[2])).Should().BeInRange((c0 * 0.9f) - 1e-4f, (c0 * 1.1f) + 1e-4f);
            if (MathF.Abs(got.X - basis.X) > 1e-3f) { differing++; }
            rules.ApplyFloat(basis, seed).Should().Be(got);
        }
        for (uint seed = 0; seed < 50; seed++)
        {
            Vector4 g = light.ApplyFloat(basis, seed);
            float d = ColorMix.SrgbToOklab(new[] { g.X, g.Y, g.Z })[0] - lab0[0];
            d.Should().BeInRange(-0.051f, 0.051f);
            if (MathF.Abs(d) > 0.01f) { moved = true; }
        }
        differing.Should().BeGreaterThan(150);
        moved.Should().BeTrue();
    }

    [Fact]
    public void The_hash_is_the_shaders_bit_for_bit()
    {
        //Assert: the values computed by hand from the shader's noise_hash
        ShaderNoise.Hash(0u, 0, 0, 0).Should().Be(3680091388u);
        ShaderNoise.Hash(7u, 123, 2, 0).Should().Be(4012080169u);
        ShaderNoise.Hash(0xDEADBEEFu, -5, 1, 3).Should().Be(3437864188u);
    }

    [Fact]
    public void Validate_says_what_is_wrong()
    {
        //Arrange
        ColorRules Palette(Color[] pigments, float snap) => new ColorRules { Palette = new PaintPalette(pigments) { Snap = snap } };
        ColorRules Broken(BrokenColor b) => new ColorRules { Broken = b };
        Color[] many = new Color[33];
        Array.Fill(many, Blue);

        //Assert
        ((Action)Palette(Array.Empty<Color>(), 1f).Validate).Should().Throw<ArgumentException>().WithMessage("*1 to 32 pigments*");
        ((Action)Palette(many, 1f).Validate).Should().Throw<ArgumentException>().WithMessage("*it has 33*");
        ((Action)Palette(new[] { Blue }, 1.5f).Validate).Should().Throw<ArgumentException>().WithMessage("*snap*");
        ((Action)Palette(new[] { Blue }, float.NaN).Validate).Should().Throw<ArgumentException>();
        ((Action)Palette(many[..32], 0.25f).Validate).Should().NotThrow();
        ((Action)Broken(new BrokenColor { Hue = -1f }).Validate).Should().Throw<ArgumentException>().WithMessage("*hue*");
        ((Action)Broken(new BrokenColor { Chroma = 2f }).Validate).Should().Throw<ArgumentException>().WithMessage("*chroma*");
        ((Action)Broken(new BrokenColor { Lightness = float.PositiveInfinity }).Validate).Should().Throw<ArgumentException>().WithMessage("*lightness*");
        ((Action)Broken(new BrokenColor()).Validate).Should().NotThrow();
        Palette(Array.Empty<Color>(), 1f).Apply(Blue, 0).Should().Be(Blue);
    }
}
