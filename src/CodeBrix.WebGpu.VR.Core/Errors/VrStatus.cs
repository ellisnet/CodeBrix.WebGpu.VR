namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The status codes of the native library's C interface (<c>CBHMD_OK</c>, <c>CBHMD_ERR_*</c>).
/// </summary>
public enum VrStatus
{
    /// <summary>Success.</summary>
    Ok = 0,

    /// <summary>A wait ran out (no new frame in time).</summary>
    Timeout = 1,

    /// <summary>An argument is out of range or malformed.</summary>
    InvalidArgument = -1,

    /// <summary>A handle is 0, destroyed or of the wrong kind.</summary>
    InvalidHandle = -2,

    /// <summary>The call does not fit the session's state (closed, failed, live-only or headless-only).</summary>
    WrongState = -3,

    /// <summary>Something named does not exist (for example no frame has been published yet).</summary>
    NotFound = -4,

    /// <summary>The headset, its cameras, its controllers or its display.</summary>
    Device = -5,

    /// <summary>The headset profile is not valid.</summary>
    Profile = -6,

    /// <summary>The GPU.</summary>
    Gpu = -7,

    /// <summary>This build of the native library cannot do it.</summary>
    Unsupported = -8,

    /// <summary>An output buffer was too small (handled inside this library; never thrown).</summary>
    BufferTooSmall = -9,

    /// <summary>The native library's ABI version does not fit this managed library.</summary>
    AbiMismatch = -10,

    /// <summary>The command queue is full and nothing drains it (a headless session: step it first).</summary>
    QueueFull = -11,

    /// <summary>A bug in the native library (a panic was caught at its boundary).</summary>
    Internal = -12,
}
