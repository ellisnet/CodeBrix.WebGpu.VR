using System;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A graphics operation failed: the native library refused a call (the message carries its reason), or a model or
/// image could not be read.
/// </summary>
public class GraphicsException : Exception
{
    /// <summary>Creates the exception.</summary>
    /// <param name="message">What went wrong.</param>
    public GraphicsException(string message)
        : base(message)
    {
    }

    /// <summary>Creates the exception with an inner cause.</summary>
    /// <param name="message">What went wrong.</param>
    /// <param name="innerException">The cause.</param>
    public GraphicsException(string message, Exception innerException)
        : base(message, innerException)
    {
    }
}
