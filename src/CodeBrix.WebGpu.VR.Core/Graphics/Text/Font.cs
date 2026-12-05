using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Threading;
using CodeBrix.Imaging.Fonts;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics.Text;

/// <summary>
/// One font, read from the bytes of a TrueType or OpenType file (or one face of a collection) - never from the
/// system, and with NO FALLBACK FONT: text in a font is drawn with that font's glyphs alone, and a character it lacks
/// becomes its <c>.notdef</c> glyph (glyph 0), reported as a <see cref="MissingCharacter" />. A variable font is used
/// at its default instance, or at the location of its design space given when it is made
/// (<see cref="FromBytes(byte[], FontVariation[])" />): shaping, advances, outlines and the drawn glyphs then all
/// follow that location.
/// </summary>
/// <remarks>
/// <para>
/// A font is a PROCESS-WIDE native object of the VR library, not tied to a session: the same font draws text panels
/// and text textures in any session. Measuring, shaping and paragraph layout are SYNCHRONOUS native calls, answered by
/// the same engine that draws the text, so what is measured is exactly what a panel or a text texture shows.
/// </para>
/// <para>
/// <see cref="BuiltInDot" /> is the library's built-in 5 x 7 dot font: the fallback wherever no font is given (text
/// panels, the library's own prompts and menu). It has no outlines and is not shaped: only text panels draw it.
/// </para>
/// <para>
/// A font needs no disposing: its native object is released when the font is no longer referenced (panels and
/// textures already made with it keep what they need). Every member may be called from any thread.
/// </para>
/// </remarks>
public sealed partial class Font
{
    private static readonly Lazy<Font> DotFont = new Lazy<Font>(() => Describe(new FontHandle(1, false), true));
    private static long nextId;

    private readonly FontHandle native;
    private readonly ConcurrentDictionary<int, GlyphOutline> outlines = new ConcurrentDictionary<int, GlyphOutline>();
    private readonly Lazy<Dictionary<int, float>> advanceUnits;

    private Font(FontHandle native, string familyName, float unitsPerEm, int glyphCount, bool isBuiltInDot)
    {
        this.native = native;
        Id = Interlocked.Increment(ref nextId);
        FamilyName = familyName;
        UnitsPerEm = unitsPerEm;
        GlyphCount = glyphCount;
        IsBuiltInDot = isBuiltInDot;
        advanceUnits = new Lazy<Dictionary<int, float>>(ReadAdvances);
    }

    /// <summary>The library's built-in 5 x 7 dot font (native handle 1): the fallback for text panels and the
    /// library's own prompts. Only text panels draw it; measuring, shaping and outlines throw
    /// <see cref="NotSupportedException" />.</summary>
    public static Font BuiltInDot => DotFont.Value;

    /// <summary>A number no other font of this process has.</summary>
    public long Id { get; }

    /// <summary>The font's native handle (1 for <see cref="BuiltInDot" />).</summary>
    public ulong Handle => native.Value;

    /// <summary>True for <see cref="BuiltInDot" />.</summary>
    public bool IsBuiltInDot { get; }

    /// <summary>The family name from the font's name table ("Doto"), or "Unnamed font".</summary>
    public string FamilyName { get; }

    /// <summary>The font's design units per em (the unit of <see cref="GetGlyphOutline" />).</summary>
    public float UnitsPerEm { get; }

    /// <summary>How many glyphs the font holds (glyph ids run from 0, the <c>.notdef</c> glyph, to one less).</summary>
    public int GlyphCount { get; }

    /// <summary>
    /// Reads a font from the bytes of a TrueType (.ttf) or OpenType (.otf) file - for a font collection (.ttc), its
    /// first face. The bytes are copied (into the native font). A variable font is used at its default instance.
    /// </summary>
    /// <param name="bytes">The font file's bytes.</param>
    /// <returns>The font.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="bytes" /> is null.</exception>
    /// <exception cref="ArgumentException"><paramref name="bytes" /> is empty.</exception>
    /// <exception cref="InvalidDataException">The bytes are not a font file, or the font holds no glyphs (the message says what to pass instead).</exception>
    public static Font FromBytes(byte[] bytes) => FromCollection(bytes, 0, Array.Empty<FontVariation>());

