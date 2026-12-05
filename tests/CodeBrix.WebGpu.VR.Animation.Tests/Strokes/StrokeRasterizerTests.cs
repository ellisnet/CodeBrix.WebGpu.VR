using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Strokes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Strokes;

/// <summary>
/// The stroke rasteriser: the shader's progress rule, the analytic outline against the CPU twin's
/// polygon, the oriented box holding the outline, the boil's timing and hash, anchors, the
/// thin-stroke rule, the height pass, and results that do not depend on the thread count or on how
/// the target is tiled (the reference crate's strokes/tests_gpu.rs, plus the tile rules).
/// </summary>
public class StrokeRasterizerTests
{
    private static BrushStrokeRecord Record(float bend, float profile)
        => new BrushStrokeRecord(new PointF(40f, 30f), 60f, 14f, 25f, Color.FromRgb(200, 100, 50)) { Bend = bend, Profile = profile };

    private static float Unit(uint h) => ((h / 4294967295f) * 2f) - 1f;

    private static bool InsidePolygon(PointF[] points, float x, float y)
    {
        bool inside = false;
        for (int i = 0, j = points.Length - 1; i < points.Length; j = i++)
        {
            PointF a = points[i], b = points[j];
            if ((a.Y > y) != (b.Y > y) && x < ((b.X - a.X) * (y - a.Y) / (b.Y - a.Y)) + a.X) { inside = !inside; }
        }
        return inside;
    }

    private static float DistanceToPolygon(PointF[] points, float x, float y)
    {
        float best = float.PositiveInfinity;
        for (int i = 0, j = points.Length - 1; i < points.Length; j = i++)
        {
            PointF a = points[j], b = points[i];
            float dx = b.X - a.X, dy = b.Y - a.Y;
            float len2 = MathF.Max((dx * dx) + (dy * dy), 1e-12f);
            float t = Math.Clamp((((x - a.X) * dx) + ((y - a.Y) * dy)) / len2, 0f, 1f);
            float px = a.X + (t * dx) - x, py = a.Y + (t * dy) - y;
            best = MathF.Min(best, MathF.Sqrt((px * px) + (py * py)));
        }
        return best;
    }

    [Fact]
    public void The_boil_redraw_number_is_the_floor_of_time_times_rate()
    {
        //Assert
        StrokeBoil.GetEpoch(0.0, 10f).Should().Be(0);
        StrokeBoil.GetEpoch(0.0999, 10f).Should().Be(0);
        StrokeBoil.GetEpoch(0.1, 10f).Should().Be(1);
        StrokeBoil.GetEpoch(1.25, 8f).Should().Be(10);
        StrokeBoil.GetEpoch(-0.05, 10f).Should().Be(-1);
        StrokeBoil.GetEpoch(-0.1, 10f).Should().Be(-1);
        StrokeBoil.GetEpoch(-0.1001, 10f).Should().Be(-2);
        StrokeBoil.GetEpoch(5.0, 0f).Should().Be(0);
        StrokeBoil.GetEpoch(5.0, -3f).Should().Be(0);
        StrokeBoil.GetEpoch(double.NaN, 10f).Should().Be(0);
        StrokeBoil.GetEpoch(5.0, float.PositiveInfinity).Should().Be(0);
    }

    [Fact]
    public void A_followed_element_gives_its_transform_at_the_sessions_time_and_again_after_a_seek_back()
    {
        //Arrange
        using var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(200, 100) });
        session.AddLayer("Figure", Color.White);
        DrawingShape figure = session.DrawCircle(0f, 0f, 5f);
        var track = new PointTrack { { 0.0, new PointF(0f, 0f) }, { 2.0, new PointF(100f, 40f) } };
        session.Animations.Bind(figure, AnimatedProperty.Position, track);
        StrokeAnchor follow = StrokeAnchor.FollowElement(figure);
        StrokeAnchor fixedAnchor = StrokeAnchor.Fixed(DrawingTransform.Translate(5f, 6f));

        //Act
        session.Time = 1.0;
        Matrix3x2 atOne = follow.Resolve();
        session.Time = 2.0;
        session.Time = 1.0;
        Matrix3x2 again = follow.Resolve();

        //Assert
        atOne.Should().Be(Matrix3x2.CreateTranslation(50f, 20f));
        again.Should().Be(atOne);
        fixedAnchor.Resolve().Should().Be(Matrix3x2.CreateTranslation(5f, 6f));
        follow.ResolveFixed().Should().Be(Matrix3x2.Identity);
    }

}
