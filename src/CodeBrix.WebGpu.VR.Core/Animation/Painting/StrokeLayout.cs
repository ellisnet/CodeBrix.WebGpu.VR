using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Formations;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Strokes;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// Where the strokes of a painting go: an area filled band by band (broad strokes everywhere,
/// smaller ones where a detail map asks for them), each stroke posed by a direction field and
/// coloured by a function (<see cref="Fill"/>), and the area an element covers in its own
/// coordinates (<see cref="ElementArea"/>). Planning-time work, deterministic: the same inputs and
/// seed give the same records.
/// </summary>
public static class StrokeLayout
{

    private static bool Positive(float v) => Single.IsFinite(v) && v > 0f;

    /// <summary>
    /// Strokes filling an area, band by band. Each band is <see cref="FormationTargets.Fill(FormationArea, FormationTargetOptions)"/>
    /// over the area (the band's spacing, the options' jitter, no edge clearance, the default random
    /// order, a seed drawn for the band from <c>DrawingRandom.ForKey(seed, band)</c>), keeping the
    /// places where the detail map (read with <see cref="DetailMap.Sample"/>; 0 without one) is at
    /// least the band's <see cref="StrokeSize.MinDetail"/>. Each place gets a pose from the field
    /// (<see cref="DirectionField.StrokePose"/> at the band's length, the angle jittered by a normal
    /// draw), the band's size (varied), the colour <paramref name="colorAt"/> gives at the place (a
    /// picture's colour, a function), and a seed of its own; the times are left
    /// <see cref="BrushStrokeRecord.Always"/> (a <see cref="PaintingTimeline"/> gives them).
    /// </summary>
    /// <param name="area">The area to fill.</param>
    /// <param name="field">The directions.</param>
    /// <param name="detail">A detail map (0..1, see <see cref="DetailValues"/>); or <c>null</c> for none.</param>
    /// <param name="detailDestination">Where the detail map lies, calibrated units (ignored without one).</param>
    /// <param name="colorAt">Each stroke's colour at its centre (x, y).</param>
    /// <param name="options">The bands, jitters and seed.</param>
    /// <returns>The records band by band, in each band's fill order.</returns>
    /// <exception cref="ArgumentNullException">Thrown when the area, field, colour function or options is null.</exception>
    /// <exception cref="ArgumentException">Thrown when an option is unusable (the message says which).</exception>
    public static IReadOnlyList<IReadOnlyList<BrushStrokeRecord>> Fill(FormationArea area, DirectionField field, DetailValues detail,
        RectangleF detailDestination, Func<float, float, Color> colorAt, StrokeLayoutOptions options)
    {
        if (area == null) { throw new ArgumentNullException(nameof(area)); }
        if (field == null) { throw new ArgumentNullException(nameof(field)); }
        if (colorAt == null) { throw new ArgumentNullException(nameof(colorAt)); }
        if (options == null) { throw new ArgumentNullException(nameof(options)); }
        IList<StrokeSize> sizes = options.Sizes;
        if (sizes == null || sizes.Count == 0)
        {
            throw new ArgumentException("Give the layout at least one stroke size (StrokeLayoutOptions.Sizes).", nameof(options));
        }
        if (!Single.IsFinite(options.Jitter) || options.Jitter < 0f) { throw new ArgumentException("The jitter must be a finite fraction, 0 or more.", nameof(options)); }
        if (!Single.IsFinite(options.AngleJitter) || options.AngleJitter < 0f)
        {
            throw new ArgumentException("The angle jitter must be a finite number of degrees, 0 or more.", nameof(options));
        }
        for (int i = 0; i < sizes.Count; i++)
        {
            StrokeSize size = sizes[i] ?? throw new ArgumentException($"Stroke size {i} is null.", nameof(options));
            if (!Positive(size.Length) || !Positive(size.Width) || !Positive(size.Spacing))
            {
                throw new ArgumentException($"Stroke size {i}: the length, width and spacing must be positive, finite distances.", nameof(options));
            }
            if (Single.IsNaN(size.MinDetail)) { throw new ArgumentException($"Stroke size {i}: the least detail must be a number.", nameof(options)); }
            if (!(size.Variation >= 0f && size.Variation < 1f))
            {
                throw new ArgumentException($"Stroke size {i}: the variation must be 0 or more and below 1.", nameof(options));
            }
        }
        var bands = new IReadOnlyList<BrushStrokeRecord>[sizes.Count];
        for (int band = 0; band < sizes.Count; band++)
        {
            StrokeSize size = sizes[band];
            DrawingRandom random = DrawingRandom.ForKey(options.Seed, band);
            long targetSeed = unchecked((long)random.NextUInt64());
            List<FormationTarget> targets = FormationTargets.Fill(area, new FormationTargetOptions
            {
                Spacing = size.Spacing,
                Jitter = options.Jitter,
                EdgeClearance = 0f,
                Seed = targetSeed,
            });
            var records = new List<BrushStrokeRecord>();
            foreach (FormationTarget target in targets)
            {
                float x = target.Position.X, y = target.Position.Y;
                float level = detail == null ? 0f : DetailMap.Sample(detail, detailDestination, x, y);
                if (size.MinDetail > 0f && !(level >= size.MinDetail)) { continue; }
                float scale = 1f + (float)(size.Variation * random.Uniform(-1.0, 1.0));
                float length = size.Length * scale;
                (float angle, float bend) = field.StrokePose(target.Position, length);
                angle += (float)random.Normal(0.0, options.AngleJitter);
                uint seed = (uint)(random.NextUInt64() >> 32);
                records.Add(new BrushStrokeRecord(new PointF(x, y), length, size.Width * scale, angle, colorAt(x, y))
                {
                    Bend = bend,
                    Seed = seed,
                });
            }
            bands[band] = records.ToArray();
        }
        return bands;
    }

