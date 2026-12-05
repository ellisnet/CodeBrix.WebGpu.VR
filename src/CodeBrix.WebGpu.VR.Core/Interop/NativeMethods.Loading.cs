using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

/// <summary>
/// The functions of ABI 1.4: the loading display (#123-#125), the font of the library's own text (#126) and a font's
/// variation axes (#127).
/// </summary>
internal static unsafe partial class NativeMethods
{
    [LibraryImport(Library)]
    internal static partial int cbhmd_loading_begin(SessionSafeHandle s, NLoadingOptions* options);

    [LibraryImport(Library)]
    internal static partial int cbhmd_loading_end(SessionSafeHandle s, uint mode);

    [LibraryImport(Library)]
    internal static partial int cbhmd_loading_state(SessionSafeHandle s, NLoadingState* state);

    [LibraryImport(Library)]
    internal static partial int cbhmd_interface_font_set(SessionSafeHandle s, ulong font);

    [LibraryImport(Library)]
    internal static partial int cbhmd_font_axes(ulong font, NFontAxis* axes, uint cap, uint* count);
}
