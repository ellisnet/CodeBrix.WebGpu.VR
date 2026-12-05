using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Fills;
using CodeBrix.WebGpu.VR.Animation.Planes;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>
/// Two stroke sets paired stroke by stroke for a STROKE-LEVEL TRANSITION: every stroke of one
/// painting paired with a nearby stroke of the other, each pair sliding, turning, resizing and
/// recolouring (in Oklab) from one to the other as a fraction goes from 0 to 1; strokes without a
/// partner paint themselves off (from the first painting) or on (into the second). Drawn by a
/// <see cref="Shapes.BrushStrokesShape"/> made from it, at its <c>MorphFraction</c> (bind
/// <c>AnimatedProperty.MorphFraction</c>). Immutable.
/// <para>
/// JUDGED BY EYE - LIMITS, plainly: the pairing is GREEDY (a grid over the second set's centres, the
/// first set's strokes visited in a seeded order, each taking the cheapest free partner within the
/// search radius), not optimal: strokes may cross on long journeys, two very different paintings
/// look like a shuffle, very different stroke counts leave many strokes to paint off or on. A
/// stroke turns the SHORTER way using its 180-degree symmetry (more than 90 degrees apart, it turns
/// the other way and its bend changes sign); its brush tip, seed and anchors switch from the first
/// stroke's to the second's at the pair's halfway point. The overlap order is the first painting's
/// until the fraction reaches 0.5, the second's from then on. At fraction 0 the transition draws
/// exactly the first set, at 1 exactly the second. A pair's own weight
/// (<see cref="BrushStrokeSet.WithOwnWeights"/>) travels linearly with the pair's own fraction; a
/// stroke painting off or on keeps its own.
/// </para>
/// </summary>
public sealed class BrushStrokeMorph
{
    private readonly StrokePair[] _pairs;

    private BrushStrokeMorph(BrushStrokeSet from, BrushStrokeSet to, StrokePair[] pairs, long seed)
    {
        From = from;
        To = to;
        _pairs = pairs;
        Seed = seed;
    }

    /// <summary>
    /// Pairs every stroke of <paramref name="from"/> with a nearby stroke of <paramref name="to"/>:
    /// greedy over a grid of <paramref name="to"/>'s centres, <paramref name="from"/>'s strokes
    /// visited in an order shuffled by the seed (Fisher-Yates on <see cref="DrawingRandom"/>), each
    /// taking the free stroke within the search radius that costs least (distance and colour, see
    /// <see cref="StrokePairingOptions"/>; ties: the lower index). Deterministic for a seed. Strokes
    /// left over on either side have no partner: they paint off or on.
    /// </summary>
    /// <param name="from">The first painting (fraction 0).</param>
    /// <param name="to">The second painting (fraction 1).</param>
    /// <param name="options">How strokes are paired; or <c>null</c> for the defaults.</param>
    /// <returns>The paired transition.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="from"/> or <paramref name="to"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when an option is unusable (the message says which).</exception>
    public static BrushStrokeMorph Pair(BrushStrokeSet from, BrushStrokeSet to, StrokePairingOptions options = null)
    {
        if (from == null) { throw new ArgumentNullException(nameof(from)); }
        if (to == null) { throw new ArgumentNullException(nameof(to)); }
        StrokePairingOptions o = options ?? new StrokePairingOptions();
        o.Validate();
        float radius = o.SearchRadius;
        BrushStrokeRecord[] a = from.RecordArray, b = to.RecordArray;
        var grid = new Dictionary<(long, long), List<int>>();
        for (int j = 0; j < b.Length; j++)
        {
            (long, long) key = Cell(b[j].Center.X, b[j].Center.Y, radius);
            if (!grid.TryGetValue(key, out List<int> list))
            {
                list = new List<int>();
                grid.Add(key, list);
            }
            list.Add(j);
        }
        var toLab = new float[b.Length][];
        for (int j = 0; j < b.Length; j++) { toLab[j] = Lab(b[j].Color); }
        var taken = new bool[b.Length];
        var partner = new int[a.Length];
        Array.Fill(partner, -1);
        //The order the first set's strokes choose in: a seeded shuffle (Fisher-Yates)
        var order = new int[a.Length];
        for (int i = 0; i < order.Length; i++) { order[i] = i; }
        var random = new DrawingRandom(o.Seed);
        for (int i = order.Length - 1; i >= 1; i--)
        {
            int k = (int)(random.NextUInt64() % (ulong)(i + 1));
            (order[i], order[k]) = (order[k], order[i]);
        }
        foreach (int i in order)
        {
            BrushStrokeRecord r = a[i];
            float[] aLab = Lab(r.Color);
            (long cx, long cy) = Cell(r.Center.X, r.Center.Y, radius);
            bool found = false;
            float bestCost = 0f;
            int bestIndex = 0;
            for (long dy = -1; dy <= 1; dy++)
            {
                for (long dx = -1; dx <= 1; dx++)
                {
                    if (!grid.TryGetValue((cx + dx, cy + dy), out List<int> list)) { continue; }
                    //Partners taken already leave the list as it is read
                    list.RemoveAll(j => taken[j]);
                    foreach (int j in list)
                    {
                        BrushStrokeRecord s = b[j];
                        float ex = r.Center.X - s.Center.X, ey = r.Center.Y - s.Center.Y;
                        float d = MathF.Sqrt((ex * ex) + (ey * ey));
                        if (d > radius) { continue; }
                        float cost = (d / radius) + (o.ColorWeight * Distance(aLab, toLab[j]) / 0.25f);
                        if (!found || cost < bestCost || (cost == bestCost && j < bestIndex))
                        {
                            found = true;
                            bestCost = cost;
                            bestIndex = j;
                        }
                    }
                }
            }
            if (found)
            {
                taken[bestIndex] = true;
                partner[i] = bestIndex;
            }
        }
        var pairs = new List<StrokePair>(a.Length + b.Length);
        for (int i = 0; i < a.Length; i++) { pairs.Add(new StrokePair(i, partner[i] < 0 ? null : partner[i])); }
        for (int j = 0; j < b.Length; j++)
        {
            if (!taken[j]) { pairs.Add(new StrokePair(null, j)); }
        }
        return new BrushStrokeMorph(from, to, pairs.ToArray(), o.Seed);
    }

