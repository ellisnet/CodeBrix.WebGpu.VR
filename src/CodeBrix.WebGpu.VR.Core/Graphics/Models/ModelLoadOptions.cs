using System;
using System.Collections.Generic;
using CodeBrix.WebGpu.VR.Graphics.Cbmd;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>How strictly a glTF file is validated while it is read.</summary>
public enum ModelValidation
{
    /// <summary>Full validation; any problem fails the load.</summary>
    Strict,

    /// <summary>Validate, repairing what can be repaired (the default).</summary>
    TryFix,

    /// <summary>No validation (fastest; for files you trust).</summary>
    Skip,
}

/// <summary>
/// How a model is uploaded by the native loading thread: <see cref="BytesPerStep"/> bytes of texture data, then a
/// <see cref="Pause"/>, until everything is on the GPU, so that a large model (a temple of 30 to 45 MB) loads in the
/// background without costing the frames around it more than a fraction of a millisecond now and then.
/// </summary>
public sealed class UploadPace
{
    /// <summary>A pace.</summary>
    /// <param name="bytesPerStep">Texture bytes uploaded per step (above 0).</param>
    /// <param name="pause">The wait after each step (0 or more).</param>
    /// <exception cref="ArgumentOutOfRangeException"><paramref name="bytesPerStep"/> is not above 0, or <paramref name="pause"/> is negative.</exception>
    public UploadPace(long bytesPerStep, TimeSpan pause)
    {
        if (bytesPerStep <= 0) throw new ArgumentOutOfRangeException(nameof(bytesPerStep), bytesPerStep, "Upload at least one byte per step.");
        if (pause < TimeSpan.Zero) throw new ArgumentOutOfRangeException(nameof(pause), pause, "The pause cannot be negative.");
        BytesPerStep = bytesPerStep;
        Pause = pause;
    }

    /// <summary>Texture bytes uploaded per step.</summary>
    public long BytesPerStep { get; }

    /// <summary>The wait after each step.</summary>
    public TimeSpan Pause { get; }

    /// <summary>The forest game's pace for its temples: 4 MiB every 50 ms.</summary>
    public static UploadPace Gentle => new UploadPace(4L << 20, TimeSpan.FromMilliseconds(50));
}

/// <summary>Options for loading a glTF model (<c>GraphicsContext.LoadModel</c>).</summary>
public sealed class ModelLoadOptions
{
    /// <summary>True (default) to decode the material textures and send them with the model.</summary>
    public bool LoadTextures { get; set; } = true;

    /// <summary>True (default) for mipmaps on every texture (the native loading thread makes the mip chains).</summary>
    public bool Mipmaps { get; set; } = true;

    /// <summary>
    /// True (default) to create colour textures (base colour, emissive) as sRGB, as glTF specifies; false creates them
    /// linear (sampling returns the stored values). Data textures (normal, metallic-roughness, occlusion) are always
    /// linear.
    /// </summary>
    public bool ColorTexturesSrgb { get; set; } = true;

    /// <summary>True (default) to generate tangents for primitives whose material has a normal map and whose file has no TANGENT.</summary>
    public bool GenerateTangents { get; set; } = true;

    /// <summary>True (default) to decode the images of a model on several threads.</summary>
    public bool DecodeTexturesInParallel { get; set; } = true;

    /// <summary>
    /// The largest side a texture may have, in pixels; 0 (the default) keeps every image at its own size. A larger image
    /// is halved (both sides) until both sides fit, resampled by CodeBrix.Imaging's default resize filter. Decoded
    /// textures sit on the GPU as uncompressed RGBA8, so this is the main lever on a model's memory: 2048 x 2048 is
    /// 16 MiB, 1024 x 1024 is 4 MiB. Negative values are treated as 0.
    /// </summary>
    public int MaxTextureSize { get; set; }

    /// <summary>The validation level. Default <see cref="ModelValidation.TryFix" />.</summary>
    public ModelValidation Validation { get; set; } = ModelValidation.TryFix;

    /// <summary>
    /// A cache shared by several loads: an external image file (for example a kit's shared colormap.png) is decoded once
    /// and reused by every later load that names it. Null (the default) = every load decodes its images. (Within one
    /// load of several models, an image file they share is decoded once and stored once anyway.)
    /// </summary>
    public ModelTextureCache TextureCache { get; set; }

    /// <summary>A label for the model, or null (the file name).</summary>
    public string Label { get; set; }

