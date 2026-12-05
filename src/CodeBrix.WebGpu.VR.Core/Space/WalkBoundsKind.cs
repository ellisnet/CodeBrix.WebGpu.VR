namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The kinds of <see cref="WalkBounds"/>.
/// </summary>
public enum WalkBoundsKind
{
    /// <summary>No limit.</summary>
    None = 0,

    /// <summary>A square about the origin (clamped).</summary>
    Square = 1,

    /// <summary>A circle about the origin (pulled back).</summary>
    Circle = 2,
}
