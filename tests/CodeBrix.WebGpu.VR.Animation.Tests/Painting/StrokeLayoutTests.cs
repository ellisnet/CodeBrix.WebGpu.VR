using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Formations;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Strokes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Painting;

/// <summary>StrokeLayout: band-by-band fills, determinism, the checks, and an element's own area (the reference crate's painting/tests_fields.rs).</summary>
public class StrokeLayoutTests
{
    private static readonly RectangleF AreaRect = new RectangleF(0f, 0f, 200f, 100f);

    private static StrokeLayoutOptions Options(long seed, float angleJitter) => new StrokeLayoutOptions
    {
        Sizes = new List<StrokeSize> { new StrokeSize(20f, 6f, 12f), new StrokeSize(8f, 3f, 6f) { MinDetail = 0.5f, Variation = 0.25f } },
        AngleJitter = angleJitter,
        Seed = seed,
    };

    private static Color ColorAt(float x, float y) => Color.FromRgb((byte)x, (byte)y, 7);

    private static void SameRecords(IReadOnlyList<IReadOnlyList<BrushStrokeRecord>> a, IReadOnlyList<IReadOnlyList<BrushStrokeRecord>> b, bool equal)
    {
        bool same = a.Count == b.Count;
        for (int i = 0; same && i < a.Count; i++)
        {
            same = a[i].Count == b[i].Count;
            for (int k = 0; same && k < a[i].Count; k++) { same = a[i][k] == b[i][k]; }
        }
        same.Should().Be(equal);
    }

    [Fact]
    public void Fill_says_which_option_is_unusable()
    {
        //Arrange
        FormationArea area = FormationArea.FromGeometry(PathGeometry.Rectangle(AreaRect));
        DirectionField field = DirectionField.FromGuides(new Size(4, 4), AreaRect, Array.Empty<DirectionGuide>());

        //Act + Assert
        ((Action)(() => StrokeLayout.Fill(area, field, null, default, ColorAt, new StrokeLayoutOptions())))
            .Should().Throw<ArgumentException>().WithMessage("*at least one stroke size*");
        ((Action)(() => StrokeLayout.Fill(area, field, null, default, ColorAt, new StrokeLayoutOptions { Sizes = new List<StrokeSize> { new StrokeSize(10f, 0f, 5f) } })))
            .Should().Throw<ArgumentException>().WithMessage("Stroke size 0*");
        ((Action)(() => StrokeLayout.Fill(area, field, null, default, ColorAt, new StrokeLayoutOptions { Sizes = new List<StrokeSize> { new StrokeSize(10f, 2f, 5f) { Variation = 1f } } })))
            .Should().Throw<ArgumentException>().WithMessage("*variation*");
    }

    [Fact]
    public void ElementArea_is_in_the_elements_own_coordinates()
    {
        //Arrange
        using var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(200, 100) });
        session.AddLayer("Ink", Color.Black);
        DrawingShape rectangle = session.DrawRectangle(10f, 20f, 50f, 30f, filled: true);
        rectangle.Transform = DrawingTransform.Translate(70f, 5f);
        DrawingShape circle = session.DrawCircle(150f, 50f, 10f, filled: true);
        using var elsewhere = new DrawingSession(new DrawingSessionOptions());
        elsewhere.AddLayer("Ink", Color.Black);
        DrawingShape missing = elsewhere.DrawRectangle(0f, 0f, 1f, 1f, filled: true);

        //Act
        FormationArea area = StrokeLayout.ElementArea(session, rectangle, 0.0);
        FormationArea round = StrokeLayout.ElementArea(session, circle, 0.0);

        //Assert
        area.Bounds.X.Should().BeApproximately(10f, 1e-3f);
        area.Bounds.Y.Should().BeApproximately(20f, 1e-3f);
        area.Bounds.Width.Should().BeApproximately(50f, 1e-3f);
        area.Bounds.Height.Should().BeApproximately(30f, 1e-3f);
        area.Contains(30f, 30f).Should().BeTrue();
        area.Contains(90f, 30f).Should().BeFalse();
        round.Contains(150f, 50f).Should().BeTrue();
        round.Contains(150f, 62f).Should().BeFalse();
        ((Action)(() => StrokeLayout.ElementArea(session, missing, 0.0))).Should().Throw<ArgumentException>().WithMessage("*has no such element*");
    }
}
