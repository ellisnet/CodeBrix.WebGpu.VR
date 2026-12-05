using System;
using System.Collections.Generic;
using CodeBrix.WebGpu.VR.Graphics.Cbmd;

namespace CodeBrix.WebGpu.VR.Graphics.Loading;

/// <summary>
/// The textures of one load (one model data blob): each decoded texture once, with the <see cref="GpuTexture"/> that
/// stands for it in the models' materials (handle 0: it lives inside its model on the native side). An external image
/// file that several models of the load name (by full path and colour space) is stored once; the native scene shares
/// textures between the models of one blob.
/// </summary>
internal sealed class SharedTextures
{
    private readonly Dictionary<(string Path, TextureColorSpace Space), GpuTexture> byPath = new Dictionary<(string, TextureColorSpace), GpuTexture>();
    private readonly Dictionary<GpuTexture, int> positions = new Dictionary<GpuTexture, int>(ReferenceEqualityComparer.Instance);

    /// <summary>The decoded textures, in blob order.</summary>
    public List<ModelTextureData> Data { get; } = new List<ModelTextureData>();

    /// <summary>The texture objects, in blob order.</summary>
    public List<GpuTexture> Textures { get; } = new List<GpuTexture>();

    /// <summary>The texture of an external image already in the load.</summary>
    /// <param name="path">The image's full path.</param>
    /// <param name="space">The colour space.</param>
    /// <param name="texture">The texture.</param>
    /// <returns>True when present.</returns>
    public bool TryGet(string path, TextureColorSpace space, out GpuTexture texture) => byPath.TryGetValue((path, space), out texture);

    /// <summary>Adds a decoded texture (under its path when it came from an external file).</summary>
    /// <param name="path">The image's full path, or null for an image inside the model.</param>
    /// <param name="space">The colour space.</param>
    /// <param name="data">The decoded pixels.</param>
    /// <returns>The texture that stands for it.</returns>
    public GpuTexture Add(string path, TextureColorSpace space, ModelTextureData data)
    {
        if (path != null && byPath.TryGetValue((path, space), out GpuTexture known)) return known;
        int mips = data.Mipmaps ? MipLevels(data.Width, data.Height) : 1;
        GpuTexture texture = new GpuTexture(null, 0, data.Width, data.Height, space == TextureColorSpace.Srgb ? TextureFormat.Rgba8UnormSrgb : TextureFormat.Rgba8Unorm, mips, space, data.Name);
        positions[texture] = Data.Count;
        Data.Add(data);
        Textures.Add(texture);
        if (path != null) byPath[(path, space)] = texture;
        return texture;
    }

    /// <summary>The position of a texture of this load in the blob's texture list, or -1.</summary>
    /// <param name="texture">The texture.</param>
    /// <returns>The position.</returns>
    public int IndexOf(GpuTexture texture) => texture != null && positions.TryGetValue(texture, out int position) ? position : -1;

    /// <summary>The number of levels of a full mip chain.</summary>
    /// <param name="width">The width.</param>
    /// <param name="height">The height.</param>
    /// <returns>The level count.</returns>
    public static int MipLevels(int width, int height)
    {
        int largest = Math.Max(Math.Max(width, height), 1);
        int levels = 1;
        while (largest > 1)
        {
            largest >>= 1;
            levels++;
        }

        return levels;
    }
}
