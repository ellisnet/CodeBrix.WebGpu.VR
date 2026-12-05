using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Formations;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Strokes;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// A painting painted as the viewer watches: stages, each giving its strokes their start and end,
/// merged into ONE <see cref="BrushStrokeSet"/> in painting order (<see cref="Schedule"/>). The frame
/// at a time is then simply every stroke at its progress at that time - so pausing, seeking back and
/// drawing frames in any order need nothing more. Planning-time work, deterministic.
/// </summary>
public sealed class PaintingTimeline
{
    private readonly List<PaintingStage> _stages = new List<PaintingStage>();

    /// <summary>The stages, in the order added.</summary>
    public IReadOnlyList<PaintingStage> Stages => _stages;

    /// <summary>Adds a stage.</summary>
    /// <param name="stage">The stage.</param>
    /// <returns>This timeline.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="stage"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown with a message that says what is wrong: an empty or repeated name, times that are not finite or out of order, stroke durations out of range, an unusable profile.</exception>
    public PaintingTimeline AddStage(PaintingStage stage)
    {
        if (stage == null) { throw new ArgumentNullException(nameof(stage)); }
        string name = (stage.Name ?? String.Empty).Trim();
        if (name.Length == 0) { throw new ArgumentException("A painting stage needs a name (it names the stage's cue).", nameof(stage)); }
        foreach (PaintingStage s in _stages)
        {
            if (String.Equals(s.Name.Trim(), name, StringComparison.Ordinal))
            {
                throw new ArgumentException($"A painting stage named '{name}' already exists: give each stage its own name.", nameof(stage));
            }
        }
        if (!Double.IsFinite(stage.FirstTime) || !Double.IsFinite(stage.LastTime) || stage.LastTime < stage.FirstTime)
        {
            throw new ArgumentException($"Stage '{name}': the first and last times must be finite, the last not before the first.", nameof(stage));
        }
        double low = stage.MinStrokeDuration, high = stage.MaxStrokeDuration;
        if (!(low >= 0) || !Double.IsFinite(high) || high < low)
        {
            throw new ArgumentException($"Stage '{name}': the stroke durations must be finite, 0 or more, the shortest not above the longest.", nameof(stage));
        }
        try
        {
            _ = new ArrivalSchedule(stage.FirstTime, stage.LastTime, stage.Profile);
        }
        catch (ArgumentException e)
        {
            throw new ArgumentException($"Stage '{name}': {e.Message}", nameof(stage), e);
        }
        _stages.Add(stage);
        return this;
    }

    /// <summary>
    /// Gives every stroke of every stage its start and end, and returns them as one set: each stage's
    /// strokes ranked by its order (ties: the records' order), the starts spaced by the stage's
    /// <see cref="ArrivalSchedule"/> (rank r starts at the schedule's r-th time), each duration drawn
    /// uniformly between the stage's two stroke durations by <c>DrawingRandom.ForKey(seed, stage index)</c>
    /// in rank order; then ALL strokes sorted by start (ties: stage, then rank) so later paint lies
    /// over earlier. <paramref name="strokes"/>[i] are stage i's records (for example the bands of
    /// <see cref="StrokeLayout.Fill"/>); their other values are kept. Strokes whose key is NaN or
    /// infinite are dropped. A positional order is prepared for each schedule.
    /// </summary>
    /// <param name="strokes">One list of records per stage.</param>
    /// <param name="seed">The seed of the durations (and of positional orders).</param>
    /// <returns>The scheduled set.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="strokes"/> or one of its lists is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the list count is not the stage count, or a record is unusable (the message names it).</exception>
    public BrushStrokeSet Schedule(IReadOnlyList<IReadOnlyList<BrushStrokeRecord>> strokes, long seed)
    {
        if (strokes == null) { throw new ArgumentNullException(nameof(strokes)); }
        if (strokes.Count != _stages.Count)
        {
            throw new ArgumentException($"Give one list of strokes per stage: the timeline has {_stages.Count} stages and {strokes.Count} lists were given.", nameof(strokes));
        }
        var all = new List<(double Start, int Stage, int Rank, BrushStrokeRecord Record)>();
        for (int stageIndex = 0; stageIndex < _stages.Count; stageIndex++)
        {
            PaintingStage stage = _stages[stageIndex];
            IReadOnlyList<BrushStrokeRecord> records = strokes[stageIndex] ?? throw new ArgumentNullException(nameof(strokes), $"The strokes of stage {stageIndex} are null.");
            float[] keys = StageKeys(stage.Order, records, seed);
            var ranked = new List<(float Key, int Index)>();
            for (int i = 0; i < keys.Length; i++)
            {
                if (Single.IsFinite(keys[i])) { ranked.Add((keys[i], i)); }
            }
            ranked.Sort((a, b) => a.Key != b.Key ? a.Key.CompareTo(b.Key) : a.Index.CompareTo(b.Index));
            double[] times = new ArrivalSchedule(stage.FirstTime, stage.LastTime, stage.Profile).GetTimes(ranked.Count);
            DrawingRandom random = DrawingRandom.ForKey(seed, stageIndex);
            for (int rank = 0; rank < ranked.Count; rank++)
            {
                double start = times[rank];
                double duration = random.Uniform(stage.MinStrokeDuration, stage.MaxStrokeDuration);
                BrushStrokeRecord record = records[ranked[rank].Index];
                record.StartTime = (float)start;
                record.EndTime = (float)(start + duration);
                all.Add((start, stageIndex, rank, record));
            }
        }
        all.Sort((a, b) =>
        {
            int c = a.Start.CompareTo(b.Start);
            if (c != 0) { return c; }
            c = a.Stage.CompareTo(b.Stage);
            return c != 0 ? c : a.Rank.CompareTo(b.Rank);
        });
        var result = new BrushStrokeRecord[all.Count];
        for (int i = 0; i < result.Length; i++) { result[i] = all[i].Record; }
        return new BrushStrokeSet(result);
    }

