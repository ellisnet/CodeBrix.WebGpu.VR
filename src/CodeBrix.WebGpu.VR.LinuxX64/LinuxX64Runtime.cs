namespace CodeBrix.WebGpu.VR.LinuxX64;

/// <summary>
/// Names of the Linux x64 runtime this package targets and of the native library it carries.
/// </summary>
/// <remarks>
/// The package places the native library in the standard NuGet <c>runtimes/linux-x64/native/</c> folder, with
/// its licence text beside it, so NuGet copies both into the output of an application that runs on Linux x64:
/// under <c>runtimes/linux-x64/native/</c> in a build for any runtime, directly into the output folder in a
/// build or publish for <c>linux-x64</c>.
/// </remarks>
public static class LinuxX64Runtime
{
    /// <summary>
    /// The .NET runtime identifier of the platform this package supports: <c>linux-x64</c>.
    /// </summary>
    public const string RuntimeIdentifier = "linux-x64";

    /// <summary>
    /// The file name of the native library: <c>libcodebrix_hmd.so</c>. It talks to the headset, its cameras and
    /// its controllers, tracks them, and renders through WebGPU.
    /// </summary>
    public const string NativeLibraryFileName = "libcodebrix_hmd.so";

    /// <summary>
    /// The file name of the licence text that ships beside the native library: <c>LICENSE-CodeBrixHmd.txt</c>.
    /// It covers the native library and the third-party code compiled into it.
    /// </summary>
    public const string NativeLibraryLicenseFileName = "LICENSE-CodeBrixHmd.txt";
}