    /// <summary>
    /// Reads a VARIABLE font at a location of its design space: one value per axis given (the others at their defaults).
    /// Shaping (the font's substitutions and positions for that location), the advances, the outlines - so the glyphs
    /// text panels, text textures, sprites and the library's own text draw - and the vertical metrics are all that
    /// instance's. The axes are <see cref="VariationAxes" />. One location per font: make another for another weight.
    /// </summary>
    /// <param name="bytes">The font file's bytes.</param>
    /// <param name="variations">The axis values, in each axis's own units (for example
    /// <c>FontVariation.Weight(900)</c>); none: the default instance.</param>
    /// <returns>The font.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="bytes" /> is null.</exception>
    /// <exception cref="ArgumentException"><paramref name="bytes" /> is empty.</exception>
    /// <exception cref="InvalidDataException">The bytes are not a font file; or the font has no such axis (the message
    /// lists its axes), a value is outside its axis's range, an axis is given twice, or the font is not variable.</exception>
    public static Font FromBytes(byte[] bytes, params FontVariation[] variations) => FromCollection(bytes, 0, variations);

    /// <summary>The axis values this font was made with (empty: its default instance).</summary>
    public IReadOnlyList<FontVariation> Variations { get; private set; } = Array.Empty<FontVariation>();

    /// <summary>The axes of the font's design space (empty: not a variable font, or the dot font). Read once.</summary>
    public unsafe IReadOnlyList<FontAxis> VariationAxes
    {
        get
        {
            if (axes != null) return axes;
            uint count = 0;
            int status = NativeMethods.cbhmd_font_axes(Handle, null, 0, &count);
            NFontAxis[] buffer = new NFontAxis[count];
            if (status == (int)VrStatus.BufferTooSmall)
            {
                fixed (NFontAxis* p = buffer)
                {
                    status = NativeMethods.cbhmd_font_axes(Handle, p, count, &count);
                }
            }

            NativeCall.Check(status, "Reading a font's variation axes");
            GC.KeepAlive(native);
            List<FontAxis> list = new List<FontAxis>();
            foreach (NFontAxis a in buffer)
            {
                string tag = new string(new[] { (char)(a.Tag & 0xff), (char)((a.Tag >> 8) & 0xff), (char)((a.Tag >> 16) & 0xff), (char)(a.Tag >> 24) });
                list.Add(new FontAxis(tag, a.Min, a.Default, a.Max, (a.Flags & 1) != 0));
            }

            axes = list;
            return axes;
        }
    }

    private IReadOnlyList<FontAxis> axes;

    /// <summary>
    /// Reads face <paramref name="index" /> (0 = the first) of a font collection, or face 0 of a single font file. The
    /// same rules and messages as <see cref="FromBytes(byte[])" />; a face the file does not hold is refused.
    /// </summary>
    /// <param name="bytes">The font file's bytes.</param>
    /// <param name="index">The face.</param>
    /// <returns>The font.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="bytes" /> is null.</exception>
    /// <exception cref="ArgumentException"><paramref name="bytes" /> is empty, or the index is negative.</exception>
    /// <exception cref="InvalidDataException">The bytes are not a font file, the face is not there, or it holds no glyphs.</exception>
    public static Font FromCollection(byte[] bytes, int index) => FromCollection(bytes, index, Array.Empty<FontVariation>());

    /// <summary>
    /// Reads face <paramref name="index" /> of a font file at a location of its design space (see
    /// <see cref="FromBytes(byte[], FontVariation[])" />).
    /// </summary>
    /// <param name="bytes">The font file's bytes.</param>
    /// <param name="index">The face.</param>
    /// <param name="variations">The axis values (none: the default instance).</param>
    /// <returns>The font.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="bytes" /> is null.</exception>
    /// <exception cref="ArgumentException"><paramref name="bytes" /> is empty, or the index is negative.</exception>
    /// <exception cref="InvalidDataException">The bytes are not a font file, the face is not there, it holds no glyphs,
    /// or the variations cannot be honoured (the message says why).</exception>
    public static unsafe Font FromCollection(byte[] bytes, int index, params FontVariation[] variations)
    {
        variations ??= Array.Empty<FontVariation>();
        ArgumentNullException.ThrowIfNull(bytes);
        if (bytes.Length == 0) throw new ArgumentException("The data could not be read as a font: it is empty. Pass the bytes of a TrueType or OpenType font file.", nameof(bytes));
        if (index < 0) throw new ArgumentException("The face index must be 0 or more.", nameof(index));
        NativeLibraryLoader.EnsureLoaded();
        ulong handle = 0;
        int status;
        NFontVariation[] values = new NFontVariation[variations.Length];
        for (int i = 0; i < variations.Length; i++)
        {
            string tag = variations[i].Tag ?? "    ";
            values[i] = new NFontVariation { Tag = (uint)tag[0] | ((uint)tag[1] << 8) | ((uint)tag[2] << 16) | ((uint)tag[3] << 24), Value = variations[i].Value };
        }

        fixed (byte* p = bytes)
        fixed (NFontVariation* v = values)
        {
            status = NativeMethods.cbhmd_font_create(p, (uint)bytes.Length, (uint)index, null, 0, values.Length > 0 ? v : null, (uint)values.Length, &handle);
        }

        if (status == (int)VrStatus.InvalidArgument)
        {
            throw new InvalidDataException(NativeCall.LastError());
        }

        NativeCall.Check(status, "Reading a font");
        Font font = Describe(new FontHandle(handle, true), isBuiltInDot: false);
        font.Variations = (FontVariation[])variations.Clone();
        return font;
    }

