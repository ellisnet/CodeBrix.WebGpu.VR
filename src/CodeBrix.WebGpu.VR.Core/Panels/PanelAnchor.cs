namespace CodeBrix.WebGpu.VR;

/// <summary>
/// What a panel is attached to.
/// </summary>
public enum PanelAnchor
{
    /// <summary>Fixed in the world.</summary>
    World = 0,

    /// <summary>Moves with the head (head-locked).</summary>
    Head = 1,

    /// <summary>Moves with the left controller (hidden while it has no pose).</summary>
    LeftHand = 2,

    /// <summary>Moves with the right controller (hidden while it has no pose).</summary>
    RightHand = 3,

    /// <summary>
    /// Follows the gaze lazily: a frame at the head that stays put while the gaze is within
    /// <see cref="PanelPlacement.FollowSlack"/> of it and turns towards the gaze (at most
    /// <see cref="PanelPlacement.FollowTurnRate"/>) when it is further off; its height follows the head smoothly
    /// above the play space's floor (a change of <see cref="SessionPlaySpace.Altitude"/> carries it at once).
    /// </summary>
    FollowGaze = 4,
}
