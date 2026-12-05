using System;
using System.IO;
using System.Runtime.CompilerServices;
using CodeBrix.WebGpu.VR.Graphics.Text;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Text;

/// <summary>
/// The Doto font of the test assets (tests/assets/fonts/Doto in this repository; OFL 1.1, a test asset only, never
/// packed), found from the test output folder by walking up to the repository root.
/// </summary>
internal static class TextAssets
{
    private static readonly Lazy<string> RootFolder = new Lazy<string>(FindRoot);
    private static readonly Lazy<Font> DotoFont = new Lazy<Font>(() => Font.FromFile(DotoPath));

    /// <summary>The repository root (the folder of CodeBrix.WebGpu.VR.slnx).</summary>
    public static string Root => RootFolder.Value;

    /// <summary>Doto Regular (the static instance the native crate's own Doto tests read).</summary>
    public static string DotoPath => Path.Combine(Root, "tests", "assets", "fonts", "Doto", "static", "Doto-Regular.ttf");

    /// <summary>The variable Doto font file (the one the forest game ships).</summary>
    public static string DotoVariablePath => Path.Combine(Root, "tests", "assets", "fonts", "Doto", "Doto-VariableFont_ROND,wght.ttf");

    /// <summary>Doto Regular, read once.</summary>
    public static Font Doto => DotoFont.Value;

    /// <summary>The folder proof images are written to, outside the repository: the folder the environment variable
    /// CODEBRIX_VR_PROOFS names, else codebrix-webgpu-vr-csharp-proofs in the system's temporary folder.</summary>
    public static string CaptureFolder
    {
        get
        {
            string named = Environment.GetEnvironmentVariable("CODEBRIX_VR_PROOFS");
            string folder = string.IsNullOrWhiteSpace(named) ? Path.Combine(Path.GetTempPath(), "codebrix-webgpu-vr-csharp-proofs") : named;
            Directory.CreateDirectory(folder);
            return folder;
        }
    }

    private static string FindRoot()
    {
        DirectoryInfo folder = Above(AppContext.BaseDirectory) ?? Above(SourceFolder());
        if (folder == null)
        {
            throw new DirectoryNotFoundException("The repository root (the folder of CodeBrix.WebGpu.VR.slnx) was not found above " + AppContext.BaseDirectory + ".");
        }

        return folder.FullName;
    }

    private static DirectoryInfo Above(string start)
    {
        DirectoryInfo folder = string.IsNullOrEmpty(start) ? null : new DirectoryInfo(start);
        while (folder != null && !File.Exists(Path.Combine(folder.FullName, "CodeBrix.WebGpu.VR.slnx")))
        {
            folder = folder.Parent;
        }

        return folder;
    }

    private static string SourceFolder([CallerFilePath] string file = null) => Path.GetDirectoryName(file);
}
