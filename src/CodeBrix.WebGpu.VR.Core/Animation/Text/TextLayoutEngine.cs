using System;
using System.Collections.Generic;
using System.Text;

namespace CodeBrix.WebGpu.VR.Animation.Text;

/// <summary>
/// Lays out blocks of text - several lines, wrapped to a width, aligned, spaced, trimmed - in
/// fonts the caller registered (<see cref="FontRegistry"/>; system fonts are never used). Shaping
/// (glyph choice, advances, kerning, ligatures), line breaking, alignment, justification and trimming
/// are done by the NATIVE text engine - the one that draws the text, so the numbers agree with the
/// picture. <see cref="Layout(FontRegistry, IReadOnlyList{TextRunDescriptor}, TextLayoutOptions)"/>
/// checks its arguments and returns at once; the block is laid out the first time a measured member of the
/// result is read (describing a text block for a drawing needs no layout on this side).
/// <para>
/// Line breaking: the text breaks at its own line breaks (LF, CR, CR LF, NEL, LS, PS, VT, FF) and,
/// with <see cref="TextLayoutOptions.MaxWidth"/>, wraps after spaces (not no-break spaces), after
/// hyphens inside words, after a zero width space and between CJK ideographs; a word wider than
/// the line is broken between characters. Spaces at a wrapped line's end hang past the width and
/// do not count in it. Lines are laid out left to right; with the default
/// <see cref="TextShapingMode.WholeParagraph"/> shaping a run whose first strong character is right
/// to left is placed from right to left (see that mode for its rules and limits; there is no
/// bidirectional reordering), with <see cref="TextShapingMode.PerCluster"/> every run is placed left
/// to right.
/// </para>
/// </summary>
public static class TextLayoutEngine
{
    /// <summary>
    /// Lays out one uniformly styled block of text.
    /// </summary>
    /// <param name="fonts">The registry the font comes from.</param>
    /// <param name="text">The text; null is treated as empty.</param>
    /// <param name="size">The em size, in calibrated drawing units; must be positive and finite.</param>
    /// <param name="familyName">The family; or <c>null</c> for the registry's first font.</param>
    /// <param name="options">The layout settings; or <c>null</c> for the defaults.</param>
    /// <returns>The laid-out block.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="fonts"/> is null.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the size or an option is out of range.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the registry holds no font at all.</exception>
    public static TextLayoutResult Layout(FontRegistry fonts, string text, float size, string familyName = null, TextLayoutOptions options = null)
        => Layout(fonts, new[] { new TextRunDescriptor(text ?? String.Empty, size, familyName) }, options);

    /// <summary>
    /// Lays out a sequence of styled runs as one block; the runs' texts are concatenated in order.
    /// </summary>
    /// <param name="fonts">The registry the fonts come from.</param>
    /// <param name="runs">The runs; at least one (pass one run with empty text to lay out nothing).</param>
    /// <param name="options">The layout settings; or <c>null</c> for the defaults.</param>
    /// <returns>The laid-out block.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="fonts"/> or <paramref name="runs"/> is null, or a run is null.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="runs"/> is empty or a run's family is not registered.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when an option is out of range.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the registry holds no font at all.</exception>
    public static TextLayoutResult Layout(FontRegistry fonts, IReadOnlyList<TextRunDescriptor> runs, TextLayoutOptions options = null)
    {
        if (fonts == null) { throw new ArgumentNullException(nameof(fonts)); }
        if (runs == null) { throw new ArgumentNullException(nameof(runs)); }
        if (runs.Count == 0) { throw new ArgumentException("At least one run is required; pass one run with empty text to lay out nothing.", nameof(runs)); }
        TextLayoutOptions settings = (options ?? new TextLayoutOptions()).Clone();
        settings.Validate();
        fonts.CheckShaping(settings.Shaping);
        settings.Ellipsis ??= String.Empty;
        TextRunDescriptor[] copy = Copy(runs);
        var text = new StringBuilder();
        foreach (TextRunDescriptor run in copy)
        {
            fonts.ResolveFamilyName(run.FamilyName);
            text.Append(run.Text);
        }
        return new TextLayoutResult(fonts, text.ToString(), copy, settings);
    }

    private static TextRunDescriptor[] Copy(IReadOnlyList<TextRunDescriptor> runs)
    {
        var copy = new TextRunDescriptor[runs.Count];
        for (int i = 0; i < copy.Length; i++)
        {
            copy[i] = runs[i] ?? throw new ArgumentNullException(nameof(runs), "A run is null.");
        }
        return copy;
    }
}
