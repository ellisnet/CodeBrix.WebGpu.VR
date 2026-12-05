using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Text;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Native text as a panel's content (<see cref="Panel.SetText"/>): lines of text in a font (the built-in dot font when
/// none is given) on an optional rounded plate. The picture is drawn natively by the same engine that measures text
/// (<see cref="Font.LayoutParagraph"/>), once when it is set; its pixel size follows the text unless fixed.
/// </summary>
public sealed class TextPanel
{
    /// <summary>Creates a text panel's content with the defaults (white text, no plate, the dot font).</summary>
    public TextPanel()
    {
    }

    /// <summary>Creates a text panel's content showing <paramref name="text"/>.</summary>
    /// <param name="text">The text (lines separated by '\n').</param>
    public TextPanel(string text)
    {
        Text = text;
    }

    /// <summary>The text; lines are separated by '\n'. Default empty.</summary>
    public string Text { get; set; } = string.Empty;

    /// <summary>The font, or null (the default) for the built-in 5 x 7 dot font.</summary>
    public Font Font { get; set; }

    /// <summary>The height of a capital letter, in the panel picture's pixels (default 28). The dot font's letters are a
    /// whole number of blocks tall: its height is rounded down to a multiple of 7 (at least 7).</summary>
    public float LetterHeight { get; set; } = 28f;

    /// <summary>The text colour: sRGB-encoded, straight alpha, 0 to 1 (default white).</summary>
    public Color4 Color { get; set; } = Color4.White;

    /// <summary>The plate behind the text: sRGB-encoded, straight alpha, 0 to 1 (default fully transparent: no plate).</summary>
    public Color4 PlateColor { get; set; } = new Color4(0f, 0f, 0f, 0f);

    /// <summary>The plate's corner radius in pixels (default 0).</summary>
    public float CornerRadius { get; set; }

    /// <summary>Empty pixels between the plate's edge and the text on every side (default 8).</summary>
    public float Padding { get; set; } = 8f;

    /// <summary>How lines sit across the picture (default centred). The dot font always centres its lines.</summary>
    public TextAlign Align { get; set; } = TextAlign.Center;

    /// <summary>The distance between baselines as a multiple of the font's line height (default 1).</summary>
    public float LineSpacing { get; set; } = 1f;

    /// <summary>Flashes per second (shown in the first half of each period); 0 (the default) for steady text.</summary>
    public float FlashRate { get; set; }

    /// <summary>The picture's width in pixels; 0 (the default) follows the text. With a width, text in a TrueType font
    /// wraps to it.</summary>
    public int FixedWidth { get; set; }

    /// <summary>The picture's height in pixels; 0 (the default) follows the text.</summary>
    public int FixedHeight { get; set; }
}
