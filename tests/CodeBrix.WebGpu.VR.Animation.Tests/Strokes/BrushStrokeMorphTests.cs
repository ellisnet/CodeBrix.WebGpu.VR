using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Fills;
using CodeBrix.WebGpu.VR.Animation.Formations;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Strokes;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Strokes;

/// <summary>
/// Stroke-level transitions (BrushStrokeMorph and BrushStrokesShape.Morph) - ports of the reference
/// crate's host tests: the greedy pairing (deterministic for a seed, every stroke in exactly one
/// slot, the nearest within the radius, colour weighting), the interpolation's CPU mirror (endpoints
/// exactly the two sets, the shorter turn with the bend flipped, Oklab colour, painting off / on), the
/// spread, the two draw orders, the own weight and the MorphFraction binding; plus the rasteriser:
/// fraction 0 and 1 draw exactly the two plain sets, and one thread equals many.
/// </summary>
public class BrushStrokeMorphTests
{
    private static BrushStrokeRecord At(float x, float y, Color color) => new BrushStrokeRecord(new PointF(x, y), 20f, 6f, 0f, color);

    private static BrushStrokeSet Grid(int n, float dx, Color color, uint seedOffset)
    {
        var records = new List<BrushStrokeRecord>();
        for (int i = 0; i < n; i++)
        {
            BrushStrokeRecord r = At(30f + ((i % 20) * 25f) + dx, 30f + ((i / 20) * 25f), color);
            r.Angle = i * 37 % 180;
            r.Seed = (uint)i + seedOffset;
            records.Add(r);
        }
        return new BrushStrokeSet(records);
    }

    [Fact]
    public void Pair_is_deterministic_for_a_seed_and_every_stroke_is_in_exactly_one_slot()
    {
        //Arrange
        BrushStrokeSet from = Grid(200, 0f, Color.FromRgb(200, 40, 40), 0);
        BrushStrokeSet to = Grid(170, 7f, Color.FromRgb(40, 40, 200), 1000);
        var options = new StrokePairingOptions { Seed = 5 };

        //Act
        BrushStrokeMorph a = BrushStrokeMorph.Pair(from, to, options);
        BrushStrokeMorph b = BrushStrokeMorph.Pair(from, to, options);

        //Assert
        a.Pairs.Should().Equal(b.Pairs);
        a.Pairs.Where(p => p.From.HasValue).Select(p => p.From.Value).OrderBy(v => v).Should().Equal(Enumerable.Range(0, 200));
        a.Pairs.Where(p => p.To.HasValue).Select(p => p.To.Value).OrderBy(v => v).Should().Equal(Enumerable.Range(0, 170));
        a.Pairs.All(p => p.From.HasValue || p.To.HasValue).Should().BeTrue();
        a.PairedCount.Should().Be(170);
        a.Count.Should().Be(200);
        a.Pairs.Take(200).Select(p => p.From.Value).Should().Equal(Enumerable.Range(0, 200));
    }

    [Fact]
    public void Pair_takes_the_nearest_free_partner_within_the_radius()
    {
        //Arrange
        var from = new BrushStrokeSet(new[] { At(0f, 0f, Color.Black), At(500f, 0f, Color.Black) });
        var to = new BrushStrokeSet(new[] { At(30f, 0f, Color.Black), At(10f, 0f, Color.Black), At(560f, 0f, Color.Black) });

        //Act
        BrushStrokeMorph m = BrushStrokeMorph.Pair(from, to);

        //Assert
        m.Pairs.Should().Equal(new StrokePair(0, 1), new StrokePair(1, null), new StrokePair(null, 0), new StrokePair(null, 2));
    }

    [Fact]
    public void Pair_with_a_colour_weight_prefers_a_partner_of_a_closer_colour()
    {
        //Arrange
        Color red = Color.FromRgb(220, 30, 30);
        var from = new BrushStrokeSet(new[] { At(100f, 100f, red) });
        var to = new BrushStrokeSet(new[] { At(115f, 100f, Color.FromRgb(30, 30, 220)), At(80f, 100f, red) });

        //Act
        BrushStrokeMorph byPlace = BrushStrokeMorph.Pair(from, to, new StrokePairingOptions { ColorWeight = 0f });
        BrushStrokeMorph byColour = BrushStrokeMorph.Pair(from, to);

        //Assert
        byPlace.Pairs[0].To.Should().Be(0);
        byColour.Pairs[0].To.Should().Be(1);
    }

