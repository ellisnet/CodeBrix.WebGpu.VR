using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using CodeBrix.Imaging.Fonts;
using CodeBrix.WebGpu.VR.Animation.Native;

namespace CodeBrix.WebGpu.VR.Animation.Text;

/// <summary>
/// The fonts text shapes may use: a small registry of font files the CALLER supplies (by
/// path, bytes or stream). The registry reads each file's family name and variation axes here
/// (CodeBrix.Imaging's font support) and keeps its bytes: a drawing that uses the registry sends
/// the files to the native library, whose text engine shapes, measures and draws the text
/// (measuring members of this class are answered natively). System fonts are never
/// consulted and there is no system font fallback, so text renders the same on every
/// machine and in both packages. Every <see cref="DrawingSession"/> owns one
/// (<see cref="DrawingSession.Fonts"/>), or several sessions can share one through
/// <see cref="DrawingSessionOptions.Fonts"/>; a <see cref="CodeBrix.WebGpu.VR.Animation.Shapes.TextShape"/>
/// can also be given any registry directly. Thread-safe.
/// <para>
/// Family resolution: a null family name means the FIRST registered font; a named family
/// must be registered (by its own name or the override it was registered under), matched
/// without regard to case. One font file is one face: register each face you need
/// (for example a bold file) under a family name of its own. Each registration keeps its own
/// file, so two files that declare the same family name never stand in for each other.
/// </para>
/// <para>
/// VARIABLE FONTS: <see cref="RegisterFont(byte[], string, IEnumerable{FontVariation})"/> registers
/// a variable font at chosen axis values (a weight of 700, a width of 87.5...): every text drawn
/// or measured in that family - shaping, advances, kerning, metrics, outlines - uses that one
/// instance. ONE INSTANCE PER REGISTRATION: to use several weights of one file, register its
/// bytes once per weight, each under its own family name; to animate an axis, register the
/// instances the animation steps through. <see cref="GetVariationAxes"/> and
/// <see cref="GetNamedInstances"/> list what a font offers.
/// </para>
/// </summary>
public sealed class FontRegistry
{
    private sealed class Entry
    {
        public string Name;
        public FontFamily Family;
        public FontStyle Style;
        public FontVariation[] Variations;
        public byte[] Data;
    }

    private readonly object _locker = new object();
    private readonly List<Entry> _entries = new List<Entry>();

    /// <summary>
    /// Whether this registry's fonts lay out their empty glyphs (spaces, no-break spaces, tabs)
    /// with the rule of earlier CodeBrix.Imaging versions; <c>false</c> by default. Set it only
    /// to reproduce output pinned with those versions: the old rule gave some empty glyphs the
    /// font's whole bounding box, so text in a font whose box reaches above its ascender (Roboto)
    /// that contained a second kind of empty glyph (a no-break space after a space, for example)
    /// was drawn lower and measured taller, depending on which glyphs the font had looked up
    /// before. Set it when the registry is created (<c>new FontRegistry { UseLegacyEmptyGlyphLayout = true }</c>),
    /// before any font is registered.
    /// <para>
    /// In the VR library text is laid out by the native text engine, which cannot reproduce that order-dependent rule:
    /// text with <see cref="TextShapingMode.PerCluster"/> in such a registry (the only shaping the rule ever moved)
    /// throws an <see cref="InvalidOperationException"/> that says so; whole-paragraph text is unaffected by it.
    /// </para>
    /// </summary>
    public bool UseLegacyEmptyGlyphLayout { get; init; }

    // Per-cluster shaping is drawn and measured by the native text engine by the earlier font stack's rules; a registry
    //  made with UseLegacyEmptyGlyphLayout asks for that stack's old empty-glyph boxes, which depended on the order the
    //  process had looked glyphs up in and which no engine can be told - so that combination is refused by name
    internal void CheckShaping(TextShapingMode shaping)
    {
        if (shaping == TextShapingMode.PerCluster && UseLegacyEmptyGlyphLayout)
        {
            throw new InvalidOperationException("Per-cluster text shaping cannot be used with a FontRegistry made with UseLegacyEmptyGlyphLayout: "
                + "the old empty-glyph boxes depended on the order the process had looked glyphs up in, which the native text engine "
                + "cannot reproduce. Register the fonts without UseLegacyEmptyGlyphLayout, or use TextShapingMode.WholeParagraph.");
        }
    }

