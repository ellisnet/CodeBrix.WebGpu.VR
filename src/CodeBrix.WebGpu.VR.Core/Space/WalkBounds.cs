namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The outer limit of a <see cref="WalkArea"/>.
/// </summary>
public readonly struct WalkBounds
{
    private WalkBounds(WalkBoundsKind kind, float size)
    {
        Kind = kind;
        Size = size;
    }

    /// <summary>No limit.</summary>
    public static WalkBounds None => default;

    /// <summary>What kind of limit.</summary>
    public WalkBoundsKind Kind { get; }

    /// <summary>Half the square's side, or the circle's radius, metres.</summary>
    public float Size { get; }

    /// <summary>A square centred on the world origin: x and z are each clamped to -halfSize..halfSize.</summary>
    /// <param name="halfSize">Half the side, metres.</param>
    /// <returns>The bounds.</returns>
    public static WalkBounds Square(float halfSize) => new WalkBounds(WalkBoundsKind.Square, halfSize);

    /// <summary>A circle centred on the world origin: a point outside is pulled back onto it.</summary>
    /// <param name="radius">The radius, metres.</param>
    /// <returns>The bounds.</returns>
    public static WalkBounds Circle(float radius) => new WalkBounds(WalkBoundsKind.Circle, radius);
}
