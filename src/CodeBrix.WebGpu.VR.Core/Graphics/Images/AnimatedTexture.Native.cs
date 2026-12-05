using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>The native half of the animated texture: a texture handle whose picture follows the session's clock.</summary>
/// <remarks>
/// Every frame is uploaded once when the command that makes it is applied (a large animation costs that frame some
/// milliseconds); a frame change is one GPU copy. Its picture follows the session's clock from the frame it is applied
/// in: <see cref="GetFrameIndex"/> of the time since then is the frame shown.
/// </remarks>
public sealed partial class AnimatedTexture : GraphicsResource
{
    internal AnimatedTexture(VrSession session, ulong handle, string label)
        : base(session, handle, label)
    {
    }

    /// <summary>Whether the native side has uploaded it.</summary>
    public bool IsReady => !IsDisposed && Session.ResourceStatus(Handle) == 2;

    /// <summary>Shows the animation from its first frame again, from the frame this is applied in (a command; VR addition).</summary>
    public void Restart() => SendLoop(true);

    partial void OnLoopModeChanged()
    {
        if (Handle == 0 || Session == null)
        {
            return;
        }

        SendLoop(false);
    }

    private void SendLoop(bool restart)
    {
        ThrowIfDisposed();
        NativeCall.Check(NativeMethods.cbhmd_animated_texture_loop_set(Session.Native, Handle, (uint)LoopMode, Interop.Native.Flag(restart)), "Setting an animated texture's loop");
    }
}
