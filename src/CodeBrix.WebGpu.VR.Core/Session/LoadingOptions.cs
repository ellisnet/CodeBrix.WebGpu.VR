using System;
using CodeBrix.WebGpu.VR.Graphics;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// How the LOADING DISPLAY looks and fades (<see cref="SessionLoading.Begin"/>, <see cref="SessionOptions.Loading"/>): a
/// calm field of one colour over the whole view and, unless <see cref="ShowText"/> is off, one short line in the middle
/// of it, in the library's own font (the built-in dot font, or the font given to <see cref="VrSession.InterfaceFont"/>).
/// </summary>
/// <remarks>
/// The line hangs in the world in front of the wearer and follows the gaze lazily (it stays put while the gaze is within
/// 20 degrees of it, then turns after it at most 60 degrees a second): on a uniform field it is the one thing that answers
/// a turn of the head, so it never swims with the head and is never lost.
/// </remarks>
public sealed class LoadingOptions
{
    /// <summary>The default line.</summary>
    public const string DefaultText = "LOADING...";

    /// <summary>The field's colour (LINEAR RGB, as <see cref="FadeSettings.Color"/>; alpha is ignored). Default a dark
    /// blue-grey.</summary>
    public Color4 Color { get; set; } = new Color4(0.012f, 0.014f, 0.02f);

    /// <summary>Whether the line is shown (default true; false: the field alone, as for a fade to white that holds while
    /// a level loads).</summary>
    public bool ShowText { get; set; } = true;

    /// <summary>The line (default <see cref="DefaultText"/>; at most 200 UTF-8 bytes, lines separated by '\n').</summary>
    public string Text { get; set; } = DefaultText;

    /// <summary>The line's colour: sRGB-encoded, straight alpha, 0 to 1 (default a soft white).</summary>
    public Color4 TextColor { get; set; } = new Color4(225f / 255f, 228f / 255f, 235f / 255f);

    /// <summary>How long the field takes to cover the world (default 0.3 s; zero: at once). The first frame of a
    /// session is covered at once.</summary>
    public TimeSpan FadeIn { get; set; } = TimeSpan.FromSeconds(0.3);

    /// <summary>How long it takes to uncover the world at the end (default 0.5 s; zero: at once).</summary>
    public TimeSpan FadeOut { get; set; } = TimeSpan.FromSeconds(0.5);

    /// <summary>The native struct for these options; <paramref name="text"/> holds the line's UTF-8 bytes (pinned by the
    /// caller).</summary>
    internal unsafe Interop.NLoadingOptions ToNative(byte* text, int textLen)
    {
        if (FadeIn < TimeSpan.Zero || FadeIn > TimeSpan.FromSeconds(10) || FadeOut < TimeSpan.Zero || FadeOut > TimeSpan.FromSeconds(10))
        {
            throw new ArgumentOutOfRangeException(nameof(FadeIn), "The loading display's fades are 0 to 10 seconds.");
        }

        var n = new Interop.NLoadingOptions
        {
            Size = (uint)sizeof(Interop.NLoadingOptions),
            Flags = ShowText ? 1u : 0u,
            ColorR = Color.R,
            ColorG = Color.G,
            ColorB = Color.B,
            FadeIn = (float)FadeIn.TotalSeconds,
            FadeOut = (float)FadeOut.TotalSeconds,
            Text = text,
            TextLen = (uint)textLen,
        };
        n.TextColor[0] = Byte(TextColor.R);
        n.TextColor[1] = Byte(TextColor.G);
        n.TextColor[2] = Byte(TextColor.B);
        n.TextColor[3] = Byte(TextColor.A);
        return n;
    }

    private static byte Byte(float v) => (byte)Math.Clamp((int)MathF.Round(v * 255f), 0, 255);
}
