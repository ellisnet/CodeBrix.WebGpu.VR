using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Formations;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Strokes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Painting;

/// <summary>
/// PaintingTimeline: starts on the schedule, the orders, durations per seed, the final sort with its
/// ties, the checks and the cues (the reference crate's painting/tests_timeline.rs).
/// </summary>
public class PaintingTimelineTests
{
    private static BrushStrokeRecord Stroke(float x, byte grey) => new BrushStrokeRecord(new PointF(x, 10f), 10f, 3f, 0f, Color.FromRgb(grey, grey, grey));

    private static List<BrushStrokeRecord> Row(int n)
    {
        var row = new List<BrushStrokeRecord>();
        for (int i = 0; i < n; i++) { row.Add(Stroke(i * 10f, (byte)((i * 37) % 256))); }
        return row;
    }

    [Fact]
    public void Starts_follow_the_schedule_and_stay_in_the_span()
    {
        //Arrange
        var profile = new ArrivalRateProfile { StartRate = 0.5 };
        var timeline = new PaintingTimeline();
        timeline.AddStage(new PaintingStage("wash", 2.0, 12.0, 1.0, 1.0).WithProfile(profile));

        //Act
        BrushStrokeSet set = timeline.Schedule(new[] { Row(25) }, 7);
        double[] times = new ArrivalSchedule(2.0, 12.0, profile).GetTimes(25);

        //Assert
        set.Count.Should().Be(25);
        for (int i = 0; i < 25; i++)
        {
            BrushStrokeRecord r = set.Records[i];
            r.StartTime.Should().Be((float)times[i]);
            r.EndTime.Should().Be((float)(times[i] + 1.0));
            r.StartTime.Should().BeInRange(2f, 12f);
            r.Center.X.Should().Be(i * 10f);
        }
    }

    [Fact]
    public void Dark_to_light_ranks_by_oklab_lightness()
    {
        //Arrange
        var records = new[] { Stroke(0f, 200), Stroke(1f, 20), Stroke(2f, 120), Stroke(3f, 0) with { Color = Color.FromRgb(0, 0, 255) } };
        var timeline = new PaintingTimeline().AddStage(new PaintingStage("tones", 0.0, 3.0, 0.0, 0.0).WithOrder(StrokeOrder.DarkToLight));
        var reverse = new PaintingTimeline().AddStage(new PaintingStage("tones", 0.0, 3.0, 0.0, 0.0).WithOrder(StrokeOrder.LightToDark));

        //Act
        BrushStrokeSet set = timeline.Schedule(new[] { records }, 1);
        BrushStrokeSet reversed = reverse.Schedule(new[] { records }, 1);

        //Assert
        for (int i = 1; i < set.Count; i++)
        {
            ColorRules.PigmentOklab(set.Records[i - 1].Color)[0].Should().BeLessThanOrEqualTo(ColorRules.PigmentOklab(set.Records[i].Color)[0]);
        }
        set.Records[0].Center.X.Should().Be(1f);
        reversed.Records[0].Center.X.Should().Be(0f);
        foreach (BrushStrokeRecord r in reversed.Records) { r.StartTime.Should().Be(r.EndTime); }
    }

    [Fact]
    public void Positional_and_key_orders_and_dropped_strokes()
    {
        //Arrange
        var sweep = new PaintingTimeline().AddStage(new PaintingStage("sweep", 0.0, 5.0, 0.5, 0.5).WithOrder(StrokeOrder.Positional(new DirectionalArrivalOrder(180f))));
        var keyed = new PaintingTimeline().AddStage(new PaintingStage("keyed", 0.0, 1.0, 0.0, 0.0)
            .WithOrder(StrokeOrder.Key(r => r.Center.X == 20f ? float.NaN : -r.Center.X)));

        //Act
        BrushStrokeSet swept = sweep.Schedule(new[] { Row(6) }, 1);
        BrushStrokeSet keyedSet = keyed.Schedule(new[] { Row(5) }, 1);

        //Assert
        var xs = new List<float>();
        foreach (BrushStrokeRecord r in swept.Records) { xs.Add(r.Center.X); }
        (IsMonotonic(xs, 1) || IsMonotonic(xs, -1)).Should().BeTrue();
        var keyedXs = new List<float>();
        foreach (BrushStrokeRecord r in keyedSet.Records) { keyedXs.Add(r.Center.X); }
        keyedXs.Should().Equal(40f, 30f, 10f, 0f);
    }

    private static bool IsMonotonic(List<float> values, int direction)
    {
        for (int i = 1; i < values.Count; i++)
        {
            if ((values[i] - values[i - 1]) * direction < 0f) { return false; }
        }
        return true;
    }

    [Fact]
    public void Durations_are_drawn_per_seed_within_the_range()
    {
        //Arrange
        BrushStrokeSet Run(long seed) => new PaintingTimeline().AddStage(new PaintingStage("detail", 0.0, 10.0, 0.5, 2.0)).Schedule(new[] { Row(40) }, seed);

        //Act
        BrushStrokeSet a = Run(11), b = Run(11), c = Run(12);

        //Assert
        bool differs = false;
        for (int i = 0; i < a.Count; i++)
        {
            (a.Records[i].EndTime - a.Records[i].StartTime).Should().BeInRange(0.5f - 1e-5f, 2f + 1e-5f);
            a.Records[i].Should().Be(b.Records[i]);
            if ((a.Records[i].EndTime - a.Records[i].StartTime) != (c.Records[i].EndTime - c.Records[i].StartTime)) { differs = true; }
        }
        differs.Should().BeTrue();
    }

