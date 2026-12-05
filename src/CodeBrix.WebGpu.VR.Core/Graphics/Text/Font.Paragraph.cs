using System;
using System.Collections.Generic;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

public sealed partial class Font
{
    /// <summary>
    /// Lays out <paramref name="text" /> at an em size in pixels as a PARAGRAPH (natively, by the engine that draws
    /// text panels and text textures): lines break at <c>\n</c> and WRAP so that none is wider than
    /// <see cref="ParagraphOptions.Width" /> - after a run of spaces (or, with BreakAnywhere, between any two
    /// clusters); a word wider than the box alone is broken inside itself as a last resort
    /// (<see cref="LineEnd.WordBroken" />; every line holds at least one cluster). A no-break space (U+00A0) never
    /// wraps. Each line is shaped on its own. Spaces at the end of a line never count towards its width or alignment.
    /// There is no hyphenation.
    /// </summary>
    /// <remarks>
    /// Each line is aligned in the box (<see cref="TextAlign" />). Characters the font lacks become its <c>.notdef</c>
    /// glyph and are reported (<see cref="Paragraph.Missing" />). With MaxLines or MaxHeight, the lines that fit are
    /// laid out and the rest is cut (<see cref="Paragraph.Truncated" />, <see cref="Paragraph.TextEnd" />). An empty
    /// text gives one empty line. A size that is not a positive number gives an empty paragraph.
    /// </remarks>
    /// <param name="text">The text.</param>
    /// <param name="size">The em size in pixels.</param>
    /// <param name="options">The box, alignment, limits and shaping, or null for the defaults (no wrapping).</param>
    /// <returns>The paragraph.</returns>
    public unsafe Paragraph LayoutParagraph(string text, float size, ParagraphOptions options = null)
    {
        RequireOutlines();
        text ??= string.Empty;
        if (!ValidSize(size))
        {
            Paragraph empty = Paragraph.Empty();
            empty.SourceText = text;
            empty.SourceOptions = options;
            return empty;
        }

        Utf8Text utf8 = Utf8Text.Of(text);
        NParagraphOptions native = ToNative(options);
        NParagraphGlyph[] glyphs = new NParagraphGlyph[utf8.RuneCount + 4];
        NParagraphLine[] lines = new NParagraphLine[8];
        NParagraphInfo info = default;
        for (int attempt = 0; ; attempt++)
        {
            info = new NParagraphInfo { Size = (uint)sizeof(NParagraphInfo) };
            int status;
            fixed (byte* p = utf8.Bytes)
            fixed (NParagraphGlyph* g = glyphs)
            fixed (NParagraphLine* l = lines)
            {
                NParagraphInfo local = info;
                status = NativeMethods.cbhmd_text_paragraph(Handle, p, (uint)utf8.Bytes.Length, size, &native, g, (uint)glyphs.Length, l, (uint)lines.Length, &local);
                info = local;
            }

            if (status == (int)VrStatus.BufferTooSmall && attempt == 0)
            {
                glyphs = new NParagraphGlyph[Math.Max(info.GlyphCount, (uint)glyphs.Length)];
                lines = new NParagraphLine[Math.Max(info.LineCount, (uint)lines.Length)];
                continue;
            }

            NativeCall.Check(status, "Laying out a paragraph");
            break;
        }

        GC.KeepAlive(this);
        ParagraphGlyph[] laidGlyphs = new ParagraphGlyph[info.GlyphCount];
        for (int i = 0; i < laidGlyphs.Length; i++)
        {
            NParagraphGlyph g = glyphs[i];
            laidGlyphs[i] = new ParagraphGlyph((int)g.Glyph, g.X, g.Y, g.Advance, utf8.CharIndex(g.TextIndex), (int)g.Line, g.Missing != 0);
        }

        ParagraphLine[] laidLines = new ParagraphLine[info.LineCount];
        List<MissingCharacter> missing = new List<MissingCharacter>();
        for (int i = 0; i < laidLines.Length; i++)
        {
            NParagraphLine l = lines[i];
            laidLines[i] = new ParagraphLine(utf8.CharIndex(l.TextStart), utf8.CharIndex(l.TextEnd), utf8.CharIndex(l.NextStart), l.Width, l.X, l.Baseline, (int)l.FirstGlyph, (int)l.GlyphCount, l.RightToLeft != 0, (LineEnd)l.EndKind);
            List<ShapedGlyph> lineGlyphs = new List<ShapedGlyph>((int)l.GlyphCount);
            for (int k = 0; k < l.GlyphCount; k++)
            {
                ParagraphGlyph g = laidGlyphs[l.FirstGlyph + k];
                lineGlyphs.Add(new ShapedGlyph(g.GlyphId, g.X, g.Y, g.Advance, g.TextIndex, g.IsMissing));
            }

            missing.AddRange(MissingInClusters(text, lineGlyphs, laidLines[i].TextStart, Math.Max(laidLines[i].TextEnd, laidLines[i].TextStart)));
        }

        float requested = options?.Width ?? float.PositiveInfinity;
        float boxWidth = float.IsNaN(requested) || requested <= 0f ? 0f : requested;
        Paragraph paragraph = new Paragraph(info.EmSize, boxWidth, options?.Align ?? TextAlign.Left, laidGlyphs, laidLines, info.ContentWidth, info.Height, info.Ascent, info.Descent, info.LineHeight, info.Truncated != 0, utf8.CharIndex(info.TextEnd), missing.ToArray());
        paragraph.SourceText = text;
        paragraph.SourceOptions = options;
        return paragraph;
    }