    /// <summary>
    /// True (default) to keep the model's geometry on the managed side after loading: <see cref="Model.Vertices"/>,
    /// <see cref="Model.Indices"/> and <see cref="Model.SkinVertices"/> (for measuring, ray tests, cutting walls), and
    /// what a simplified copy is made from. False frees them once the model data has gone to the native side.
    /// </summary>
    public bool KeepCpuData { get; set; } = true;

    /// <summary>
    /// Above 0: the model is SIMPLIFIED at load by vertex clustering in cubes of this size (metres for the game's
    /// models): vertices of one primitive in the same cube, facing the same way and in the same eighth of the texture
    /// merge into one; collapsed triangles are dropped; skinned and morphed primitives stay as they are. 0 (the
    /// default): no simplification.
    /// </summary>
    public float SimplifyCell { get; set; }

    /// <summary>How the native loading thread uploads the model (null, the default: as fast as it can).</summary>
    public UploadPace UploadPace { get; set; }

    /// <summary>A copy of these options.</summary>
    /// <returns>The copy (the same texture cache and upload pace objects).</returns>
    internal ModelLoadOptions Clone() => (ModelLoadOptions)MemberwiseClone();
}

/// <summary>
/// Textures decoded from external image files, shared between loads made with the same cache
/// (<see cref="ModelLoadOptions.TextureCache" />): an image is decoded once and its pixels reused, keyed by the image's
/// full path, colour space, mipmap flag and <see cref="ModelLoadOptions.MaxTextureSize"/>. The cache holds the decoded
/// pixels in memory (RGBA8: 16 MiB for a 2048 x 2048 image) until <see cref="Clear"/> or <see cref="Dispose"/>.
/// Thread-safe.
/// </summary>
public sealed class ModelTextureCache : IDisposable
{
    private readonly Dictionary<(string Path, TextureColorSpace ColorSpace, bool Mipmaps, int MaxSize), ModelTextureData> textures = new Dictionary<(string, TextureColorSpace, bool, int), ModelTextureData>(new KeyComparer());

    /// <summary>The number of cached textures.</summary>
    public int Count
    {
        get
        {
            lock (textures)
            {
                return textures.Count;
            }
        }
    }

    /// <summary>Forgets every cached texture.</summary>
    public void Clear()
    {
        lock (textures)
        {
            textures.Clear();
        }
    }

    /// <summary>Forgets every cached texture (the same as <see cref="Clear"/>).</summary>
    public void Dispose() => Clear();

    /// <summary>Looks a texture up.</summary>
    /// <param name="path">The full path of the image file.</param>
    /// <param name="colorSpace">The colour space.</param>
    /// <param name="mipmaps">Whether it has mipmaps.</param>
    /// <param name="maxSize">The <see cref="ModelLoadOptions.MaxTextureSize" /> it was loaded with.</param>
    /// <param name="texture">The decoded texture.</param>
    /// <returns>True when cached.</returns>
    internal bool TryGet(string path, TextureColorSpace colorSpace, bool mipmaps, int maxSize, out ModelTextureData texture)
    {
        lock (textures)
        {
            return textures.TryGetValue((path, colorSpace, mipmaps, Math.Max(maxSize, 0)), out texture);
        }
    }

    /// <summary>Adds a texture.</summary>
    /// <param name="path">The full path.</param>
    /// <param name="colorSpace">The colour space.</param>
    /// <param name="mipmaps">Whether it has mipmaps.</param>
    /// <param name="maxSize">The <see cref="ModelLoadOptions.MaxTextureSize" /> it was loaded with.</param>
    /// <param name="texture">The decoded texture.</param>
    internal void Add(string path, TextureColorSpace colorSpace, bool mipmaps, int maxSize, ModelTextureData texture)
    {
        lock (textures)
        {
            textures[(path, colorSpace, mipmaps, Math.Max(maxSize, 0))] = texture;
        }
    }

    private sealed class KeyComparer : IEqualityComparer<(string Path, TextureColorSpace ColorSpace, bool Mipmaps, int MaxSize)>
    {
        public bool Equals((string Path, TextureColorSpace ColorSpace, bool Mipmaps, int MaxSize) x, (string Path, TextureColorSpace ColorSpace, bool Mipmaps, int MaxSize) y) =>
            string.Equals(x.Path, y.Path, StringComparison.Ordinal) && x.ColorSpace == y.ColorSpace && x.Mipmaps == y.Mipmaps && x.MaxSize == y.MaxSize;

        public int GetHashCode((string Path, TextureColorSpace ColorSpace, bool Mipmaps, int MaxSize) value) =>
            HashCode.Combine(StringComparer.Ordinal.GetHashCode(value.Path), value.ColorSpace, value.Mipmaps, value.MaxSize);
    }
}
