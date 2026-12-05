using System;
using System.Text;
using CodeBrix.WebGpu.VR.Graphics.Text;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

public sealed partial class Panel
{
    /// <summary>
    /// The panel's content becomes native text (a command): <paramref name="text"/>'s lines in its font (the built-in
    /// dot font when it has none) on its plate. The picture is drawn on the calling thread by the native text engine
    /// and replaces any earlier content; a flashing rate makes the panel blink natively.
    /// </summary>
    /// <param name="text">What to show.</param>
    /// <exception cref="ArgumentNullException"><paramref name="text"/> is null.</exception>
    /// <exception cref="VrException">A value is out of range (<see cref="VrStatus.InvalidArgument"/>: a letter height
    /// outside 1 to 1024, a picture larger than 8192 pixels on a side) or the panel is destroyed
    /// (<see cref="VrStatus.InvalidHandle"/>).</exception>
    public unsafe void SetText(TextPanel text)
    {
        ArgumentNullException.ThrowIfNull(text);
        Font font = text.Font ?? Font.BuiltInDot;
        byte[] utf8 = Encoding.UTF8.GetBytes(text.Text ?? string.Empty);
        NTextPanel n = new NTextPanel
        {
            Size = (uint)sizeof(NTextPanel),
            Font = font.Handle,
            LetterHeightPx = text.LetterHeight,
            Color = new NVec4 { X = text.Color.R, Y = text.Color.G, Z = text.Color.B, W = text.Color.A },
            PlateColor = new NVec4 { X = text.PlateColor.R, Y = text.PlateColor.G, Z = text.PlateColor.B, W = text.PlateColor.A },
            CornerRadiusPx = text.CornerRadius,
            PaddingPx = text.Padding,
            Align = (uint)text.Align,
            LineSpacing = text.LineSpacing,
            FlashRateHz = text.FlashRate,
            FixedWidthPx = (uint)Math.Max(text.FixedWidth, 0),
            FixedHeightPx = (uint)Math.Max(text.FixedHeight, 0),
        };
        fixed (byte* p = utf8)
        {
            OnOtherContent();
            NativeCall.Check(NativeMethods.cbhmd_panel_text_set(session.Native, Handle, &n, p, (uint)utf8.Length), "Setting a panel's text");
        }

        GC.KeepAlive(font);
    }
}
