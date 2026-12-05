using System;
using System.Buffers.Binary;
using System.Collections.Generic;
using System.Text;

namespace CodeBrix.WebGpu.VR.Animation.Native.Linked;

/// <summary>
/// Writes the fields of a request to the native 2D services in order: little-endian, no padding; a string is a u32
/// byte length (<see cref="uint.MaxValue"/> for null) and its UTF-8 bytes (hmd-native-tools/specs/
/// drawing-services-format.md).
/// </summary>
internal sealed class RecordWriter
{
    private byte[] _bytes = new byte[256];

    /// <summary>The bytes written so far.</summary>
    public int Length { get; private set; }

    /// <summary>The magic of a text request ("CBTX").</summary>
    public const uint TextMagic = 0x58544243;

    /// <summary>The magic of a text answer ("CBTL").</summary>
    public const uint TextAnswerMagic = 0x4C544243;

    /// <summary>The magic of a geometry request and answer ("CBGM").</summary>
    public const uint GeometryMagic = 0x4D474243;

    /// <summary>The layouts' version.</summary>
    public const ushort Version = 1;

    private Span<byte> Take(int n)
    {
        if (Length + n > _bytes.Length) { Array.Resize(ref _bytes, Math.Max(_bytes.Length * 2, Length + n)); }
        Span<byte> s = _bytes.AsSpan(Length, n);
        Length += n;
        return s;
    }

    /// <summary>A byte.</summary>
    public void U8(byte v) => Take(1)[0] = v;

    /// <summary>A boolean as a byte.</summary>
    public void Bool(bool v) => U8(v ? (byte)1 : (byte)0);

    /// <summary>A u16.</summary>
    public void U16(ushort v) => BinaryPrimitives.WriteUInt16LittleEndian(Take(2), v);

    /// <summary>A u32.</summary>
    public void U32(uint v) => BinaryPrimitives.WriteUInt32LittleEndian(Take(4), v);

    /// <summary>A u64.</summary>
    public void U64(ulong v) => BinaryPrimitives.WriteUInt64LittleEndian(Take(8), v);

    /// <summary>An f32.</summary>
    public void F32(float v) => BinaryPrimitives.WriteSingleLittleEndian(Take(4), v);

    /// <summary>An f64.</summary>
    public void F64(double v) => BinaryPrimitives.WriteDoubleLittleEndian(Take(8), v);

    /// <summary>Bytes as they are.</summary>
    public void Bytes(ReadOnlySpan<byte> v) => v.CopyTo(Take(v.Length));

    /// <summary>A string, or null.</summary>
    public void Str(string v)
    {
        if (v == null) { U32(uint.MaxValue); return; }
        int n = Encoding.UTF8.GetByteCount(v);
        U32((uint)n);
        Encoding.UTF8.GetBytes(v, Take(n));
    }

    /// <summary>A request's header: magic, version, operation.</summary>
    public void Header(uint magic, ushort operation)
    {
        U32(magic);
        U16(Version);
        U16(operation);
    }

    /// <summary>A list of handles: a u32 count, then each u64.</summary>
    public void Handles(IReadOnlyList<ulong> handles)
    {
        U32((uint)handles.Count);
        foreach (ulong h in handles) { U64(h); }
    }

    /// <summary>The bytes written.</summary>
    public byte[] ToArray() => _bytes.AsSpan(0, Length).ToArray();
}

/// <summary>Reads the fields of an answer of the native 2D services in order (see <see cref="RecordWriter"/>).</summary>
internal ref struct RecordReader
{
    private readonly ReadOnlySpan<byte> _bytes;
    private int _at;

    /// <summary>A reader at the start of an answer.</summary>
    public RecordReader(ReadOnlySpan<byte> bytes)
    {
        _bytes = bytes;
        _at = 0;
    }

    private ReadOnlySpan<byte> Take(int n)
    {
        if (n < 0 || _at + n > _bytes.Length) { throw new InvalidOperationException("The native answer ended early (at byte " + _at + ")."); }
        ReadOnlySpan<byte> s = _bytes.Slice(_at, n);
        _at += n;
        return s;
    }

    /// <summary>A byte.</summary>
    public byte U8() => Take(1)[0];

    /// <summary>A boolean.</summary>
    public bool Bool() => U8() != 0;

    /// <summary>A u16.</summary>
    public ushort U16() => BinaryPrimitives.ReadUInt16LittleEndian(Take(2));

    /// <summary>A u32.</summary>
    public uint U32() => BinaryPrimitives.ReadUInt32LittleEndian(Take(4));

    /// <summary>An i32.</summary>
    public int I32() => BinaryPrimitives.ReadInt32LittleEndian(Take(4));

    /// <summary>An f32.</summary>
    public float F32() => BinaryPrimitives.ReadSingleLittleEndian(Take(4));

    /// <summary>An f64.</summary>
    public double F64() => BinaryPrimitives.ReadDoubleLittleEndian(Take(8));

    /// <summary>A string, or null.</summary>
    public string Str()
    {
        uint n = U32();
        return n == uint.MaxValue ? null : Encoding.UTF8.GetString(Take((int)n));
    }

    /// <summary>A count of items each at least <paramref name="minBytes"/> long.</summary>
    public int Count(int minBytes)
    {
        uint n = U32();
        if ((long)n * minBytes > _bytes.Length - _at) { throw new InvalidOperationException("The native answer names more items than it holds."); }
        return (int)n;
    }

    /// <summary>Checks an answer's header.</summary>
    public void Header(uint magic)
    {
        if (U32() != magic || U16() != RecordWriter.Version) { throw new InvalidOperationException("The native answer is not of the expected kind or version."); }
        U16();
    }

    /// <summary>A rectangle (x, y, width, height).</summary>
    public CodeBrix.Imaging.RectangleF Rect() => new CodeBrix.Imaging.RectangleF(F32(), F32(), F32(), F32());

    /// <summary>Bytes.</summary>
    public byte[] Bytes(int n) => Take(n).ToArray();
}

/// <summary>Maps UTF-8 byte offsets into a string (what the native side counts in) to UTF-16 indices (C#'s).</summary>
internal sealed class Utf8Offsets
{
    private readonly int[] _map;

    /// <summary>The map of a string.</summary>
    public Utf8Offsets(string text)
    {
        text ??= String.Empty;
        _map = new int[Encoding.UTF8.GetByteCount(text) + 1];
        int b = 0;
        for (int i = 0; i < text.Length; i++)
        {
            int units = Char.IsHighSurrogate(text[i]) && i + 1 < text.Length && Char.IsLowSurrogate(text[i + 1]) ? 2 : 1;
            int bytes = Encoding.UTF8.GetByteCount(text.AsSpan(i, units));
            for (int k = 0; k < bytes; k++) { _map[b + k] = i; }
            b += bytes;
            i += units - 1;
        }
        _map[b] = text.Length;
    }

    /// <summary>The UTF-16 index of a byte offset (clamped to the text).</summary>
    public int this[uint byteOffset] => _map[(int)Math.Min(byteOffset, (uint)(_map.Length - 1))];
}
