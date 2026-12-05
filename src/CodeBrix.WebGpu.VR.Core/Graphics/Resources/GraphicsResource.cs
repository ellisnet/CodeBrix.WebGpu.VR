using System;
using System.Threading;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// The base of every object that names something in the native scene of a session (a texture, a mesh, a material, a
/// model, an instance, a ground): a 64-bit native <see cref="Handle"/> and the session it belongs to.
/// </summary>
/// <remarks>
/// <para>
/// The session tracks each one from creation to <see cref="Dispose"/> (as source A's graphics context tracks its
/// resources): an object the application no longer references stays in the scene - an instance stays drawn - until it
/// is disposed or the session closes. There is no finalizer, so nothing ever disappears because the garbage collector
/// ran.
/// </para>
/// <para>
/// <see cref="Dispose"/> queues the native destroy (a command; the handle is invalid at once). Idempotent; after the
/// session has closed it does nothing (the object went with the session).
/// </para>
/// </remarks>
public abstract class GraphicsResource : IDisposable
{
    private int disposed;

    private protected GraphicsResource(VrSession session, ulong handle, string label)
    {
        Session = session;
        Handle = handle;
        Label = label;
        session?.Track(this);
    }

    /// <summary>The native handle (bits 56-63 its kind, 32-55 a generation, 0-31 a slot); 0 for an object that has
    /// no handle of its own (a model's texture, which lives inside its model).</summary>
    public ulong Handle { get; }

    /// <summary>The label given at creation, or null.</summary>
    public string Label { get; }

    /// <summary>True once <see cref="Dispose"/> was called (or the session closed).</summary>
    public bool IsDisposed => Volatile.Read(ref disposed) != 0 || (Session != null && Session.IsClosed);

    /// <summary>The session the object belongs to.</summary>
    internal VrSession Session { get; }

    /// <summary>Destroys the native object (a command). Safe to call twice.</summary>
    public void Dispose()
    {
        if (Interlocked.Exchange(ref disposed, 1) != 0)
        {
            return;
        }

        Session?.Untrack(this);
        OnDisposing();
        if (Handle == 0 || Session == null || Session.IsClosed)
        {
            return;
        }

        try
        {
            NativeCall.Check(NativeMethods.cbhmd_destroy(Session.Native, Handle), "Destroying " + GetType().Name);
        }
        catch (ObjectDisposedException)
        {
            // The session closed meanwhile: the object went with it.
        }
        catch (VrException ex) when (ex.Status is VrStatus.WrongState or VrStatus.InvalidHandle)
        {
            // The session failed or is closing, or a parent took the object with it (a model's instances).
        }
    }

    /// <summary>Called once by <see cref="Dispose"/> before the native destroy (C#-side bookkeeping).</summary>
    private protected virtual void OnDisposing()
    {
    }

    /// <summary>Throws <see cref="ObjectDisposedException"/> when the object was disposed or its session closed.</summary>
    internal void ThrowIfDisposed() => ObjectDisposedException.ThrowIf(IsDisposed, this);

    /// <summary>The type name and label.</summary>
    /// <returns>For example <c>GpuTexture 'bark'</c>.</returns>
    public override string ToString() => GetType().Name + (Label == null ? string.Empty : " '" + Label + "'") + (IsDisposed ? " (disposed)" : string.Empty);
}
