using System;
using System.Collections.Generic;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>
/// Brushstrokes in PAINTING ORDER (later over earlier), checked once - the data a painting of tens
/// of thousands of strokes is planned in and drawn from (<see cref="Shapes.BrushStrokesShape"/>). A
/// set is IMMUTABLE: a change - one stroke edited, a new keyframe painting - is a new set. Two sets
/// made separately are never equal, even with equal records (a set is compared by identity).
/// </summary>
public sealed class BrushStrokeSet
{
    private readonly BrushStrokeRecord[] _records;
    private readonly RectangleF[] _anchorBounds;
    //Per record, the earliest start of it and every record after it (non-decreasing): how many
    //  records must be drawn at a time is a binary search
    private readonly float[] _suffixStart;
    //Per record, the latest end of it and every record before it (non-decreasing): how many records
    //  from the first are whole at a time
    private readonly float[] _prefixEnd;
    //Per record, its own weight as 8 bits (255 = 1); null = every stroke 255
    private readonly byte[] _ownWeights;

    /// <summary>
    /// A set of records in painting order. Every record is checked. An empty set is allowed (it draws
    /// nothing).
    /// </summary>
    /// <param name="records">The records, in painting order. Copied.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="records"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown with a message that names the unusable record and why: a geometry value that is not finite or not positive, a start or end that is not finite or an end before its start, a load or anchor blend outside 0..1.</exception>
    public BrushStrokeSet(IEnumerable<BrushStrokeRecord> records)
        : this(Copy(records), null)
    {
    }

    private BrushStrokeSet(BrushStrokeRecord[] records, byte[] ownWeights)
    {
        _records = records;
        _ownWeights = ownWeights;
        float left = Single.PositiveInfinity, top = Single.PositiveInfinity, right = Single.NegativeInfinity, bottom = Single.NegativeInfinity;
        bool any = false;
        var anchors = new List<(float L, float T, float R, float B, bool Used)>();
        float firstStart = Single.PositiveInfinity;
        float reach = 0f;
        for (int i = 0; i < records.Length; i++)
        {
            BrushStrokeRecord r = records[i];
            string problem = r.Validate();
            if (problem != null) { throw new ArgumentException($"Brushstroke record {i} is unusable: {problem}", nameof(records)); }
            RectangleF b = r.GetBounds();
            left = MathF.Min(left, b.X);
            top = MathF.Min(top, b.Y);
            right = MathF.Max(right, b.Right);
            bottom = MathF.Max(bottom, b.Bottom);
            any = true;
            //A stroke between two anchors moves with both, so it counts in both anchors' boxes
            if (r.AnchorBlend < 1f) { Grow(anchors, r.FirstAnchor, b); }
            if (r.AnchorBlend > 0f) { Grow(anchors, r.SecondAnchor, b); }
            firstStart = MathF.Min(firstStart, r.StartTime);
            float bow = MathF.Abs(r.Bend * r.Length);
            float halfLength = r.Length / 2f, across = bow + (r.Width / 2f);
            reach = MathF.Max(reach, MathF.Sqrt((halfLength * halfLength) + (across * across)));
        }
        Bounds = any ? new RectangleF(left, top, right - left, bottom - top) : default;
        _anchorBounds = new RectangleF[anchors.Count];
        for (int i = 0; i < anchors.Count; i++)
        {
            var a = anchors[i];
            _anchorBounds[i] = a.Used ? new RectangleF(a.L, a.T, a.R - a.L, a.B - a.T) : default;
        }
        FirstStartTime = firstStart;
        Reach = reach;
        _suffixStart = new float[records.Length];
        float earliest = Single.PositiveInfinity;
        for (int i = records.Length - 1; i >= 0; i--)
        {
            earliest = MathF.Min(earliest, records[i].StartTime);
            _suffixStart[i] = earliest;
        }
        _prefixEnd = new float[records.Length];
        float latest = Single.NegativeInfinity;
        for (int i = 0; i < records.Length; i++)
        {
            latest = MathF.Max(latest, records[i].EndTime);
            _prefixEnd[i] = latest;
        }
        LastEndTime = records.Length == 0 ? Single.NegativeInfinity : latest;
    }

    private static BrushStrokeRecord[] Copy(IEnumerable<BrushStrokeRecord> records)
    {
        if (records == null) { throw new ArgumentNullException(nameof(records)); }
        return new List<BrushStrokeRecord>(records).ToArray();
    }

    private static void Grow(List<(float L, float T, float R, float B, bool Used)> anchors, ushort anchor, RectangleF b)
    {
        while (anchors.Count <= anchor) { anchors.Add((0f, 0f, 0f, 0f, false)); }
        var a = anchors[anchor];
        anchors[anchor] = a.Used
            ? (MathF.Min(a.L, b.X), MathF.Min(a.T, b.Y), MathF.Max(a.R, b.Right), MathF.Max(a.B, b.Bottom), true)
            : (b.X, b.Y, b.Right, b.Bottom, true);
    }

    //A process-wide identity: the handle by which the contents cross to the native library once (CBDS RSRC)
    internal long Id { get; } = System.Threading.Interlocked.Increment(ref s_lastId);

    private static long s_lastId;

    /// <summary>The records, in painting order.</summary>
    public IReadOnlyList<BrushStrokeRecord> Records => _records;

    /// <summary>The number of strokes.</summary>
    public int Count => _records.Length;

    /// <summary>True when the set has no strokes.</summary>
    public bool IsEmpty => _records.Length == 0;

    /// <summary>The box of every whole stroke (bend included; see <see cref="BrushStrokeRecord.GetBounds"/>), set coordinates - before any anchor moves the strokes. Empty for an empty set.</summary>
    public RectangleF Bounds { get; }

