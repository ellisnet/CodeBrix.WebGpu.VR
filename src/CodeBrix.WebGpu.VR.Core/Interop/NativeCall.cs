using System;
using System.Text;

namespace CodeBrix.WebGpu.VR.Interop;

/// <summary>
/// Turns the native library's statuses into exceptions and its output strings into managed ones.
/// </summary>
internal static unsafe class NativeCall
{
    /// <summary>The first buffer tried for an output string; a longer one is retried at its needed size.</summary>
    private const int FirstBuffer = 1024;

    /// <summary>
    /// Throws a <see cref="VrException"/> for a non-zero status, with the calling thread's last error text (which
    /// the native library keeps per thread, so this must run on the thread that made the failing call).
    /// <see cref="VrStatus.Timeout"/> is not an error and returns false; success returns true.
    /// </summary>
    internal static bool Check(int status, string what)
    {
        if (status == (int)VrStatus.Ok)
        {
            return true;
        }

        if (status == (int)VrStatus.Timeout)
        {
            return false;
        }

        throw new VrException((VrStatus)status, what + ": " + LastError());
    }

    /// <summary>The calling thread's last error text from the native library.</summary>
    internal static string LastError()
        => ReadString((buf, cap, len) => NativeMethods.cbhmd_last_error(buf, cap, len), LastErrorWhat);

    private const string LastErrorWhat = "the last error";

    /// <summary>A native output string written through (buf, cap, len): retried once at the needed size.</summary>
    internal delegate int StringOut(byte* buf, uint cap, uint* len);

    /// <summary>
    /// Calls <paramref name="call"/> with a buffer, and again with a buffer of the needed size if the first one was
    /// too small; throws for any other error.
    /// </summary>
    internal static string ReadString(StringOut call, string what)
    {
        byte[] buffer = new byte[FirstBuffer];
        for (int attempt = 0; attempt < 2; attempt++)
        {
            uint len = 0;
            int status;
            fixed (byte* p = buffer)
            {
                status = call(p, (uint)buffer.Length, &len);
            }

            if (status == (int)VrStatus.BufferTooSmall && attempt == 0)
            {
                buffer = new byte[len];
                continue;
            }

            if (status != (int)VrStatus.Ok)
            {
                // (Not through Check for the last error itself, which could recurse.)
                if (what == LastErrorWhat)
                {
                    return string.Empty;
                }

                Check(status, what);
            }

            return Encoding.UTF8.GetString(buffer, 0, (int)Math.Min(len, (uint)buffer.Length));
        }

        throw new VrException(VrStatus.Internal, what + ": the native library asked for a larger buffer twice");
    }

    /// <summary>A NUL-padded UTF-8 name from a fixed-size native field.</summary>
    internal static string FixedText(byte* text, int capacity)
    {
        int n = 0;
        while (n < capacity && text[n] != 0)
        {
            n++;
        }

        return Encoding.UTF8.GetString(text, n);
    }
}
