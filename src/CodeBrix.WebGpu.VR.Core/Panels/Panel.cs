using System;
using System.Threading;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// A flat picture shown in the world, in front of the head, lazily following the gaze or on a controller: a
/// textured, alpha-blended rectangle (the one primitive for anything shown as a picture: text, scores, menus).
/// </summary>
/// <remarks>
/// <para>
/// Made by <see cref="SessionPanels.Create"/>; hidden until it has content (<see cref="SetPixels"/>). Every member
/// is a command: it is checked at once (a bad argument throws) and applied by the native frame loop between frames
/// (inside a <see cref="VrSession.Batch"/> together with the batch's other commands).
/// </para>
/// <para>
/// <see cref="Dispose"/> destroys the panel; using it afterwards throws <see cref="VrException"/> with
/// <see cref="VrStatus.InvalidHandle"/>. A panel needs no finalizer: it lives in its session and goes with it.
/// </para>
/// </remarks>
public sealed partial class Panel : IDisposable
{
    private readonly VrSession session;
    private PanelPlacement placement;
    private bool visible = true;
    private int disposed;

    internal Panel(VrSession session, ulong handle, PanelPlacement placement)
    {
        this.session = session;
        Handle = handle;
        this.placement = placement;
    }

    /// <summary>The panel's native handle (bits 56-63 its kind, 32-55 a generation, 0-31 a slot).</summary>
    public ulong Handle { get; }

    /// <summary>Where it is and how big; setting it moves the panel (a command).</summary>
    public PanelPlacement Placement
    {
        get => placement;
        set
        {
            Interop.NPanelPlacement n = value.ToNative();
            unsafe
            {
                NativeCall.Check(NativeMethods.cbhmd_panel_place(session.Native, Handle, &n), "Placing a panel");
            }

            placement = value;
        }
    }

    /// <summary>Whether it is shown (once it has content); setting it is a command.</summary>
    public bool Visible
    {
        get => visible;
        set
        {
            NativeCall.Check(NativeMethods.cbhmd_panel_visible_set(session.Native, Handle, Interop.Native.Flag(value)), "Showing or hiding a panel");
            visible = value;
        }
    }

    /// <summary>Whether its content has reached the frame loop (false until the first picture is applied).</summary>
    public bool IsReady => session.ResourceStatus(Handle) == 2;

    /// <summary>
    /// The panel's content: an RGBA8 picture of <paramref name="width"/> x <paramref name="height"/> pixels, sRGB
    /// colour, straight (not premultiplied) alpha, rows top first, pixel (0, 0) the top-left corner seen from the
    /// front, <paramref name="stride"/> bytes a row (0: tightly packed, 4 x width). With <paramref name="dirty"/>,
    /// <paramref name="rgba"/> holds only that rectangle (its rows <paramref name="stride"/> apart, or packed) and
    /// only it is uploaded; a new size makes a new texture. The pixels are copied before this returns.
    /// </summary>
    /// <param name="rgba">The pixels.</param>
    /// <param name="width">The picture's width, 1 to 8192.</param>
    /// <param name="height">The picture's height, 1 to 8192.</param>
    /// <param name="dirty">The part that changed, or null for all of it.</param>
    /// <param name="stride">Bytes a row of <paramref name="rgba"/> (0: packed).</param>
    /// <exception cref="VrException">The sizes do not fit (<see cref="VrStatus.InvalidArgument"/>) or the panel is
    /// destroyed (<see cref="VrStatus.InvalidHandle"/>).</exception>
    public unsafe void SetPixels(ReadOnlySpan<byte> rgba, int width, int height, PixelRect? dirty = null, int stride = 0)
    {
        if (width <= 0 || height <= 0 || stride < 0)
        {
            throw new VrException(VrStatus.InvalidArgument, "A panel picture's width and height must be above 0 and its stride 0 or more.");
        }

        NPixelRect rect = default;
        if (dirty.HasValue)
        {
            PixelRect d = dirty.Value;
            if (d.X < 0 || d.Y < 0 || d.Width <= 0 || d.Height <= 0)
            {
                throw new VrException(VrStatus.InvalidArgument, "The dirty rectangle must have a positive size inside the picture.");
            }

            rect = new NPixelRect { X = (uint)d.X, Y = (uint)d.Y, Width = (uint)d.Width, Height = (uint)d.Height };
        }

        OnOtherContent();
        fixed (byte* p = rgba)
        {
            NativeCall.Check(
                NativeMethods.cbhmd_panel_pixels_set(session.Native, Handle, (uint)width, (uint)height, dirty.HasValue ? &rect : null, p, (ulong)rgba.Length, (uint)stride),
                "Setting a panel's pixels");
        }
    }

    /// <summary>
    /// The panel's content: a TEXTURE (straight alpha), shown as it is and as it changes (a command). Ray hits report
    /// pixels of its size.
    /// </summary>
    /// <param name="texture">The texture (not one of a model's own textures).</param>
    public void SetTexture(Graphics.GpuTexture texture)
    {
        ArgumentNullException.ThrowIfNull(texture);
        texture.ThrowIfDisposed();
        if (texture.IsModelTexture)
        {
            throw new ArgumentException("A model's own texture cannot be a panel's content: it lives inside its model.", nameof(texture));
        }

        SetTextureHandle(texture.Handle);
    }

    /// <summary>The panel's content: an ANIMATED texture, its frames following the session's clock (a command).</summary>
    /// <param name="texture">The animated texture.</param>
    public void SetTexture(Graphics.AnimatedTexture texture)
    {
        ArgumentNullException.ThrowIfNull(texture);
        texture.ThrowIfDisposed();
        SetTextureHandle(texture.Handle);
    }

    /// <summary>The panel's content: a text texture (a command).</summary>
    /// <param name="texture">The text texture.</param>
    public void SetTexture(Graphics.Text.TextTexture texture)
    {
        ArgumentNullException.ThrowIfNull(texture);
        SetTexture(texture.Texture);
    }

    private void SetTextureHandle(ulong texture)
    {
        OnOtherContent();
        NativeCall.Check(NativeMethods.cbhmd_panel_texture_set(session.Native, Handle, texture), "Setting a panel's texture");
    }

    // The panel shows something else now (or goes away): the 2D drawing layer (Animation/Native/Linked) forgets the
    //  drawings it showed; without the 2D contract this compiles to nothing.
    partial void OnOtherContent();

    /// <summary>
    /// Destroys the panel (a command; the handle is invalid at once). Idempotent; after its session has closed it
    /// does nothing.
    /// </summary>
    public void Dispose()
    {
        if (Interlocked.Exchange(ref disposed, 1) != 0 || session.IsClosed)
        {
            return;
        }

        OnOtherContent();

        try
        {
            NativeCall.Check(NativeMethods.cbhmd_destroy(session.Native, Handle), "Destroying a panel");
        }
        catch (ObjectDisposedException)
        {
            // The session closed meanwhile: the panel went with it.
        }
        catch (VrException ex) when (ex.Status == VrStatus.WrongState)
        {
            // The session failed or is closing: the panel goes with it.
        }
    }
}
