using System;
using System.IO;

namespace CodeBrix.WebGpu.VR.Graphics.Loading;

/// <summary>
/// Where a model to load comes from: a file (<see cref="FromFile"/>; external .bin and image files resolve against its
/// folder), or the bytes of a stream (<see cref="FromStream"/>; external files resolve against a base directory, if
/// given). A stream is copied once, so the source can be read again (a simplified copy is made by loading again).
/// </summary>
internal sealed class ModelImportSource
{
    private ModelImportSource(string path, byte[] bytes, string baseDirectory, string name)
    {
        Path = path;
        Bytes = bytes;
        BaseDirectory = baseDirectory;
        Name = name;
    }

    /// <summary>The full path of the file, or null for a stream.</summary>
    public string Path { get; }

    /// <summary>The stream's bytes, or null for a file.</summary>
    public byte[] Bytes { get; }

    /// <summary>The folder external files resolve against (the file's folder, or the stream's base directory), or null.</summary>
    public string BaseDirectory { get; }

    /// <summary>The model's name: the file name without its extension, or the name given for a stream.</summary>
    public string Name { get; }

    /// <summary>A model file.</summary>
    /// <param name="path">The .glb or .gltf file.</param>
    /// <returns>The source.</returns>
    public static ModelImportSource FromFile(string path)
    {
        ArgumentNullException.ThrowIfNull(path);
        string fullPath = System.IO.Path.GetFullPath(path);
        return new ModelImportSource(fullPath, null, System.IO.Path.GetDirectoryName(fullPath), System.IO.Path.GetFileNameWithoutExtension(fullPath));
    }

    /// <summary>A model in a stream (read to its end now).</summary>
    /// <param name="stream">The stream, positioned at the model.</param>
    /// <param name="baseDirectory">The folder external files are read from, or null when the model has none.</param>
    /// <param name="name">The model's name (null: "model").</param>
    /// <returns>The source.</returns>
    public static ModelImportSource FromStream(Stream stream, string baseDirectory, string name)
    {
        ArgumentNullException.ThrowIfNull(stream);
        using MemoryStream copy = new MemoryStream();
        stream.CopyTo(copy);
        return new ModelImportSource(null, copy.ToArray(), baseDirectory == null ? null : System.IO.Path.GetFullPath(baseDirectory), name ?? "model");
    }
}