    /// <summary>The first set (fraction 0).</summary>
    public BrushStrokeSet From { get; }

    /// <summary>The second set (fraction 1).</summary>
    public BrushStrokeSet To { get; }

    /// <summary>
    /// The slots: every stroke of the first set in its order (with its partner, or <c>null</c>), then
    /// the strokes of the second set left without a partner, in their order. Every stroke of either
    /// set is in exactly one slot.
    /// </summary>
    public IReadOnlyList<StrokePair> Pairs => _pairs;

    /// <summary>The number of slots (the strokes the transition draws).</summary>
    public int Count => _pairs.Length;

    /// <summary>True when both sets are empty.</summary>
    public bool IsEmpty => _pairs.Length == 0;

    /// <summary>How many slots hold a stroke of each set.</summary>
    public int PairedCount
    {
        get
        {
            int n = 0;
            foreach (StrokePair p in _pairs)
            {
                if (p.Kind == StrokePairKind.Paired) { n++; }
            }
            return n;
        }
    }

    /// <summary>The pairing's seed (also what a spread's arrival order is prepared with).</summary>
    public long Seed { get; }

    /// <summary>
    /// The stroke a slot draws at a fraction of ITS OWN (0..1), computed on the CPU (the drawing
    /// computes the same within float rounding, without rounding the colour to bytes), and how much
    /// of it is painted relative to its record's own progress: 1 for a pair; <c>1 - fraction</c> for a
    /// stroke painting itself off, <c>fraction</c> for one painting itself on. At 0 a pair is exactly
    /// its first stroke, at 1 exactly its second; between, centre, length, width, profile, load, the
    /// anchor blend, start and end interpolate linearly, the angle turns the shorter way (bend flipped
    /// when that uses the stroke's symmetry), the colour mixes in Oklab (alpha linearly, rounded to
    /// bytes), and tip, seed and anchors are the first stroke's below halfway and the second's from
    /// then on. A NaN fraction counts as 0.
    /// </summary>
    /// <param name="slot">The slot, 0 to <see cref="Count"/> - 1.</param>
    /// <param name="fraction">The slot's own fraction.</param>
    /// <param name="painted">The share of the record's own progress that is painted.</param>
    /// <returns>The record.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="slot"/> is not a slot.</exception>
    public BrushStrokeRecord RecordAt(int slot, float fraction, out float painted)
    {
        if (slot < 0 || slot >= _pairs.Length) { throw new ArgumentOutOfRangeException(nameof(slot)); }
        StrokePair p = _pairs[slot];
        GetEnds(p, out BrushStrokeRecord a, out BrushStrokeRecord b);
        BrushStrokeRecord record = MorphRecord(a, b, p.Kind, fraction, out painted, out _);
        return record;
    }

