using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

// The structs of fonts and text (ABI 1.1), byte for byte as hmd-native-tools/crates/codebrix-hmd/include/codebrix_hmd.h
// declares them (Rust: crates/codebrix-hmd/src/types_scene.rs). Sizes and offsets are pinned by
// Interop/NativeTextStructLayoutTests. Text indices in these structs are UTF-8 BYTE offsets into the text passed.

/// <summary>CbhmdFontVariation (8 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NFontVariation
{
    public uint Tag;
    public float Value;
}

/// <summary>CbhmdFontInfo (output; 20 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NFontInfo
{
    public uint Size;
    public float UnitsPerEm;
    public uint GlyphCount;
    public uint AxisCount;
    public uint NamedInstanceCount;
}

/// <summary>CbhmdFontMetrics (output; 32 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NFontMetrics
{
    public uint Size;
    public float EmSize;
    public float Ascent;
    public float Descent;
    public float LineGap;
    public float LineHeight;
    public float CapHeight;
    public float XHeight;
}

/// <summary>CbhmdGlyphInfo (16 bytes): one character of a text.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NGlyphInfo
{
    public uint TextIndex;
    public uint Codepoint;
    public int Glyph;
    public float Advance;
}

/// <summary>CbhmdShaping (input; 12 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NShaping
{
    public uint Size;
    public float LetterSpacing;
    public byte Kerning;
    public byte Pad0;
    public byte Pad1;
    public byte Pad2;
}

/// <summary>CbhmdShapedGlyph (24 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NShapedGlyph
{
    public uint Glyph;
    public float X;
    public float Y;
    public float Advance;
    public uint TextIndex;
    public byte Missing;
    public byte Pad0;
    public byte Pad1;
    public byte Pad2;
}

/// <summary>CbhmdTextMetrics (output; 44 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NTextMetrics
{
    public uint Size;
    public float EmSize;
    public float Width;
    public float Height;
    public float Ascent;
    public float Descent;
    public float LineGap;
    public float LineHeight;
    public uint LineCount;
    public uint GlyphCount;
    public byte RightToLeft;
    public byte Pad0;
    public byte Pad1;
    public byte Pad2;
}

/// <summary>CbhmdParagraphOptions (input; 28 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NParagraphOptions
{
    public uint Size;
    public float Width;
    public uint Align;
    public int MaxLines;
    public float MaxHeight;
    public float LetterSpacing;
    public byte BreakAnywhere;
    public byte Kerning;
    public byte Pad0;
    public byte Pad1;
}

/// <summary>CbhmdParagraphGlyph (28 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NParagraphGlyph
{
    public uint Glyph;
    public float X;
    public float Y;
    public float Advance;
    public uint TextIndex;
    public uint Line;
    public byte Missing;
    public byte Pad0;
    public byte Pad1;
    public byte Pad2;
}

/// <summary>CbhmdParagraphLine (40 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NParagraphLine
{
    public uint TextStart;
    public uint TextEnd;
    public uint NextStart;
    public float Width;
    public float X;
    public float Baseline;
    public uint FirstGlyph;
    public uint GlyphCount;
    public uint EndKind;
    public byte RightToLeft;
    public byte Pad0;
    public byte Pad1;
    public byte Pad2;
}

/// <summary>CbhmdParagraphInfo (output; 48 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NParagraphInfo
{
    public uint Size;
    public float EmSize;
    public float BoxWidth;
    public uint GlyphCount;
    public uint LineCount;
    public float ContentWidth;
    public float Height;
    public float Ascent;
    public float Descent;
    public float LineHeight;
    public byte Truncated;
    public byte Pad0;
    public byte Pad1;
    public byte Pad2;
    public uint TextEnd;
}

/// <summary>CbhmdOutlineCommand (28 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NOutlineCommand
{
    public uint Kind;
    public NVec2 Point;
    public NVec2 Control1;
    public NVec2 Control2;
}

/// <summary>CbhmdTextTextureOptions (input; 28 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NTextTextureOptions
{
    public uint Size;
    public NVec4 Color;
    public uint Padding;
    public byte Premultiplied;
    public byte Mipmaps;
    public byte Srgb;
    public byte Pad;
}

/// <summary>CbhmdTextTextureInfo (output; 20 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NTextTextureInfo
{
    public uint Size;
    public uint Width;
    public uint Height;
    public NVec2 Origin;
}

/// <summary>CbhmdTextPanel (input; 80 bytes).</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct NTextPanel
{
    public uint Size;
    public uint Pad0;
    public ulong Font;
    public float LetterHeightPx;
    public NVec4 Color;
    public NVec4 PlateColor;
    public float CornerRadiusPx;
    public float PaddingPx;
    public uint Align;
    public float LineSpacing;
    public float FlashRateHz;
    public uint FixedWidthPx;
    public uint FixedHeightPx;
}
