using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Native thumbstick locomotion (<see cref="VrSession.Locomotion"/>): one stick moves the head where it looks,
/// the other turns in snaps about the head, inside the <see cref="WalkArea"/>.
/// </summary>
/// <remarks>
/// Native so that walking, its collisions and rendering share one frame: run from the application, every move
/// would reach the picture a frame late. The application decides WHEN the player may move (<see cref="Enabled"/>;
/// locomotion also pauses by itself while the library's menu is open or a REALIGN waits) and WHERE
/// (<see cref="WalkArea"/>); each frame's step is in <see cref="FrameInput.Locomotion"/>. Off until enabled.
/// Every setter is a command.
/// </remarks>
public sealed class SessionLocomotion
{
    private readonly VrSession session;
    private readonly object gate = new object();
    private bool enabled;
    private bool vignette = true;
    private Hand moveHand = Hand.Left;
    private Hand turnHand = Hand.Right;
    private LocomotionSettings settings = LocomotionSettings.Default;
    private WalkArea walkArea;

    internal SessionLocomotion(VrSession session)
    {
        this.session = session;
    }

    /// <summary>Whether the sticks move the player (false until set).</summary>
    public bool Enabled
    {
        get => enabled;
        set => Send(value, vignette, moveHand, turnHand, settings);
    }

    /// <summary>Draw a comfort vignette while moving (full during a snap turn); on by default.</summary>
    public bool Vignette
    {
        get => vignette;
        set => Send(enabled, value, moveHand, turnHand, settings);
    }

    /// <summary>The hand whose stick moves where the head looks (left by default).</summary>
    public Hand MoveHand
    {
        get => moveHand;
        set => Send(enabled, vignette, value, turnHand, settings);
    }

    /// <summary>The hand whose stick snap-turns about the head (right by default).</summary>
    public Hand TurnHand
    {
        get => turnHand;
        set => Send(enabled, vignette, moveHand, value, settings);
    }

    /// <summary>Speeds, angles and dead zones (<see cref="LocomotionSettings.Default"/> at first).</summary>
    public LocomotionSettings Settings
    {
        get => settings;
        set => Send(enabled, vignette, moveHand, turnHand, value);
    }

    /// <summary>
    /// Where the head may walk (null: anywhere). Setting it replaces the whole area (one command); later changes to
    /// the object set here are not seen until it is set again.
    /// </summary>
    public WalkArea WalkArea
    {
        get => walkArea;
        set
        {
            SendWalkArea(value ?? new WalkArea { BodyRadius = 0f });
            walkArea = value;
        }
    }

    private unsafe void Send(bool on, bool withVignette, Hand move, Hand turn, LocomotionSettings s)
    {
        lock (gate)
        {
            var n = new NLocomotion
            {
                Size = (uint)sizeof(NLocomotion),
                Enabled = Interop.Native.Flag(on),
                Vignette = Interop.Native.Flag(withVignette),
                MoveHand = (byte)move,
                TurnHand = (byte)turn,
                Speed = s.Speed,
                SnapAngle = s.SnapAngle,
                SnapDeadTime = s.SnapDeadTime,
                SnapRepeat = s.SnapRepeat,
                Deadzone = s.Deadzone,
                SnapThreshold = s.SnapThreshold,
                SnapRearm = s.SnapRearm,
            };
            NativeCall.Check(NativeMethods.cbhmd_locomotion_set(session.Native, &n), "Setting the locomotion");
            enabled = on;
            vignette = withVignette;
            moveHand = move;
            turnHand = turn;
            settings = s;
        }
    }

    private unsafe void SendWalkArea(WalkArea area)
    {
        var colliders = new NVec3[area.Colliders.Count];
        for (int i = 0; i < colliders.Length; i++)
        {
            WalkCollider c = area.Colliders[i];
            colliders[i] = new NVec3 { X = c.Center.X, Y = c.Center.Y, Z = c.Radius };
        }

        WalkGrid grid = area.Grid;
        byte[] bits = grid != null ? grid.PackBits() : System.Array.Empty<byte>();
        var n = new NWalkArea
        {
            Size = (uint)sizeof(NWalkArea),
            BoundsKind = (uint)area.Bounds.Kind,
            BoundsSize = area.Bounds.Size,
            BodyRadius = area.BodyRadius,
            ColliderCount = (uint)colliders.Length,
            GridColumns = grid != null ? (uint)grid.Columns : 0,
            GridRows = grid != null ? (uint)grid.Rows : 0,
            GridOriginX = grid != null ? grid.Origin.X : 0f,
            GridOriginZ = grid != null ? grid.Origin.Y : 0f,
            GridCell = grid != null ? grid.Cell : 0f,
        };
        fixed (NVec3* c = colliders)
        fixed (byte* b = bits)
        {
            NativeCall.Check(NativeMethods.cbhmd_walk_area_set(session.Native, &n, c, b), "Setting the walk area");
        }
    }
}