    /// <summary>The number of registered fonts.</summary>
    public int Count
    {
        get
        {
            lock (_locker) { return _entries.Count; }
        }
    }

    /// <summary>
    /// Registers a font file (TrueType or OpenType) under the family name it declares.
    /// </summary>
    /// <param name="path">The font file's path. The file is read once and not kept open.</param>
    /// <returns>The family name the font was registered under.</returns>
    /// <exception cref="ArgumentException">Thrown when <paramref name="path"/> is null or empty, or the file is not a readable font.</exception>
    /// <exception cref="IOException">Thrown when the file cannot be read.</exception>
    public string RegisterFont(string path) => RegisterFont(path, null);

    /// <summary>
    /// Registers a font file (TrueType or OpenType) under a family name of the caller's choosing.
    /// </summary>
    /// <param name="path">The font file's path. The file is read once and not kept open.</param>
    /// <param name="familyNameOverride">The name text shapes use to ask for this font; or <c>null</c> for the name the font declares.</param>
    /// <returns>The family name the font was registered under.</returns>
    /// <exception cref="ArgumentException">Thrown when <paramref name="path"/> is null or empty, or the file is not a readable font.</exception>
    /// <exception cref="IOException">Thrown when the file cannot be read.</exception>
    public string RegisterFont(string path, string familyNameOverride)
    {
        if (String.IsNullOrEmpty(path)) { throw new ArgumentException("A font file path is required.", nameof(path)); }
        return RegisterFont(File.ReadAllBytes(path), familyNameOverride);
    }

    /// <summary>
    /// Registers a font (TrueType or OpenType) from its bytes, under the family name it declares.
    /// </summary>
    /// <param name="data">The font file's bytes; copied, so the caller may reuse the array.</param>
    /// <returns>The family name the font was registered under.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="data"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the bytes are not a readable font.</exception>
    public string RegisterFont(byte[] data) => RegisterFont(data, null);

    /// <summary>
    /// Registers a font (TrueType or OpenType) from its bytes, under a family name of the caller's choosing.
    /// </summary>
    /// <param name="data">The font file's bytes; copied, so the caller may reuse the array.</param>
    /// <param name="familyNameOverride">The name text shapes use to ask for this font; or <c>null</c> for the name the font declares.</param>
    /// <returns>The family name the font was registered under.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="data"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the bytes are not a readable font.</exception>
    public string RegisterFont(byte[] data, string familyNameOverride) => RegisterFont(data, familyNameOverride, null);

    /// <summary>
    /// Registers a VARIABLE font (TrueType or OpenType) from its bytes at the instance the axis
    /// values choose - a weight of 700, a width of 87.5 - under the family name it declares or
    /// the override. Every axis not named keeps its default; no values at all (null or empty)
    /// register the font's default instance, exactly as <see cref="RegisterFont(byte[], string)"/>.
    /// All text drawn or measured in that family - shaping, advances, kerning, metrics, outlines -
    /// uses that one instance. Register the bytes once per instance you need, each under its own
    /// family name (without an override every instance answers to the font's own family name and
    /// the first registered one wins).
    /// </summary>
    /// <param name="data">The font file's bytes; copied, so the caller may reuse the array.</param>
    /// <param name="familyNameOverride">The name text shapes use to ask for this instance; or <c>null</c> for the name the font declares.</param>
    /// <param name="variations">The axis values, in the axes' own units (see <see cref="GetVariationAxes"/>); or <c>null</c> for none.</param>
    /// <returns>The family name the font was registered under.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="data"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the bytes are not a readable font; or when an axis value names an axis the font does not have (any value, for a font that is not variable), lies outside its axis's range or is not finite, or gives an axis twice - the message names the font's axes. Nothing is registered then.</exception>
    public string RegisterFont(byte[] data, string familyNameOverride, IEnumerable<FontVariation> variations)
    {
        if (data == null) { throw new ArgumentNullException(nameof(data)); }
        FontVariation[] values = variations == null ? Array.Empty<FontVariation>() : new List<FontVariation>(variations).ToArray();

        lock (_locker)
        {
            FontFamily family;
            FontDescription description;
            try
            {
                //Each registration in a collection of its own, so a later file that declares the
                //  same family name and style never resolves to an earlier one
                var collection = new FontCollection { UseLegacyEmptyGlyphLayout = UseLegacyEmptyGlyphLayout };
                using var stream = new MemoryStream((byte[])data.Clone(), writable: false);
                family = collection.Add(stream, out description);
            }
            catch (Exception e) when (e is not OutOfMemoryException)
            {
                throw new ArgumentException("The data could not be read as a font.", nameof(data), e);
            }

            if (values.Length > 0)
            {
                string problem = CheckVariations(family.CreateFont(12f, description.Style).VariationAxes, values);
                if (problem != null) { throw new ArgumentException(problem, nameof(variations)); }
            }

            string name = String.IsNullOrWhiteSpace(familyNameOverride) ? family.Name : familyNameOverride.Trim();
            _entries.Add(new Entry { Name = name, Family = family, Style = description.Style, Variations = values, Data = (byte[])data.Clone() });
            return name;
        }
    }

