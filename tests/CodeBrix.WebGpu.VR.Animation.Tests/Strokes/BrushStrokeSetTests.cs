using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Strokes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Strokes;

/// <summary>
/// BrushStrokeSet: checks that name the record, the box with the bend, anchor boxes, started
/// counts, identity, own weights and how many records a frame draws (the reference crate's
/// strokes/tests.rs and tests_gpu.rs).
/// </summary>
public class BrushStrokeSetTests
{
    private static readonly Color Red = Color.FromRgb(200, 30, 40);

    private static BrushStrokeRecord Record() => new BrushStrokeRecord(new PointF(50f, 40f), 20f, 6f, 0f, Red);

    private static BrushStrokeRecord Timed(float start, float end) => Record() with { StartTime = start, EndTime = end };

    private static Action Bad(BrushStrokeRecord r) => () => new BrushStrokeSet(new[] { Record(), Record(), r });

    [Fact]
    public void A_set_names_the_unusable_record()
    {
        //Assert
        Bad(Record() with { Length = 0f }).Should().Throw<ArgumentException>()
            .WithMessage("Brushstroke record 2 is unusable: A brushstroke's length must be a positive, finite distance.*");
        Bad(Timed(3f, 2f)).Should().Throw<ArgumentException>().WithMessage("*record 2*end must not be before its start*");
        Bad(Timed(float.NaN, 2f)).Should().Throw<ArgumentException>().WithMessage("*start and end must be finite*");
        Bad(Record() with { Load = 1.5f }).Should().Throw<ArgumentException>().WithMessage("*load must be a fraction*");
        Bad(Record() with { Load = float.NaN }).Should().Throw<ArgumentException>().WithMessage("*load must be a fraction*");
        Bad(Record() with { AnchorBlend = -0.1f }).Should().Throw<ArgumentException>().WithMessage("*anchor blend*");
        new BrushStrokeSet(new[] { Timed(1f, 1f) with { Load = 0f, AnchorBlend = 1f } }).Count.Should().Be(1);
    }

    [Fact]
    public void Bounds_hold_the_bend_and_unite_the_strokes()
    {
        //Arrange
        var straight = new BrushStrokeSet(new[] { Record() });
        var bent = new BrushStrokeSet(new[] { Record() with { Bend = 0.25f } });
        var two = new BrushStrokeSet(new[] { Record(), Record() with { Center = new PointF(100f, 90f) } });
        var empty = new BrushStrokeSet(Array.Empty<BrushStrokeRecord>());

        //Assert
        straight.Bounds.Should().Be(new RectangleF(40f, 37f, 20f, 6f));
        bent.Bounds.Y.Should().BeApproximately(32f, 1e-4f);
        bent.Bounds.Bottom.Should().BeApproximately(43f, 1e-4f);
        two.Bounds.Should().Be(new RectangleF(40f, 37f, 70f, 56f));
        empty.IsEmpty.Should().BeTrue();
        empty.Bounds.Width.Should().Be(0f);
        empty.FirstStartTime.Should().Be(float.PositiveInfinity);
        empty.AnchorBounds.Should().BeEmpty();
    }

    [Fact]
    public void AnchorBounds_follow_the_anchors_each_stroke_uses()
    {
        //Arrange
        var set = new BrushStrokeSet(new[]
        {
            Record(),
            Record() with { Center = new PointF(200f, 40f), FirstAnchor = 2, SecondAnchor = 3 },
            Record() with { Center = new PointF(300f, 40f), FirstAnchor = 1, SecondAnchor = 3, AnchorBlend = 0.5f },
            Record() with { Center = new PointF(400f, 40f), FirstAnchor = 0, SecondAnchor = 1, AnchorBlend = 1f },
        });

        //Act
        IReadOnlyList<RectangleF> b = set.AnchorBounds;

        //Assert
        b.Count.Should().Be(4);
        (b[0].X, b[0].Right).Should().Be((40f, 60f));
        (b[1].X, b[1].Right).Should().Be((290f, 410f));
        (b[2].X, b[2].Right).Should().Be((190f, 210f));
        (b[3].X, b[3].Right).Should().Be((290f, 310f));
    }

