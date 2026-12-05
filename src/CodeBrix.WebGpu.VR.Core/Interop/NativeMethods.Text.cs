using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

/// <summary>
/// The fonts-and-text functions of the C interface (ABI 1.1): #33-39 (session-free: fonts are process-wide), #43
/// (text textures) and #100 (text panels). Text indices cross as UTF-8 byte offsets.
/// </summary>
internal static unsafe partial class NativeMethods
{
    // ---- Fonts and text (#33-39) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_font_create(byte* bytes, uint len, uint collectionIndex, byte* familyOverride, uint familyLen, NFontVariation* variations, uint variationCount, ulong* font);

    [LibraryImport(Library)]
    internal static partial int cbhmd_font_info(ulong font, NFontInfo* info, byte* family, uint cap, uint* len);

    [LibraryImport(Library)]
    internal static partial int cbhmd_font_metrics(ulong font, float size, NFontMetrics* metrics);

    [LibraryImport(Library)]
    internal static partial int cbhmd_font_glyphs(ulong font, byte* text, uint len, float size, NGlyphInfo* glyphs, uint cap, uint* count);

    [LibraryImport(Library)]
    internal static partial int cbhmd_text_shape(ulong font, byte* text, uint len, float size, NShaping* options, NShapedGlyph* glyphs, uint cap, uint* count, NTextMetrics* metrics, float* lineWidths, uint lineCap);

    [LibraryImport(Library)]
    internal static partial int cbhmd_text_paragraph(ulong font, byte* text, uint len, float size, NParagraphOptions* options, NParagraphGlyph* glyphs, uint glyphCap, NParagraphLine* lines, uint lineCap, NParagraphInfo* info);

    [LibraryImport(Library)]
    internal static partial int cbhmd_font_glyph_outline(ulong font, int glyph, NOutlineCommand* commands, uint cap, uint* count);

    /// <summary>#13 with a null session: releases a font (fonts are process-wide).</summary>
    [LibraryImport(Library, EntryPoint = "cbhmd_destroy")]
    internal static partial int cbhmd_destroy_font(nint session, ulong font);

    // ---- Text textures (#43) and text panels (#100) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_text_texture_create(SessionSafeHandle s, ulong font, byte* text, uint len, float size, NParagraphOptions* paragraph, NTextTextureOptions* options, ulong* texture, NTextTextureInfo* info);

    [LibraryImport(Library)]
    internal static partial int cbhmd_panel_text_set(SessionSafeHandle s, ulong panel, NTextPanel* text, byte* utf8, uint len);
}