    /// <summary>
    /// Registers a VARIABLE font file at the instance the axis values choose (see
    /// <see cref="RegisterFont(byte[], string, IEnumerable{FontVariation})"/>).
    /// </summary>
    /// <param name="path">The font file's path. The file is read once and not kept open.</param>
    /// <param name="familyNameOverride">The name text shapes use to ask for this instance; or <c>null</c> for the name the font declares.</param>
    /// <param name="variations">The axis values, in the axes' own units; or <c>null</c> for none.</param>
    /// <returns>The family name the font was registered under.</returns>
    /// <exception cref="ArgumentException">Thrown when <paramref name="path"/> is null or empty, the file is not a readable font, or an axis value is refused (see the byte overload).</exception>
    /// <exception cref="IOException">Thrown when the file cannot be read.</exception>
    public string RegisterFont(string path, string familyNameOverride, IEnumerable<FontVariation> variations)
    {
        if (String.IsNullOrEmpty(path)) { throw new ArgumentException("A font file path is required.", nameof(path)); }
        return RegisterFont(File.ReadAllBytes(path), familyNameOverride, variations);
    }

    /// <summary>
    /// Registers a VARIABLE font read from a stream at the instance the axis values choose (see
    /// <see cref="RegisterFont(byte[], string, IEnumerable{FontVariation})"/>).
    /// </summary>
    /// <param name="stream">The stream to read the font from (read to its end; not disposed).</param>
    /// <param name="familyNameOverride">The name text shapes use to ask for this instance; or <c>null</c> for the name the font declares.</param>
    /// <param name="variations">The axis values, in the axes' own units; or <c>null</c> for none.</param>
    /// <returns>The family name the font was registered under.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="stream"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the data is not a readable font, or an axis value is refused (see the byte overload).</exception>
    public string RegisterFont(Stream stream, string familyNameOverride, IEnumerable<FontVariation> variations)
    {
        if (stream == null) { throw new ArgumentNullException(nameof(stream)); }
        using var copy = new MemoryStream();
        stream.CopyTo(copy);
        return RegisterFont(copy.ToArray(), familyNameOverride, variations);
    }

    /// <summary>
    /// The variation axes of the font a family name resolves to, in the font's order, each with
    /// its tag, name, smallest, default and largest value; empty for a font that is not variable.
    /// </summary>
    /// <param name="familyName">The family (case-insensitive); or <c>null</c> for the first registered font.</param>
    /// <returns>The axes.</returns>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered at all.</exception>
    public IReadOnlyList<FontVariationAxis> GetVariationAxes(string familyName = null)
        => CreateFont(familyName, 12f, out _).VariationAxes;

    /// <summary>
    /// The named instances the font a family name resolves to defines ("Bold", "Condensed
    /// Light"...), each with its axis values - ready to pass to
    /// <see cref="RegisterFont(byte[], string, IEnumerable{FontVariation})"/>; empty for a font that
    /// is not variable or names none.
    /// </summary>
    /// <param name="familyName">The family (case-insensitive); or <c>null</c> for the first registered font.</param>
    /// <returns>The named instances.</returns>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered at all.</exception>
    public IReadOnlyList<FontNamedInstance> GetNamedInstances(string familyName = null)
        => CreateFont(familyName, 12f, out _).NamedInstances;