    /// <summary>Reads a font from a stream holding a font file (read to its end; the stream is not closed). See <see cref="FromBytes(byte[])" />.</summary>
    /// <param name="stream">The stream.</param>
    /// <returns>The font.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="stream" /> is null.</exception>
    /// <exception cref="ArgumentException">The stream is empty.</exception>
    /// <exception cref="InvalidDataException">The bytes are not a font file.</exception>
    public static Font FromStream(Stream stream)
    {
        ArgumentNullException.ThrowIfNull(stream);
        using MemoryStream copy = new MemoryStream();
        stream.CopyTo(copy);
        return FromBytes(copy.ToArray());
    }

    /// <summary>
    /// Reads a font from the bytes of a font file the application ships (its own file, never a system font lookup).
    /// See <see cref="FromBytes(byte[])" />.
    /// </summary>
    /// <param name="path">The font file's path.</param>
    /// <returns>The font.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="path" /> is null.</exception>
    /// <exception cref="FileNotFoundException">The file does not exist.</exception>
    /// <exception cref="InvalidDataException">The file is not a font file.</exception>
    public static Font FromFile(string path) => FromFile(path, Array.Empty<FontVariation>());

    /// <summary>
    /// Reads a variable font from a file the application ships, at a location of its design space (see
    /// <see cref="FromBytes(byte[], FontVariation[])" />).
    /// </summary>
    /// <param name="path">The font file's path.</param>
    /// <param name="variations">The axis values (none: the default instance).</param>
    /// <returns>The font.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="path" /> is null.</exception>
    /// <exception cref="FileNotFoundException">The file does not exist.</exception>
    /// <exception cref="InvalidDataException">The file is not a font file, or the variations cannot be honoured.</exception>
    public static Font FromFile(string path, params FontVariation[] variations)
    {
        ArgumentNullException.ThrowIfNull(path);
        if (!File.Exists(path)) throw new FileNotFoundException("The font file does not exist.", path);
        return FromCollection(File.ReadAllBytes(path), 0, variations);
    }

    /// <summary>The vertical metrics at an em size in pixels (a size that is not a positive number gives zeros).</summary>
    /// <param name="size">The em size in pixels.</param>
    /// <returns>The metrics.</returns>
    public unsafe FontMetrics GetMetrics(float size)
    {
        RequireOutlines();
        if (!ValidSize(size)) return new FontMetrics(0f, 0f, 0f, 0f, 0f, 0f, 0f);
        NFontMetrics m = new NFontMetrics { Size = (uint)sizeof(NFontMetrics) };
        NativeCall.Check(NativeMethods.cbhmd_font_metrics(Handle, size, &m), "Reading a font's metrics");
        GC.KeepAlive(native);
        return new FontMetrics(m.EmSize, m.Ascent, m.Descent, m.LineGap, m.LineHeight, m.CapHeight, m.XHeight);
    }

    /// <summary>The glyph the font's character map gives a character, or null when the font lacks it (shaping then uses glyph 0, <c>.notdef</c>).</summary>
    /// <param name="character">The character.</param>
    /// <returns>The glyph id, or null.</returns>
    public int? GlyphForChar(Rune character)
    {
        RequireOutlines();
        NGlyphInfo[] infos = Glyphs(character.ToString(), 16f);
        int glyph = infos.Length == 1 ? infos[0].Glyph : -1;
        return glyph > 0 && glyph < GlyphCount ? glyph : null;
    }

    /// <summary>The glyph the font's character map gives a character, or null (a surrogate half is never in a font).</summary>
    /// <param name="character">The character.</param>
    /// <returns>The glyph id, or null.</returns>
    public int? GlyphForChar(char character) => Rune.TryCreate(character, out Rune rune) ? GlyphForChar(rune) : null;

