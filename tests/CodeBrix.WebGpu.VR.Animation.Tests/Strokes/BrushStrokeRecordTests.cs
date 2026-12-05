using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Strokes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Strokes;

/// <summary>
/// BrushStrokeRecord: the defaults, progress at the boundaries, the CPU twin, the round trip from a
/// shape and the box with the bend (the reference crate's strokes/tests.rs).
/// </summary>
public class BrushStrokeRecordTests
{
    private static readonly Color Red = Color.FromRgb(200, 30, 40);

    private static BrushStrokeRecord Record() => new BrushStrokeRecord(new PointF(50f, 40f), 20f, 6f, 0f, Red);

    private static BrushStrokeRecord Timed(float start, float end) => Record() with { StartTime = start, EndTime = end };

    [Fact]
    public void A_new_record_is_always_whole_with_the_defaults()
    {
        //Act
        BrushStrokeRecord r = Record();

        //Assert
        r.StartTime.Should().Be(BrushStrokeRecord.Always);
        r.EndTime.Should().Be(BrushStrokeRecord.Always);
        r.Profile.Should().Be(BrushStrokeShape.DefaultProfile);
        r.Bend.Should().Be(0f);
        r.Load.Should().Be(1f);
        r.Tip.Should().Be((ushort)0);
        r.FirstAnchor.Should().Be((ushort)0);
        r.SecondAnchor.Should().Be((ushort)0);
        r.AnchorBlend.Should().Be(0f);
        r.Seed.Should().Be(0u);
        r.ProgressAt(-1.0e20).Should().Be(1f);
        r.ProgressAt(0.0).Should().Be(1f);
        r.ProgressAt(1.0e9).Should().Be(1f);
    }

    [Fact]
    public void ProgressAt_follows_the_boundaries()
    {
        //Arrange
        BrushStrokeRecord r = Timed(2f, 6f);
        BrushStrokeRecord instant = Timed(3f, 3f);
        BrushStrokeRecord backwards = Timed(5f, 1f);

        //Assert
        r.ProgressAt(1.999).Should().Be(0f);
        r.ProgressAt(2.0).Should().Be(0f);
        r.ProgressAt(4.0).Should().Be(0.5f);
        r.ProgressAt(5.0).Should().Be(0.75f);
        r.ProgressAt(6.0).Should().Be(1f);
        r.ProgressAt(60.0).Should().Be(1f);
        r.ProgressAt(double.NaN).Should().Be(0f);
        instant.ProgressAt(2.99).Should().Be(0f);
        instant.ProgressAt(3.0).Should().Be(1f);
        instant.ProgressAt(10.0).Should().Be(1f);
        backwards.ProgressAt(4.0).Should().Be(0f);
        backwards.ProgressAt(5.0).Should().Be(1f);
        r.HasStarted(1.9).Should().BeFalse();
        r.HasStarted(2.0).Should().BeTrue();
    }

    [Fact]
    public void ToShape_equals_a_brush_stroke_shape_painted_to_the_progress()
    {
        //Arrange
        BrushStrokeRecord r = Timed(1f, 3f) with { Bend = 0.12f, Profile = 3f, Angle = 33f };

        foreach (double t in new[] { 0.0, 1.0, 1.5, 2.2, 3.0, 9.0 })
        {
            //Act
            BrushStrokeShape shape = r.ToShape(t);
            var expected = new BrushStrokeShape(50f, 40f, 20f, 6f, 33f, 0.12f, 3f, Red) { Progress = r.ProgressAt(t) };

            //Assert
            shape.GetDrawnPoints().Should().Equal(expected.GetDrawnPoints());
            shape.Color.Should().Be(Red);
            shape.Progress.Should().Be(r.ProgressAt(t));
        }
    }

    [Fact]
    public void ToShape_multiplies_the_alpha_by_the_load() => (Record() with { Load = 0.5f, Color = Color.FromRgba(10, 20, 30, 201) })
        .ToShape(0.0).Color.Should().Be(Color.FromRgba(10, 20, 30, 101));

    [Fact]
    public void FromShape_round_trips_the_geometry_and_the_colour()
    {
        //Arrange
        var shape = new BrushStrokeShape(5f, 6f, 30f, 4f, -20f, -0.1f, 2f, Red) { Progress = 0.3f };
        var layerColoured = new BrushStrokeShape(5f, 6f, 30f, 4f, 0f);

        //Act
        BrushStrokeRecord r = BrushStrokeRecord.FromShape(shape);

        //Assert
        r.Center.Should().Be(new PointF(5f, 6f));
        r.Length.Should().Be(30f);
        r.Width.Should().Be(4f);
        r.Angle.Should().Be(-20f);
        r.Bend.Should().Be(-0.1f);
        r.Profile.Should().Be(2f);
        r.Color.Should().Be(Red);
        r.StartTime.Should().Be(BrushStrokeRecord.Always);
        r.Load.Should().Be(1f);
        r.ToShape(0.0).GetDrawnPoints().Should().Equal(shape.GetPoints());
        BrushStrokeRecord.FromShape(layerColoured).Color.Should().Be(Color.Black);
    }

    [Fact]
    public void ToShape_refuses_the_geometry_a_brush_stroke_shape_refuses()
    {
        //Arrange
        BrushStrokeRecord[] bad =
        {
            Record() with { Center = new PointF(float.NaN, 0f) },
            Record() with { Length = 0f },
            Record() with { Width = -1f },
            Record() with { Angle = float.PositiveInfinity },
            Record() with { Bend = float.NaN },
            Record() with { Profile = 0f },
        };

        foreach (BrushStrokeRecord r in bad)
        {
            //Act
            Action shape = () => r.ToShape(0.0);
            Action set = () => new BrushStrokeSet(new[] { r });

            //Assert
            shape.Should().Throw<ArgumentOutOfRangeException>();
            set.Should().Throw<ArgumentException>().WithMessage("Brushstroke record 0 is unusable: A brushstroke's*");
        }
    }

    [Fact]
    public void GetBounds_holds_the_bend_and_the_cpu_twin()
    {
        //Arrange
        RectangleF straight = Record().GetBounds();
        RectangleF bent = (Record() with { Bend = 0.25f }).GetBounds();

        //Assert
        straight.Should().Be(new RectangleF(40f, 37f, 20f, 6f));
        bent.Y.Should().BeApproximately(32f, 1e-4f);
        bent.Bottom.Should().BeApproximately(43f, 1e-4f);
        foreach (float angle in new[] { 0f, 30f, 90f, 137f, -60f })
        {
            foreach (float bend in new[] { -0.3f, 0f, 0.2f })
            {
                BrushStrokeRecord r = Record() with { Angle = angle, Bend = bend };
                RectangleF b = r.GetBounds();
                foreach (PointF p in r.ToShape(0.0).GetPoints())
                {
                    p.X.Should().BeInRange(b.X - 1e-3f, b.Right + 1e-3f);
                    p.Y.Should().BeInRange(b.Y - 1e-3f, b.Bottom + 1e-3f);
                }
            }
        }
    }

    [Fact]
    public void Records_with_the_same_values_are_equal()
    {
        //Arrange
        BrushStrokeRecord a = Record() with { Seed = 3, Tip = 2 };
        BrushStrokeRecord b = Record() with { Seed = 3, Tip = 2 };

        //Assert
        (a == b).Should().BeTrue();
        a.GetHashCode().Should().Be(b.GetHashCode());
        (a != (b with { Seed = 4 })).Should().BeTrue();
    }
}
