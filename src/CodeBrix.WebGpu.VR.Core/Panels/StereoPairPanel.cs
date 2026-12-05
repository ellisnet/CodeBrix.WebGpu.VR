using System;
using CodeBrix.WebGpu.VR.Animation;
using CodeBrix.WebGpu.VR.Animation.Animation;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// A panel showing a STEREO PAIR of drawings (form 2 of the stereo panels): two versions of the same panel, <see cref="Left"/>
/// for the left eye and <see cref="Right"/> for the right eye, which the application builds to differ - for example by
/// moving some parts of an animated scene a little to the side in one of them (a part moved RIGHT in the right eye's
/// drawing, relative to the left eye's, is seen behind the panel's surface; moved left, in front of it). Made by
/// <see cref="SessionPanels.CreateStereoPair"/>; the same as a <see cref="CodeBrix.WebGpu.VR.Panel"/> with
/// <see cref="CodeBrix.WebGpu.VR.Panel.AttachStereo"/>, with the clock calls that drive both eyes at once.
/// </summary>
/// <remarks>
/// <para>
/// CLOCKS: with <see cref="StereoClocks.Together"/> (the default) the right drawing runs natively on the left one's clock,
/// so the eyes never show different times; <see cref="SetTime"/>, <see cref="Play"/>, <see cref="Pause"/> and
/// <see cref="Seek"/> are ONE call each that changes both in the same frame (they drive the left drawing, and the right
/// one too when the clocks are separate, inside one batch).
/// </para>
/// <para>
/// COMFORT: the eyes focus at the panel's surface; keep the sideways differences moderate - the library holds its own
/// drawings with depth to at most 2 degrees of view (on a panel 1 m wide at 2 m, about 7 cm on the panel) and never more
/// than the distance between the eyes behind the surface (beyond that the eyes would have to turn outwards) - see
/// <see cref="StereoDrawingOptions"/>; a pair is drawn exactly as made, so apply the same bounds to it.
/// </para>
/// </remarks>
/// <example>
/// <code>
/// StereoPairPanel pair = vr.Panels.CreateStereoPair(PanelPlacement.Head(1.8f, 0.1f, new Vector2(1.2f, 0.675f)), left, right);
/// left.Playback = new PlaybackController(timeline);
/// pair.Play();                      // both eyes, same frame
/// </code>
/// </example>
public sealed class StereoPairPanel : IDisposable
{
    private readonly VrSession _vr;

    internal StereoPairPanel(VrSession vr, Panel panel, DrawingSession left, DrawingSession right, StereoClocks clocks)
    {
        _vr = vr;
        Panel = panel;
        Left = left;
        Right = right;
        Clocks = clocks;
    }

    /// <summary>The panel (placement, visibility, ray hits, events).</summary>
    public Panel Panel { get; }

    /// <summary>The left eye's drawing.</summary>
    public DrawingSession Left { get; }

    /// <summary>The right eye's drawing.</summary>
    public DrawingSession Right { get; }

    /// <summary>Whether the eyes keep one time.</summary>
    public StereoClocks Clocks { get; }

    /// <summary>Fixes both drawings' time (one batch: the same frame).</summary>
    /// <param name="seconds">The time, seconds.</param>
    public void SetTime(double seconds)
    {
        using (_vr.Batch())
        {
            Left.Time = seconds;
            Right.Time = seconds;
        }
    }

    /// <summary>Plays both drawings' playback controllers (one batch: the same frame).</summary>
    /// <exception cref="InvalidOperationException">Thrown when a drawing that must be driven has no <c>Playback</c>.</exception>
    public void Play() => Drive(p => p.Play());

    /// <summary>Pauses both drawings' playback controllers (one batch: the same frame).</summary>
    /// <exception cref="InvalidOperationException">Thrown when a drawing that must be driven has no <c>Playback</c>.</exception>
    public void Pause() => Drive(p => p.Pause());

    /// <summary>Seeks both drawings' playback controllers (one batch: the same frame).</summary>
    /// <param name="seconds">The time to seek to, seconds.</param>
    /// <exception cref="InvalidOperationException">Thrown when a drawing that must be driven has no <c>Playback</c>.</exception>
    public void Seek(double seconds) => Drive(p => p.Seek(seconds));

    // The left drawing's controller, and the right one's when the clocks are separate (together it follows natively)
    private void Drive(Action<PlaybackController> command)
    {
        PlaybackController left = Left.Playback ?? throw new InvalidOperationException("The left eye's drawing has no Playback controller to drive.");
        PlaybackController right = null;
        if (Clocks == StereoClocks.Separate)
        {
            right = Right.Playback ?? throw new InvalidOperationException("The right eye's drawing has no Playback controller (its clock is separate).");
        }
        using (_vr.Batch())
        {
            command(left);
            if (right != null && !ReferenceEquals(right, left)) { command(right); }
        }
    }

    /// <summary>Destroys the panel (the drawings stay the application's).</summary>
    public void Dispose() => Panel.Dispose();
}
