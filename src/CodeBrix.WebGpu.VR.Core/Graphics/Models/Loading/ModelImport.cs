using System;
using System.Collections.Generic;
using Schema = CodeBrix.Graphics3D.Gltf2.Schema2;

namespace CodeBrix.WebGpu.VR.Graphics.Loading;

/// <summary>What <see cref="ModelImport" /> produces: the CPU side of each model and the blob that holds them all.</summary>
internal sealed class ModelImportResult
{
    /// <summary>Creates the result.</summary>
    /// <param name="models">The models' content, in the order of the sources.</param>
    /// <param name="blob">The model data blob (CBMD 1.0) holding exactly those models, in that order, and their textures.</param>
    /// <param name="textures">The textures in the blob, in blob order (model textures: handle 0).</param>
    public ModelImportResult(IReadOnlyList<ModelContent> models, byte[] blob, IReadOnlyList<GpuTexture> textures)
    {
        Models = models;
        Blob = blob;
        Textures = textures;
    }

    /// <summary>The models' content, in the order of the sources.</summary>
    public IReadOnlyList<ModelContent> Models { get; }

    /// <summary>The model data blob holding exactly <see cref="Models" /> and their textures.</summary>
    public byte[] Blob { get; }

    /// <summary>The textures in the blob, in blob order.</summary>
    public IReadOnlyList<GpuTexture> Textures { get; }
}

/// <summary>
/// The managed half of model loading: glTF documents read by CodeBrix.Graphics3D.Gltf2, converted by the glTF loader
/// (<see cref="GltfModelLoader" />), textures decoded by CodeBrix.Imaging, simplified when the
/// options ask for it, and written as ONE model data blob that the native library loads on its loading thread. Runs on
/// the calling thread (any thread); nothing here touches the native library.
/// </summary>
internal static class ModelImport
{
    /// <summary>Loads one or more models into one blob (textures that several of them name by file are stored once).</summary>
    /// <param name="sources">The models.</param>
    /// <param name="options">The options (null: the defaults).</param>
    /// <returns>The models' content and the blob.</returns>
    /// <exception cref="ArgumentException">No source was given.</exception>
    /// <exception cref="System.IO.FileNotFoundException">A model file does not exist.</exception>
    /// <exception cref="System.IO.InvalidDataException">A file is not a glTF 2.0 model the reader accepts (the message says why).</exception>
    internal static ModelImportResult Load(IReadOnlyList<ModelImportSource> sources, ModelLoadOptions options)
    {
        ArgumentNullException.ThrowIfNull(sources);
        if (sources.Count == 0) throw new ArgumentException("Give at least one model to load.", nameof(sources));
        options ??= new ModelLoadOptions();
        SharedTextures textures = new SharedTextures();
        List<ModelContent> models = new List<ModelContent>(sources.Count);
        foreach (ModelImportSource source in sources)
        {
            ArgumentNullException.ThrowIfNull(source, nameof(sources));
            Schema.ModelRoot root = GltfDocumentReader.Read(source, options.Validation, out string validationWarning);
            ModelContent content = GltfModelLoader.Load(root, source.Name, source.Path, source.BaseDirectory, options, validationWarning, textures);
            content.Source = source;
            content.Options = options;
            if (options.SimplifyCell > 0f)
            {
                MeshSimplifier.Simplify(content, options.SimplifyCell);
                content.Label += " (simplified)";
            }

            models.Add(content);
        }

        byte[] blob = CbmdConversion.Write(models, textures);
        return new ModelImportResult(models, blob, textures.Textures);
    }

    /// <summary>
    /// A simplified copy of a loaded model (<see cref="MeshSimplifier" />, cubes of <paramref name="cellSize" />): the
    /// model is read again from its file (or the copy of its stream) and simplified, so its textures need not be kept
    /// in memory meanwhile (a <see cref="ModelLoadOptions.TextureCache" /> saves decoding them again).
    /// </summary>
    /// <param name="source">The loaded model's content.</param>
    /// <param name="cellSize">The cube size (above 0).</param>
    /// <returns>The copy's content and its blob.</returns>
    /// <exception cref="ArgumentOutOfRangeException"><paramref name="cellSize" /> is not above 0.</exception>
    internal static ModelImportResult Simplify(ModelContent source, float cellSize)
    {
        ArgumentNullException.ThrowIfNull(source);
        if (!(cellSize > 0f)) throw new ArgumentOutOfRangeException(nameof(cellSize), cellSize, "The cell size must be above 0 (metres).");
        ModelLoadOptions options = (source.Options ?? new ModelLoadOptions()).Clone();
        options.SimplifyCell = cellSize;
        return Load(new[] { source.Source }, options);
    }
}
