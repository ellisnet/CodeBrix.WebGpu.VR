using System;
using System.Numerics;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The scripted head and controllers of one headless frame (<see cref="VrSession.Step"/>).
/// </summary>
public sealed class ScriptedFrame
{
    private readonly ScriptedHand[] hands = { new ScriptedHand(), new ScriptedHand() };

    /// <summary>The head, room coordinates (the identity by default: at the room origin, looking ahead).</summary>
    public Pose HeadRoom { get; set; } = Pose.Identity;

    /// <summary>Whether the head's position counts as tracked by the cameras. True.</summary>
    public bool HeadPositionTracked { get; set; } = true;

    /// <summary>Both controllers: index with <see cref="Hand"/> (absent by default).</summary>
    public ScriptedHand this[Hand hand]
    {
        get => hands[(int)hand];
        set => hands[(int)hand] = value ?? throw new ArgumentNullException(nameof(value));
    }

    /// <summary>The left controller.</summary>
    public ScriptedHand Left
    {
        get => hands[0];
        set => this[Hand.Left] = value;
    }

    /// <summary>The right controller.</summary>
    public ScriptedHand Right
    {
        get => hands[1];
        set => this[Hand.Right] = value;
    }

    /// <summary>Recentre before this frame (as both Windows buttons do).</summary>
    public bool Recentre { get; set; }

    /// <summary>A headset volume button press this frame: +1 up, -1 down, 0 none.</summary>
    public int Volume { get; set; }

    /// <summary>Move the play space before this frame so that the head is above this world x (X) and z (Y).</summary>
    public Vector2? TeleportTo { get; set; }

    /// <summary>With <see cref="TeleportTo"/>: the world heading to face, radians (positive left).</summary>
    public float TeleportHeading { get; set; }

    /// <summary>The wear sensor (null: no reading); a change is <see cref="VrEventKind.PutOn"/> or
    /// <see cref="VrEventKind.TakenOff"/>.</summary>
    public bool? Worn { get; set; }

    internal unsafe Interop.NScriptedFrame ToNative()
    {
        uint flags = 0;
        if (HeadPositionTracked)
        {
            flags |= 1;
        }

        if (Recentre)
        {
            flags |= 2;
        }

        if (TeleportTo.HasValue)
        {
            flags |= 4;
        }

        if (Worn.HasValue)
        {
            flags |= 8;
            if (Worn.Value)
            {
                flags |= 16;
            }
        }

        return new Interop.NScriptedFrame
        {
            Size = (uint)sizeof(Interop.NScriptedFrame),
            Flags = flags,
            HeadRoom = Interop.Native.FromPose(HeadRoom),
            Volume = Math.Sign(Volume),
            TeleportX = TeleportTo?.X ?? 0f,
            TeleportZ = TeleportTo?.Y ?? 0f,
            TeleportHeading = TeleportHeading,
            Left = hands[0].ToNative(),
            Right = hands[1].ToNative(),
        };
    }
}