    /// <summary>
    /// The axis values the font a family name resolves to was registered with, as given (empty for
    /// a font registered at its default instance).
    /// </summary>
    /// <param name="familyName">The family (case-insensitive); or <c>null</c> for the first registered font.</param>
    /// <returns>The axis values.</returns>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered at all.</exception>
    public IReadOnlyList<FontVariation> GetVariations(string familyName = null)
    {
        lock (_locker)
        {
            Entry entry = ResolveOrThrow(familyName);
            return (FontVariation[])entry.Variations.Clone();
        }
    }

    //Checks axis values against a font's axes: each must name an axis the font has, once, at a
    //  finite value inside its range. Returns the message naming the font's axes, or null
    internal static string CheckVariations(IReadOnlyList<FontVariationAxis> axes, IReadOnlyList<FontVariation> variations)
    {
        for (int i = 0; i < variations.Count; i++)
        {
            FontVariation variation = variations[i];
            FontVariationAxis axis = null;
            foreach (FontVariationAxis candidate in axes)
            {
                if (candidate.Tag == variation.Tag) { axis = candidate; break; }
            }
            if (axis == null) { return $"The font has no '{variation.Tag}' axis; {AxesText(axes)}."; }
            for (int j = 0; j < i; j++)
            {
                if (variations[j].Tag == variation.Tag)
                {
                    return $"The '{variation.Tag}' axis is given more than once: give each axis one value ({AxesText(axes)}).";
                }
            }
            if (!Single.IsFinite(variation.Value) || variation.Value < axis.MinValue || variation.Value > axis.MaxValue)
            {
                return $"The value {Number(variation.Value)} is outside the font's '{variation.Tag}' axis, which runs from {Number(axis.MinValue)} to {Number(axis.MaxValue)} (default {Number(axis.DefaultValue)}): pass a value in that range.";
            }
        }
        return null;
    }

    private static string AxesText(IReadOnlyList<FontVariationAxis> axes)
    {
        if (axes.Count == 0) { return "it has no variation axes (it is not a variable font): register it without axis values"; }
        var parts = new List<string>(axes.Count);
        foreach (FontVariationAxis axis in axes)
        {
            parts.Add($"{axis.Tag} {Number(axis.MinValue)}..{Number(axis.MaxValue)} (default {Number(axis.DefaultValue)})");
        }
        return "its axes are " + String.Join(", ", parts);
    }

    private static string Number(float value) => value.ToString(CultureInfo.InvariantCulture);

    /// <summary>
    /// Registers a font (TrueType or OpenType) read from a stream, under the family name it declares.
    /// </summary>
    /// <param name="stream">The stream to read the font from (read to its end; not disposed).</param>
    /// <returns>The family name the font was registered under.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="stream"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the data is not a readable font.</exception>
    public string RegisterFont(Stream stream) => RegisterFont(stream, null);

    /// <summary>
    /// Registers a font (TrueType or OpenType) read from a stream, under a family name of the caller's choosing.
    /// </summary>
    /// <param name="stream">The stream to read the font from (read to its end; not disposed).</param>
    /// <param name="familyNameOverride">The name text shapes use to ask for this font; or <c>null</c> for the name the font declares.</param>
    /// <returns>The family name the font was registered under.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="stream"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the data is not a readable font.</exception>
    public string RegisterFont(Stream stream, string familyNameOverride)
    {
        if (stream == null) { throw new ArgumentNullException(nameof(stream)); }
        using var copy = new MemoryStream();
        stream.CopyTo(copy);
        return RegisterFont(copy.ToArray(), familyNameOverride);
    }

    /// <summary>
    /// Lists the family names fonts were registered under, in registration order.
    /// </summary>
    /// <returns>A new list of names (the first one is the default family).</returns>
    public IReadOnlyList<string> GetRegisteredFamilyNames()
    {
        lock (_locker)
        {
            var names = new List<string>(_entries.Count);
            foreach (Entry entry in _entries) { names.Add(entry.Name); }
            return names;
        }
    }