    //The two records of a slot (a stroke without a partner stands for both)
    internal void GetEnds(StrokePair p, out BrushStrokeRecord a, out BrushStrokeRecord b)
    {
        a = p.From.HasValue ? From.RecordArray[p.From.Value] : To.RecordArray[p.To.Value];
        b = p.To.HasValue ? To.RecordArray[p.To.Value] : a;
    }

    //The own weights of a slot's two records (a stroke without a partner stands for both)
    internal void GetOwnWeights(StrokePair p, out float a, out float b)
    {
        a = p.From.HasValue ? BrushStrokeSet.OwnWeightOf(From.OwnWeightBits(p.From.Value)) : BrushStrokeSet.OwnWeightOf(To.OwnWeightBits(p.To.Value));
        b = p.To.HasValue ? BrushStrokeSet.OwnWeightOf(To.OwnWeightBits(p.To.Value)) : a;
    }

    internal StrokePair PairAt(int slot) => _pairs[slot];

    //The slots in the order a variant draws them: 0 = the first painting's order (its strokes, then
    //  those that arrive, in the second's order); 1 = the second's (its strokes, then those that
    //  leave, in the first's order)
    internal int[] VariantOrder(int variant)
    {
        var order = new List<int>(_pairs.Length);
        if (variant == 0)
        {
            for (int k = 0; k < _pairs.Length; k++) { order.Add(k); }
            return order.ToArray();
        }
        var byTo = new int[To.Count];
        Array.Fill(byTo, -1);
        for (int k = 0; k < _pairs.Length; k++)
        {
            if (_pairs[k].To.HasValue) { byTo[_pairs[k].To.Value] = k; }
        }
        foreach (int k in byTo)
        {
            if (k >= 0) { order.Add(k); }
        }
        for (int k = 0; k < _pairs.Length; k++)
        {
            if (_pairs[k].Kind == StrokePairKind.Leaves) { order.Add(k); }
        }
        return order.ToArray();
    }

    //A pair's own fraction under a spread: clamp((fraction - spread x delay) / (1 - spread), 0, 1)
    //  (the shader's formula, the divisor held at 1e-6 or more)
    internal static float PairFraction(float fraction, float spread, float delay)
        => Math.Clamp((fraction - (spread * delay)) / MathF.Max(1f - spread, 1e-6f), 0f, 1f);

    //A slot's own weight at its own fraction (the shader's own_w): a's at 0 or below (and NaN), b's at
    //  1 or above, linear between; a stroke leaving keeps a's, one arriving b's
    internal static float PairOwnWeight(float a, float b, StrokePairKind kind, float f)
    {
        if (Single.IsNaN(f)) { f = 0f; }
        switch (kind)
        {
            case StrokePairKind.Leaves: return a;
            case StrokePairKind.Arrives: return b;
        }
        if (f <= 0f) { return a; }
        if (f >= 1f) { return b; }
        return (a * (1f - f)) + (b * f);
    }

    //The angle difference from a to b in degrees wrapped into (-180, 180], and whether the shorter
    //  turn uses the stroke's 180-degree symmetry (more than 90 apart: the other way, bend negated)
    internal static float ShorterTurn(float a, float b, out bool flipped)
    {
        float d = (b - a) % 360f;
        if (d > 180f) { d -= 360f; }
        else if (d <= -180f) { d += 360f; }
        flipped = MathF.Abs(d) > 90f;
        return flipped ? d - MathF.CopySign(180f, d) : d;
    }

