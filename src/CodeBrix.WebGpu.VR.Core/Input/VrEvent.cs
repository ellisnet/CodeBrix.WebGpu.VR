using System.Text;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Something that happened, from the session's event queue (<see cref="VrSession.PollEvents"/>).
/// </summary>
public readonly struct VrEvent
{
    internal unsafe VrEvent(in NEvent e)
    {
        Kind = (VrEventKind)e.Kind;
        Hand = e.Hand < 0 ? null : (Hand)e.Hand;
        Handle = e.Handle;
        Frame = e.Frame;
        Time = e.Time;
        Int0 = e.I0;
        Int1 = e.I1;
        Float0 = e.F0;
        Float1 = e.F1;
        fixed (byte* text = e.Text)
        {
            Text = Encoding.UTF8.GetString(text, (int)System.Math.Min(e.TextLen, 255u));
        }
    }

    /// <summary>What happened.</summary>
    public VrEventKind Kind { get; }

    /// <summary>The controller it concerns, if any.</summary>
    public Hand? Hand { get; }

    /// <summary>The resource it concerns (a panel, ...), or 0.</summary>
    public ulong Handle { get; }

    /// <summary>The frame it belongs to.</summary>
    public ulong Frame { get; }

    /// <summary>Seconds since the session opened.</summary>
    public double Time { get; }

    /// <summary>A whole-number payload (see <see cref="VrEventKind"/>).</summary>
    public int Int0 { get; }

    /// <summary>A second whole-number payload.</summary>
    public int Int1 { get; }

    /// <summary>A number payload (see <see cref="VrEventKind"/>).</summary>
    public float Float0 { get; }

    /// <summary>A second number payload.</summary>
    public float Float1 { get; }

    /// <summary>The event's text (empty when it has none; at most 255 bytes of UTF-8).</summary>
    public string Text { get; }

    /// <inheritdoc/>
    public override string ToString()
        => Kind + (Hand.HasValue ? " " + Hand.Value : string.Empty) + " frame " + Frame
           + (Text.Length > 0 ? ": " + Text : string.Empty);
}
