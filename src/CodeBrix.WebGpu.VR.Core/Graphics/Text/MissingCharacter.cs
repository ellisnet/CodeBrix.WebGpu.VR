using System.Text;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>
/// A character of a text that the font's character map does not hold: its UTF-16 index in the text and the character.
/// Default-ignorable characters (format characters, variation selectors and the like) are never reported: shaping
/// makes them invisible either way. The character is drawn as the font's own <c>.notdef</c> glyph (glyph 0).
/// </summary>
/// <param name="TextIndex">The character's UTF-16 index in the text (the high surrogate's, for a character beyond U+FFFF).</param>
/// <param name="Character">The character.</param>
public readonly record struct MissingCharacter(int TextIndex, Rune Character);
