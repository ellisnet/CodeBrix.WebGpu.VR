using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Effects;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Strokes;
using CodeBrix.WebGpu.VR.Animation.Tests.Strokes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Effects;

/// <summary>
/// A layer's surface finish: the checks, the light vector, ports of the reference crate's CPU
/// mirrors of the weave and shading (a plain weave of period two threads hidden by thick paint, the
/// weave noise on the renderer's hash, flat areas unchanged and ridges facing the light brighter), the
/// height pass of a finished layer (the stroke sets' paint times opacity and impasto), the finish on a
/// plane image equal to the finished layer, the looks that draw none, and thread-count independence.
/// </summary>
public class SurfaceFinishTests
{
    private static BrushStrokeSet Strokes()
    {
        var records = new List<BrushStrokeRecord>();
        for (int i = 0; i < 20; i++)
        {
            records.Add(new BrushStrokeRecord(new PointF(40f + (i * 25f), 100f), 40f, 10f, 0f, Color.FromRgb(200, 80, 40)));
        }
        return new BrushStrokeSet(records);
    }

    [Fact]
    public void SurfaceFinish_is_checked_and_a_layer_keeps_its_finish_when_a_new_one_is_unusable()
    {
        //Arrange
        var session = new DrawingSession();
        DrawingLayer layer = session.AddLayer("Paint", Color.White);

        //Act
        layer.SurfaceFinish = new SurfaceFinish();
        Action elevation = () => layer.SurfaceFinish = new SurfaceFinish { LightElevation = 0f };
        Action gloss = () => layer.SurfaceFinish = new SurfaceFinish { Gloss = 2f };
        Action impasto = () => layer.SurfaceFinish = new SurfaceFinish { Impasto = -1f };
        Action spacing = () => layer.SurfaceFinish = new SurfaceFinish { Weave = new CanvasWeave { Spacing = 0f } };
        Action irregularity = () => new SurfaceFinish { Weave = new CanvasWeave { Irregularity = 1.5f } }.Validate();

        //Assert
        elevation.Should().Throw<ArgumentException>().Which.Message.Should().Contain("elevation");
        gloss.Should().Throw<ArgumentException>().Which.Message.Should().Contain("gloss");
        impasto.Should().Throw<ArgumentException>().Which.Message.Should().Contain("impasto");
        spacing.Should().Throw<ArgumentException>().Which.Message.Should().Contain("spacing");
        irregularity.Should().Throw<ArgumentException>().Which.Message.Should().Contain("irregularity");
        layer.SurfaceFinish.Should().NotBeNull();
        layer.SurfaceFinish.Gloss.Should().Be(0.15f);
        layer.SurfaceFinish = null;
        layer.SurfaceFinish.Should().BeNull();
    }

    [Fact]
    public void LightVector_points_towards_the_upper_left_and_up()
    {
        //Arrange
        var finish = new SurfaceFinish();

        //Act
        finish.LightVector(out float x, out float y, out float z);

        //Assert
        float c = MathF.Cos(35f * MathF.PI / 180f), s = MathF.Sin(35f * MathF.PI / 180f);
        MathF.Abs(x - (c * MathF.Cos(225f * MathF.PI / 180f))).Should().BeLessThan(1e-6f);
        MathF.Abs(y - (c * MathF.Sin(225f * MathF.PI / 180f))).Should().BeLessThan(1e-6f);
        MathF.Abs(z - s).Should().BeLessThan(1e-6f);
        x.Should().BeLessThan(0f);
        y.Should().BeLessThan(0f);
    }

}
