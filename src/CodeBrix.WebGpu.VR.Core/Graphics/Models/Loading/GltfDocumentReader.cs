using System;
using System.IO;
using Schema = CodeBrix.Graphics3D.Gltf2.Schema2;
using ValidationMode = CodeBrix.Graphics3D.Gltf2.Validation.ValidationMode;

namespace CodeBrix.WebGpu.VR.Graphics.Loading;

/// <summary>
/// Reads a glTF 2.0 document (a .glb, or a .gltf with its external .bin and image files) with CodeBrix.Graphics3D.Gltf2
/// at the requested validation level. Under <see cref="ModelValidation.TryFix" /> a document that fails validation is
/// read once more without validation (many exporters write small spec violations, such as a scene root that is another
/// node's child); the validation message becomes a model warning.
/// </summary>
internal static class GltfDocumentReader
{
    /// <summary>Reads the document a source names.</summary>
    /// <param name="source">The file or stream.</param>
    /// <param name="validation">The validation level.</param>
    /// <param name="validationWarning">The warning when validation was skipped after a failure, else null.</param>
    /// <returns>The document.</returns>
    /// <exception cref="FileNotFoundException">The file does not exist.</exception>
    /// <exception cref="InvalidDataException">The bytes are not a glTF 2.0 model the reader accepts (the message says why).</exception>
    public static Schema.ModelRoot Read(ModelImportSource source, ModelValidation validation, out string validationWarning)
    {
        if (source.Path != null)
        {
            if (!File.Exists(source.Path)) throw new FileNotFoundException("The model file does not exist.", source.Path);
            string fullPath = source.Path;
            return Read(mode => Schema.ModelRoot.Load(fullPath, new Schema.ReadSettings { Validation = mode }), validation, "'" + source.Path + "'", out validationWarning);
        }

        byte[] bytes = source.Bytes;
        string baseDirectory = source.BaseDirectory;
        return Read(
            mode =>
            {
                using MemoryStream stream = new MemoryStream(bytes, false);
                Schema.ReadContext context = baseDirectory != null
                    ? Schema.ReadContext.CreateFromDirectory(new DirectoryInfo(baseDirectory))
                    : Schema.ReadContext.Create(asset => throw new FileNotFoundException("The model refers to the external file '" + asset + "', but no base directory was given."));
                return context.WithSettingsFrom(new Schema.ReadSettings { Validation = mode }).ReadSchema2(stream);
            },
            validation,
            source.Name == null ? "stream" : "'" + source.Name + "'",
            out validationWarning);
    }

    private static Schema.ModelRoot Read(Func<ValidationMode, Schema.ModelRoot> read, ModelValidation validation, string what, out string validationWarning)
    {
        validationWarning = null;
        try
        {
            return read(Map(validation));
        }
        catch (Exception exception) when (exception is not OutOfMemoryException)
        {
            if (validation == ModelValidation.TryFix && exception is CodeBrix.Graphics3D.Gltf2.Validation.ModelException)
            {
                try
                {
                    Schema.ModelRoot root = read(ValidationMode.Skip);
                    validationWarning = "The file failed glTF validation and was read without it: " + exception.Message;
                    return root;
                }
                catch (Exception retry) when (retry is not OutOfMemoryException)
                {
                    throw new InvalidDataException("The glTF model " + what + " could not be read: " + exception.Message + " (reading it without validation failed too: " + retry.Message + ")", exception);
                }
            }

            throw new InvalidDataException("The glTF model " + what + " could not be read: " + exception.Message, exception);
        }
    }

    private static ValidationMode Map(ModelValidation validation) => validation switch
    {
        ModelValidation.Strict => ValidationMode.Strict,
        ModelValidation.Skip => ValidationMode.Skip,
        _ => ValidationMode.TryFix,
    };
}
