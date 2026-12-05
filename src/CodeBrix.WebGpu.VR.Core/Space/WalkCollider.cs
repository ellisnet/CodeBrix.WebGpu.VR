using System.Numerics;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// A round obstacle (a tree trunk, a boulder) the head is kept out of, seen from above.
/// </summary>
public readonly struct WalkCollider
{
    /// <summary>
    /// Creates a collider.
    /// </summary>
    /// <param name="center">Its centre: world x and z (as the vector's X and Y), metres.</param>
    /// <param name="radius">Its radius, metres (the body's radius is added).</param>
    public WalkCollider(Vector2 center, float radius)
    {
        Center = center;
        Radius = radius;
    }

    /// <summary>Its centre: world x (X) and z (Y), metres.</summary>
    public Vector2 Center { get; }

    /// <summary>Its radius, metres.</summary>
    public float Radius { get; }
}