    [Fact]
    public void Pair_refuses_unusable_options_with_a_message_that_says_what_to_change()
    {
        //Arrange
        BrushStrokeSet s = Grid(3, 0f, Color.Black, 0);
        var empty = new BrushStrokeSet(Array.Empty<BrushStrokeRecord>());

        //Act
        Action radius = () => BrushStrokeMorph.Pair(s, s, new StrokePairingOptions { SearchRadius = 0f });
        Action colour = () => BrushStrokeMorph.Pair(s, s, new StrokePairingOptions { ColorWeight = -1f });

        //Assert
        radius.Should().Throw<ArgumentException>().Which.Message.Should().Contain("search radius");
        colour.Should().Throw<ArgumentException>().Which.Message.Should().Contain("colour weight");
        BrushStrokeMorph.Pair(empty, empty).IsEmpty.Should().BeTrue();
    }

    [Fact]
    public void RecordAt_the_endpoints_is_exactly_the_two_sets()
    {
        //Arrange
        BrushStrokeSet from = Grid(60, 0f, Color.FromRgb(200, 120, 40), 0);
        BrushStrokeSet to = Grid(45, 9f, Color.FromRgb(40, 120, 200), 77);
        BrushStrokeMorph m = BrushStrokeMorph.Pair(from, to);

        //Act / Assert
        for (int k = 0; k < m.Count; k++)
        {
            StrokePair p = m.Pairs[k];
            BrushStrokeRecord start = m.RecordAt(k, 0f, out float startPaint);
            BrushStrokeRecord end = m.RecordAt(k, 1f, out float endPaint);
            if (p.From.HasValue && p.To.HasValue)
            {
                start.Should().Be(from.Records[p.From.Value]);
                end.Should().Be(to.Records[p.To.Value]);
                startPaint.Should().Be(1f);
                endPaint.Should().Be(1f);
            }
            else if (p.From.HasValue)
            {
                start.Should().Be(from.Records[p.From.Value]);
                startPaint.Should().Be(1f);
                endPaint.Should().Be(0f);
            }
            else
            {
                startPaint.Should().Be(0f);
                end.Should().Be(to.Records[p.To.Value]);
                endPaint.Should().Be(1f);
            }
        }
        Action past = () => m.RecordAt(m.Count, 0.5f, out _);
        past.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void ShorterTurn_uses_the_strokes_symmetry_and_a_pair_switches_tip_and_seed_at_halfway()
    {
        //Arrange
        BrushStrokeRecord a = At(0f, 0f, Color.Black);
        a.Angle = 10f;
        a.Bend = 0.1f;
        BrushStrokeRecord b = At(100f, 50f, Color.Black);
        b.Angle = 170f;
        b.Bend = 0.2f;
        b.Tip = 3;
        b.Seed = 9;

        //Act
        BrushStrokeRecord mid = BrushStrokeMorph.MorphRecord(a, b, StrokePairKind.Paired, 0.5f, out _, out bool midReversed);
        BrushStrokeRecord early = BrushStrokeMorph.MorphRecord(a, b, StrokePairKind.Paired, 0.25f, out _, out bool earlyReversed);

        //Assert
        BrushStrokeMorph.ShorterTurn(10f, 80f, out bool f1).Should().Be(70f);
        f1.Should().BeFalse();
        BrushStrokeMorph.ShorterTurn(10f, 170f, out bool f2).Should().Be(-20f);
        f2.Should().BeTrue();
        BrushStrokeMorph.ShorterTurn(350f, 20f, out bool f3).Should().Be(30f);
        f3.Should().BeFalse();
        BrushStrokeMorph.ShorterTurn(0f, -100f, out bool f4).Should().Be(80f);
        f4.Should().BeTrue();
        mid.Angle.Should().Be(0f);
        MathF.Abs(mid.Bend - (-0.05f)).Should().BeLessThan(1e-6f);
        mid.Center.Should().Be(new PointF(50f, 25f));
        midReversed.Should().BeTrue();
        earlyReversed.Should().BeFalse();
        (mid.Tip, mid.Seed, early.Tip, early.Seed).Should().Be(((ushort)3, 9u, (ushort)0, 0u));
    }

    [Fact]
    public void ShorterTurnRadians_is_the_shaders_form_of_the_same_turn()
    {
        //Arrange
        float r = MathF.PI / 180f;

        //Act
        float turn = BrushStrokeMorph.ShorterTurnRadians(10f * r, 170f * r, out bool flipped);
        float plain = BrushStrokeMorph.ShorterTurnRadians(350f * r, 20f * r, out bool notFlipped);

        //Assert
        MathF.Abs(turn - (-20f * r)).Should().BeLessThan(1e-5f);
        flipped.Should().BeTrue();
        MathF.Abs(plain - (30f * r)).Should().BeLessThan(1e-5f);
        notFlipped.Should().BeFalse();
    }

    [Fact]
    public void MorphRecord_mixes_the_colour_in_oklab()
    {
        //Arrange: blue to yellow - the sRGB midpoint is a grey
        BrushStrokeRecord a = At(0f, 0f, Color.FromRgb(0, 0, 255));
        BrushStrokeRecord b = At(0f, 0f, Color.FromRgb(255, 255, 0));

        //Act
        Color mid = BrushStrokeMorph.MorphRecord(a, b, StrokePairKind.Paired, 0.5f, out _, out _).Color;

        //Assert
        static float Chroma(Color c)
        {
            float[] l = BrushStrokeMorph.Lab(c);
            return MathF.Sqrt((l[1] * l[1]) + (l[2] * l[2]));
        }
        Chroma(mid).Should().BeGreaterThan(Chroma(Color.FromRgb(128, 128, 128)) + 0.02f);
        mid.ToRgba32().A.Should().Be((byte)255);
    }

    [Fact]
    public void PairFraction_staggers_each_pairs_own_fraction_and_the_spread_ranks_the_pairs()
    {
        //Arrange: a left-to-right sweep over three pairs
        var from = new BrushStrokeSet(new[] { At(300f, 0f, Color.Black), At(0f, 0f, Color.Black), At(150f, 0f, Color.Black) });
        BrushStrokeMorph m = BrushStrokeMorph.Pair(from, from);

        //Act
        BrushStrokesShape shape = BrushStrokesShape.Morph(m, null, new DirectionalArrivalOrder(0f), 0.5f);
        Action whole = () => BrushStrokesShape.Morph(m, null, new DirectionalArrivalOrder(0f), 1f);
        Action noOrder = () => BrushStrokesShape.Morph(m, null, null, 0.5f);

        //Assert
        BrushStrokeMorph.PairFraction(0.5f, 0f, 0.7f).Should().Be(0.5f);
        BrushStrokeMorph.PairFraction(0.25f, 0.5f, 0f).Should().Be(0.5f);
        BrushStrokeMorph.PairFraction(0.25f, 0.5f, 1f).Should().Be(0f);
        BrushStrokeMorph.PairFraction(1f, 0.5f, 1f).Should().Be(1f);
        BrushStrokeMorph.PairFraction(0f, 0.9f, 0f).Should().Be(0f);
        shape.Delays.Should().Equal(1f, 0f, 0.5f);
        whole.Should().Throw<ArgumentOutOfRangeException>();
        noOrder.Should().Throw<ArgumentException>();
        BrushStrokesShape.Morph(m).Delays.Should().Equal(0f, 0f, 0f);
    }

    [Fact]
    public void VariantOrder_is_each_paintings_own_order()
    {
        //Arrange: from 0 -> to 1, from 1 -> to 0; to 2 arrives
        var from = new BrushStrokeSet(new[] { At(0f, 0f, Color.Black), At(100f, 0f, Color.Black) });
        var to = new BrushStrokeSet(new[] { At(105f, 0f, Color.White), At(5f, 0f, Color.White), At(400f, 0f, Color.White) });
        BrushStrokeMorph m = BrushStrokeMorph.Pair(from, to);

        //Act
        int[] first = m.VariantOrder(0);
        int[] second = m.VariantOrder(1);

        //Assert
        first.Should().Equal(0, 1, 2);
        second.Should().Equal(1, 0, 2);
    }

    [Fact]
    public void PairOwnWeight_travels_with_its_fraction_and_a_stroke_off_or_on_keeps_its_own()
    {
        BrushStrokeMorph.PairOwnWeight(0.2f, 0.8f, StrokePairKind.Paired, 0f).Should().Be(0.2f);
        BrushStrokeMorph.PairOwnWeight(0.2f, 0.8f, StrokePairKind.Paired, -1f).Should().Be(0.2f);
        BrushStrokeMorph.PairOwnWeight(0.2f, 0.8f, StrokePairKind.Paired, Single.NaN).Should().Be(0.2f);
        BrushStrokeMorph.PairOwnWeight(0.2f, 0.8f, StrokePairKind.Paired, 1f).Should().Be(0.8f);
        MathF.Abs(BrushStrokeMorph.PairOwnWeight(0.2f, 0.8f, StrokePairKind.Paired, 0.25f) - 0.35f).Should().BeLessThan(1e-6f);
        BrushStrokeMorph.PairOwnWeight(0.2f, 0.8f, StrokePairKind.Leaves, 0.5f).Should().Be(0.2f);
        BrushStrokeMorph.PairOwnWeight(0.2f, 0.8f, StrokePairKind.Arrives, 0.5f).Should().Be(0.8f);
    }

    [Fact]
    public void MorphFraction_binding_reaches_a_transition_and_is_refused_on_a_plain_set()
    {
        //Arrange
        BrushStrokeSet from = Grid(20, 0f, Color.Black, 0);
        BrushStrokeSet to = Grid(20, 5f, Color.White, 0);
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(640, 360) });
        session.AddLayer("Paint", Color.White);
        BrushStrokesShape morph = session.DrawBrushStrokes(BrushStrokesShape.Morph(BrushStrokeMorph.Pair(from, to)));
        BrushStrokesShape plain = session.DrawBrushStrokes(new BrushStrokesShape(from));
        var track = new FloatTrack().Add(0.0, 0f).Add(4.0, 1f);

