namespace CodeBrix.WebGpu.VR.Animation.Text;

/// <summary>
/// What is drawn for a character the font does not have. There is never a fallback font and
/// never a system font: the text keeps the font it was given, and the character keeps the
/// advance the font gives it (its <c>.notdef</c> glyph's), whatever the mode - so the layout is
/// the same in every mode. Whatever the mode, the missing characters are REPORTED
/// (<c>TextShape.MissingCharacters</c>, <c>TextLayoutResult.MissingCharacters</c>,
/// <c>FontRegistry.GetMissingCharacters</c>, and a session report).
/// </summary>
public enum MissingCharacterMode
{
    /// <summary>
    /// The font's own <c>.notdef</c> glyph, ink or not (the default - what text has always drawn):
    /// a box in a font whose <c>.notdef</c> is a box (Roboto), nothing visible in a font whose
    /// <c>.notdef</c> is empty (Open Sans).
    /// </summary>
    FontDefault = 0,

    /// <summary>
    /// A visible box, always: the font's <c>.notdef</c> glyph when it has ink, otherwise a hollow
    /// box drawn inside the character's advance (from the baseline to the cap height, inset a
    /// tenth of an em, its wall 0.06 em). You see that a character is missing.
    /// </summary>
    ShowTofu = 1,

    /// <summary>Nothing visible: a blank advance, like a space.</summary>
    Blank = 2,
}