    //The shader's form in radians (strokes.wgsl shorter_turn): wrapped with floor into -pi..pi
    internal static float ShorterTurnRadians(float a, float b, out bool flipped)
    {
        const float Tau = 6.2831853f, Pi = 3.14159265f;
        float d = b - a;
        d -= Tau * MathF.Floor((d + Pi) / Tau);
        flipped = MathF.Abs(d) > 0.5f * Pi;
        return flipped ? d - (MathF.Sign(d) * Pi) : d;
    }

    //A slot at its own fraction (the CPU mirror of strokes.wgsl morph_record, the colour rounded to
    //  bytes): at 0 (or below) exactly a, at 1 (or above) exactly b; a stroke leaving or arriving
    //  keeps its record and paints off or on
    internal static BrushStrokeRecord MorphRecord(BrushStrokeRecord a, BrushStrokeRecord b, StrokePairKind kind, float f, out float painted,
        out bool reversed)
    {
        if (Single.IsNaN(f)) { f = 0f; }
        reversed = false;
        painted = 1f;
        switch (kind)
        {
            case StrokePairKind.Leaves:
                painted = 1f - Math.Clamp(f, 0f, 1f);
                return a;
            case StrokePairKind.Arrives:
                painted = Math.Clamp(f, 0f, 1f);
                return b;
        }
        if (f <= 0f) { return a; }
        if (f >= 1f) { return b; }
        float turn = ShorterTurn(a.Angle, b.Angle, out bool flipped);
        float[] la = Lab(a.Color), lb = Lab(b.Color);
        float[] rgb = ColorMix.OklabToSrgb(new[] { Mix(la[0], lb[0], f), Mix(la[1], lb[1], f), Mix(la[2], lb[2], f) });
        Rgba32 ca = a.Color.ToRgba32(), cb = b.Color.ToRgba32();
        byte alpha = (byte)Math.Clamp(MathF.Round(Mix(ca.A, cb.A, f), MidpointRounding.AwayFromZero), 0f, 255f);
        bool late = f >= 0.5f;
        BrushStrokeRecord side = late ? b : a;
        var record = new BrushStrokeRecord(new PointF(Mix(a.Center.X, b.Center.X, f), Mix(a.Center.Y, b.Center.Y, f)),
            Mix(a.Length, b.Length, f), Mix(a.Width, b.Width, f), a.Angle + (turn * f),
            Color.FromRgba(Byte(rgb[0]), Byte(rgb[1]), Byte(rgb[2]), alpha))
        {
            Bend = Mix(a.Bend, flipped ? -b.Bend : b.Bend, f),
            Profile = Mix(a.Profile, b.Profile, f),
            Load = Mix(a.Load, b.Load, f),
            Tip = side.Tip,
            FirstAnchor = side.FirstAnchor,
            SecondAnchor = side.SecondAnchor,
            AnchorBlend = Mix(a.AnchorBlend, b.AnchorBlend, f),
            StartTime = Mix(a.StartTime, b.StartTime, f),
            EndTime = Mix(a.EndTime, b.EndTime, f),
            Seed = side.Seed,
        };
        reversed = flipped && late;
        return record;
    }

    //An encoded channel of an Oklab mix, through linear light clamped to 0..1, as a byte
    private static byte Byte(float encoded)
    {
        float linear = Math.Clamp(ColorMix.SrgbToLinear(encoded), 0f, 1f);
        return (byte)Math.Clamp(MathF.Round(ColorMix.LinearToSrgb(linear) * 255f, MidpointRounding.AwayFromZero), 0f, 255f);
    }

    private static float Mix(float x, float y, float f) => (x * (1f - f)) + (y * f);

    //A colour in Oklab (the crate's own single-precision conversion)
    internal static float[] Lab(Color c)
    {
        Rgba32 p = c.ToRgba32();
        return ColorMix.SrgbToOklab(new[] { p.R / 255f, p.G / 255f, p.B / 255f });
    }

    private static float Distance(float[] a, float[] b)
    {
        float x = a[0] - b[0], y = a[1] - b[1], z = a[2] - b[2];
        return MathF.Sqrt((x * x) + (y * y) + (z * z));
    }

    private static (long, long) Cell(float x, float y, float radius) => ((long)MathF.Floor(x / radius), (long)MathF.Floor(y / radius));
}
