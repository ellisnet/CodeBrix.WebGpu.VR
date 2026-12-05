namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>
/// The vertical metrics of a <see cref="Font" /> at one em size, in PIXELS, every value positive or zero: the ascent
/// above the baseline, the descent below it, the font's extra gap between lines, and the distance from one baseline
/// to the next (<c>Ascent + Descent + LineGap</c>).
/// </summary>
/// <param name="Size">The em size the metrics are for, in pixels (0 for a size that is not a positive number).</param>
/// <param name="Ascent">How far the font's line reaches above the baseline.</param>
/// <param name="Descent">How far the font's line reaches below the baseline (a positive number).</param>
/// <param name="LineGap">The font's extra space between the bottom of one line and the top of the next.</param>
/// <param name="LineHeight">The distance from one baseline to the next: <c>Ascent + Descent + LineGap</c>.</param>
/// <param name="CapHeight">The height of a capital letter above the baseline (the font's value; 0.7 em when the font gives none).</param>
/// <param name="XHeight">The height of a lowercase x above the baseline (the font's value; half an em when the font gives none).</param>
public readonly record struct FontMetrics(float Size, float Ascent, float Descent, float LineGap, float LineHeight, float CapHeight, float XHeight);
