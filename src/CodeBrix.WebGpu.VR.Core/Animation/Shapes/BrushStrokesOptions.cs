using System;
using CodeBrix.WebGpu.VR.Animation.Strokes;

namespace CodeBrix.WebGpu.VR.Animation.Shapes;

/// <summary>
/// How a <see cref="BrushStrokesShape"/> draws its set. The defaults draw the set as the same
/// <see cref="BrushStrokeShape"/>s would look (with smoother edges): no time offset, a straight cut at
/// the brush's head, tips mirrored by seed, no boil, no flow. The shape copies the options.
/// </summary>
public sealed class BrushStrokesOptions
{
    /// <summary>The set's times are the session time minus this (seconds; replay a set later). 0 by default.</summary>
    public double TimeOffset { get; set; }

    /// <summary>
    /// 0 (the default): the painted part ends in a straight cut across the stroke (BrushStrokeShape's
    /// rule); above 0: the head fades out over this fraction of the length, ending at the cut (0..1).
    /// </summary>
    public float HeadSoftness { get; set; }

    /// <summary>Mirror a stroke's tip across the stroke by its seed's low bit (more variety from few tips). True by default.</summary>
    public bool TipMirroring { get; set; } = true;

    /// <summary>Boiling: every stroke jittered a few times a second; or <c>null</c> (the default) for none.</summary>
    public StrokeBoil Boil { get; set; }

    /// <summary>Flow: every stroke turned by an animated noise field; or <c>null</c> (the default) for none.</summary>
    public StrokeFlow Flow { get; set; }

    /// <summary>A copy (the boil and flow copied too).</summary>
    /// <returns>The copy.</returns>
    public BrushStrokesOptions Clone()
        => new BrushStrokesOptions { TimeOffset = TimeOffset, HeadSoftness = HeadSoftness, TipMirroring = TipMirroring, Boil = Boil?.Clone(), Flow = Flow?.Clone() };

    //The checks a shape makes; the message says which option is unusable
    internal void Validate()
    {
        if (!Double.IsFinite(TimeOffset)) { throw new ArgumentException("A stroke shape's time offset must be finite seconds."); }
        if (!(HeadSoftness >= 0f && HeadSoftness <= 1f))
        {
            throw new ArgumentException("A stroke shape's head softness must be a fraction of the length, 0..1 (0 for a straight cut).");
        }
        Boil?.Validate();
        Flow?.Validate();
    }
}