    /// <summary>
    /// Indicates whether a family name resolves to a registered font.
    /// </summary>
    /// <param name="familyName">The family name (case-insensitive); or <c>null</c> for "the default font".</param>
    /// <returns><c>true</c> when text in that family can be drawn.</returns>
    public bool Contains(string familyName) => TryResolve(familyName, out _);

    /// <summary>
    /// Measures the advance width of a line of text - the width a <see cref="CodeBrix.WebGpu.VR.Animation.Shapes.TextShape"/>
    /// with the same values would report as its <c>Width</c> - without creating a shape.
    /// </summary>
    /// <param name="text">The text; null or empty measures zero.</param>
    /// <param name="size">The font size (the em height), in calibrated drawing units; must be positive.</param>
    /// <param name="tracking">Extra space after every character but the last, as a fraction of <paramref name="size"/>.</param>
    /// <param name="familyName">The family; or <c>null</c> for the first registered font.</param>
    /// <returns>The advance width, in calibrated drawing units.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="size"/> is not positive or <paramref name="tracking"/> is not finite.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered at all.</exception>
    public float MeasureText(string text, float size, float tracking = 0f, string familyName = null)
    {
        TextOutline outline = TextOutline.Build(this, text, size, familyName, tracking);
        return outline.Advance;
    }

    /// <summary>
    /// Measures the advance width of a line of text with the font's kerning switched on or off -
    /// the width a <see cref="CodeBrix.WebGpu.VR.Animation.Shapes.TextShape"/> created with the same
    /// values (and the same <paramref name="kerning"/>) would report.
    /// </summary>
    /// <param name="text">The text; null or empty measures zero.</param>
    /// <param name="size">The font size (the em height), in calibrated drawing units; must be positive.</param>
    /// <param name="tracking">Extra space after every character but the last, as a fraction of <paramref name="size"/>.</param>
    /// <param name="familyName">The family; or <c>null</c> for the first registered font.</param>
    /// <param name="kerning"><c>true</c> to apply the font's kerning (what the other overload does).</param>
    /// <returns>The advance width, in calibrated drawing units.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="size"/> is not positive or <paramref name="tracking"/> is not finite.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered at all.</exception>
    public float MeasureText(string text, float size, float tracking, string familyName, bool kerning)
    {
        TextOutline outline = TextOutline.Build(this, text, size, familyName, tracking, kerning);
        return outline.Advance;
    }

    /// <summary>
    /// Measures the advance width of a line of text as a <see cref="CodeBrix.WebGpu.VR.Animation.Shapes.TextShape"/>
    /// created with the same values and shaping mode would report it (the other overloads measure
    /// with <see cref="TextShapingMode.WholeParagraph"/>, the shapes' default).
    /// </summary>
    /// <param name="text">The text; null or empty measures zero.</param>
    /// <param name="size">The font size (the em height), in calibrated drawing units; must be positive.</param>
    /// <param name="tracking">Extra space after every character but the last, as a fraction of <paramref name="size"/>.</param>
    /// <param name="familyName">The family; or <c>null</c> for the first registered font.</param>
    /// <param name="kerning"><c>true</c> to apply the font's kerning.</param>
    /// <param name="shaping">The shaping mode (<see cref="TextShapingMode.PerCluster"/> reproduces earlier versions' widths).</param>
    /// <returns>The advance width, in calibrated drawing units.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="size"/> is not positive, <paramref name="tracking"/> is not finite, or <paramref name="shaping"/> is not defined.</exception>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered at all.</exception>
    public float MeasureText(string text, float size, float tracking, string familyName, bool kerning, TextShapingMode shaping)
    {
        if (!Enum.IsDefined(shaping)) { throw new ArgumentOutOfRangeException(nameof(shaping)); }
        CheckShaping(shaping);
        TextOutline outline = TextOutline.Build(this, text, size, familyName, tracking, kerning, MissingCharacterMode.FontDefault, shaping);
        return outline.Advance;
    }

