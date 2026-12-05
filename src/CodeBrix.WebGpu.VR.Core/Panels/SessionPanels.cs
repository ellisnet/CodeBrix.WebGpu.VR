using System;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Makes panels in a session (<see cref="VrSession.Panels"/>).
/// </summary>
public sealed class SessionPanels
{
    private readonly VrSession session;

    internal SessionPanels(VrSession session)
    {
        this.session = session;
    }

    /// <summary>
    /// A new panel at <paramref name="placement"/>, hidden until it has content (<see cref="Panel.SetPixels"/>).
    /// Its handle is valid at once (usable in the same batch).
    /// </summary>
    /// <param name="placement">Where it is and how big.</param>
    /// <returns>The panel.</returns>
    /// <exception cref="VrException">The placement is not valid (for example a size of 0).</exception>
    public unsafe Panel Create(PanelPlacement placement)
    {
        NPanelPlacement n = placement.ToNative();
        ulong handle = 0;
        NativeCall.Check(NativeMethods.cbhmd_panel_create(session.Native, &n, &handle), "Creating a panel");
        Panel panel = new Panel(session, handle, placement);
        session.RegisterPanel(panel);
        return panel;
    }

    /// <summary>
    /// A new panel showing a STEREO PAIR of drawings (form 2 of the stereo panels): <paramref name="left"/> to the left
    /// eye and <paramref name="right"/> to the right eye - two versions of the same panel that the application builds to
    /// differ. The same as <see cref="Create"/> and <see cref="Panel.AttachStereo"/>, with calls that drive both clocks at
    /// once (<see cref="StereoPairPanel"/>).
    /// </summary>
    /// <param name="placement">Where it is and how big.</param>
    /// <param name="left">The left eye's drawing.</param>
    /// <param name="right">The right eye's drawing (another session of the same calibrated size).</param>
    /// <param name="pixelWidth">The textures' width, pixels (0: default).</param>
    /// <param name="pixelHeight">The textures' height, pixels (0: default).</param>
    /// <param name="options">How both look on the panel, or null for as authored.</param>
    /// <param name="clocks">Whether the eyes keep one time (the default) or each its own.</param>
    /// <returns>The stereo pair panel.</returns>
    /// <exception cref="ArgumentException">Thrown when both drawings are the same session or their calibrated sizes
    /// differ.</exception>
    public StereoPairPanel CreateStereoPair(PanelPlacement placement, Animation.DrawingSession left, Animation.DrawingSession right, int pixelWidth = 0, int pixelHeight = 0,
        Animation.SessionRenderOptions options = null, StereoClocks clocks = StereoClocks.Together)
    {
        Panel panel = Create(placement);
        try
        {
            panel.AttachStereo(left, right, pixelWidth, pixelHeight, options, clocks);
        }
        catch
        {
            panel.Dispose();
            throw;
        }
        return new StereoPairPanel(session, panel, left, right, clocks);
    }
}