    [Fact]
    public void All_stages_are_sorted_by_start_with_stage_then_rank_ties()
    {
        //Arrange
        var timeline = new PaintingTimeline()
            .AddStage(new PaintingStage("block-in", 0.0, 10.0, 1.0, 1.0))
            .AddStage(new PaintingStage("detail", 5.0, 15.0, 1.0, 1.0))
            .AddStage(new PaintingStage("signature", 5.0, 5.0, 0.0, 0.0));
        var first = new List<BrushStrokeRecord>();
        var second = new List<BrushStrokeRecord>();
        var third = new List<BrushStrokeRecord>();
        for (uint i = 0; i < 11; i++)
        {
            first.Add(Stroke(0f, 10) with { Seed = 100 + i });
            second.Add(Stroke(0f, 10) with { Seed = 200 + i });
        }
        for (uint i = 0; i < 2; i++) { third.Add(Stroke(0f, 10) with { Seed = 300 + i }); }

        //Act
        BrushStrokeSet set = timeline.Schedule(new[] { first, second, third }, 3);

        //Assert
        set.Count.Should().Be(24);
        var atFive = new List<uint>();
        for (int i = 0; i < set.Count; i++)
        {
            if (i > 0) { set.Records[i - 1].StartTime.Should().BeLessThanOrEqualTo(set.Records[i].StartTime); }
            if (set.Records[i].StartTime == 5f) { atFive.Add(set.Records[i].Seed); }
        }
        for (int i = 1; i < atFive.Count; i++) { (atFive[i - 1] / 100).Should().BeLessThanOrEqualTo(atFive[i] / 100); }
        atFive.Should().Contain(300u);
        atFive.Should().Contain(301u);
        atFive.Should().Contain(200u);
        atFive.IndexOf(300u).Should().BeLessThan(atFive.IndexOf(301u));
    }

    [Fact]
    public void Stages_and_schedules_say_what_is_wrong()
    {
        //Arrange
        var timeline = new PaintingTimeline();
        timeline.AddStage(new PaintingStage("wash", 0.0, 1.0, 0.0, 0.0));
        List<BrushStrokeRecord> bad = Row(2);
        bad[1] = bad[1] with { Length = -1f };

        //Act + Assert
        ((Action)(() => timeline.AddStage(new PaintingStage("  ", 0.0, 1.0, 0.0, 0.0)))).Should().Throw<ArgumentException>().WithMessage("*needs a name*");
        ((Action)(() => timeline.AddStage(new PaintingStage("wash", 0.0, 1.0, 0.0, 0.0)))).Should().Throw<ArgumentException>().WithMessage("*already exists*");
        ((Action)(() => timeline.AddStage(new PaintingStage("late", 2.0, 1.0, 0.0, 0.0)))).Should().Throw<ArgumentException>().WithMessage("*last not before the first*");
        ((Action)(() => timeline.AddStage(new PaintingStage("slow", 0.0, 1.0, 2.0, 1.0)))).Should().Throw<ArgumentException>().WithMessage("*stroke durations*");
        ((Action)(() => timeline.AddStage(new PaintingStage("nan", 0.0, 1.0, double.NaN, 1.0)))).Should().Throw<ArgumentException>();
        ((Action)(() => timeline.AddStage(new PaintingStage("odd", 0.0, 1.0, 0.0, 0.0).WithProfile(new ArrivalRateProfile { RampUntil = 2.0 }))))
            .Should().Throw<ArgumentException>().WithMessage("Stage 'odd'*");
        timeline.Stages.Count.Should().Be(1);
        ((Action)(() => timeline.Schedule(new[] { Row(2), Row(2) }, 1))).Should().Throw<ArgumentException>().WithMessage("*one list of strokes per stage*");
        ((Action)(() => timeline.Schedule(new[] { bad }, 1))).Should().Throw<ArgumentException>().WithMessage("*record 1*");
        timeline.Schedule(new[] { new List<BrushStrokeRecord>() }, 1).IsEmpty.Should().BeTrue();
    }

    [Fact]
    public void AddCues_names_and_spans()
    {
        //Arrange
        var timeline = new PaintingTimeline()
            .AddStage(new PaintingStage("wash", 0.0, 10.0, 0.5, 2.0))
            .AddStage(new PaintingStage("highlights", 40.0, 55.0, 0.25, 0.25));
        var cues = new AnimationTimeline(60.0, 30.0);
        var clash = new AnimationTimeline(60.0, 30.0);
        clash.AddMarker("highlights", 1.0);

        //Act
        timeline.AddCues(cues);

        //Assert
        (cues.GetCue("wash").StartTime, cues.GetCue("wash").EndTime).Should().Be((0.0, 12.0));
        (cues.GetCue("highlights").StartTime, cues.GetCue("highlights").EndTime).Should().Be((40.0, 55.25));
        ((Action)(() => timeline.AddCues(clash))).Should().Throw<ArgumentException>().WithMessage("*highlights*");
        clash.Cues.Count.Should().Be(1);
    }
}
