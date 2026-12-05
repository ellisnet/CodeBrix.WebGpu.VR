using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Fills;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Strokes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Strokes;

/// <summary>
/// Colour pickup in the stroke rasteriser: the pickup's checks, the tap positions along straight,
/// bent, turned and anchored strokes, source texels as linear colour, the rasteriser's Oklab against
/// ColorMix's, its colour rules against ColorRules.ApplyFloat, the alpha-weighted mean and the own
/// colour mix (the reference crate's strokes/tests_color_gpu.rs).
/// </summary>
public class StrokeColorMathTests
{
    private static StrokeColorSource Picture()
    {
        var px = new byte[8 * 8 * 4];
        for (int y = 0; y < 8; y++)
        {
            for (int x = 0; x < 8; x++)
            {
                int o = ((y * 8) + x) * 4;
                px[o] = (byte)(x * 32);
                px[o + 1] = (byte)(y * 32);
                px[o + 2] = 128;
                px[o + 3] = 255;
            }
        }
        return StrokeColorSource.FromRgba(px, 8, 8);
    }

    private static StrokePickup Pickup() => new StrokePickup(Picture(), new RectangleF(0f, 0f, 200f, 100f));

    private static IEnumerable<Vector3> Grid()
    {
        foreach (float r in new[] { 0f, 0.1f, 0.35f, 0.6f, 0.85f, 1f })
        {
            foreach (float g in new[] { 0f, 0.2f, 0.5f, 0.75f, 1f })
            {
                foreach (float b in new[] { 0f, 0.15f, 0.45f, 0.9f }) { yield return new Vector3(r, g, b); }
            }
        }
    }

    private static Vector3 Decode(Vector3 c) => new Vector3(ColorMix.SrgbToLinear(c.X), ColorMix.SrgbToLinear(c.Y), ColorMix.SrgbToLinear(c.Z));

    private static Vector3 Encode(Vector3 c) => new Vector3(ColorMix.LinearToSrgb(c.X), ColorMix.LinearToSrgb(c.Y), ColorMix.LinearToSrgb(c.Z));

    private static void Close(Vector3 a, Vector3 b, float tolerance)
    {
        a.X.Should().BeApproximately(b.X, tolerance);
        a.Y.Should().BeApproximately(b.Y, tolerance);
        a.Z.Should().BeApproximately(b.Z, tolerance);
    }

    private static Color[] SixPigments() => new[]
    {
        Color.FromRgb(20, 30, 90), Color.FromRgb(230, 200, 60), Color.FromRgb(180, 40, 40),
        Color.FromRgb(40, 120, 60), Color.FromRgb(245, 240, 230), Color.FromRgb(90, 60, 40),
    };

    [Fact]
    public void A_pickup_is_checked_when_it_is_given_to_a_shape()
    {
        //Arrange
        var shape = new BrushStrokesShape(new BrushStrokeSet(new[] { new BrushStrokeRecord(new PointF(10f, 10f), 20f, 5f, 0f, Color.White) }));
        StrokePickup taps = Pickup();
        taps.Taps = 2;
        StrokePickup own = Pickup();
        own.OwnWeight = 1.5f;
        StrokePickup place = Pickup();
        place.Place = new RectangleF(0f, 0f, 0f, 10f);
        StrokePickup rules = Pickup();
        rules.Rules = new ColorRules { Palette = new PaintPalette(Array.Empty<Color>()) };

        //Act + Assert
        ((Action)(() => shape.Pickup = taps)).Should().Throw<ArgumentException>().WithMessage("*1, 3 or 5 taps*");
        ((Action)(() => shape.Pickup = own)).Should().Throw<ArgumentException>().WithMessage("*own weight*");
        ((Action)(() => shape.Pickup = place)).Should().Throw<ArgumentException>().WithMessage("*place*");
        ((Action)(() => shape.Pickup = rules)).Should().Throw<ArgumentException>().WithMessage("*pigments*");
        shape.Pickup.Should().BeNull();
        shape.Pickup = Pickup();
        shape.Pickup.Taps.Should().Be(5);
        shape.Pickup.OwnWeight.Should().Be(0f);
        shape.Pickup.Rules.Should().BeNull();
    }

