namespace CodeBrix.WebGpu.VR;

/// <summary>
/// A rectangle of pixels: x right, y down from the top-left corner.
/// </summary>
public readonly struct PixelRect
{
    /// <summary>
    /// Creates a rectangle.
    /// </summary>
    /// <param name="x">Its left column.</param>
    /// <param name="y">Its top row.</param>
    /// <param name="width">Its width, pixels.</param>
    /// <param name="height">Its height, pixels.</param>
    public PixelRect(int x, int y, int width, int height)
    {
        X = x;
        Y = y;
        Width = width;
        Height = height;
    }

    /// <summary>Its left column.</summary>
    public int X { get; }

    /// <summary>Its top row.</summary>
    public int Y { get; }

    /// <summary>Its width, pixels.</summary>
    public int Width { get; }

    /// <summary>Its height, pixels.</summary>
    public int Height { get; }
}