    /// <summary>True when the font's character map holds the character.</summary>
    /// <param name="character">The character.</param>
    /// <returns>True when the font has it.</returns>
    public bool HasChar(Rune character) => GlyphForChar(character).HasValue;

    /// <summary>True when the font's character map holds the character.</summary>
    /// <param name="character">The character.</param>
    /// <returns>True when the font has it.</returns>
    public bool HasChar(char character) => GlyphForChar(character).HasValue;

    /// <summary>
    /// The characters of <paramref name="text" /> the font lacks, in text order, without shaping it (line breaks and
    /// other control characters are not reported, nor are default-ignorable ones) - to check a string before showing it.
    /// </summary>
    /// <param name="text">The text.</param>
    /// <returns>The missing characters (empty when the font has them all).</returns>
    public IReadOnlyList<MissingCharacter> MissingCharacters(string text)
    {
        RequireOutlines();
        List<MissingCharacter> missing = new List<MissingCharacter>();
        if (string.IsNullOrEmpty(text)) return missing;
        HashSet<int> lacking = Lacking(text);
        for (int index = 0; index < text.Length;)
        {
            Rune rune = RuneAt(text, index, out int length);
            if (!Rune.IsControl(rune) && !TextCharacters.IsDefaultIgnorable(rune.Value) && lacking.Contains(rune.Value)) missing.Add(new MissingCharacter(index, rune));
            index += length;
        }

        return missing;
    }

    /// <summary>
    /// A glyph's own advance width at an em size, in pixels (without shaping: no kerning); 0 for a glyph the font does
    /// not hold. Known for every glyph the font's character map reaches (the advances are read once, through the
    /// native character lookup, for the Basic Multilingual Plane); a glyph reached by no character (an alternate, a
    /// ligature, <c>.notdef</c>) gives 0.
    /// </summary>
    /// <param name="glyphId">The glyph.</param>
    /// <param name="size">The em size in pixels.</param>
    /// <returns>The advance in pixels.</returns>
    public float GlyphAdvance(int glyphId, float size)
    {
        RequireOutlines();
        return advanceUnits.Value.TryGetValue(glyphId, out float units) && ValidSize(size) ? units * size / UnitsPerEm : 0f;
    }

    /// <summary>
    /// The outline of a glyph in FONT UNITS (y up; the origin is the glyph's origin on the baseline), unhinted. A glyph
    /// the font does not hold and a glyph without ink (a space) give an empty outline. Glyph 0 is the font's
    /// <c>.notdef</c> glyph. Outlines are kept once read.
    /// </summary>
    /// <param name="glyphId">The glyph.</param>
    /// <returns>The outline.</returns>
    public GlyphOutline GetGlyphOutline(int glyphId)
    {
        RequireOutlines();
        if (glyphId < 0 || glyphId >= GlyphCount) return GlyphOutline.Empty;
        return outlines.GetOrAdd(glyphId, ReadOutline);
    }

    /// <summary>The font's number and family name.</summary>
    /// <returns>For example <c>Font 3 'Doto'</c>.</returns>
    public override string ToString() => "Font " + Id + " '" + FamilyName + "'";

    /// <summary>The code point at a UTF-16 index (a lone surrogate reads as U+FFFD) and how many chars it takes.</summary>
    /// <param name="text">The text.</param>
    /// <param name="index">The index.</param>
    /// <param name="length">1 or 2.</param>
    /// <returns>The character.</returns>
    internal static Rune RuneAt(string text, int index, out int length)
    {
        if (Rune.DecodeFromUtf16(text.AsSpan(index), out Rune rune, out length) != System.Buffers.OperationStatus.Done)
        {
            length = Math.Max(length, 1);
            return Rune.ReplacementChar;
        }

        return rune;
    }

    /// <summary>Throws for the dot font, which has no outlines and is not shaped.</summary>
    internal void RequireOutlines()
    {
        if (IsBuiltInDot)
        {
            throw new NotSupportedException("The built-in dot font has no outlines and is not shaped: it is drawn by text panels only. Read a TrueType or OpenType font (Font.FromBytes) to measure, shape or lay out text.");
        }
    }

    /// <summary>True for an em size that can be laid out.</summary>
    internal static bool ValidSize(float size) => float.IsFinite(size) && size > 0f && size <= 10000f;