    [Fact]
    public void StartedCountAt_and_FirstStartTime_count_the_started_strokes()
    {
        //Arrange
        var set = new BrushStrokeSet(new[] { Timed(1f, 2f), Timed(3f, 3f), Timed(0.5f, 4f), Timed(5f, 6f) });
        var always = new BrushStrokeSet(new[] { Record(), Timed(5f, 6f) });

        //Assert
        set.FirstStartTime.Should().Be(0.5f);
        set.StartedCountAt(0.0).Should().Be(0);
        set.StartedCountAt(0.5).Should().Be(1);
        set.StartedCountAt(2.9).Should().Be(2);
        set.StartedCountAt(3.0).Should().Be(3);
        set.StartedCountAt(100.0).Should().Be(4);
        always.FirstStartTime.Should().Be(BrushStrokeRecord.Always);
        always.StartedCountAt(0.0).Should().Be(1);
    }

    [Fact]
    public void Two_sets_made_apart_are_not_equal()
    {
        //Arrange
        var set = new BrushStrokeSet(new[] { Record() });
        var other = new BrushStrokeSet(new[] { Record() });

        //Assert
        set.Equals(other).Should().BeFalse();
        set.Records[0].Should().Be(other.Records[0]);
        set.Count.Should().Be(1);
    }

    [Fact]
    public void WithOwnWeights_checks_one_weight_per_stroke_and_makes_a_new_set()
    {
        //Arrange
        var set = new BrushStrokeSet(new[] { Record(), Record(), Record() });

        //Act
        BrushStrokeSet weighted = set.WithOwnWeights(new[] { 0f, 0.5f, 1f });
        Action tooFew = () => set.WithOwnWeights(new[] { 1f });
        Action outside = () => set.WithOwnWeights(new[] { 0f, 1.5f, 1f });
        Action nan = () => set.WithOwnWeights(new[] { 0f, float.NaN, 1f });

        //Assert
        set.OwnWeight(0).Should().Be(1f);
        set.OwnWeight(2).Should().Be(1f);
        set.HasOwnWeights.Should().BeFalse();
        weighted.OwnWeight(0).Should().Be(0f);
        weighted.OwnWeight(1).Should().Be(128f / 255f);
        weighted.OwnWeight(2).Should().Be(1f);
        weighted.HasOwnWeights.Should().BeTrue();
        weighted.Should().NotBeSameAs(set);
        weighted.Records.Should().Equal(set.Records);
        tooFew.Should().Throw<ArgumentException>().WithMessage("*the set has 3 strokes and 1 weights were given*");
        outside.Should().Throw<ArgumentException>().WithMessage("Own weight 1 of a stroke set must be a fraction, 0..1*");
        nan.Should().Throw<ArgumentException>().WithMessage("*it is NaN*");
        ((Action)(() => set.OwnWeight(3))).Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void A_frame_draws_the_records_up_to_the_last_one_that_has_started()
    {
        //Arrange
        var records = new List<BrushStrokeRecord>();
        foreach (float start in new[] { 5f, 1f, 9f, 3f, 20f }) { records.Add(Timed(start, start + 1f)); }
        var set = new BrushStrokeSet(records);
        var always = new BrushStrokeSet(new[] { Record(), Record(), Record() });

        //Assert
        set.DrawnCount(0.5).Should().Be(0);
        set.DrawnCount(1.0).Should().Be(2);
        set.DrawnCount(4.0).Should().Be(4);
        set.DrawnCount(19.0).Should().Be(4);
        set.DrawnCount(20.0).Should().Be(5);
        always.DrawnCount(-1.0e9).Should().Be(3);
        always.Reach.Should().BeGreaterThanOrEqualTo(Record().Length / 2f);
        set.WholeCount(1.5f).Should().Be(0);
        set.WholeCount(6.0f).Should().Be(2);
        set.WholeCount(10.0f).Should().Be(4);
        set.WholeCount(float.NaN).Should().Be(0);
        set.LastEndTime.Should().Be(21f);
    }
}