    /// <summary>
    /// One cue per stage on an animation timeline, named as the stage, from its first start to its
    /// last start plus the longest stroke duration (when every stroke of the stage has surely ended),
    /// linear - for a scrub bar's stage marks and named points. Nothing is added when a name is
    /// already on the timeline.
    /// </summary>
    /// <param name="timeline">The animation timeline.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="timeline"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the timeline already has a cue of a stage's name (the message names it).</exception>
    public void AddCues(AnimationTimeline timeline)
    {
        if (timeline == null) { throw new ArgumentNullException(nameof(timeline)); }
        foreach (PaintingStage stage in _stages)
        {
            string name = stage.Name.Trim();
            foreach (TimelineCue cue in timeline.Cues)
            {
                if (String.Equals(cue.Name, name, StringComparison.Ordinal))
                {
                    throw new ArgumentException($"The timeline already has a cue named '{name}': rename the stage or the cue.", nameof(timeline));
                }
            }
        }
        foreach (PaintingStage stage in _stages)
        {
            timeline.AddCue(stage.Name.Trim(), stage.FirstTime, stage.LastTime + stage.MaxStrokeDuration, EasingKind.Linear);
        }
    }

    //The key of each record by a stage's order (smaller first)
    private static float[] StageKeys(StrokeOrder order, IReadOnlyList<BrushStrokeRecord> records, long seed)
    {
        var keys = new float[records.Count];
        switch (order.Kind)
        {
            case StrokeOrderKind.DarkToLight:
                for (int i = 0; i < keys.Length; i++) { keys[i] = ColorRules.PigmentOklab(records[i].Color)[0]; }
                break;
            case StrokeOrderKind.LightToDark:
                for (int i = 0; i < keys.Length; i++) { keys[i] = -ColorRules.PigmentOklab(records[i].Color)[0]; }
                break;
            case StrokeOrderKind.Key:
                for (int i = 0; i < keys.Length; i++) { keys[i] = order.KeyFunction(records[i]); }
                break;
            case StrokeOrderKind.Positional:
            {
                if (keys.Length == 0) { break; }
                float left = Single.PositiveInfinity, top = Single.PositiveInfinity, right = Single.NegativeInfinity, bottom = Single.NegativeInfinity;
                foreach (BrushStrokeRecord r in records)
                {
                    left = MathF.Min(left, r.Center.X);
                    top = MathF.Min(top, r.Center.Y);
                    right = MathF.Max(right, r.Center.X);
                    bottom = MathF.Max(bottom, r.Center.Y);
                }
                //The box of the centres, grown by half a unit so a single stroke or a line of them
                //  still has an area
                var bounds = new RectangleF(left - 0.5f, top - 0.5f, (right - left) + 1f, (bottom - top) + 1f);
                FormationArea area;
                try
                {
                    area = FormationArea.FromGeometry(PathGeometry.Rectangle(bounds));
                }
                catch (ArgumentException)
                {
                    Array.Fill(keys, Single.NaN);
                    break;
                }
                order.ArrivalOrder.Prepare(area, seed);
                for (int i = 0; i < keys.Length; i++)
                {
                    PointF c = records[i].Center;
                    keys[i] = order.ArrivalOrder.GetKey(c.X, c.Y, area.DistanceToEdge(c.X, c.Y));
                }
                break;
            }
            default:
                for (int i = 0; i < keys.Length; i++) { keys[i] = i; }
                break;
        }
        return keys;
    }
}
