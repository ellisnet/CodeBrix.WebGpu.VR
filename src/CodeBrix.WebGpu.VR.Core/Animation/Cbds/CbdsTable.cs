using System;
using System.Buffers.Binary;
using System.Text;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Models;

namespace CodeBrix.WebGpu.VR.Animation.Cbds;

/// <summary>
/// One section of a drawing description being written: a growable little-endian byte buffer with the CBDS field
/// encodings (see hmd-native-tools/specs/cbds-format.md, "Field types").
/// </summary>
internal sealed class CbdsTable
{
    private byte[] _bytes = new byte[256];

    /// <summary>A table for a section.</summary>
    /// <param name="tag">The section's tag.</param>
    /// <param name="recordSize">Its record size, bytes.</param>
    public CbdsTable(string tag, int recordSize)
    {
        Tag = tag;
        RecordSize = recordSize;
    }

    /// <summary>The section's tag.</summary>
    public string Tag { get; }

    /// <summary>The record size, bytes.</summary>
    public int RecordSize { get; }

    /// <summary>The number of bytes written.</summary>
    public int Length { get; private set; }

    /// <summary>The number of whole records written.</summary>
    public int Count => Length / RecordSize;

    /// <summary>The bytes written.</summary>
    public ReadOnlySpan<byte> Bytes => _bytes.AsSpan(0, Length);

    /// <summary>Appends a u32.</summary>
    /// <param name="value">The value.</param>
    public void U32(uint value) => BinaryPrimitives.WriteUInt32LittleEndian(Grow(4), value);

    /// <summary>Appends an i32.</summary>
    /// <param name="value">The value.</param>
    public void I32(int value) => BinaryPrimitives.WriteInt32LittleEndian(Grow(4), value);

    /// <summary>Appends an i64.</summary>
    /// <param name="value">The value.</param>
    public void I64(long value) => BinaryPrimitives.WriteInt64LittleEndian(Grow(8), value);

    /// <summary>Appends a u64.</summary>
    /// <param name="value">The value.</param>
    public void U64(ulong value) => BinaryPrimitives.WriteUInt64LittleEndian(Grow(8), value);

    /// <summary>Appends an f32.</summary>
    /// <param name="value">The value.</param>
    public void F32(float value) => BinaryPrimitives.WriteSingleLittleEndian(Grow(4), value);

    /// <summary>Appends an f64.</summary>
    /// <param name="value">The value.</param>
    public void F64(double value) => BinaryPrimitives.WriteDoubleLittleEndian(Grow(8), value);

    /// <summary>Appends a boolean as a u32 0 or 1.</summary>
    /// <param name="value">The value.</param>
    public void Bool(bool value) => U32(value ? 1u : 0u);

    /// <summary>Appends an index, or <see cref="CbdsFormat.None"/> for a negative one.</summary>
    /// <param name="index">The index, or -1.</param>
    public void Index(int index) => U32(index < 0 ? CbdsFormat.None : (uint)index);

    /// <summary>Appends a range: first, count.</summary>
    /// <param name="first">The first item.</param>
    /// <param name="count">The count.</param>
    public void Range(int first, int count)
    {
        U32((uint)first);
        U32((uint)count);
    }

    /// <summary>Appends a colour: R, G, B, A bytes (8-bit sRGB-encoded, straight alpha).</summary>
    /// <param name="color">The colour.</param>
    public void Color(DrawingColor color)
    {
        Span<byte> span = Grow(4);
        span[0] = color.Red;
        span[1] = color.Green;
        span[2] = color.Blue;
        span[3] = color.Alpha;
    }

    /// <summary>Appends a colour.</summary>
    /// <param name="color">The colour.</param>
    public void Color(Color color)
    {
        Rgba32 c = color.ToRgba32();
        Color(new DrawingColor(c.R, c.G, c.B, c.A));
    }

    /// <summary>Appends an optional colour: u32 present, then the colour (0 when absent).</summary>
    /// <param name="color">The colour, or null.</param>
    public void OptionalColor(DrawingColor? color)
    {
        Bool(color.HasValue);
        Color(color ?? DrawingColors.Transparent);
    }

    /// <summary>Appends an optional colour.</summary>
    /// <param name="color">The colour, or null.</param>
    public void OptionalColor(Color? color) => OptionalColor(color.HasValue ? GraphicsInterop.ToGraphics(color.Value) : (DrawingColor?)null);

    /// <summary>Appends a point: x, y.</summary>
    /// <param name="point">The point.</param>
    public void Point(PointF point)
    {
        F32(point.X);
        F32(point.Y);
    }

    /// <summary>Appends a rectangle: x, y, width, height.</summary>
    /// <param name="rect">The rectangle.</param>
    public void Rect(RectangleF rect)
    {
        F32(rect.X);
        F32(rect.Y);
        F32(rect.Width);
        F32(rect.Height);
    }

    /// <summary>Appends a time window: start, end (f64; NaN = none).</summary>
    /// <param name="start">The start, or null.</param>
    /// <param name="end">The end, or null.</param>
    public void Window(double? start, double? end)
    {
        F64(start ?? Double.NaN);
        F64(end ?? Double.NaN);
    }

    /// <summary>Appends a transform: translation x, y, anchor x, y, rotation (degrees), scale x, y.</summary>
    /// <param name="transform">The transform.</param>
    public void Transform(DrawingTransform transform)
    {
        Point(transform.Translation);
        Point(transform.Anchor);
        F32(transform.Rotation);
        F32(transform.ScaleX);
        F32(transform.ScaleY);
    }

    /// <summary>Appends raw bytes.</summary>
    /// <param name="bytes">The bytes.</param>
    public void Raw(ReadOnlySpan<byte> bytes) => bytes.CopyTo(Grow(bytes.Length));

    /// <summary>Overwrites a record written (reserved) earlier.</summary>
    /// <param name="slot">The record's index.</param>
    /// <param name="record">Its bytes, one record long.</param>
    public void Overwrite(int slot, ReadOnlySpan<byte> record) => record.CopyTo(_bytes.AsSpan(slot * RecordSize, RecordSize));

    /// <summary>Appends a string's UTF-8 bytes (no terminator) and returns where they start.</summary>
    /// <param name="value">The string.</param>
    /// <returns>The offset of its first byte.</returns>
    public int Utf8(string value)
    {
        int start = Length;
        int count = Encoding.UTF8.GetByteCount(value);
        Encoding.UTF8.GetBytes(value, Grow(count));
        return start;
    }

    /// <summary>Checks that the last record was written whole (an internal consistency check).</summary>
    /// <param name="start">The record's first byte.</param>
    /// <exception cref="InvalidOperationException">Thrown when the record has the wrong size.</exception>
    public void EndRecord(int start)
    {
        if (Length - start != RecordSize)
        {
            throw new InvalidOperationException($"Internal error: a {Tag} record took {Length - start} bytes instead of {RecordSize}; report this as a bug of CodeBrix.WebGpu.VR.Core.");
        }
    }

    private Span<byte> Grow(int count)
    {
        if (Length + count > _bytes.Length)
        {
            Array.Resize(ref _bytes, Math.Max(_bytes.Length * 2, Length + count));
        }
        Span<byte> span = _bytes.AsSpan(Length, count);
        Length += count;
        return span;
    }
}
