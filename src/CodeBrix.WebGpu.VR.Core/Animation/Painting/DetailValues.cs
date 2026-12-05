using System;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>A detail map's values: <see cref="Size"/>'s width x height values 0..1, rows top first (1 = the most detail).</summary>
public sealed class DetailValues
{
    /// <summary>Values of a size (copied).</summary>
    /// <param name="size">The size, at least 1 x 1.</param>
    /// <param name="values">Width x height values.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="values"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the size is empty or the array has the wrong length.</exception>
    public DetailValues(Size size, float[] values)
    {
        if (values == null) { throw new ArgumentNullException(nameof(values)); }
        if (size.Width < 1 || size.Height < 1 || values.Length != size.Width * size.Height)
        {
            throw new ArgumentException($"A {size.Width} x {size.Height} detail map needs that many values ({values.Length} were given).", nameof(values));
        }
        Size = size;
        Values = (float[])values.Clone();
    }

    /// <summary>The size.</summary>
    public Size Size { get; }

    /// <summary>The values, rows top first.</summary>
    public float[] Values { get; }
}
