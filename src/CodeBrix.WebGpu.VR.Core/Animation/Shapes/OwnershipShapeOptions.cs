using System;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Shapes;

/// <summary>
/// The options of an <see cref="OwnershipShape"/>: the colour of pixels nobody owns and the soft
/// seams between owners. The shape copies them when it is made.
/// </summary>
public sealed class OwnershipShapeOptions
{
    private float _seamStrength = 1f;

    /// <summary>The colour of pixels no element owns (transparent by default).</summary>
    public Color Unowned { get; set; } = Color.Transparent;

    /// <summary>
    /// The seams: the colour blended in where a pixel's owner differs from its left or upper
    /// neighbour's (the boundary softened over a 3 x 3 neighbourhood), or <c>null</c> (the default)
    /// for no seams.
    /// </summary>
    public Color? SeamColor { get; set; }

    /// <summary>
    /// How strongly the seams are blended in: the softened boundary times this, clamped to 0..1
    /// (1 by default; about 1 to 2 gives the look of a painted canvas's dark edges).
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to a negative or non-finite value.</exception>
    public float SeamStrength
    {
        get => _seamStrength;
        set
        {
            if (!(value >= 0f) || !float.IsFinite(value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _seamStrength = value;
        }
    }

    /// <summary>A copy of these options.</summary>
    /// <returns>The copy.</returns>
    public OwnershipShapeOptions Clone() => (OwnershipShapeOptions)MemberwiseClone();
}
