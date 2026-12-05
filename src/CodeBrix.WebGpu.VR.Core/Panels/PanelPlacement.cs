using System;
using System.Numerics;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Where a panel is and how big: its anchor, its pose relative to the anchor (the panel's centre; the picture faces
/// the pose's +Z, its right is +X, its up +Y), its size in metres, and whether the scene can hide it.
/// </summary>
public readonly struct PanelPlacement
{
    /// <summary>The forest game's follow slack: 35 degrees, in radians.</summary>
    public const float DefaultFollowSlack = 35f * MathF.PI / 180f;

    /// <summary>The forest game's follow turn rate: 1.5 times a quarter turn a second, in radians a second.</summary>
    public const float DefaultFollowTurnRate = MathF.PI / 2f * 1.5f;

    /// <summary>
    /// Creates a placement.
    /// </summary>
    /// <param name="anchor">What it is attached to.</param>
    /// <param name="pose">Its centre and orientation relative to the anchor.</param>
    /// <param name="size">Width and height, metres (above 0).</param>
    /// <param name="layer">Whether the scene can hide it.</param>
    /// <param name="followSlack">For <see cref="PanelAnchor.FollowGaze"/>: how far the gaze may turn away before
    /// it follows, radians.</param>
    /// <param name="followTurnRate">For <see cref="PanelAnchor.FollowGaze"/>: the fastest it turns, radians a
    /// second.</param>
    public PanelPlacement(PanelAnchor anchor, Pose pose, Vector2 size, PanelLayer layer = PanelLayer.Scene, float followSlack = DefaultFollowSlack, float followTurnRate = DefaultFollowTurnRate)
    {
        Anchor = anchor;
        Pose = pose;
        Size = size;
        Layer = layer;
        FollowSlack = followSlack;
        FollowTurnRate = followTurnRate;
    }

    /// <summary>What it is attached to.</summary>
    public PanelAnchor Anchor { get; }

    /// <summary>Its centre and orientation relative to the anchor (it faces +Z).</summary>
    public Pose Pose { get; }

    /// <summary>Width and height, metres.</summary>
    public Vector2 Size { get; }

    /// <summary>Whether the scene can hide it.</summary>
    public PanelLayer Layer { get; }

    /// <summary>For <see cref="PanelAnchor.FollowGaze"/>: how far the gaze may turn away before it follows,
    /// radians.</summary>
    public float FollowSlack { get; }

    /// <summary>For <see cref="PanelAnchor.FollowGaze"/>: the fastest it turns, radians a second.</summary>
    public float FollowTurnRate { get; }

    /// <summary>
    /// A world panel centred at <paramref name="center"/>, upright, facing towards <paramref name="facing"/> (a world
    /// point, for example the viewer's head; only its horizontal direction counts).
    /// </summary>
    /// <param name="center">Its centre, world metres.</param>
    /// <param name="facing">The point it faces.</param>
    /// <param name="size">Width and height, metres.</param>
    /// <returns>The placement.</returns>
    public static PanelPlacement WorldFacing(Vector3 center, Vector3 facing, Vector2 size)
    {
        float dx = facing.X - center.X;
        float dz = facing.Z - center.Z;
        float yaw = dx * dx + dz * dz > 1e-8f ? MathF.Atan2(dx, dz) : 0f;
        return new PanelPlacement(PanelAnchor.World, new Pose(Quaternion.CreateFromAxisAngle(Vector3.UnitY, yaw), center), size);
    }

    /// <summary>
    /// A head-locked panel <paramref name="distance"/> metres in front of the eyes and <paramref name="down"/>
    /// metres below their level, drawn over the scene.
    /// </summary>
    /// <param name="distance">How far in front, metres.</param>
    /// <param name="down">How far below eye level, metres.</param>
    /// <param name="size">Width and height, metres.</param>
    /// <returns>The placement.</returns>
    public static PanelPlacement Head(float distance, float down, Vector2 size)
        => new PanelPlacement(PanelAnchor.Head, new Pose(Quaternion.Identity, new Vector3(0f, -down, -distance)), size, PanelLayer.Overlay);

    /// <summary>
    /// A panel that follows the gaze lazily (<see cref="PanelAnchor.FollowGaze"/>), <paramref name="distance"/>
    /// metres in front of the followed frame and <paramref name="down"/> metres below its height, facing the head,
    /// drawn over the scene.
    /// </summary>
    /// <param name="distance">How far in front, metres.</param>
    /// <param name="down">How far below eye level, metres.</param>
    /// <param name="size">Width and height, metres.</param>
    /// <param name="slack">How far the gaze may turn away before it follows, radians.</param>
    /// <param name="turnRate">The fastest it turns, radians a second.</param>
    /// <returns>The placement.</returns>
    public static PanelPlacement FollowGaze(float distance, float down, Vector2 size, float slack = DefaultFollowSlack, float turnRate = DefaultFollowTurnRate)
        => new PanelPlacement(PanelAnchor.FollowGaze, new Pose(Quaternion.Identity, new Vector3(0f, -down, -distance)), size, PanelLayer.Overlay, slack, turnRate);

    /// <summary>
    /// The same placement drawn over the scene.
    /// </summary>
    /// <returns>The placement on the overlay layer.</returns>
    public PanelPlacement Overlay() => new PanelPlacement(Anchor, Pose, Size, PanelLayer.Overlay, FollowSlack, FollowTurnRate);

    internal Interop.NPanelPlacement ToNative()
        => new Interop.NPanelPlacement
        {
            Size = (uint)System.Runtime.InteropServices.Marshal.SizeOf<Interop.NPanelPlacement>(),
            Anchor = (uint)Anchor,
            Pose = Interop.Native.FromPose(Pose),
            Extent = Interop.Native.FromVector2(Size),
            Layer = (uint)Layer,
            FollowSlack = FollowSlack,
            FollowTurnRate = FollowTurnRate,
        };
}
