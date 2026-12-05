using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Native;
using CodeBrix.WebGpu.VR.Animation.Paths;

namespace CodeBrix.WebGpu.VR.Animation.Text;

/// <summary>
/// One line of text shaped and outlined by the NATIVE text engine (the engine that draws it):
/// glyph outlines as path verbs and points placed from the pen at (0, 0) on the baseline, the advance, the family
/// it resolved to, the ink box and the characters the font lacks.
/// </summary>
internal sealed class TextOutline
{
    internal const byte VerbMove = 0;
    internal const byte VerbLine = 1;
    internal const byte VerbQuad = 2;
    internal const byte VerbCubic = 3;
    internal const byte VerbClose = 4;

    /// <summary>An outline as the native engine answers it.</summary>
    /// <param name="verbs">The path verbs.</param>
    /// <param name="points">The verbs' points as x, y pairs.</param>
    /// <param name="advance">The advance width, tracking included.</param>
    /// <param name="familyName">The family the text resolved to.</param>
    /// <param name="ink">The ink box, or null.</param>
    /// <param name="missing">The characters the font lacks.</param>
    /// <param name="rightToLeft">Whether the line was shaped right to left.</param>
    internal TextOutline(byte[] verbs, float[] points, float advance, string familyName, RectangleF? ink, MissingCharacter[] missing,
        bool rightToLeft = false)
    {
        IsRightToLeft = rightToLeft;
        Verbs = verbs ?? Array.Empty<byte>();
        Points = points ?? Array.Empty<float>();
        Advance = advance;
        FamilyName = familyName;
        InkBounds = ink;
        Missing = missing ?? Array.Empty<MissingCharacter>();
    }

    /// <summary>The path verbs, in order.</summary>
    public byte[] Verbs { get; }

    /// <summary>The verbs' points as x, y pairs: one for move/line, two for quad, three for cubic, none for close.</summary>
    public float[] Points { get; }

    /// <summary>The line's advance width, tracking included.</summary>
    public float Advance { get; }

    /// <summary>The family the text resolved to.</summary>
    public string FamilyName { get; }

    /// <summary>The box around every outline point (control points included); null when there is no ink.</summary>
    public RectangleF? InkBounds { get; }

    /// <summary>The characters the font lacks, in text order (empty when it has them all).</summary>
    public MissingCharacter[] Missing { get; }

    /// <summary>Whether the line was shaped right to left (whole-paragraph shaping only).</summary>
    public bool IsRightToLeft { get; }

    /// <summary>Shapes and outlines a line of text with the native engine.</summary>
    /// <param name="fonts">The registry to resolve the family from.</param>
    /// <param name="text">The text; null is treated as empty.</param>
    /// <param name="size">The em size, calibrated units.</param>
    /// <param name="familyName">The family, or null for the default font.</param>
    /// <param name="tracking">Extra space after every character but the last, as a fraction of the size.</param>
    /// <param name="kerning">Whether the font's kerning is applied.</param>
    /// <param name="missingCharacters">What is drawn for a character the font lacks.</param>
    /// <param name="shaping">Where the glyphs come from.</param>
    /// <returns>The outline.</returns>
    public static TextOutline Build(FontRegistry fonts, string text, float size, string familyName, float tracking, bool kerning = true,
        MissingCharacterMode missingCharacters = MissingCharacterMode.FontDefault, TextShapingMode shaping = TextShapingMode.WholeParagraph)
        => DrawingNative.Current.ShapeLine(fonts, text ?? String.Empty, size, familyName, tracking, kerning, missingCharacters, shaping);

    /// <summary>Adds stored glyph outlines to a path builder, moved by an offset.</summary>
    /// <param name="builder">The builder to add to.</param>
    /// <param name="verbs">The outline's verbs.</param>
    /// <param name="p">The outline's points, as x, y pairs.</param>
    /// <param name="dx">The horizontal offset.</param>
    /// <param name="dy">The vertical offset.</param>
    internal static void AppendTo(PathGeometryBuilder builder, byte[] verbs, float[] p, float dx, float dy)
    {
        int index = 0;
        foreach (byte verb in verbs)
        {
            switch (verb)
            {
                case VerbMove:
                    builder.MoveTo(new PointF(p[index] + dx, p[index + 1] + dy));
                    index += 2;
                    break;
                case VerbLine:
                    builder.LineTo(new PointF(p[index] + dx, p[index + 1] + dy));
                    index += 2;
                    break;
                case VerbQuad:
                    builder.QuadraticTo(new PointF(p[index] + dx, p[index + 1] + dy), new PointF(p[index + 2] + dx, p[index + 3] + dy));
                    index += 4;
                    break;
                case VerbCubic:
                    builder.CubicTo(new PointF(p[index] + dx, p[index + 1] + dy), new PointF(p[index + 2] + dx, p[index + 3] + dy),
                        new PointF(p[index + 4] + dx, p[index + 5] + dy));
                    index += 6;
                    break;
                default:
                    builder.Close();
                    break;
            }
        }
    }
}
