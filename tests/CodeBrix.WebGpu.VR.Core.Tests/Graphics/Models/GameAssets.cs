using System;
using System.IO;
using System.Runtime.CompilerServices;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Loading;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Models;

/// <summary>
/// The forest game's assets (samples/ForestGame/assets in this repository), found from the test output folder by
/// walking up to the repository root; and loading helpers that make a <see cref="Model"/> without a session.
/// </summary>
internal static class GameAssets
{
    private static readonly Lazy<string> RootFolder = new Lazy<string>(FindRoot);

    /// <summary>The assets folder.</summary>
    public static string Root => RootFolder.Value;

    /// <summary>The full path of an asset.</summary>
    public static string Path(string relative) => System.IO.Path.Combine(Root, relative);

    /// <summary>Loads one asset (no session: the model has no native handle).</summary>
    public static (Model Model, ModelImportResult Result) Load(string relative, ModelLoadOptions options = null)
    {
        ModelImportResult result = ModelImport.Load(new[] { ModelImportSource.FromFile(Path(relative)) }, options ?? new ModelLoadOptions());
        return (new Model(null, 0, result.Models[0]), result);
    }

    private static string FindRoot()
    {
        // The test output folder (a build inside the repository), else this source file's folder (a build whose
        // output lies elsewhere, for example with an artifacts path).
        DirectoryInfo folder = Above(AppContext.BaseDirectory) ?? Above(SourceFolder());
        if (folder == null)
        {
            throw new DirectoryNotFoundException("The repository root (the folder of CodeBrix.WebGpu.VR.slnx) was not found above " + AppContext.BaseDirectory + ".");
        }

        return System.IO.Path.Combine(folder.FullName, "samples", "ForestGame", "assets");
    }

    private static DirectoryInfo Above(string start)
    {
        DirectoryInfo folder = string.IsNullOrEmpty(start) ? null : new DirectoryInfo(start);
        while (folder != null && !File.Exists(System.IO.Path.Combine(folder.FullName, "CodeBrix.WebGpu.VR.slnx")))
        {
            folder = folder.Parent;
        }

        return folder;
    }

    private static string SourceFolder([CallerFilePath] string file = null) => System.IO.Path.GetDirectoryName(file);
}