    /// <summary>
    /// The area an element covers at a time, in the element's OWN coordinates (its coverage areas at
    /// tolerance 0.25, without its own transform; an animated shape's shape made for
    /// <paramref name="seconds"/> by its factory, the session itself not changed - animated shapes
    /// inside a group keep their current state): fill it with <see cref="Fill"/> and anchor the
    /// strokes to the element (<see cref="StrokeAnchor.FollowElement"/>) so they travel with it.
    /// Several coverage areas are united.
    /// </summary>
    /// <param name="session">The session the element belongs to.</param>
    /// <param name="element">The element.</param>
    /// <param name="seconds">The time.</param>
    /// <returns>The area.</returns>
    /// <exception cref="ArgumentNullException">Thrown when an argument is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the session does not hold the element, or it covers nothing at the time.</exception>
    public static FormationArea ElementArea(DrawingSession session, DrawingElement element, double seconds)
    {
        if (session == null) { throw new ArgumentNullException(nameof(session)); }
        if (element == null) { throw new ArgumentNullException(nameof(element)); }
        if (!Holds(session, element))
        {
            throw new ArgumentException("The session has no such element: pass an element of this session.", nameof(element));
        }
        const float Tolerance = 0.25f;
        IReadOnlyList<PathGeometry> areas;
        switch (element)
        {
            case AnimatedShape animated when Double.IsFinite(seconds):
            {
                DrawingShape shape = animated.Factory(seconds);
                areas = shape == null ? null : DrawingGroup.TransformedAreas(shape, Tolerance);
                break;
            }
            case DrawingShape shape:
                areas = shape.GetCoverageAreas(Tolerance);
                break;
            case Stroke stroke:
                PathGeometry line = DrawingGroup.StrokeArea(stroke, Tolerance);
                areas = line == null ? null : new[] { line };
                break;
            default:
                areas = null;
                break;
        }
        var nonEmpty = new List<PathGeometry>();
        if (areas != null)
        {
            foreach (PathGeometry area in areas)
            {
                if (area != null && !area.IsEmpty) { nonEmpty.Add(area); }
            }
        }
        if (nonEmpty.Count == 0) { throw new ArgumentException($"The element covers nothing at {seconds} s: there is no area to fill.", nameof(element)); }
        PathGeometry geometry = nonEmpty.Count == 1 ? nonEmpty[0] : PathGeometry.CombineAll(nonEmpty, PathBooleanOperation.Union);
        return FormationArea.FromGeometry(geometry);
    }

    private static bool Holds(DrawingSession session, DrawingElement element)
    {
        foreach (DrawingLayer layer in session.Layers)
        {
            foreach (DrawingElement e in layer.GetElements())
            {
                if (Contains(e, element)) { return true; }
            }
        }
        return false;
    }

    private static bool Contains(DrawingElement candidate, DrawingElement element)
    {
        if (ReferenceEquals(candidate, element)) { return true; }
        if (candidate is DrawingGroup group)
        {
            foreach (DrawingElement child in group.GetChildren())
            {
                if (Contains(child, element)) { return true; }
            }
        }
        return false;
    }
}
