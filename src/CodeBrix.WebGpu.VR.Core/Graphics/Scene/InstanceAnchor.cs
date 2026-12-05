namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// What an instance's world matrix is relative to: a held object anchored to a hand follows it with no frame of lag
/// (the native side places it every frame). The numbers cross the native interface.
/// </summary>
public enum InstanceAnchor
{
    /// <summary>The world (the default).</summary>
    World = 0,

    /// <summary>The head.</summary>
    Head = 1,

    /// <summary>The left controller (hidden while it has no pose).</summary>
    LeftHand = 2,

    /// <summary>The right controller (hidden while it has no pose).</summary>
    RightHand = 3,
}
