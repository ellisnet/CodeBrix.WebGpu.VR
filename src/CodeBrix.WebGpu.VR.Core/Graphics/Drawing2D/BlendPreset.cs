namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>How a <see cref="SpriteBatch" /> blends what it draws with what is already in the panel's picture.</summary>
public enum BlendPreset
{
    /// <summary>No blending: the fragment replaces the pixel.</summary>
    Opaque,

    /// <summary>Straight (non-premultiplied) alpha: <c>src * a + dst * (1 - a)</c>.</summary>
    AlphaBlend,

    /// <summary>Premultiplied alpha: <c>src + dst * (1 - a)</c>.</summary>
    PremultipliedAlpha,

    /// <summary>Additive: <c>src * a + dst</c> (glows, particles).</summary>
    Additive,

    /// <summary>Multiply: <c>src * dst</c>.</summary>
    Multiply,

    /// <summary>
    /// Additive for a PREMULTIPLIED source (a render target's texels, a premultiplied tint): <c>src + dst</c> (alpha
    /// too). <see cref="Additive" /> multiplies the colour by alpha a second time, which takes a half-covered texel of a
    /// premultiplied picture down to a quarter.
    /// </summary>
    PremultipliedAdditive,

    /// <summary>
    /// Multiply for a PREMULTIPLIED source: <c>src * dst + dst * (1 - a)</c>. Where the source is opaque this is
    /// <see cref="Multiply" />; where it is transparent the pixel below is left as it is (a plain <see cref="Multiply" />
    /// of a transparent premultiplied texel - all zeros - would turn it black). The alpha below is kept (a multiply
    /// darkens; it does not change what is covered).
    /// </summary>
    PremultipliedMultiply,
}