    /// <summary>The per-character glyph lookup (#36) of a text.</summary>
    internal unsafe NGlyphInfo[] Glyphs(string text, float size)
    {
        Utf8Text utf8 = Utf8Text.Of(text);
        NGlyphInfo[] infos = new NGlyphInfo[Math.Max(utf8.RuneCount, 1)];
        uint count = 0;
        fixed (byte* p = utf8.Bytes)
        fixed (NGlyphInfo* o = infos)
        {
            NativeCall.Check(NativeMethods.cbhmd_font_glyphs(Handle, p, (uint)utf8.Bytes.Length, size, o, (uint)infos.Length, &count), "Looking up a font's glyphs");
        }

        GC.KeepAlive(native);
        Array.Resize(ref infos, (int)count);
        return infos;
    }

    /// <summary>The code points of <paramref name="text" /> the font's character map does not hold.</summary>
    internal HashSet<int> Lacking(string text)
    {
        HashSet<int> lacking = new HashSet<int>();
        if (string.IsNullOrEmpty(text)) return lacking;
        foreach (NGlyphInfo info in Glyphs(text, 16f))
        {
            if (info.Glyph <= 0) lacking.Add((int)info.Codepoint);
        }

        return lacking;
    }

    private static unsafe Font Describe(FontHandle handle, bool isBuiltInDot)
    {
        NFontInfo info = new NFontInfo { Size = (uint)sizeof(NFontInfo) };
        string family = NativeCall.ReadString((buf, cap, len) =>
        {
            NFontInfo local = new NFontInfo { Size = (uint)sizeof(NFontInfo) };
            int status = NativeMethods.cbhmd_font_info(handle.Value, &local, buf, cap, len);
            info = local;
            return status;
        }, "Reading a font's facts");
        return new Font(handle, string.IsNullOrWhiteSpace(family) ? "Unnamed font" : family.Trim(), info.UnitsPerEm, (int)info.GlyphCount, isBuiltInDot);
    }

    private unsafe GlyphOutline ReadOutline(int glyphId)
    {
        NOutlineCommand[] buffer = new NOutlineCommand[64];
        for (int attempt = 0; attempt < 2; attempt++)
        {
            uint count = 0;
            int status;
            fixed (NOutlineCommand* p = buffer)
            {
                status = NativeMethods.cbhmd_font_glyph_outline(Handle, glyphId, p, (uint)buffer.Length, &count);
            }

            if (status == (int)VrStatus.BufferTooSmall && attempt == 0)
            {
                buffer = new NOutlineCommand[count];
                continue;
            }

            NativeCall.Check(status, "Reading a glyph outline");
            GC.KeepAlive(native);
            OutlineCommand[] commands = new OutlineCommand[count];
            for (int i = 0; i < commands.Length; i++)
            {
                NOutlineCommand c = buffer[i];
                commands[i] = new OutlineCommand((OutlineCommandKind)c.Kind, new System.Numerics.Vector2(c.Point.X, c.Point.Y), new System.Numerics.Vector2(c.Control1.X, c.Control1.Y), new System.Numerics.Vector2(c.Control2.X, c.Control2.Y));
            }

            return GlyphOutline.FromCommands(commands);
        }

        throw new VrException(VrStatus.Internal, "Reading a glyph outline: the native library asked for a larger buffer twice");
    }

    /// <summary>Every glyph the character map reaches in the Basic Multilingual Plane, with its advance in font units.</summary>
    private Dictionary<int, float> ReadAdvances()
    {
        StringBuilder all = new StringBuilder(0xD800);
        for (int c = 0x20; c < 0xD800; c++) all.Append((char)c);
        for (int c = 0xE000; c < 0xFFFE; c++) all.Append((char)c);
        Dictionary<int, float> advances = new Dictionary<int, float>();
        foreach (NGlyphInfo info in Glyphs(all.ToString(), UnitsPerEm))
        {
            if (info.Glyph > 0) advances.TryAdd(info.Glyph, info.Advance);
        }

        return advances;
    }

    /// <summary>The native font, released when the font is no longer referenced (never the dot font).</summary>
    private sealed class FontHandle : System.Runtime.InteropServices.SafeHandle
    {
        public FontHandle(ulong value, bool owns)
            : base(IntPtr.Zero, owns)
        {
            SetHandle((nint)(long)value);
        }

        public ulong Value => (ulong)(long)handle;

        public override bool IsInvalid => handle == IntPtr.Zero;

        protected override bool ReleaseHandle()
            => NativeMethods.cbhmd_destroy_font(0, Value) == (int)VrStatus.Ok;
    }
}
