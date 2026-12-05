using System;

namespace CodeBrix.WebGpu.VR.Animation.Cbds;

/// <summary>
/// The constants of the CodeBrix drawing-description format ("CBDS", a ".cbds" blob): what
/// <see cref="CbdsWriter"/> writes and the native library reads (crate codebrix-hmd-animation, module
/// <c>vr::cbds</c>). The full specification is hmd-native-tools/specs/cbds-format.md; this class and that
/// document must change together. One blob is one drawing (a <see cref="DrawingSession"/> as it describes itself).
/// </summary>
/// <remarks>
/// CONTAINER (as the model-data format CBMD): a 32-byte header (magic, u16 major, u16 minor, u32 section count,
/// u32 reserved, u32 total length, 12 reserved bytes), then one 24-byte table entry per section (u32 tag, u32
/// record size, u32 record count, u32 reserved, u32 offset, u32 length), then the sections, each starting at a
/// multiple of 16 bytes, zero padded; little-endian. Every section of the version is present, empty ones too, in
/// the order of <see cref="Tags"/>. A reader refuses another major version and, for a higher minor version, reads
/// the fields it knows at the start of each record and skips the rest (record sizes come from the table).
/// </remarks>
internal static class CbdsFormat
{
    /// <summary>The major version written; a reader refuses another.</summary>
    public const int MajorVersion = 1;

    /// <summary>
    /// The minor version written; a reader accepts higher ones (it skips trailing fields and sections it does not
    /// know) and refuses lower ones (blobs are not stored: the writer and the reader ship together). Version 1.2 gave an
    /// SVG resource its flag, <see cref="SvgDocumentSet"/>.
    /// </summary>
    public const int MinorVersion = 2;

    /// <summary>The file extension of a blob, with its dot.</summary>
    public const string FileExtension = ".cbds";

    /// <summary>The size of the header, bytes.</summary>
    public const int HeaderSize = 32;

    /// <summary>The size of one section table entry, bytes.</summary>
    public const int TableEntrySize = 24;

    /// <summary>The alignment of every section, bytes.</summary>
    public const int Alignment = 16;

    /// <summary>An index or offset meaning "none".</summary>
    public const uint None = uint.MaxValue;

    /// <summary>The number of samples a function easing curve is turned into.</summary>
    public const int CurveSamples = 256;

    /// <summary>The four bytes every blob starts with: "CBDS" in ASCII.</summary>
    public static ReadOnlySpan<byte> Magic => "CBDS"u8;

    /// <summary>RSRC kind: a picture (straight RGBA8, sRGB-encoded, rows top first).</summary>
    public const uint ResourcePicture = 1;

    /// <summary>RSRC kind: an SVG document's markup (UTF-8), or with <see cref="SvgDocumentSet"/> an SVG document set.</summary>
    public const uint ResourceSvg = 2;

    /// <summary>
    /// (1.2) The flag of an SVG resource whose contents are an SVG DOCUMENT SET: the document's markup and the separate
    /// documents its <c>&lt;image&gt;</c> elements name, with their links (specification section 7; written by
    /// <see cref="Svg.SvgExternalDocuments.EncodeSet"/>). An SVG document that names none crosses as its markup alone
    /// (flags 0).
    /// </summary>
    public const uint SvgDocumentSet = 1;

    /// <summary>RSRC kind: a Lottie document's JSON (UTF-8).</summary>
    public const uint ResourceLottie = 3;

    /// <summary>RSRC kind: brushstroke records (64 bytes each, then one own-weight byte each when flag 1 is set).</summary>
    public const uint ResourceStrokes = 4;

    /// <summary>RSRC kind: brush tips (every mip level's texels, two bytes each).</summary>
    public const uint ResourceTips = 5;

    /// <summary>
    /// How many poses per second of travel an application's way in (a formation member's <c>IArrivalPath</c> that is
    /// not one of the library's) and a falling member's air offset are sampled at (at least 64, at most 1024 per
    /// member); linearly interpolated natively.
    /// </summary>
    public const int PathSamplesPerSecond = 60;

    /// <summary>RSRC kind: a live picture (pixels that change in place; written separately by the picture's handle).</summary>
    public const uint ResourceLive = 6;

    /// <summary>The size of one embedded brushstroke record, bytes.</summary>
    public const int StrokeRecordSize = 64;

    /// <summary>The section tags, in the order written (version 1.2, whose sections are 1.1's).</summary>
    public static readonly string[] Tags =
    {
        "STRG", "U32S", "F32S", "BLOB", "SESN", "LAYR", "ELEM", "KLIN", "KARR", "KCIR", "KELL", "KREC", "KPLY", "KPTH",
        "KTXT", "KTBK", "TRUN", "TLOP", "KIMG", "KSPR", "SPSH", "KGRP", "KPAR", "PSYS", "PEMT", "PATH", "STRK", "FILL",
        "STOP", "EFCT", "MASK", "TRCK", "KEYF", "CURV", "BIND", "PTRV", "PTRN", "CAMR", "TRAN", "TIML", "CUES", "DBGO",
        "RSRC", "FONT",
        // 1.1
        "KNOI", "KBST", "KBSS", "BSAN", "PICK", "RULE", "BMOR", "FROP", "SFIN", "WSRC", "WREF", "WRFL", "RIPL", "RDRP",
        "SWEL", "SAFE", "SGDE", "SCRP", "SVGD", "KSVG", "SPRT", "LIMG", "LOTD", "KLOT", "KCAP", "CCUE", "CSTY",
        "FORM", "FMEM", "FSWY", "KOWN",
    };

    /// <summary>The record size of each section of <see cref="Tags"/> (1 for byte sections, 4 for the number pools).</summary>
    public static readonly int[] RecordSizes =
    {
        1, 4, 4, 1, 64, 108, 88, 28, 32, 32, 36, 40, 32, 56,
        60, 72, 36, 52, 52, 36, 12, 8, 12, 16, 112, 20, 36, 36,
        8, 36, 56, 16, 60, 8, 56, 20, 60, 28, 56, 24, 60, 36,
        32, 28,
        // 1.1
        88, 44, 84, 36, 32, 40, 40, 60, 44, 32, 72, 36, 128, 24,
        20, 36, 68, 16, 24, 108, 56, 12, 12, 92, 40, 84, 116,
        8, 104, 104, 60,
    };

    /// <summary>The index of a tag in <see cref="Tags"/>.</summary>
    /// <param name="tag">The tag.</param>
    /// <returns>The index.</returns>
    public static int IndexOf(string tag) => Array.IndexOf(Tags, tag);

    /// <summary>A tag as the little-endian u32 the section table stores.</summary>
    /// <param name="tag">Four ASCII characters.</param>
    /// <returns>The value.</returns>
    public static uint TagValue(string tag) => tag[0] | ((uint)tag[1] << 8) | ((uint)tag[2] << 16) | ((uint)tag[3] << 24);

    /// <summary>A position rounded up to the alignment.</summary>
    /// <param name="position">The position.</param>
    /// <returns>The aligned position.</returns>
    public static int Align(int position) => (position + Alignment - 1) / Alignment * Alignment;
}