    [Fact]
    public void The_taps_lie_along_the_centre_line_of_straight_bent_turned_and_anchored_strokes()
    {
        //Arrange
        var math = new StrokeColorMath(Pickup());
        var identity = new Vector4(1f, 0f, 0f, 1f);
        float quarter = (float)(90.0 * (Math.PI / 180.0));
        var down = new Vector2(MathF.Cos(quarter), MathF.Sin(quarter));
        var center = new Vector2(100f, 50f);

        //Act + Assert
        StrokeColorMath.TapOffset(1, 0).Should().Be(0f);
        new[] { StrokeColorMath.TapOffset(3, 0), StrokeColorMath.TapOffset(3, 1), StrokeColorMath.TapOffset(3, 2) }.Should().Equal(-0.4f, 0f, 0.4f);
        StrokeColorMath.TapOffset(5, 1).Should().BeApproximately(-0.2f, 1e-6f);
        StrokeColorMath.TapOffset(5, 3).Should().BeApproximately(0.2f, 1e-6f);
        for (int k = 0; k < 5; k++)
        {
            math.TapUv(k, center, new Vector2(1f, 0f), new Vector2(0f, 1f), 40f, 0f, identity, Vector2.Zero, out float u, out float v);
            u.Should().BeApproximately((100f + (40f * StrokeColorMath.TapOffset(5, k))) / 200f, 1e-6f);
            v.Should().BeApproximately(0.5f, 1e-6f);
            math.TapUv(k, center, new Vector2(1f, 0f), new Vector2(0f, 1f), 40f, 0f, identity, new Vector2(50f, 10f), out float au, out float av);
            (au - u).Should().BeApproximately(0.25f, 1e-6f);
            (av - v).Should().BeApproximately(0.1f, 1e-6f);
            math.TapUv(k, center, down, new Vector2(-down.Y, down.X), 40f, 0f, identity, Vector2.Zero, out float tu, out _);
            tu.Should().BeApproximately(0.5f, 1e-6f);
        }
        math.TapUv(2, center, new Vector2(1f, 0f), new Vector2(0f, 1f), 40f, 4f, identity, Vector2.Zero, out _, out float middle);
        math.TapUv(0, center, new Vector2(1f, 0f), new Vector2(0f, 1f), 40f, 4f, identity, Vector2.Zero, out _, out float first);
        math.TapUv(4, center, down, new Vector2(-down.Y, down.X), 40f, 0f, identity, Vector2.Zero, out _, out float last);
        (middle * 100f).Should().BeApproximately(46f, 1e-4f);
        (first * 100f).Should().BeApproximately(50f - 1.44f, 1e-4f);
        (last * 100f).Should().BeApproximately(66f, 1e-4f);
    }

    [Fact]
    public void Source_texels_become_linear_premultiplied_colour()
    {
        //Act
        StrokeColorMath.SourceTexel(1f, 0.5f, 0f, 0.5f, out float r, out float g, out float b, out float a);
        StrokeColorMath.SourceTexel(2f, -1f, 0.5f, 1.5f, out float cr, out float cg, out _, out float ca);

        //Assert
        r.Should().Be(0.5f);
        g.Should().BeApproximately(ColorMix.SrgbToLinear(0.5f) * 0.5f, 1e-6f);
        b.Should().Be(0f);
        a.Should().Be(0.5f);
        (cr, cg, ca).Should().Be((1f, 0f, 1f));
    }

    [Fact]
    public void The_rasterisers_oklab_agrees_with_color_mix()
    {
        foreach (Vector3 c in Grid())
        {
            //Act
            Vector3 lab = StrokeColorMath.LinearToOklab(Decode(c));
            Vector3 back = Encode(StrokeColorMath.OklabToLinear(lab));
            float[] expected = ColorMix.SrgbToOklab(new[] { c.X, c.Y, c.Z });

            //Assert
            Close(lab, new Vector3(expected[0], expected[1], expected[2]), 2e-5f);
            Close(back, c, 2e-4f);
        }
    }

