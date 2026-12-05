using System;
using System.Threading;

namespace CodeBrix.WebGpu.VR.Animation.Native;

/// <summary>
/// Where the 2D contract's NATIVE services are answered: text
/// shaping, measuring and layout; path combining, stroking to outlines and offsetting; SVG and Lottie parsing;
/// renders and read-backs; safe-area checks; painting plans; ownership maps; releasing what the native side holds.
/// The native link (<c>Linked/LinkedDrawingNative</c>, functions #103-#121a of the C interface) is installed by a
/// module initializer when CodeBrix.WebGpu.VR.Core loads; <see cref="UnlinkedDrawingNative"/> is what answers until
/// then (and in a test that sets it), every call with a <see cref="NotSupportedException"/> that names the missing
/// native function - never a wrong answer.
/// </summary>
internal static class DrawingNative
{
    private static IDrawingNative _current = new UnlinkedDrawingNative();

    /// <summary>The services in use (the native link, installed when the assembly loads).</summary>
    public static IDrawingNative Current
    {
        get => Volatile.Read(ref _current);
        set => Volatile.Write(ref _current, value ?? throw new ArgumentNullException(nameof(value)));
    }
}
