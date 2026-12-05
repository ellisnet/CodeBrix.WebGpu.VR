using System;
using System.Collections.Generic;
using System.Text;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

public sealed partial class Font
{
    /// <summary>
    /// Shapes ONE LINE of <paramref name="text" /> at an em size in pixels (natively, through harfrust): kerning
    /// unless switched off, ligatures, contextual forms and marks. A line whose first strong character is
    /// right-to-left comes out right to left (<see cref="ShapedText.RightToLeft" />), its glyphs in drawing order.
    /// Split lines first (<see cref="MeasureText" /> and paragraphs do): a line break inside the text does not start a
    /// new line here.
    /// </summary>
    /// <remarks>
    /// A character the font lacks becomes glyph 0 (<c>.notdef</c>) with a sensible advance (the <c>.notdef</c> glyph's
    /// own, else the space's, else half an em) and is listed in <see cref="ShapedText.Missing" />. A size that is not a
    /// positive number gives an empty result.
    /// </remarks>
    /// <param name="text">The line.</param>
    /// <param name="size">The em size in pixels.</param>
    /// <param name="options">The shaping options, or null for the defaults.</param>
    /// <returns>The shaped line.</returns>
    public ShapedText ShapeText(string text, float size, ShapingOptions options = null)
    {
        RequireOutlines();
        bool validSize = ValidSize(size);
        if (string.IsNullOrEmpty(text) || !validSize) return ShapedText.Empty(validSize ? size : 0f);
        Utf8Text utf8 = Utf8Text.Of(text);
        (NShapedGlyph[] glyphs, NTextMetrics metrics, _) = Shape(utf8, size, options);
        ShapedGlyph[] shaped = new ShapedGlyph[glyphs.Length];
        for (int i = 0; i < glyphs.Length; i++)
        {
            NShapedGlyph g = glyphs[i];
            shaped[i] = new ShapedGlyph((int)g.Glyph, g.X, g.Y, g.Advance, utf8.CharIndex(g.TextIndex), g.Missing != 0);
        }

        float width = 0f;
        foreach (ShapedGlyph g in shaped) width += g.Advance;
        return new ShapedText(size, shaped, width, metrics.RightToLeft != 0, MissingInClusters(text, shaped, 0, text.Length));
    }

    /// <summary>
    /// Measures <paramref name="text" /> at an em size in pixels: each line's advance width (shaped, with the options'
    /// kerning and letter spacing), the widest, and the vertical metrics. The width is the pen's advance, not the ink:
    /// a trailing space counts, a glyph's overhang does not. Lines break at <c>\n</c> only (a <c>\r</c> before it is
    /// dropped).
    /// </summary>
    /// <param name="text">The text.</param>
    /// <param name="size">The em size in pixels.</param>
    /// <param name="options">The shaping options, or null for the defaults.</param>
    /// <returns>The metrics.</returns>
    public TextMetrics MeasureText(string text, float size, ShapingOptions options = null)
    {
        RequireOutlines();
        text ??= string.Empty;
        if (!ValidSize(size))
        {
            float[] zeros = new float[TextCharacters.SplitLines(text).Count];
            return new TextMetrics(0f, 0f, 0f, 0f, 0f, 0f, 0f, zeros);
        }

        (_, NTextMetrics m, float[] widths) = Shape(Utf8Text.Of(text), size, options);
        return new TextMetrics(m.EmSize, m.Width, m.Height, m.Ascent, m.Descent, m.LineGap, m.LineHeight, widths);
    }

    /// <summary>#37: the glyphs, metrics and line widths of a text.</summary>
    private unsafe (NShapedGlyph[] Glyphs, NTextMetrics Metrics, float[] LineWidths) Shape(Utf8Text utf8, float size, ShapingOptions options)
    {
        NShaping shaping = new NShaping
        {
            Size = (uint)sizeof(NShaping),
            Kerning = Interop.Native.Flag(options?.Kerning ?? true),
            LetterSpacing = options != null && float.IsFinite(options.LetterSpacing) ? options.LetterSpacing : 0f,
        };
        int lines = 1;
        foreach (byte b in utf8.Bytes)
        {
            if (b == (byte)'\n') lines++;
        }

        NShapedGlyph[] glyphs = new NShapedGlyph[utf8.RuneCount + 4];
        float[] widths = new float[lines];
        for (int attempt = 0; attempt < 2; attempt++)
        {
            NTextMetrics metrics = new NTextMetrics { Size = (uint)sizeof(NTextMetrics) };
            uint count = 0;
            int status;
            fixed (byte* p = utf8.Bytes)
            fixed (NShapedGlyph* g = glyphs)
            fixed (float* w = widths)
            {
                status = NativeMethods.cbhmd_text_shape(Handle, p, (uint)utf8.Bytes.Length, size, &shaping, g, (uint)glyphs.Length, &count, &metrics, w, (uint)widths.Length);
            }

            if (status == (int)VrStatus.BufferTooSmall && attempt == 0)
            {
                glyphs = new NShapedGlyph[Math.Max(count, metrics.GlyphCount)];
                widths = new float[Math.Max(metrics.LineCount, (uint)lines)];
                continue;
            }

            NativeCall.Check(status, "Shaping text");
            GC.KeepAlive(native);
            Array.Resize(ref glyphs, (int)count);
            Array.Resize(ref widths, (int)metrics.LineCount);
            return (glyphs, metrics, widths);
        }

        throw new VrException(VrStatus.Internal, "Shaping text: the native library asked for larger buffers twice");
    }

    /// <summary>
    /// The characters the font lacks in the clusters shaped to glyph 0 (glyphs' text indices in the whole text), in
    /// text order: those the character map does not hold (the cluster's first character when it holds them all); a
    /// cluster ends at the next cluster's start or at <paramref name="end" />.
    /// </summary>
    internal MissingCharacter[] MissingInClusters(string text, IEnumerable<ShapedGlyph> glyphs, int start, int end)
    {
        SortedSet<int> starts = new SortedSet<int>();
        SortedSet<int> missingStarts = new SortedSet<int>();
        foreach (ShapedGlyph glyph in glyphs)
        {
            starts.Add(glyph.TextIndex);
            if (glyph.IsMissing) missingStarts.Add(glyph.TextIndex);
        }

        if (missingStarts.Count == 0) return Array.Empty<MissingCharacter>();
        HashSet<int> lacking = Lacking(text.Substring(start, end - start));
        List<MissingCharacter> missing = new List<MissingCharacter>();
        foreach (int first in missingStarts)
        {
            int stop = end;
            foreach (int next in starts.GetViewBetween(first, int.MaxValue))
            {
                if (next > first)
                {
                    stop = Math.Min(next, end);
                    break;
                }
            }

            int before = missing.Count;
            for (int index = first; index < stop && index < text.Length;)
            {
                Rune rune = RuneAt(text, index, out int length);
                if (lacking.Contains(rune.Value) && !TextCharacters.IsDefaultIgnorable(rune.Value)) missing.Add(new MissingCharacter(index, rune));
                index += length;
            }

            if (missing.Count == before && first < text.Length) missing.Add(new MissingCharacter(first, RuneAt(text, first, out _)));
        }

        return missing.ToArray();
    }
}