    /// <summary>
    /// The largest size between <paramref name="minSize" /> and <paramref name="maxSize" /> at which the whole of
    /// <paramref name="text" /> fits the box of <paramref name="options" /> (<see cref="Paragraph.Fits" />: its width,
    /// and its MaxLines / MaxHeight), found by halving to 1/64 pixel, with the paragraph laid out at it. When it does
    /// not fit even at <paramref name="minSize" />, the result is laid out at the minimum with Fits false. Sizes that are
    /// not positive numbers, or a minimum above the maximum, give the minimum's layout (or an empty one). Assumes that a
    /// text that fits at a size fits at every smaller one (true but for rare kerning effects at the edge of a break).
    /// </summary>
    /// <param name="text">The text.</param>
    /// <param name="minSize">The smallest size, pixels.</param>
    /// <param name="maxSize">The largest size, pixels.</param>
    /// <param name="options">The box, alignment, limits and shaping, or null for the defaults.</param>
    /// <returns>The size and the paragraph.</returns>
    public ParagraphFit FitParagraph(string text, float minSize, float maxSize, ParagraphOptions options = null)
    {
        float lowKey = MathF.Ceiling(minSize * 64f);
        float highKey = MathF.Floor(maxSize * 64f);
        if (!float.IsFinite(lowKey) || !float.IsFinite(highKey) || lowKey <= 0f || highKey < lowKey)
        {
            Paragraph paragraph = LayoutParagraph(text, minSize, options);
            return new ParagraphFit(paragraph.Size, paragraph.Size > 0f && paragraph.Fits(), paragraph);
        }

        long low = (long)lowKey;
        long high = (long)highKey;
        Paragraph top = LayoutParagraph(text, high / 64f, options);
        if (top.Fits()) return new ParagraphFit(top.Size, true, top);
        Paragraph bottom = LayoutParagraph(text, low / 64f, options);
        if (!bottom.Fits()) return new ParagraphFit(bottom.Size, false, bottom);
        Paragraph best = bottom;

        // low fits, high does not.
        while (high - low > 1)
        {
            long middle = low + ((high - low) / 2);
            Paragraph paragraph = LayoutParagraph(text, middle / 64f, options);
            if (paragraph.Fits())
            {
                low = middle;
                best = paragraph;
            }
            else
            {
                high = middle;
            }
        }

        return new ParagraphFit(best.Size, true, best);
    }

    /// <summary>The native form of paragraph options (null: the defaults). A width that is not a positive number is
    /// taken as the smallest positive one (every line then holds one cluster, as with a width of 0).</summary>
    internal static unsafe NParagraphOptions ToNative(ParagraphOptions options)
    {
        options ??= new ParagraphOptions();
        ShapingOptions shaping = options.Shaping ?? new ShapingOptions();
        float width = float.IsNaN(options.Width) || options.Width <= 0f ? float.Epsilon : options.Width;
        float maxHeight = options.MaxHeight.HasValue ? (float.IsNaN(options.MaxHeight.Value) || options.MaxHeight.Value < 0f ? 0f : options.MaxHeight.Value) : float.NaN;
        return new NParagraphOptions
        {
            Size = (uint)sizeof(NParagraphOptions),
            Width = width,
            Align = (uint)options.Align,
            MaxLines = options.MaxLines.HasValue ? Math.Max(options.MaxLines.Value, 0) : -1,
            MaxHeight = maxHeight,
            LetterSpacing = float.IsFinite(shaping.LetterSpacing) ? shaping.LetterSpacing : 0f,
            BreakAnywhere = Interop.Native.Flag(options.BreakAnywhere),
            Kerning = Interop.Native.Flag(shaping.Kerning),
        };
    }
}
