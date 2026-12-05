using System;
using System.Linq;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Water;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Water;

/// <summary>
/// Water seen through and mirrored - ports of the reference crate's CPU mirrors of the composite
/// shader's water (the per-pixel ripple loop equals the field's own queries, a pixel's water point and
/// offset follow the drawing space, strength 0 without light leaves the picture unchanged, shading,
/// glints and the caustic light by their formulas, a height picture's red channel and four-tap slope,
/// the mirror and its fade, the region growth) and the layer and session paths (live after seeks equal
/// fresh, the looks, the cap's report, one thread equals many).
/// </summary>
public class WaterRefractionTests
{
    private static RectangleF Place() => new RectangleF(0f, 0f, 640f, 360f);

    private static RippleField Field() => new RippleField(Place())
        .WithDrops(new[] { new RippleDrop(new PointF(200f, 150f), 0.5), new RippleDrop(new PointF(420f, 220f), 1.2) { Strength = 0.7f, Size = 1.3f } })
        .WithRain(new RippleRain(3f, 9))
        .WithSwell(RippleSwell.Gentle(4, 160f, 0.6f));

    private static DrawingSession Session(Action<DrawingLayer> setUp, float x = 0f, float y = 0f, float w = 640f, float h = 360f)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(640, 360), LayerOpacity = 255 });
        DrawingLayer layer = session.AddLayer("Pool", Color.White);
        session.DrawShape(new RectangleShape(x, y, w, h, 1f, Color.FromRgb(90, 150, 200), true));
        session.DrawShape(new EllipseShape(x + (w / 2f), y + (h / 2f), w / 4f, h / 4f, 1f, Color.FromRgb(230, 200, 60), true));
        setUp(layer);
        return session;
    }

    [Fact]
    public void The_per_pixel_water_equals_the_fields_own_queries_through_the_drawing_map()
    {
        //Arrange
        RippleField walled = new RippleField(new RectangleF(100f, 50f, 300f, 200f), new RippleOptions { Walls = true })
            .WithDrop(new RippleDrop(new PointF(150f, 120f), 0.2));
        foreach (double t in new[] { 0.75, 1.9, 3.3, 6.0, 11.25 })
        {
            foreach (RippleField f in new[] { Field(), walled })
            {
                //Act
                WaterTap tap = WaterSource.Ripples(f).CreateTap(t);

                //Assert
                for (int i = 0; i < 60; i++)
                {
                    float x = 7f + (i * 10.6f), y = 13f + ((i * 37 % 60) * 5.7f);
                    RippleSample s = tap.Evaluate(x, y);
                    s.Height.Should().Be(f.HeightAt(x, y, t));
                    PointF slope = f.SlopeAt(x, y, t);
                    (s.SlopeX, s.SlopeY).Should().Be((slope.X, slope.Y));
                    s.Focus.Should().Be(f.FocusAt(x, y, t));
                }
            }
        }
    }

    [Fact]
    public void A_height_picture_is_decoded_from_its_red_channel_and_its_slope_comes_from_four_taps()
    {
        //Arrange: a 64 x 32 picture whose red byte rises by 2 per pixel
        var rgba = new byte[64 * 32 * 4];
        for (int y = 0; y < 32; y++)
        {
            for (int x = 0; x < 64; x++)
            {
                int o = ((y * 64) + x) * 4;
                rgba[o] = (byte)(64 + (2 * x));
                rgba[o + 3] = 255;
            }
        }
        using ImageSource picture = ImageSource.FromRgba(rgba, 64, 32);
        WaterSource source = WaterSource.Picture(picture, new RectangleF(0f, 0f, 320f, 160f), 5f);

        //Act
        RippleSample water = source.CreateTap(0.0).Evaluate(100f, 80f);

        //Assert: per texel (5 units) the byte rises by 2: dh/dx = 2 / 255 x 10 / 5
        MathF.Abs(water.SlopeX - (2f / 255f * 10f / 5f)).Should().BeLessThan(1e-4f);
        MathF.Abs(water.SlopeY).Should().BeLessThan(1e-6f);
        MathF.Abs(water.Focus).Should().BeLessThan(1e-4f);
        (source.PictureWidth, source.PictureHeight, source.Height).Should().Be((64, 32, 5f));
    }

    [Fact]
    public void Refraction_and_reflection_are_checked_and_a_layer_keeps_its_own_when_a_new_one_is_unusable()
    {
        //Arrange
        var session = new DrawingSession();
        DrawingLayer layer = session.AddLayer("Pool", Color.White);
        layer.Refraction = new WaterRefraction(WaterSource.Ripples(Field()));

        //Act
        Action elevation = () => layer.Refraction = new WaterRefraction(WaterSource.Ripples(Field())) { LightElevation = 0f };
        Action glints = () => layer.Refraction = new WaterRefraction(WaterSource.Ripples(Field())) { Glints = new WaterGlints { Sharpness = 0f } };
        Action caustics = () => layer.Refraction = new WaterRefraction(WaterSource.Ripples(Field())) { Caustics = new CausticLight { Frequency = 0f } };
        Action opacity = () => layer.Reflection = new WaterReflection(10f) { Opacity = 2f };
        Action fade = () => layer.Reflection = new WaterReflection(10f) { FadeDistance = 0f };
        Action place = () => WaterSource.Picture(ImageSource.FromRgba(new byte[16], 2, 2), new RectangleF(0f, 0f, 0f, 1f), 1f);

        //Assert
        elevation.Should().Throw<ArgumentException>().Which.Message.Should().Contain("LightElevation");
        glints.Should().Throw<ArgumentException>().Which.Message.Should().Contain("Sharpness");
        caustics.Should().Throw<ArgumentException>().Which.Message.Should().Contain("Frequency");
        opacity.Should().Throw<ArgumentException>().Which.Message.Should().Contain("Opacity");
        fade.Should().Throw<ArgumentException>().Which.Message.Should().Contain("FadeDistance");
        place.Should().Throw<ArgumentException>().Which.Message.Should().Contain("place");
        layer.Refraction.Strength.Should().Be(12f);
        layer.Reflection.Should().BeNull();
    }

}
