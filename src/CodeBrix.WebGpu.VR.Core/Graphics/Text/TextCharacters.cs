using System.Collections.Generic;
using System.Globalization;
using System.Text;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>Character facts the text facility needs (default-ignorables, break spaces, marks, direction, line splitting).</summary>
internal static class TextCharacters
{
    /// <summary>Unicode's default-ignorable code points (format characters, variation selectors and the like): invisible, never reported as missing.</summary>
    /// <param name="c">The code point.</param>
    /// <returns>True when default-ignorable.</returns>
    public static bool IsDefaultIgnorable(int c) =>
        c is 0x00AD or 0x034F or 0x061C or (>= 0x115F and <= 0x1160) or (>= 0x17B4 and <= 0x17B5) or (>= 0x180B and <= 0x180F)
        or (>= 0x200B and <= 0x200F) or (>= 0x202A and <= 0x202E) or (>= 0x2060 and <= 0x206F) or 0x3164 or (>= 0xFE00 and <= 0xFE0F)
        or 0xFEFF or 0xFFA0 or (>= 0xFFF0 and <= 0xFFF8) or (>= 0x1BCA0 and <= 0x1BCA3) or (>= 0x1D173 and <= 0x1D17A)
        or (>= 0xE0000 and <= 0xE0FFF);

    /// <summary>A space a paragraph line may wrap after: white space, but never a no-break space.</summary>
    /// <param name="rune">The character.</param>
    /// <returns>True for a break space.</returns>
    public static bool IsBreakSpace(Rune rune) => Rune.IsWhiteSpace(rune) && rune.Value is not (0x00A0 or 0x2007 or 0x202F or 0xFEFF);

    /// <summary>True for a combining mark (it joins the cluster of the character before it).</summary>
    /// <param name="rune">The character.</param>
    /// <returns>True for a mark.</returns>
    public static bool IsMark(Rune rune) => Rune.GetUnicodeCategory(rune) is UnicodeCategory.NonSpacingMark or UnicodeCategory.SpacingCombiningMark or UnicodeCategory.EnclosingMark;

    /// <summary>True when the first strong character of the text belongs to a right-to-left script.</summary>
    /// <param name="text">The text.</param>
    /// <returns>True for a right-to-left line.</returns>
    public static bool FirstStrongIsRightToLeft(string text)
    {
        for (int index = 0; index < text.Length;)
        {
            Rune rune = Font.RuneAt(text, index, out int length);
            index += length;
            if (!Rune.IsLetter(rune)) continue;
            int c = rune.Value;
            return c is (>= 0x0590 and <= 0x08FF) or (>= 0xFB1D and <= 0xFDFF) or (>= 0xFE70 and <= 0xFEFF) or (>= 0x10800 and <= 0x10FFF) or (>= 0x1E800 and <= 0x1EFFF);
        }

        return false;
    }

    /// <summary>For each UTF-16 index, the index its cluster starts at: a combining mark joins the cluster before it; a low surrogate its high one.</summary>
    /// <param name="text">The text.</param>
    /// <returns>One start per index.</returns>
    public static int[] ClusterStarts(string text)
    {
        int[] starts = new int[text.Length];
        int previous = -1;
        for (int index = 0; index < text.Length;)
        {
            Rune rune = Font.RuneAt(text, index, out int length);
            int start = previous >= 0 && IsMark(rune) ? starts[previous] : index;
            for (int k = 0; k < length && index + k < text.Length; k++) starts[index + k] = start;
            previous = index;
            index += length;
        }

        return starts;
    }

    /// <summary>The lines of a text with their UTF-16 offsets: split at <c>\n</c>, a <c>\r</c> before it dropped. Always at least one line.</summary>
    /// <param name="text">The text.</param>
    /// <returns>(start, the line's text) per line.</returns>
    public static List<(int Start, string Line)> SplitLines(string text)
    {
        List<(int, string)> lines = new List<(int, string)>();
        text ??= string.Empty;
        int start = 0;
        while (true)
        {
            int end = text.IndexOf('\n', start);
            int stop = end < 0 ? text.Length : end;
            int content = stop > start && text[stop - 1] == '\r' ? stop - 1 : stop;
            lines.Add((start, text.Substring(start, content - start)));
            if (end < 0) break;
            start = end + 1;
        }

        return lines;
    }
}
