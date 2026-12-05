using System;
using System.Linq;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Text;

namespace ForestGame.Present;

/// <summary>
/// The measures of a text as a panel shows it: its picture's size and where its capital letters
/// sit in it, so that pictures made of several panels line up as the Rust game's single pictures
/// did. Lines are a fixed pitch apart (9/7 of the letter height, the Rust dot font's) whatever the
/// font's own line height.
/// </summary>
/// <param name="Width">The picture's width, pixels.</param>
/// <param name="Height">The picture's height, pixels.</param>
/// <param name="CapTop">From the picture's top to the first line's capital letters' top, pixels.</param>
/// <param name="CapBlock">From the first line's capitals' top to the last line's baseline, pixels.</param>
/// <param name="LineSpacing">The panel's line spacing that gives the fixed pitch.</param>
public readonly record struct TextMeasure(int Width, int Height, float CapTop, float CapBlock, float LineSpacing)
{
    /// <summary>How far the capitals' block centre is below the picture's centre, pixels.</summary>
    public float CapCentreBelowMiddle => CapTop + CapBlock * 0.5f - Height * 0.5f;
}

/// <summary>Text for the heads-up display: measured and shown in the game's font (Doto) or, without one, the library's dot font.</summary>
public sealed class HudText
{
    /// <summary>The line pitch relative to the letter height (the Rust dot font's 9 rows for 7).</summary>
    public const float LinePitch = 9f / 7f;

    /// <summary>Text in <paramref name="font"/> (null: the library's dot font).</summary>
    /// <param name="font">The font.</param>
    public HudText(Font font)
    {
        Font = font;
    }

    /// <summary>The font (null: the dot font).</summary>
    public Font Font { get; }

    /// <summary>Measures <paramref name="text"/> (lines separated by '\n') with capitals <paramref name="letterHeight"/> pixels tall, without padding.</summary>
    /// <param name="text">The text.</param>
    /// <param name="letterHeight">The capitals' height, pixels.</param>
    /// <returns>Its measures.</returns>
    public TextMeasure Measure(string text, float letterHeight)
    {
        string[] lines = text.Split('\n');
        float pitch = letterHeight * LinePitch;
        if (Font == null)
        {
            // The dot font: 5 x 7 blocks, 6 apart, lines 9 apart, at a whole number of pixels a block.
            int scale = Math.Max(1, (int)(letterHeight / 7f));
            int widest = lines.Max(l => l.Length);
            int w = widest == 0 ? 0 : (widest * 6 - 1) * scale;
            int h = (lines.Length * 9 - 2) * scale;
            return new TextMeasure(w, h, 0f, h, 1f);
        }
        float size = SizeFor(letterHeight);
        FontMetrics m = Font.GetMetrics(size);
        Paragraph p = Font.LayoutParagraph(text, size, new ParagraphOptions { Align = TextAlign.Center });
        // The library adds (spacing - 1) line heights between lines and draws the first baseline
        // one ascent below the picture's top.
        float spacing = p.LineHeight > 0f ? pitch / p.LineHeight : 1f;
        float height = p.Height + (spacing - 1f) * p.LineHeight * (lines.Length - 1);
        return new TextMeasure((int)MathF.Ceiling(p.ContentWidth), (int)MathF.Ceiling(height), p.Ascent - m.CapHeight, m.CapHeight + pitch * (lines.Length - 1), spacing);
    }

    /// <summary>The width of <paramref name="text"/> (one line), pixels, unrounded.</summary>
    /// <param name="text">The text.</param>
    /// <param name="letterHeight">The capitals' height, pixels.</param>
    /// <returns>The width.</returns>
    public float Width(string text, float letterHeight)
    {
        if (Font == null)
        {
            int scale = Math.Max(1, (int)(letterHeight / 7f));
            return text.Length == 0 ? 0f : (text.Length * 6 - 1) * scale;
        }
        return Font.MeasureText(text, SizeFor(letterHeight)).Width;
    }

    /// <summary>A panel's text content: <paramref name="text"/> in <paramref name="colour"/>, no plate, no padding.</summary>
    /// <param name="text">The text.</param>
    /// <param name="letterHeight">The capitals' height, pixels.</param>
    /// <param name="colour">The colour (sRGB bytes, as the Rust game's).</param>
    /// <returns>The content.</returns>
    public TextPanel Content(string text, float letterHeight, (byte R, byte G, byte B, byte A) colour)
    {
        TextMeasure m = Measure(text, letterHeight);
        return new TextPanel(text)
        {
            Font = Font,
            LetterHeight = letterHeight,
            Color = new Color4(colour.R / 255f, colour.G / 255f, colour.B / 255f, colour.A / 255f),
            Padding = 0f,
            LineSpacing = m.LineSpacing,
            Align = TextAlign.Center,
        };
    }

    private float SizeFor(float letterHeight)
    {
        float cap = Font.GetMetrics(1f).CapHeight;
        return cap > 0f ? letterHeight / cap : letterHeight / 0.7f;
    }
}
