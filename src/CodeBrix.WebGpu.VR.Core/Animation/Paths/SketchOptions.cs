using System;

namespace CodeBrix.WebGpu.VR.Animation.Paths;

/// <summary>
/// The settings of <see cref="PathGeometry.Sketch(SketchOptions)"/>: how far a sketched line
/// strays, how often it wobbles, how many passes, the seed and the corner angle. Lengths are in
/// the path's own units (calibrated drawing units for a session's shapes). Every property has a
/// default, so <c>new SketchOptions()</c> gives a light hand-drawn line; the values are checked
/// when the path is sketched.
/// </summary>
public sealed class SketchOptions
{
    /// <summary>How far the line strays from the path, at most; 2 by default. 0 gives the path back resampled and smoothed but in place.</summary>
    public float Roughness { get; set; } = 2f;

    /// <summary>The distance between wobbles along the path; 30 by default - short for a nervous line, long for a lazy one.</summary>
    public float WobbleLength { get; set; } = 30f;

    /// <summary>
    /// How many times the path is drawn over itself, each pass roughened differently; 2 by
    /// default. Each pass is a set of contours of its own in the result, and the first pass is
    /// the one-pass sketch.
    /// </summary>
    public int Passes { get; set; } = 2;

    /// <summary>The seed: the same seed, settings and path give the same line, always; 1 by default.</summary>
    public long Seed { get; set; } = 1;

    /// <summary>
    /// A turn sharper than this, in DEGREES, is a corner and stays a sharp point; 30 by default.
    /// Gentler turns (curves) are smoothed through.
    /// </summary>
    public float CornerAngle { get; set; } = 30f;

    /// <summary>Creates a copy of these options.</summary>
    /// <returns>A new, independent options object with the same values.</returns>
    public SketchOptions Clone() => (SketchOptions)MemberwiseClone();

    /// <summary>
    /// "Boiling" - the drawn-film look: a copy of these options with the <see cref="Seed"/> moved
    /// on <paramref name="rate"/> times a second of <paramref name="time"/> (pass the frame's
    /// time; 8 to 12 a second looks like a drawn film). Because it is a function of the time, a
    /// paused clock freezes the line and a seek always shows the same line. A rate of 0 or less
    /// (or not finite) or a time that is not finite leaves the seed as it is. The step is
    /// <see cref="GetBoilStep(double, float)"/>.
    /// </summary>
    /// <param name="time">The frame's time, seconds.</param>
    /// <param name="rate">How many new lines a second.</param>
    /// <returns>A new options object.</returns>
    public SketchOptions Boiled(double time, float rate)
    {
        SketchOptions copy = Clone();
        copy.Seed = unchecked(Seed + GetBoilStep(time, rate));
        return copy;
    }

    /// <summary>
    /// The redraw number at a time: <c>floor(seconds x rate)</c> - 0 when the rate is 0 or below
    /// or not finite, or the time is not finite.
    /// </summary>
    /// <param name="seconds">The time, seconds.</param>
    /// <param name="rate">Redraws a second.</param>
    /// <returns>The redraw number.</returns>
    public static long GetBoilStep(double seconds, float rate)
    {
        if (!Double.IsFinite(seconds) || !Single.IsFinite(rate) || rate <= 0f) { return 0; }
        double step = Math.Floor(seconds * rate);
        return step <= Int64.MinValue ? Int64.MinValue : step >= Int64.MaxValue ? Int64.MaxValue : (long)step;
    }

    //Rejects settings no sketch can honour, naming the property at fault
    internal void Validate()
    {
        if (!Single.IsFinite(Roughness) || Roughness < 0f)
        {
            throw new ArgumentOutOfRangeException(nameof(Roughness), "A sketch's roughness must be 0 or more (a finite length).");
        }
        if (!Single.IsFinite(WobbleLength) || WobbleLength <= 0f)
        {
            throw new ArgumentOutOfRangeException(nameof(WobbleLength), "A sketch's wobble length must be a positive, finite length.");
        }
        if (Passes < 1) { throw new ArgumentOutOfRangeException(nameof(Passes), "A sketch needs at least one pass."); }
        if (!Single.IsFinite(CornerAngle) || CornerAngle < 0f)
        {
            throw new ArgumentOutOfRangeException(nameof(CornerAngle), "A sketch's corner angle must be 0 degrees or more.");
        }
    }
}
