using System;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>
/// One drop on a <see cref="RippleField"/>: where and when it falls, how hard, how big. A value:
/// change one with <c>with</c> or its setters.
/// </summary>
public struct RippleDrop : IEquatable<RippleDrop>
{
    /// <summary>A drop of strength 1 and size 1 landing at <paramref name="center"/> at session time <paramref name="time"/>.</summary>
    /// <param name="center">Where it lands, calibrated units.</param>
    /// <param name="time">Session seconds it lands.</param>
    public RippleDrop(PointF center, double time)
    {
        Center = center;
        Time = time;
        Strength = 1f;
        Size = 1f;
    }

    /// <summary>Where it lands, calibrated units (the water's coordinates).</summary>
    public PointF Center { get; set; }

    /// <summary>Session seconds it lands.</summary>
    public double Time { get; set; }

    /// <summary>1 = the field's height; 0 = no ring. At least 0. 1 from the constructor.</summary>
    public float Strength { get; set; }

    /// <summary>Scales the wavelength and the ring width; above 0. 1 from the constructor.</summary>
    public float Size { get; set; }

    //Checks the drop; null when usable, else what is wrong
    internal readonly string Validate()
    {
        if (!(Single.IsFinite(Center.X) && Single.IsFinite(Center.Y) && Double.IsFinite(Time)))
        {
            return "A drop's centre and time must be finite numbers.";
        }
        if (!(Single.IsFinite(Strength) && Strength >= 0f))
        {
            return $"A drop's strength must be a finite number of at least 0 (it is {Strength}).";
        }
        if (!(Single.IsFinite(Size) && Size > 0f))
        {
            return $"A drop's size must be a finite number above 0 (it is {Size}).";
        }
        return null;
    }

    /// <inheritdoc />
    public readonly bool Equals(RippleDrop other)
        => Center.Equals(other.Center) && Time.Equals(other.Time) && Strength.Equals(other.Strength) && Size.Equals(other.Size);

    /// <inheritdoc />
    public override readonly bool Equals(object obj) => obj is RippleDrop other && Equals(other);

    /// <inheritdoc />
    public override readonly int GetHashCode() => HashCode.Combine(Center, Time, Strength, Size);

    /// <summary>True when the two drops are the same.</summary>
    /// <param name="left">The first drop.</param>
    /// <param name="right">The second drop.</param>
    /// <returns>Whether they are equal.</returns>
    public static bool operator ==(RippleDrop left, RippleDrop right) => left.Equals(right);

    /// <summary>True when the two drops differ.</summary>
    /// <param name="left">The first drop.</param>
    /// <param name="right">The second drop.</param>
    /// <returns>Whether they differ.</returns>
    public static bool operator !=(RippleDrop left, RippleDrop right) => !left.Equals(right);

    /// <inheritdoc />
    public override readonly string ToString() => $"drop at {Center} at {Time} s (strength {Strength}, size {Size})";
}
