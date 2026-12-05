using System;
using System.Text;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>
/// A managed string as the UTF-8 bytes the native library takes, with the map back from every UTF-8 byte offset to
/// the string's UTF-16 index (the native side reports text indices as byte offsets). A lone surrogate is sent as
/// U+FFFD, three bytes that map back to its one UTF-16 index.
/// </summary>
internal sealed class Utf8Text
{
    private readonly int[] charIndexOfByte;

    private Utf8Text(byte[] bytes, int[] charIndexOfByte, int runeCount)
    {
        Bytes = bytes;
        this.charIndexOfByte = charIndexOfByte;
        RuneCount = runeCount;
    }

    /// <summary>The UTF-8 bytes.</summary>
    public byte[] Bytes { get; }

    /// <summary>How many characters (code points) the text has.</summary>
    public int RuneCount { get; }

    /// <summary>The UTF-8 form of <paramref name="text"/> (null: empty).</summary>
    public static Utf8Text Of(string text)
    {
        text ??= string.Empty;
        byte[] bytes = new byte[Encoding.UTF8.GetMaxByteCount(text.Length)];
        int[] map = new int[bytes.Length + 1];
        int at = 0;
        int runes = 0;
        Span<byte> one = stackalloc byte[4];
        for (int index = 0; index < text.Length;)
        {
            Rune rune = Font.RuneAt(text, index, out int length);
            int n = rune.EncodeToUtf8(one);
            for (int b = 0; b < n; b++)
            {
                bytes[at + b] = one[b];
                map[at + b] = index;
            }

            at += n;
            index += length;
            runes++;
        }

        map[at] = text.Length;
        Array.Resize(ref bytes, at);
        return new Utf8Text(bytes, map, runes);
    }

    /// <summary>The UTF-16 index of UTF-8 byte offset <paramref name="offset"/> (the text's length at or past its end).</summary>
    public int CharIndex(uint offset) => offset >= (uint)Bytes.Length ? charIndexOfByte[Bytes.Length] : charIndexOfByte[offset];
}