    /// <summary>
    /// The characters of a text that a family does not have, in text order - what a
    /// <see cref="CodeBrix.WebGpu.VR.Animation.Shapes.TextShape"/> of that text would report in its
    /// <c>MissingCharacters</c>, without making one, so a string can be checked before it is
    /// shown. A character is missing when the font's character map has no glyph for it;
    /// default-ignorable code points (zero-width joiners, direction marks, variation selectors...)
    /// and control characters are never missing. There is no fallback font: a missing character
    /// is drawn by the text's <see cref="MissingCharacterMode"/>.
    /// </summary>
    /// <param name="text">The text; null or empty has none.</param>
    /// <param name="familyName">The family; or <c>null</c> for the first registered font.</param>
    /// <returns>The missing characters, each with its UTF-16 index in <paramref name="text"/>.</returns>
    /// <exception cref="ArgumentException">Thrown when <paramref name="familyName"/> is not registered.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no font is registered at all.</exception>
    public IReadOnlyList<MissingCharacter> GetMissingCharacters(string text, string familyName = null)
    {
        string family = ResolveFamilyName(familyName);
        return String.IsNullOrEmpty(text) ? Array.Empty<MissingCharacter>() : DrawingNative.Current.FindMissingCharacters(this, text, family);
    }

    //One registration as it crosses to the native library: the name it was registered under, the family the font
    //  declares, the axis values and the font file's bytes (each registration is registered natively from them)
    internal readonly record struct Registration(string Name, string DeclaredFamily, FontVariation[] Variations, byte[] Data, FontFamily Family);

    //Every registration, in order
    internal Registration[] GetRegistrations()
    {
        lock (_locker)
        {
            var list = new Registration[_entries.Count];
            for (int i = 0; i < list.Length; i++)
            {
                Entry e = _entries[i];
                list[i] = new Registration(e.Name, e.Family.Name, e.Variations, e.Data, e.Family);
            }
            return list;
        }
    }

    //The registration a family name resolves to, or false
    internal bool TryGetRegistration(string familyName, out Registration registration)
    {
        lock (_locker)
        {
            if (TryResolve(familyName, out Entry e))
            {
                registration = new Registration(e.Name, e.Family.Name, e.Variations, e.Data, e.Family);
                return true;
            }
        }
        registration = default;
        return false;
    }

    //The name a family resolves to by the documented rule (the registered name), or the documented exceptions
    internal string ResolveFamilyName(string familyName)
    {
        lock (_locker) { return ResolveOrThrow(familyName).Name; }
    }

    //Resolves a family name to a font of the given size, by the documented rule
    internal Font CreateFont(string familyName, float size, out string resolvedName)
    {
        lock (_locker)
        {
            Entry entry = ResolveOrThrow(familyName);
            resolvedName = entry.Name;
            return entry.Variations.Length == 0
                ? entry.Family.CreateFont(size, entry.Style)
                : new Font(entry.Family, size, entry.Style, entry.Variations);
        }
    }

    //Resolves a family name by the documented rule, or throws the documented exceptions
    private Entry ResolveOrThrow(string familyName)
    {
        if (_entries.Count < 1)
        {
            throw new InvalidOperationException("No font is registered: register a font file before drawing text (system fonts are never used).");
        }
        if (!TryResolve(familyName, out Entry entry))
        {
            throw new ArgumentException($"No font is registered under the family name '{familyName}'.", nameof(familyName));
        }
        return entry;
    }

    private bool TryResolve(string familyName, out Entry entry)
    {
        lock (_locker)
        {
            entry = null;
            if (_entries.Count < 1) { return false; }
            if (familyName == null)
            {
                entry = _entries[0];
                return true;
            }

            string trimmed = familyName.Trim();
            foreach (Entry candidate in _entries)
            {
                if (String.Equals(candidate.Name, trimmed, StringComparison.OrdinalIgnoreCase)
                    || String.Equals(candidate.Family.Name, trimmed, StringComparison.OrdinalIgnoreCase))
                {
                    entry = candidate;
                    return true;
                }
            }
            return false;
        }
    }

    /// <summary>
    /// Releases at once the native drawing fonts made from this registry's registrations (made the first time a drawing
    /// or a text service needed them; drawings already made keep theirs). The registry stays usable: the fonts are made
    /// again when needed. (The contract mirrors a type that is not disposable, so this is an explicit member; without it
    /// the native fonts go when the registrations' bytes are collected.)
    /// </summary>
    public void ReleaseNativeFonts() => Native.DrawingNative.Current.ReleaseFonts(this);
}
