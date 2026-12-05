using System;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

public sealed partial class GpuTexture
{
    /// <summary>Whether the native side has made and uploaded it (a model's texture: whether its model is ready).</summary>
    public bool IsReady => Handle != 0 ? !IsDisposed && Session.ResourceStatus(Handle) == 2 : true;

    /// <summary>
    /// Rewrites pixels of the texture (a command): RGBA8 rows top first, as the texture was made; with
    /// <paramref name="region"/> only that rectangle (<paramref name="rgba"/> holds just it), else all of it. The mip
    /// chain is made again.
    /// </summary>
    /// <param name="region">The rectangle, or null for the whole texture.</param>
    /// <param name="rgba">The pixels.</param>
    /// <exception cref="InvalidOperationException">It is one of a model's textures.</exception>
    /// <exception cref="VrException">The rectangle or the pixels do not fit.</exception>
    public unsafe void Update(PixelRect? region, ReadOnlySpan<byte> rgba)
    {
        if (IsModelTexture)
        {
            throw new InvalidOperationException("A model's texture lives inside its model and cannot be rewritten.");
        }

        ThrowIfDisposed();
        PixelRect r = region ?? new PixelRect(0, 0, Width, Height);
        if (r.X < 0 || r.Y < 0 || r.Width <= 0 || r.Height <= 0 || r.X + r.Width > Width || r.Y + r.Height > Height)
        {
            throw new VrException(VrStatus.InvalidArgument, "The rectangle must lie inside the texture.");
        }

        NPixelRect n = new NPixelRect { X = (uint)r.X, Y = (uint)r.Y, Width = (uint)r.Width, Height = (uint)r.Height };
        fixed (byte* p = rgba)
        {
            NativeCall.Check(NativeMethods.cbhmd_texture_update(Session.Native, Handle, &n, p, (ulong)rgba.Length, 0), "Updating a texture");
        }
    }
}
