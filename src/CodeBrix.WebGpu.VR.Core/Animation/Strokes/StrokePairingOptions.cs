using System;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>
/// How <see cref="BrushStrokeMorph.Pair"/> pairs the strokes of two sets: how far apart two strokes
/// may be, how much a colour difference counts against position, and the seed of the order the
/// first set's strokes choose their partners in.
/// </summary>
public sealed class StrokePairingOptions
{
    /// <summary>How far apart (set units) two strokes may be to be paired: positive and finite. 40.</summary>
    public float SearchRadius { get; set; } = 40f;

    /// <summary>
    /// How much a colour difference counts against position: a partner costs its distance in search
    /// radii plus this times its Oklab distance in quarters (an Oklab difference of 0.25 - about
    /// black to mid grey - weighs one search radius at 1). 0 or more; 0 pairs by position only. 0.5.
    /// </summary>
    public float ColorWeight { get; set; } = 0.5f;

    /// <summary>The seed of the order the first set's strokes choose their partners in (also what a spread's arrival order is prepared with). 0.</summary>
    public long Seed { get; set; }

    /// <summary>A copy of these options.</summary>
    /// <returns>The copy.</returns>
    public StrokePairingOptions Clone() => (StrokePairingOptions)MemberwiseClone();

    //Checks the options; the message says which value is unusable
    internal void Validate()
    {
        if (!(Single.IsFinite(SearchRadius) && SearchRadius > 0f))
        {
            throw new ArgumentException("A stroke pairing's search radius must be a positive, finite distance in set units (40 is the default).");
        }
        if (!(Single.IsFinite(ColorWeight) && ColorWeight >= 0f))
        {
            throw new ArgumentException("A stroke pairing's colour weight must be 0 or more (0.5 is the default; 0 pairs by position only).");
        }
    }
}
