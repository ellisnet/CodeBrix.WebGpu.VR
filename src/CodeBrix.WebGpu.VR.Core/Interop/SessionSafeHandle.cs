using System;
using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

/// <summary>
/// The native session (<c>CbhmdSession*</c>) as a safe handle.
/// </summary>
/// <remarks>
/// Releasing the handle calls <c>cbhmd_session_close</c>, which ends the session cleanly (a live one: display
/// closed, tracking stopped, devices released) and frees it. Because it is a <see cref="SafeHandle"/>: a call in
/// progress on another thread holds a reference, so the session is closed only after that call returns; a call
/// after the close throws <see cref="ObjectDisposedException"/> without reaching native code; and a session that
/// the application forgot to dispose is still closed by the handle's critical finalizer (never leaked, never
/// closed twice).
/// </remarks>
internal sealed class SessionSafeHandle : SafeHandle
{
    /// <summary>
    /// An empty handle; the interop marshaller fills it from <c>cbhmd_session_open*</c>'s out-parameter.
    /// </summary>
    public SessionSafeHandle()
        : base(IntPtr.Zero, true)
    {
    }

    /// <inheritdoc/>
    public override bool IsInvalid => handle == IntPtr.Zero;

    /// <inheritdoc/>
    protected override bool ReleaseHandle()
        => NativeMethods.cbhmd_session_close(handle) == (int)VrStatus.Ok;
}
