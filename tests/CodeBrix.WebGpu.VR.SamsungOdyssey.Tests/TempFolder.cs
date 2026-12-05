using System;
using System.IO;

namespace CodeBrix.WebGpu.VR.SamsungOdyssey.Tests;

/// <summary>
/// A fresh, empty folder under the system temporary folder, deleted with everything in it on dispose.
/// </summary>
internal sealed class TempFolder : IDisposable
{
    public TempFolder()
    {
        Path = System.IO.Path.Combine(
            System.IO.Path.GetTempPath(), "CodeBrix.WebGpu.VR.SamsungOdyssey.Tests-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(Path);
    }

    public string Path { get; }

    public string Combine(string fileName) => System.IO.Path.Combine(Path, fileName);

    public void Dispose()
    {
        if (Directory.Exists(Path))
        {
            Directory.Delete(Path, true);
        }
    }
}
