using System;
using System.Runtime.InteropServices;
using CodeBrix.WebGpu.VR.Interop;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Interop;

public class NativeTextStructLayoutTests
{
    // The numbers of the fonts-and-text structs (ABI 1.1): those of crates/codebrix-hmd/src/types_scene.rs's layout test
    // and of the header's _Static_asserts.
    [Theory]
    [InlineData(typeof(NFontVariation), 8)]
    [InlineData(typeof(NFontInfo), 20)]
    [InlineData(typeof(NFontMetrics), 32)]
    [InlineData(typeof(NGlyphInfo), 16)]
    [InlineData(typeof(NShaping), 12)]
    [InlineData(typeof(NShapedGlyph), 24)]
    [InlineData(typeof(NTextMetrics), 44)]
    [InlineData(typeof(NParagraphOptions), 28)]
    [InlineData(typeof(NParagraphGlyph), 28)]
    [InlineData(typeof(NParagraphLine), 40)]
    [InlineData(typeof(NParagraphInfo), 48)]
    [InlineData(typeof(NOutlineCommand), 28)]
    [InlineData(typeof(NTextTextureOptions), 28)]
    [InlineData(typeof(NTextTextureInfo), 20)]
    [InlineData(typeof(NTextPanel), 80)]
    public void Text_structs_have_the_header_sizes(Type type, int size)
        => Marshal.SizeOf(type).Should().Be(size);

    [Theory]
    [InlineData(typeof(NFontMetrics), nameof(NFontMetrics.XHeight), 28)]
    [InlineData(typeof(NGlyphInfo), nameof(NGlyphInfo.Advance), 12)]
    [InlineData(typeof(NShaping), nameof(NShaping.Kerning), 8)]
    [InlineData(typeof(NShapedGlyph), nameof(NShapedGlyph.TextIndex), 16)]
    [InlineData(typeof(NShapedGlyph), nameof(NShapedGlyph.Missing), 20)]
    [InlineData(typeof(NTextMetrics), nameof(NTextMetrics.LineCount), 32)]
    [InlineData(typeof(NTextMetrics), nameof(NTextMetrics.GlyphCount), 36)]
    [InlineData(typeof(NTextMetrics), nameof(NTextMetrics.RightToLeft), 40)]
    [InlineData(typeof(NParagraphOptions), nameof(NParagraphOptions.MaxHeight), 16)]
    [InlineData(typeof(NParagraphOptions), nameof(NParagraphOptions.BreakAnywhere), 24)]
    [InlineData(typeof(NParagraphOptions), nameof(NParagraphOptions.Kerning), 25)]
    [InlineData(typeof(NParagraphGlyph), nameof(NParagraphGlyph.Line), 20)]
    [InlineData(typeof(NParagraphGlyph), nameof(NParagraphGlyph.Missing), 24)]
    [InlineData(typeof(NParagraphLine), nameof(NParagraphLine.FirstGlyph), 24)]
    [InlineData(typeof(NParagraphLine), nameof(NParagraphLine.EndKind), 32)]
    [InlineData(typeof(NParagraphLine), nameof(NParagraphLine.RightToLeft), 36)]
    [InlineData(typeof(NParagraphInfo), nameof(NParagraphInfo.ContentWidth), 20)]
    [InlineData(typeof(NParagraphInfo), nameof(NParagraphInfo.Truncated), 40)]
    [InlineData(typeof(NParagraphInfo), nameof(NParagraphInfo.TextEnd), 44)]
    [InlineData(typeof(NOutlineCommand), nameof(NOutlineCommand.Point), 4)]
    [InlineData(typeof(NOutlineCommand), nameof(NOutlineCommand.Control2), 20)]
    [InlineData(typeof(NTextTextureOptions), nameof(NTextTextureOptions.Color), 4)]
    [InlineData(typeof(NTextTextureOptions), nameof(NTextTextureOptions.Padding), 20)]
    [InlineData(typeof(NTextTextureOptions), nameof(NTextTextureOptions.Premultiplied), 24)]
    [InlineData(typeof(NTextTextureInfo), nameof(NTextTextureInfo.Origin), 12)]
    [InlineData(typeof(NTextPanel), nameof(NTextPanel.Font), 8)]
    [InlineData(typeof(NTextPanel), nameof(NTextPanel.LetterHeightPx), 16)]
    [InlineData(typeof(NTextPanel), nameof(NTextPanel.Color), 20)]
    [InlineData(typeof(NTextPanel), nameof(NTextPanel.PlateColor), 36)]
    [InlineData(typeof(NTextPanel), nameof(NTextPanel.CornerRadiusPx), 52)]
    [InlineData(typeof(NTextPanel), nameof(NTextPanel.Align), 60)]
    [InlineData(typeof(NTextPanel), nameof(NTextPanel.FixedWidthPx), 72)]
    [InlineData(typeof(NTextPanel), nameof(NTextPanel.FixedHeightPx), 76)]
    public void Text_struct_fields_have_the_header_offsets(Type type, string field, int offset)
        => Marshal.OffsetOf(type, field).ToInt32().Should().Be(offset);
}
