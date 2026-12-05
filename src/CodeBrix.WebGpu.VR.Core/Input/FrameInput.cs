using System.Collections.Generic;
using System.Drawing;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Everything the application gets for one display frame: an immutable copy of the native library's published
/// snapshot (<c>CbhmdFrame</c>).
/// </summary>
/// <remarks>
/// The native frame loop publishes one snapshot per display frame; the application reads the newest when it wants
/// (<see cref="VrSession.TryWaitFrame"/>, <see cref="VrSession.LatestFrame"/>). Frames in between are not queued;
/// what happened in them is in the event queue (<see cref="VrSession.PollEvents"/>).
/// </remarks>
public sealed class FrameInput
{
    private readonly HandInput[] hands;

    internal FrameInput(in NFrame f)
    {
        Frame = f.Frame;
        Time = f.Time;
        Dt = f.Dt;
        RenderScale = f.RenderScale;
        HeadRoom = Native.ToPose(f.HeadRoom);
        Head = Native.ToPose(f.HeadWorld);
        HeadPositionTracked = (f.Flags & 1) != 0;
        Worn = (f.Flags & 2) != 0;
        MenuOpen = (f.Flags & 4) != 0;
        Realigning = (f.Flags & 8) != 0;
        Headless = (f.Flags & 64) != 0;
        LoadingDisplayUp = (f.Flags & 128) != 0;
        hands = new[] { new HandInput(VR.Hand.Left, f.Left), new HandInput(VR.Hand.Right, f.Right) };
        LensSeparationMm = f.LensSeparationMm;
        EyeSeparationMm = f.EyeSeparationMm;
        PlaySpace = new PlaySpace(f.PlayspaceYaw, Native.ToVector3(f.PlayspaceOffset), f.Altitude);
        Locomotion = new LocomotionStep(Native.ToVector3(f.LocoMoved), f.LocoTurned, f.LocoSpeedFraction);
        MenuHighlighted = f.MenuHighlighted == int.MinValue ? null : f.MenuHighlighted;
        EventsPending = (int)f.EventsPending;
        RenderSize = new Size((int)f.RenderWidth, (int)f.RenderHeight);
    }

    /// <summary>The frame's number (1 for the first).</summary>
    public ulong Frame { get; }

    /// <summary>Seconds since the session opened (headless: simulated, one frame period a step).</summary>
    public double Time { get; }

    /// <summary>Seconds since the previous frame, at most 0.1 (0 for the first).</summary>
    public float Dt { get; }

    /// <summary>The eye resolution scale this frame (relative to the panel half).</summary>
    public float RenderScale { get; }

    /// <summary>The head pose for the frame's photon time, room coordinates.</summary>
    public Pose HeadRoom { get; }

    /// <summary>The head pose in the world (after this frame's locomotion).</summary>
    public Pose Head { get; }

    /// <summary>Whether the cameras measure the head's position (otherwise it is held still; rotation only).</summary>
    public bool HeadPositionTracked { get; }

    /// <summary>Whether the wear sensor says the headset is worn.</summary>
    public bool Worn { get; }

    /// <summary>Both controllers: index with <see cref="Hand"/> (<c>(int)Hand.Left</c>, <c>(int)Hand.Right</c>).</summary>
    public IReadOnlyList<HandInput> Hands => hands;

    /// <summary>The input of one controller.</summary>
    /// <param name="hand">Which.</param>
    /// <returns>Its input.</returns>
    public HandInput Hand(Hand hand) => hands[(int)hand];

    /// <summary>The headset's lens separation (its IPD dial), millimetres; NaN until the dial reports.</summary>
    public float LensSeparationMm { get; }

    /// <summary>The eye separation used for the stereo views, millimetres.</summary>
    public float EyeSeparationMm { get; }

    /// <summary>Room to world after this frame's locomotion.</summary>
    public PlaySpace PlaySpace { get; }

    /// <summary>This frame's native locomotion step.</summary>
    public LocomotionStep Locomotion { get; }

    /// <summary>Whether the library's hold-MENU menu is open (the application should pause its world).</summary>
    public bool MenuOpen { get; }

    /// <summary>The menu's highlighted entry (its id) while the menu is open, else null.</summary>
    public int? MenuHighlighted { get; }

    /// <summary>Whether a REALIGN is under way: a connected controller is still parked after it.</summary>
    public bool Realigning { get; }

    /// <summary>Whether the session is headless.</summary>
    public bool Headless { get; }

    /// <summary>The library's loading display was up in this frame (<see cref="SessionLoading"/>): the world was not
    /// seen.</summary>
    public bool LoadingDisplayUp { get; }

    /// <summary>The part of each eye texture the previous frame rendered into (empty: none yet, or no GPU).</summary>
    public Size RenderSize { get; }

    /// <summary>Events waiting in the queue when the frame was published.</summary>
    public int EventsPending { get; }
}
