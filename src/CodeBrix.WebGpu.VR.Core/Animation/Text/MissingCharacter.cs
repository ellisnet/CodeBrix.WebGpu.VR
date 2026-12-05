using System;
using System.Globalization;
using System.Text;

namespace CodeBrix.WebGpu.VR.Animation.Text;

/// <summary>
/// A character of a text that its font does not have, and where it is in the text.
/// </summary>
public readonly struct MissingCharacter : IEquatable<MissingCharacter>
{
    /// <summary>
    /// Creates a missing-character record.
    /// </summary>
    /// <param name="textIndex">Where the character starts in the text, in UTF-16 code units.</param>
    /// <param name="character">The character.</param>
    public MissingCharacter(int textIndex, Rune character)
    {
        TextIndex = textIndex;
        Character = character;
    }

    /// <summary>Where the character starts in the text, in UTF-16 code units (a C# string index).</summary>
    public int TextIndex { get; }

    /// <summary>The character (a whole code point, so a character outside the Basic Multilingual Plane is one value).</summary>
    public Rune Character { get; }

    /// <inheritdoc />
    public bool Equals(MissingCharacter other) => TextIndex == other.TextIndex && Character == other.Character;

    /// <inheritdoc />
    public override bool Equals(object obj) => obj is MissingCharacter other && Equals(other);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(TextIndex, Character);

    /// <summary>Compares two records for equality.</summary>
    /// <param name="left">The first record.</param>
    /// <param name="right">The second record.</param>
    /// <returns><c>true</c> when both name the same character at the same index.</returns>
    public static bool operator ==(MissingCharacter left, MissingCharacter right) => left.Equals(right);

    /// <summary>Compares two records for inequality.</summary>
    /// <param name="left">The first record.</param>
    /// <param name="right">The second record.</param>
    /// <returns><c>true</c> when they differ.</returns>
    public static bool operator !=(MissingCharacter left, MissingCharacter right) => !left.Equals(right);

    /// <summary>The character as "U+XXXX 'c' at index".</summary>
    /// <returns>A short description.</returns>
    public override string ToString()
        => $"U+{Character.Value.ToString("X4", CultureInfo.InvariantCulture)} '{Character}' at {TextIndex.ToString(CultureInfo.InvariantCulture)}";
}
