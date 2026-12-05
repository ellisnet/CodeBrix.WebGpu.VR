using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Facts about the loaded native library (<c>libcodebrix_hmd.so</c>), and process-wide native settings.
/// </summary>
/// <remarks>
/// The first use of any member loads the library (see the remarks of this assembly's library loading in
/// <c>Interop/NativeLibraryLoader.cs</c>: the environment variable <c>CODEBRIX_HMD_NATIVE_LIBRARY</c>, then the
/// application's <c>runtimes/linux-x64/native/</c> and base folders, then the runtime's own probing of the
/// CodeBrix.WebGpu.VR.LinuxX64 package's asset) and checks its ABI version.
/// </remarks>
public static unsafe class VrNative
{
    /// <summary>
    /// The ABI version this managed library is written for, as <c>(major &lt;&lt; 16) | minor</c> (1.3).
    /// </summary>
    public const uint ExpectedAbiVersion = (NativeLibraryLoader.AbiMajor << 16) | NativeLibraryLoader.AbiMinor;

    /// <summary>
    /// The loaded library's ABI version, <c>(major &lt;&lt; 16) | minor</c>.
    /// </summary>
    /// <exception cref="System.DllNotFoundException">The library was not found.</exception>
    /// <exception cref="VrException">Its ABI version does not fit (<see cref="VrStatus.AbiMismatch"/>).</exception>
    public static uint AbiVersion
    {
        get
        {
            NativeLibraryLoader.EnsureLoaded();
            return NativeMethods.cbhmd_abi_version();
        }
    }

    /// <summary>
    /// One line about the loaded library's build: its crate version, the wgpu version, the target, the build
    /// profile and the build stamp (the content hash of the source a shipped library was built from). For people
    /// (logs, support), not for parsing.
    /// </summary>
    public static string BuildInfo
    {
        get
        {
            NativeLibraryLoader.EnsureLoaded();
            return NativeCall.ReadString((buf, cap, len) => NativeMethods.cbhmd_build_info(buf, cap, len), "Reading the build information");
        }
    }

    /// <summary>
    /// Sets which native log lines become <see cref="VrEventKind.Log"/> events (in every session of the process):
    /// those of <paramref name="level"/> or more important (0 errors .. 4 everything; 2, information, by default).
    /// </summary>
    /// <param name="level">0 error, 1 warning, 2 information, 3 debug, 4 trace.</param>
    /// <exception cref="VrException">The level is not 0 to 4.</exception>
    public static void SetLogLevel(int level)
    {
        NativeLibraryLoader.EnsureLoaded();
        NativeCall.Check(NativeMethods.cbhmd_log_level_set(level < 0 ? uint.MaxValue : (uint)level), "Setting the log level");
    }
}
