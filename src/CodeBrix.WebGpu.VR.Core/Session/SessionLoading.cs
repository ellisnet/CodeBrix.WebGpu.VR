using System;
using System.Text;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The session's LOADING DISPLAY (<see cref="VrSession.Loading"/>): while the application loads its models, textures,
/// fonts and drawings, the library shows a calm field of one colour and one short line instead of the world, loads at
/// FULL SPEED, and makes everything ready - including what would stall on first use - before the world is shown, so
/// that once the display has gone no refresh is missed because of loading.
/// </summary>
/// <remarks>
/// <para>
/// <see cref="Begin"/> and the ends are COMMANDS: they take effect in the order of the calling thread's commands, so
/// everything sent after <see cref="Begin"/> is loaded under the display, and <see cref="EndWhenReady"/> waits for
/// everything sent before it. Use them inside or outside <see cref="VrSession.Batch"/> as with any other change.
/// </para>
/// <para>
/// While the display is up: the world is not drawn (the GPU and the render thread are free for the uploads), models
/// load unpaced (the upload pace protects frames only while the world is visible), the library applies commands for up
/// to 50 ms a frame instead of 1 ms (frames may be late under the field; they keep coming, and head tracking, the
/// controllers and the display go on as always), the controllers' activation flow waits (no parked controllers, plate
/// or arrows are drawn, and a tap of a menu button aligns nothing), the hold-MENU menu cannot be opened, and the dynamic
/// render scale is held.
/// </para>
/// <para>
/// At the end the library WARMS what stalls on first use under the field: it draws the whole world for a few frames,
/// unseen (with the scene's fade held off, so a world faded out by the application is drawn too), so that pipelines,
/// buffers, uploads and the 2D drawings' first redraws are done before the world is shown. Then the field fades out.
/// <see cref="Ready"/> is raised when it starts to fade, <see cref="Ended"/> when it has gone (both from
/// <see cref="VrSession.DispatchEvents"/>, on the calling thread).
/// </para>
/// <code>
/// var vr = VrSession.Open(profile, new SessionOptions { Loading = new LoadingOptions() }); // covered from frame one
/// using (vr.Batch()) { /* load models, textures, fonts, panels */ }
/// vr.Loading.EndWhenReady();
/// </code>
/// </remarks>
public sealed class SessionLoading
{
    private readonly VrSession session;

    internal SessionLoading(VrSession session)
    {
        this.session = session;
    }

    /// <summary>Raised (by <see cref="VrSession.DispatchEvents"/>) when everything asked for is ready and warmed and the
    /// field begins to fade out.</summary>
    public event EventHandler Ready;

    /// <summary>Raised (by <see cref="VrSession.DispatchEvents"/>) when the loading display has gone.</summary>
    public event EventHandler Ended;

    /// <summary>The loading state as the session's last frame left it.</summary>
    public unsafe LoadingState State
    {
        get
        {
            var n = new NLoadingState { Size = (uint)sizeof(NLoadingState) };
            NativeCall.Check(NativeMethods.cbhmd_loading_state(session.Native, &n), "Reading the loading state");
            return new LoadingState(n);
        }
    }

    /// <summary>Whether the loading display is up (as of the last frame: a <see cref="Begin"/> counts from the frame that
    /// applies it).</summary>
    public bool IsActive => State.IsActive;

    /// <summary>
    /// Shows the loading display (a command): everything sent after this is loaded under it. A begin while the display is
    /// up changes its look and asks for loading again (a pending end is forgotten).
    /// </summary>
    /// <param name="options">How it looks and fades (null: the defaults).</param>
    public unsafe void Begin(LoadingOptions options = null)
    {
        options ??= new LoadingOptions();
        byte[] text = Encoding.UTF8.GetBytes(options.Text ?? string.Empty);
        fixed (byte* t = text)
        {
            NLoadingOptions n = options.ToNative(t, text.Length);
            NativeCall.Check(NativeMethods.cbhmd_loading_begin(session.Native, &n), "Showing the loading display");
        }
    }

    /// <summary>
    /// Ends the loading display once everything sent before this call is ready (a command): every model made (or failed),
    /// every level of detail made, every instance's waiting changes applied. Then the library warms and fades out.
    /// </summary>
    public void EndWhenReady() => NativeCall.Check(NativeMethods.cbhmd_loading_end(session.Native, 0), "Ending the loading display");

    /// <summary>
    /// Ends the loading display at once (a command): the application says it has loaded what it needs. The library still
    /// warms what stalls on first use before the field fades out.
    /// </summary>
    public void End() => NativeCall.Check(NativeMethods.cbhmd_loading_end(session.Native, 1), "Ending the loading display");

    /// <summary>Raises <see cref="Ready"/> or <see cref="Ended"/> for an event of the queue.</summary>
    internal void Dispatch(VrEvent e)
    {
        if (e.Kind == VrEventKind.LoadingReady)
        {
            Ready?.Invoke(session, EventArgs.Empty);
        }
        else if (e.Kind == VrEventKind.LoadingEnded)
        {
            Ended?.Invoke(session, EventArgs.Empty);
        }
    }
}