        //Act
        session.Animations.Bind(morph, AnimatedProperty.MorphFraction, track);
        Action refused = () => session.Animations.Bind(plain, AnimatedProperty.MorphFraction, track);
        session.Time = 1.0;
        float at1 = morph.MorphFraction;
        session.Time = 3.0;
        float at3 = morph.MorphFraction;
        session.Time = 1.0;
        float back = morph.MorphFraction;

        //Assert
        refused.Should().Throw<ArgumentException>().Which.Message.Should().Contain("stroke-level transition");
        at1.Should().Be(0.25f);
        at3.Should().Be(0.75f);
        back.Should().Be(0.25f);
    }

    [Fact]
    public void GetCoverageAreasAt_follows_the_fraction_and_GetBounds_holds_both_paintings()
    {
        //Arrange
        var from = new BrushStrokeSet(new[] { At(20f, 20f, Color.Black) });
        var to = new BrushStrokeSet(new[] { At(50f, 20f, Color.Black), At(400f, 300f, Color.Black) });
        BrushStrokesShape shape = BrushStrokesShape.Morph(BrushStrokeMorph.Pair(from, to));

        //Act
        int atStart = shape.GetCoverageAreasAt(0.0, 0.25f).Count;
        shape.MorphFraction = 1f;
        int atEnd = shape.GetCoverageAreasAt(0.0, 0.25f).Count;
        RectangleF bounds = shape.GetBounds().Value;

        //Assert
        atStart.Should().Be(1);
        atEnd.Should().Be(2);
        bounds.Left.Should().BeLessThan(20f);
        bounds.Right.Should().BeGreaterThan(400f);
    }

    internal static BrushStrokeSet Painting(int seedOffset, float dx)
    {
        var random = new DrawingRandom(11 + seedOffset);
        var records = new List<BrushStrokeRecord>();
        for (int i = 0; i < 40; i++)
        {
            records.Add(new BrushStrokeRecord(new PointF((float)random.Uniform(10, 190) + dx, (float)random.Uniform(10, 140)), (float)random.Uniform(14, 40),
                (float)random.Uniform(3, 10), (float)random.Uniform(-180, 180),
                Color.FromRgba((byte)random.NextInt(256), (byte)random.NextInt(256), (byte)random.NextInt(256), (byte)random.NextInt(150, 256)))
            {
                Bend = (float)random.Uniform(-0.2, 0.2),
                Tip = (ushort)random.NextInt(3),
                Seed = (uint)(i + (seedOffset * 100)),
                Load = (float)random.Uniform(0.5, 1),
            });
        }
        return new BrushStrokeSet(records);
    }
}
