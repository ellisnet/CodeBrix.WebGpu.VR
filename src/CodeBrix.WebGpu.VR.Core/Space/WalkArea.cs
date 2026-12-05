using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Where the head may go when native locomotion moves it, applied by the native side at every step (so walking
/// and its collisions run on the frame path). Heights are never changed.
/// </summary>
/// <remarks>
/// The rules, in order: the head is pushed out of every <see cref="WalkCollider"/> (by its radius plus
/// <see cref="BodyRadius"/>, sliding along it), then kept inside the <see cref="Bounds"/>, then the
/// <see cref="Grid"/> decides: a move into a blocked cell slides along one axis or stays; a head already inside a
/// blocked cell may move anywhere, so it is never trapped.
/// </remarks>
public sealed class WalkArea
{
    /// <summary>The outer limit (none by default).</summary>
    public WalkBounds Bounds { get; set; }

    /// <summary>Round obstacles.</summary>
    public List<WalkCollider> Colliders { get; } = new List<WalkCollider>();

    /// <summary>Blocked cells, or null.</summary>
    public WalkGrid Grid { get; set; }

    /// <summary>The body's radius around the head, metres (0.25 is a good start).</summary>
    public float BodyRadius { get; set; } = 0.25f;
}
