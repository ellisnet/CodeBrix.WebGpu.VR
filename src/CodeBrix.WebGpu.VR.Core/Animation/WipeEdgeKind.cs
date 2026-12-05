namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// The shapes a <see cref="WipeEdge"/> can have.
/// </summary>
public enum WipeEdgeKind
{
    /// <summary>A straight edge travelling across the area at an angle.</summary>
    Line = 0,

    /// <summary>A circle growing from a point (an iris).</summary>
    Circle = 1,
}
