using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// One motion controller in one frame (part of <see cref="FrameInput"/>).
/// </summary>
/// <remarks>
/// A parked controller's camera "ghost" (where the cameras see it while it waits for its menu tap) is drawn by the
/// library and is deliberately not here: it must never be used for pointing, picking up or menus (the menu button
/// alignment rule).
/// </remarks>
public readonly struct HandInput
{
    internal HandInput(Hand hand, in NHand n)
    {
        Hand = hand;
        Status = (HandStatus)n.Status;
        HasPose = (n.Flags & 1) != 0;
        PositionTracked = (n.Flags & 2) != 0;
        Silent = (n.Flags & 4) != 0;
        TrackpadTouched = (n.Flags & 8) != 0;
        PoseRoom = Native.ToPose(n.PoseRoom);
        Pose = Native.ToPose(n.PoseWorld);
        Trigger = n.Trigger;
        Grip = n.Grip;
        Thumbstick = new Vector2(n.Thumbstick.X, n.Thumbstick.Y);
        Trackpad = new Vector2(n.Trackpad.X, n.Trackpad.Y);
        Buttons = (ControllerButtons)n.Buttons;
        MenuHoldProgress = n.MenuHoldProgress;
        BatteryPercent = n.BatteryPercent;
    }

    /// <summary>Which controller.</summary>
    public Hand Hand { get; }

    /// <summary>Where it is in its life.</summary>
    public HandStatus Status { get; }

    /// <summary>Whether it has a pose (parked: its parking place; ready: the hand's).</summary>
    public bool HasPose { get; }

    /// <summary>Its pose in room coordinates (the identity when it has none).</summary>
    public Pose PoseRoom { get; }

    /// <summary>Its pose in the world (after this frame's locomotion; the identity when it has none).</summary>
    public Pose Pose { get; }

    /// <summary>Whether its position is measured by the cameras (otherwise a stand-in elbow model).</summary>
    public bool PositionTracked { get; }

    /// <summary>The trigger, 0 to 1.</summary>
    public float Trigger { get; }

    /// <summary>The grip, 0 to 1.</summary>
    public float Grip { get; }

    /// <summary>The thumbstick: x right, y forward, -1 to 1.</summary>
    public Vector2 Thumbstick { get; }

    /// <summary>Where a finger rests on the trackpad, -1 to 1 each way (zero while untouched).</summary>
    public Vector2 Trackpad { get; }

    /// <summary>Whether a finger rests on the trackpad.</summary>
    public bool TrackpadTouched { get; }

    /// <summary>The buttons held.</summary>
    public ControllerButtons Buttons { get; }

    /// <summary>The menu button's hold progress past a tap (0 to 1, the library's ring), else -1.</summary>
    public float MenuHoldProgress { get; }

    /// <summary>The battery reading in percent, -1 unknown (it reads low while the LEDs pulse for the cameras).</summary>
    public int BatteryPercent { get; }

    /// <summary>Connected, but its reports have stopped arriving (its link failing).</summary>
    public bool Silent { get; }

    /// <summary>Whether <paramref name="button"/> is held.</summary>
    /// <param name="button">The button (or buttons: all must be held).</param>
    /// <returns>True when held.</returns>
    public bool Held(ControllerButtons button) => (Buttons & button) == button && button != ControllerButtons.None;
}
