using System;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

/// <summary>
/// Finds and loads the native library (<c>libcodebrix_hmd.so</c>) and checks its ABI version, once per process.
/// </summary>
/// <remarks>
/// <para>
/// Where the library is looked for, in this order (the first that loads wins):
/// </para>
/// <list type="number">
/// <item><description>the file the environment variable <c>CODEBRIX_HMD_NATIVE_LIBRARY</c> names (a full path):
/// the development loop, for example a library built from the working tree at
/// <c>hmd-native-tools/target/release/libcodebrix_hmd.so</c>; when the variable is set and the file does not load,
/// that is an error (nothing else is tried, so a test never silently runs against another library);</description></item>
/// <item><description><c>runtimes/linux-x64/native/libcodebrix_hmd.so</c> under the application's base folder:
/// what a ProjectReference to the CodeBrix.WebGpu.VR.LinuxX64 project, or a build for any runtime, puts there;</description></item>
/// <item><description><c>libcodebrix_hmd.so</c> in the application's base folder (a build or publish for
/// <c>linux-x64</c>);</description></item>
/// <item><description>the runtime's own probing for this assembly: what an application that references the
/// CodeBrix.WebGpu.VR.LinuxX64 package gets from the package's runtime asset through its deps.json.</description></item>
/// </list>
/// <para>
/// Then the ABI version is checked: the library's major version must equal <see cref="AbiMajor"/> and its minor
/// must be at least <see cref="AbiMinor"/>; otherwise every use throws <see cref="VrException"/> with
/// <see cref="VrStatus.AbiMismatch"/>, naming both versions.
/// </para>
/// </remarks>
internal static class NativeLibraryLoader
{
    /// <summary>The environment variable that names the library file to load (development and tests).</summary>
    internal const string EnvironmentVariable = "CODEBRIX_HMD_NATIVE_LIBRARY";

    /// <summary>The library's file name on Linux.</summary>
    internal const string FileName = "libcodebrix_hmd.so";

    /// <summary>The ABI major version this managed library is written for.</summary>
    internal const uint AbiMajor = 1;

    /// <summary>The lowest ABI minor version this managed library needs.</summary>
    internal const uint AbiMinor = 8;

    private static readonly object Gate = new object();
    private static bool resolverSet;
    private static Exception failure;
    private static bool checkedAbi;

    /// <summary>
    /// Makes sure the library is loaded and of a fitting ABI version; throws (every time) if it is not.
    /// </summary>
    internal static void EnsureLoaded()
    {
        lock (Gate)
        {
            if (!resolverSet)
            {
                NativeLibrary.SetDllImportResolver(typeof(NativeLibraryLoader).Assembly, Resolve);
                resolverSet = true;
            }

            if (failure != null)
            {
                throw failure;
            }

            if (checkedAbi)
            {
                return;
            }

            uint abi;
            try
            {
                abi = NativeMethods.cbhmd_abi_version();
            }
            catch (DllNotFoundException ex)
            {
                failure = new DllNotFoundException(
                    "The native library " + FileName + " was not found. An application gets it from the "
                    + "CodeBrix.WebGpu.VR.LinuxX64 package (runtimes/linux-x64/native/); for development, set the "
                    + "environment variable " + EnvironmentVariable + " to the full path of a " + FileName + ". "
                    + ex.Message,
                    ex);
                throw failure;
            }

            uint major = abi >> 16;
            uint minor = abi & 0xffff;
            if (major != AbiMajor || minor < AbiMinor)
            {
                failure = new VrException(
                    VrStatus.AbiMismatch,
                    "The native library " + FileName + " implements C interface version " + major + "." + minor
                    + "; this CodeBrix.WebGpu.VR.Core needs version " + AbiMajor + "." + AbiMinor
                    + " (the same major version, at least this minor). Use the CodeBrix.WebGpu.VR.LinuxX64 package "
                    + "of the same release.");
                throw failure;
            }

            checkedAbi = true;
        }
    }

    private static IntPtr Resolve(string libraryName, Assembly assembly, DllImportSearchPath? searchPath)
    {
        if (libraryName != NativeMethods.Library)
        {
            return IntPtr.Zero;
        }

        string fromEnvironment = Environment.GetEnvironmentVariable(EnvironmentVariable);
        if (!string.IsNullOrEmpty(fromEnvironment))
        {
            // An explicit choice: load exactly that file or fail (with the loader's reason).
            return NativeLibrary.Load(fromEnvironment);
        }

        string baseFolder = AppContext.BaseDirectory;
        foreach (string candidate in new[]
                 {
                     Path.Combine(baseFolder, "runtimes", "linux-x64", "native", FileName),
                     Path.Combine(baseFolder, FileName),
                 })
        {
            if (File.Exists(candidate) && NativeLibrary.TryLoad(candidate, out IntPtr loaded))
            {
                return loaded;
            }
        }

        return NativeLibrary.TryLoad(libraryName, assembly, searchPath, out IntPtr probed) ? probed : IntPtr.Zero;
    }
}
