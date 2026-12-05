using System;
using System.Collections.Generic;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// A limited palette for <see cref="ColorRules"/>: YOUR pigments (the library ships none), how far a
/// colour is pulled onto them (<see cref="Snap"/>, in Oklab) and what "on the palette" means
/// (<see cref="Mode"/>). Checked by <see cref="ColorRules.Validate"/>.
/// </summary>
public sealed class PaintPalette
{
    /// <summary>
    /// A palette of pigments, fully snapped (<see cref="Snap"/> 1) onto the nearest pigment
    /// (<see cref="PaletteMode.Nearest"/>).
    /// </summary>
    /// <param name="pigments">The pigments, 1 to <see cref="ColorRules.MaxPigments"/> colours (their alpha is not used). Copied.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="pigments"/> is null.</exception>
    public PaintPalette(IEnumerable<Color> pigments)
    {
        if (pigments == null) { throw new ArgumentNullException(nameof(pigments)); }
        Pigments = new List<Color>(pigments);
    }

    /// <summary>The pigments, 1 to <see cref="ColorRules.MaxPigments"/> colours (their alpha is not used).</summary>
    public IReadOnlyList<Color> Pigments { get; set; }

    /// <summary>How far the colour moves onto the palette, in Oklab: 0 = untouched .. 1 = fully on it (1 by default).</summary>
    public float Snap { get; set; } = 1f;

    /// <summary>What "on the palette" means (<see cref="PaletteMode.Nearest"/> by default).</summary>
    public PaletteMode Mode { get; set; }

    /// <summary>A copy of the palette (the pigment list copied too).</summary>
    /// <returns>The copy.</returns>
    public PaintPalette Clone() => new PaintPalette(Pigments ?? Array.Empty<Color>()) { Snap = Snap, Mode = Mode };
}
