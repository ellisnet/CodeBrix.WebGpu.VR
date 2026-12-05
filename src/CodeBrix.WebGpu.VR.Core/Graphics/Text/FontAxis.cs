namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>
/// One axis of a variable font's design space (<see cref="Font.VariationAxes"/>): its four-character tag and its
/// smallest, default and largest value in the axis's own (user-space) units - the members of
/// <c>CodeBrix.Imaging.Fonts.FontVariationAxis</c> without its name.
/// </summary>
public sealed class FontAxis
{
    internal FontAxis(string tag, float minValue, float defaultValue, float maxValue, bool isHidden)
    {
        Tag = tag;
        MinValue = minValue;
        DefaultValue = defaultValue;
        MaxValue = maxValue;
        IsHidden = isHidden;
    }

    /// <summary>The axis tag, such as <c>"wght"</c> (Doto: <c>"wght"</c> and <c>"ROND"</c>).</summary>
    public string Tag { get; }

    /// <summary>The smallest value.</summary>
    public float MinValue { get; }

    /// <summary>The value of the font's default instance.</summary>
    public float DefaultValue { get; }

    /// <summary>The largest value.</summary>
    public float MaxValue { get; }

    /// <summary>Whether the font hides the axis from users (an axis for the font's own use).</summary>
    public bool IsHidden { get; }

    /// <summary>The axis as text.</summary>
    /// <returns>For example <c>wght 100..900 (default 400)</c>.</returns>
    public override string ToString() => string.Create(System.Globalization.CultureInfo.InvariantCulture, $"{Tag} {MinValue}..{MaxValue} (default {DefaultValue})");
}