    [Fact]
    public void The_rasterisers_colour_rules_agree_with_color_rules_apply_float()
    {
        //Arrange
        var nearest = new ColorRules { Palette = new PaintPalette(SixPigments()) };
        var mixOfTwo = new ColorRules { Palette = new PaintPalette(SixPigments()) { Snap = 0.7f, Mode = PaletteMode.MixOfTwo } };
        var broken = new ColorRules { Broken = new BrokenColor { Hue = 15f, Chroma = 0.2f, Lightness = 0.05f, Seed = 9 } };
        var both = new ColorRules { Palette = mixOfTwo.Palette, Broken = broken.Broken };

        foreach (ColorRules rules in new[] { nearest, mixOfTwo, broken, both })
        {
            StrokePickup pickup = Pickup();
            pickup.Rules = rules;
            var math = new StrokeColorMath(pickup);
            uint i = 0;
            foreach (Vector3 c in Grid())
            {
                uint seed = unchecked(i++ * 2654435761u);

                //Act
                Vector3 shader = Encode(math.ColourRules(Decode(c), seed));
                Vector4 cpu = rules.ApplyFloat(new Vector4(c, 1f), seed);

                //Assert
                Close(shader, new Vector3(cpu.X, cpu.Y, cpu.Z), 5e-4f);
            }
        }
    }

    [Fact]
    public void The_picked_colour_is_the_alpha_weighted_mean_then_the_rules_then_the_oklab_mix()
    {
        //Arrange
        var rules = new ColorRules { Palette = new PaintPalette(SixPigments()) { Snap = 0.5f } };
        Vector3 own = Decode(new Vector3(0.9f, 0.1f, 0.1f));
        Vector4[] texels = { new Vector4(0.2f, 0.5f, 0.8f, 1f), Vector4.Zero };
        StrokePickup plain = Pickup();
        plain.Taps = 3;
        StrokePickup mixed = plain.Clone();
        mixed.OwnWeight = 0.25f;
        mixed.Rules = rules;

        //Act
        Vector3 a = new StrokeColorMath(plain).FromTexels(own, texels, 7, 1f, out float alphaA);
        Vector3 b = new StrokeColorMath(mixed).FromTexels(own, texels, 7, 1f, out float alphaB);
        Vector3 empty = new StrokeColorMath(plain).FromTexels(own, new[] { Vector4.Zero }, 7, 1f, out float alphaEmpty);

        //Assert
        Close(Encode(a), new Vector3(0.2f, 0.5f, 0.8f), 1e-5f);
        alphaA.Should().Be(0.5f);
        Vector4 ruled = rules.ApplyFloat(new Vector4(0.2f, 0.5f, 0.8f, 1f), 7);
        float[] expected = ColorMix.MixFloat(new[] { ruled.X, ruled.Y, ruled.Z, 1f }, new[] { 0.9f, 0.1f, 0.1f, 1f }, 0.25f, ColorInterpolation.Oklab);
        Close(Encode(b), new Vector3(expected[0], expected[1], expected[2]), 5e-4f);
        alphaB.Should().BeApproximately(0.625f, 1e-6f);
        Close(empty, own, 1e-6f);
        alphaEmpty.Should().Be(0f);
    }

    [Fact]
    public void A_strokes_own_weight_scales_the_pickups_and_weight_one_is_the_pickups_exactly()
    {
        //Arrange
        Vector3 own = Decode(new Vector3(0.9f, 0.1f, 0.1f));
        Vector4[] texels = { new Vector4(0.2f, 0.5f, 0.8f, 1f), Vector4.Zero };
        StrokeColorMath With(float ownWeight)
        {
            StrokePickup p = Pickup();
            p.Taps = 3;
            p.OwnWeight = ownWeight;
            return new StrokeColorMath(p);
        }
        Vector3 Pick(StrokeColorMath m, float stroke, out float alpha) => m.FromTexels(own, texels, 7, stroke, out alpha);

        //Act + Assert
        Pick(With(0.5f), 1f, out float a1).Should().Be(Pick(With(0.5f), 1f, out float a2));
        Pick(With(0.5f), 0.5f, out float h1).Should().Be(Pick(With(0.25f), 1f, out float h2));
        h1.Should().Be(h2);
        Pick(With(1f), 0.25f, out _).Should().Be(Pick(With(0.25f), 1f, out _));
        Pick(With(0.5f), 0f, out _).Should().Be(Pick(With(0f), 1f, out _));
        Vector3 full = With(1f).FromTexels(own, new[] { Vector4.Zero }, 7, 1f, out float fullAlpha);
        Close(full, own, 1e-5f);
        fullAlpha.Should().Be(1f);
        a1.Should().Be(a2);
    }
}
