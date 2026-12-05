using System;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// A failure reported by the native library, with its status and the reason the library gave.
/// </summary>
public class VrException : Exception
{
    /// <summary>
    /// Creates an exception for <paramref name="status"/> with the native library's explanation.
    /// </summary>
    /// <param name="status">The status the native call returned.</param>
    /// <param name="message">The explanation (the native library's last error text, or this library's).</param>
    public VrException(VrStatus status, string message)
        : base(message)
    {
        Status = status;
    }

    /// <summary>
    /// The status the native call returned.
    /// </summary>
    public VrStatus Status { get; }
}
