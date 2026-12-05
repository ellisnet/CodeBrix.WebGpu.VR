using System;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The buttons of a motion controller, as flags (the bits of the native interface's <c>buttons</c> field).
/// </summary>
[Flags]
public enum ControllerButtons
{
    /// <summary>No button.</summary>
    None = 0,

    /// <summary>The menu button (a short tap aligns a parked controller; a hold opens the menu).</summary>
    Menu = 1,

    /// <summary>The system (Windows) button; both together briefly recentre.</summary>
    System = 2,

    /// <summary>The grip button.</summary>
    Grip = 4,

    /// <summary>Pressing the thumbstick down.</summary>
    ThumbstickClick = 8,

    /// <summary>Pressing the trackpad down.</summary>
    TrackpadClick = 16,

    /// <summary>A finger resting on the trackpad.</summary>
    TrackpadTouch = 32,

    /// <summary>The Bluetooth pairing button.</summary>
    Pairing = 64,
}
