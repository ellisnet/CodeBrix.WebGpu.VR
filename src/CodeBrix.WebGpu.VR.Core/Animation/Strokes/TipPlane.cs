using CodeBrix.WebGpu.VR.Animation.Planes;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>A plane of float values used while brush tips are resampled into their mip chain (the resampling of the source library's planes, which the contract does not carry).</summary>
internal sealed class TipPlane
{
    /// <summary>A plane over values (not copied).</summary>
    /// <param name="width">The width.</param>
    /// <param name="height">The height.</param>
    /// <param name="data">Width x height values, row by row.</param>
    public TipPlane(int width, int height, float[] data)
    {
        Width = width;
        Height = height;
        Data = data;
    }

    /// <summary>The width.</summary>
    public int Width { get; }

    /// <summary>The height.</summary>
    public int Height { get; }

    /// <summary>The values, row by row.</summary>
    public float[] Data { get; }

    /// <summary>A bilinear copy on the pixel-centre grid.</summary>
    /// <param name="width">The new width.</param>
    /// <param name="height">The new height.</param>
    /// <returns>The copy.</returns>
    public TipPlane Resized(int width, int height)
    {
        var result = new TipPlane(width, height, new float[width * height]);
        PlaneKernels.ResizeBilinear(Data, Width, Height, result.Data, width, height, false);
        return result;
    }

    /// <summary>A copy shrunk by a whole factor with a box filter (partial blocks average what they have).</summary>
    /// <param name="factor">The factor, 1 or more.</param>
    /// <returns>The copy.</returns>
    public TipPlane Downsampled(int factor)
    {
        int width = ((Width - 1) / factor) + 1;
        int height = ((Height - 1) / factor) + 1;
        var result = new TipPlane(width, height, new float[width * height]);
        PlaneKernels.Downsample(Data, Width, Height, factor, result.Data, width, height);
        return result;
    }
}