    /// <summary>
    /// Per anchor index, the box of the whole strokes that follow that anchor (a stroke between two
    /// anchors counts in both; one with blend 0 only in its first, with blend 1 only in its second),
    /// set coordinates before the anchor's transform. The list runs to the highest anchor index any
    /// stroke uses; an index no stroke uses has an empty box (0 x 0) - skip it.
    /// </summary>
    public IReadOnlyList<RectangleF> AnchorBounds => _anchorBounds;

    /// <summary>The earliest start of any stroke (session seconds; <see cref="BrushStrokeRecord.Always"/> when a stroke is always whole; infinity for an empty set): before it the set shows nothing.</summary>
    public float FirstStartTime { get; }

    /// <summary>True when the set was given own weights (<see cref="WithOwnWeights"/>).</summary>
    public bool HasOwnWeights => _ownWeights != null;

    //The largest distance from a stroke's centre to any point of it, set units
    internal float Reach { get; }

    //The latest end of any stroke (negative infinity for an empty set): from it on every stroke is whole
    internal float LastEndTime { get; }

    /// <summary>How many strokes have started at a time (<c>start &lt;= time</c>).</summary>
    /// <param name="seconds">The time.</param>
    /// <returns>The count.</returns>
    public int StartedCountAt(double seconds)
    {
        int n = 0;
        foreach (BrushStrokeRecord r in _records)
        {
            if (r.HasStarted(seconds)) { n++; }
        }
        return n;
    }

    /// <summary>
    /// The same strokes with a weight of its OWN COLOUR per stroke, in the set's order (0..1, one per
    /// record; 1 for every stroke of a set made by the constructor). It counts only where the colours
    /// are PICKED (<see cref="StrokePickup"/>): a stroke's colour is mixed towards its record's own by
    /// the pickup's <see cref="StrokePickup.OwnWeight"/> TIMES its weight here - 1 gives the pickup's
    /// value, 0 the picked colour alone. Kept in 8 bits (steps of 1/255; 0 and 1 exact). The result is
    /// a NEW set; this one is unchanged.
    /// </summary>
    /// <param name="weights">One weight per stroke, 0..1.</param>
    /// <returns>The new set.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="weights"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the weight count is not the stroke count, or a weight is outside 0..1 (the message says which).</exception>
    public BrushStrokeSet WithOwnWeights(IReadOnlyList<float> weights)
    {
        if (weights == null) { throw new ArgumentNullException(nameof(weights)); }
        if (weights.Count != _records.Length)
        {
            throw new ArgumentException($"A stroke set's own weights are one per stroke, in the set's order: the set has {_records.Length} strokes and {weights.Count} weights were given.", nameof(weights));
        }
        var bytes = new byte[weights.Count];
        for (int i = 0; i < bytes.Length; i++)
        {
            float w = weights[i];
            if (!(w >= 0f && w <= 1f))
            {
                throw new ArgumentException($"Own weight {i} of a stroke set must be a fraction, 0..1 (1 = the pickup's own weight in full, 0 = the picked colour alone); it is {w}.", nameof(weights));
            }
            bytes[i] = (byte)MathF.Round(w * 255f, MidpointRounding.AwayFromZero);
        }
        return new BrushStrokeSet(_records, bytes);
    }

    /// <summary>A stroke's own weight as the rasteriser uses it (see <see cref="WithOwnWeights"/>): 1 for every stroke of a set without weights.</summary>
    /// <param name="index">The stroke's index.</param>
    /// <returns>The weight, 0..1.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="index"/> is not a stroke's index.</exception>
    public float OwnWeight(int index)
    {
        if (index < 0 || index >= _records.Length) { throw new ArgumentOutOfRangeException(nameof(index)); }
        return OwnWeightOf(OwnWeightBits(index));
    }

    //A stroke's own weight in 8 bits (255 = 1; 255 for a set without weights)
    internal byte OwnWeightBits(int index) => _ownWeights == null ? (byte)255 : _ownWeights[index];

    //An 8-bit own weight as a fraction, as the stroke shader computes it: 255 is exactly 1, 0 exactly 0
    internal static float OwnWeightOf(byte bits) => bits == 255 ? 1f : bits / 255f;

    //How many records, from the first, must be drawn at a time: past the last record that has
    //  started (start <= time) nothing shows (a binary search)
    internal int DrawnCount(double seconds)
    {
        int lo = 0, hi = _suffixStart.Length;
        while (lo < hi)
        {
            int mid = (lo + hi) >> 1;
            if (_suffixStart[mid] <= seconds) { lo = mid + 1; }
            else { hi = mid; }
        }
        return lo;
    }

    //How many records, from the first, are WHOLE at a time (end <= time, the shader's rule for a
    //  stroke painted to 1); NaN gives 0
    internal int WholeCount(float time)
    {
        int lo = 0, hi = _prefixEnd.Length;
        while (lo < hi)
        {
            int mid = (lo + hi) >> 1;
            if (_prefixEnd[mid] <= time) { lo = mid + 1; }
            else { hi = mid; }
        }
        return lo;
    }

    //The records as stored (no copy)
    internal BrushStrokeRecord[] RecordArray => _records;

    /// <summary>
    /// Releases at once the copy of the stroke records the native library holds (uploaded once, the first time a drawing or a render
    /// named it; drawings already made keep their own). The object stays usable: naming it again uploads it again.
    /// (The contract mirrors a type that is not disposable, so this is an explicit member; without it the copy is
    /// released when the object is collected.)
    /// </summary>
    public void ReleaseNativeResources() => Native.DrawingNative.Current.Release(this);
}
