using System;
using System.Numerics;
using System.Text;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// One scripted controller for one headless frame (part of <see cref="ScriptedFrame"/>).
/// </summary>
/// <remarks>
/// The menu button (<see cref="ControllerButtons.Menu"/> in <see cref="Buttons"/>) goes through the same tap/hold
/// detector as on the headset: a press of at most 0.6 s, then released for 0.15 s, is a tap (it aligns a parked
/// controller, or is refused with <see cref="RefuseTap"/>); a hold fills the ring for 1.5 s more and opens the menu.
/// The ghost and the tap readiness are scriptable here because live they come from the cameras.
/// </remarks>
public sealed class ScriptedHand
{
    /// <summary>Where it is in its life (absent by default).</summary>
    public HandStatus Status { get; set; }

    /// <summary>Its pose, room coordinates (null: none).</summary>
    public Pose? PoseRoom { get; set; }

    /// <summary>Whether its position counts as measured.</summary>
    public bool PositionTracked { get; set; }

    /// <summary>The trigger, 0 to 1.</summary>
    public float Trigger { get; set; }

    /// <summary>The grip, 0 to 1.</summary>
    public float Grip { get; set; }

    /// <summary>The thumbstick, -1 to 1 (x right, y forward).</summary>
    public Vector2 Thumbstick { get; set; }

    /// <summary>Where a finger rests on the trackpad (null: untouched).</summary>
    public Vector2? Trackpad { get; set; }

    /// <summary>The buttons held.</summary>
    public ControllerButtons Buttons { get; set; }

    /// <summary>A tap would align it now (the ready cue: its parked arrow green and still).</summary>
    public bool TapReady { get; set; }

    /// <summary>Its camera ghost while parked (room coordinates; drawn only).</summary>
    public Pose? Ghost { get; set; }

    /// <summary>The ghost's visibility, 0 to 1.</summary>
    public float GhostFade { get; set; } = 1f;

    /// <summary>A menu tap of this parked controller is refused with this hint (at most 64 bytes of UTF-8), as the
    /// cameras would refuse it live; null: accepted.</summary>
    public string RefuseTap { get; set; }

    /// <summary>Connected, but its reports have stopped arriving.</summary>
    public bool Silent { get; set; }

    /// <summary>Its battery reading, percent (null: none).</summary>
    public int? BatteryPercent { get; set; }

    /// <summary>A ready controller at <paramref name="poseRoom"/>, nothing held.</summary>
    /// <param name="poseRoom">Its room pose.</param>
    /// <returns>The hand.</returns>
    public static ScriptedHand ReadyAt(Pose poseRoom) => new ScriptedHand { Status = HandStatus.Ready, PoseRoom = poseRoom };

    /// <summary>A parked controller shown at <paramref name="poseRoom"/>, nothing held.</summary>
    /// <param name="poseRoom">Its parking place (room).</param>
    /// <returns>The hand.</returns>
    public static ScriptedHand ParkedAt(Pose poseRoom) => new ScriptedHand { Status = HandStatus.Parked, PoseRoom = poseRoom };

    internal unsafe Interop.NScriptedHand ToNative()
    {
        uint flags = 0;
        if (PoseRoom.HasValue)
        {
            flags |= 1;
        }

        if (PositionTracked)
        {
            flags |= 2;
        }

        if (TapReady)
        {
            flags |= 4;
        }

        if (Ghost.HasValue)
        {
            flags |= 8;
        }

        if (Silent)
        {
            flags |= 16;
        }

        if (BatteryPercent.HasValue)
        {
            flags |= 32;
        }

        if (Trackpad.HasValue)
        {
            flags |= 64;
        }

        var n = new Interop.NScriptedHand
        {
            Status = (uint)Status,
            Flags = flags,
            PoseRoom = Interop.Native.FromPose(PoseRoom ?? Pose.Identity),
            Trigger = Trigger,
            Grip = Grip,
            Thumbstick = Interop.Native.FromVector2(Thumbstick),
            Trackpad = Interop.Native.FromVector2(Trackpad ?? Vector2.Zero),
            Buttons = (uint)Buttons,
            GhostPose = Interop.Native.FromPose(Ghost ?? Pose.Identity),
            GhostFade = GhostFade,
            BatteryPercent = (uint)Math.Clamp(BatteryPercent ?? 0, 0, 100),
        };
        if (RefuseTap != null)
        {
            byte[] text = Encoding.UTF8.GetBytes(RefuseTap);
            if (text.Length == 0 || text.Length > 64)
            {
                throw new ArgumentException("A refusal hint must be 1 to 64 bytes of UTF-8.", nameof(RefuseTap));
            }

            for (int i = 0; i < text.Length; i++)
            {
                n.RefuseTap[i] = text[i];
            }

            n.RefuseTapLen = (uint)text.Length;
        }

        return n;
    }
}
