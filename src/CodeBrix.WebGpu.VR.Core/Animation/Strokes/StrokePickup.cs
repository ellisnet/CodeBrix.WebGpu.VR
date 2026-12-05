using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Painting;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>
/// How a stroke set's strokes PICK their colours from a picture instead of each record's own colour
/// (<see cref="Shapes.BrushStrokesShape.Pickup"/>).
/// <para>
/// THE PICKUP, per stroke, each time the shape is drawn: <see cref="Taps"/> points along the stroke's
/// centre line - as the stroke is drawn then (after its boil, flow and anchors), over its whole
/// length even while it is being painted on - are mapped through <see cref="Place"/> onto the
/// <see cref="Source"/> and sampled (bilinear, clamped to the source's edge), averaged in LINEAR light
/// weighted by their alpha, then passed through the <see cref="Rules"/> (palette, broken colour, in
/// Oklab) and mixed with the record's own colour by <see cref="OwnWeight"/> (times the stroke's own
/// weight, when its set has them) in Oklab. The stroke's alpha is the record's times the source's
/// mean alpha (mixed towards 1 by that same weight): strokes over an empty part of the source paint
/// nothing. This is the reference renderer's pickup arithmetic, in single precision; the same bits in
/// both packages.
/// </para>
/// <para>
/// LIMITS: the mean of a few point samples, NOT the exact area mean of
/// <c>DrawingOwnershipMap.GetMeanColors</c> (the exact route stays);
/// an HDR source's values are clamped to 0..1.
/// </para>
/// </summary>
public sealed class StrokePickup
{
    /// <summary>Picks from a source laid over a rectangle: 5 taps, no own colour, no rules.</summary>
    /// <param name="source">The picture.</param>
    /// <param name="place">Where the picture lies in the set's coordinates.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="source"/> is null.</exception>
    public StrokePickup(StrokeColorSource source, RectangleF place)
    {
        Source = source ?? throw new ArgumentNullException(nameof(source));
        Place = place;
    }

    /// <summary>The picture.</summary>
    public StrokeColorSource Source { get; set; }

    /// <summary>
    /// Where the picture lies in the set's coordinates (calibrated units of the shape): the picture's
    /// top-left corner at the rectangle's, stretched over it. A stroke outside it picks the colour at
    /// the picture's nearest edge.
    /// </summary>
    public RectangleF Place { get; set; }

    /// <summary>Samples along each stroke's centre line, averaged: 1 (the middle), 3 or 5 (from 40 % of the length before the middle to 40 % after it). 5 by default.</summary>
    public int Taps { get; set; } = 5;

    /// <summary>0 = the picked colour .. 1 = the record's own colour, mixed in Oklab. 0 by default. A set with own weights per stroke scales it stroke by stroke.</summary>
    public float OwnWeight { get; set; }

    /// <summary>A palette and broken colour applied to the picked colour (before the mix with the own colour); or <c>null</c> (the default) for none.</summary>
    public ColorRules Rules { get; set; }

    /// <summary>A copy (the rules copied too; the source is shared - it never changes).</summary>
    /// <returns>The copy.</returns>
    public StrokePickup Clone() => new StrokePickup(Source, Place) { Taps = Taps, OwnWeight = OwnWeight, Rules = Rules?.Clone() };

    //Checks the pickup; the message says what to change
    internal void Validate()
    {
        if (Source == null) { throw new ArgumentException("A stroke pickup needs a source picture."); }
        if (Taps != 1 && Taps != 3 && Taps != 5)
        {
            throw new ArgumentException($"A stroke pickup takes 1, 3 or 5 taps along each stroke ({Taps} were asked for).");
        }
        if (!(OwnWeight >= 0f && OwnWeight <= 1f))
        {
            throw new ArgumentException("A stroke pickup's own weight must be a fraction, 0..1 (0 = the picked colour, 1 = the record's own).");
        }
        RectangleF p = Place;
        if (!Single.IsFinite(p.X) || !Single.IsFinite(p.Y) || !Single.IsFinite(p.Width) || !Single.IsFinite(p.Height)
            || !(p.Width > 0f && p.Height > 0f))
        {
            throw new ArgumentException("A stroke pickup's place must be a finite rectangle with a width and a height above 0 (where the picture lies in the set's coordinates).");
        }
        Rules?.Validate();
    }
}
