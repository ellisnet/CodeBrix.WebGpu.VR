using System;
using System.Collections.Generic;
using System.IO;
using CodeBrix.Imaging.Fonts;
using CodeBrix.WebGpu.VR.Animation.Text;

namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>
/// The fonts a <see cref="DrawingSvg"/>'s text may use, loaded from files, byte arrays or streams; reach it through
/// <see cref="DrawingSvg.Fonts"/>. Fonts are registered explicitly (system fonts are never used). The files cross
/// to the native library with the document, whose SVG engine chooses faces for the document's text (family,
/// weight, width and slope) and lays the text out. Registration (reading family names and variation axes) happens
/// here, as in a <see cref="FontRegistry"/>.
/// </summary>
public sealed class SvgFontRegistry
{
    private readonly FontRegistry _fonts = new FontRegistry();

    /// <summary>The number of registered fonts.</summary>
    public int Count => _fonts.Count;

    /// <summary>What registration noticed (always empty here: face replacement is decided by the native SVG engine).</summary>
    public IReadOnlyList<string> Warnings => Array.Empty<string>();

    /// <summary>Registers a font file by path.</summary>
    /// <param name="path">The file's path.</param>
    /// <returns>The family name it was registered under.</returns>
    public string RegisterFont(string path) => _fonts.RegisterFont(path);

    /// <summary>Registers a font file by path under a family name of the caller's.</summary>
    /// <param name="path">The file's path.</param>
    /// <param name="familyNameOverride">The family name, or null for the one the font declares.</param>
    /// <returns>The family name it was registered under.</returns>
    public string RegisterFont(string path, string familyNameOverride) => _fonts.RegisterFont(path, familyNameOverride);

    /// <summary>Registers a variable font file by path at axis values.</summary>
    /// <param name="path">The file's path.</param>
    /// <param name="familyNameOverride">The family name, or null.</param>
    /// <param name="variations">The axis values, or null.</param>
    /// <returns>The family name it was registered under.</returns>
    public string RegisterFont(string path, string familyNameOverride, IEnumerable<FontVariation> variations)
        => _fonts.RegisterFont(path, familyNameOverride, variations);

    /// <summary>Registers a font from its bytes (copied).</summary>
    /// <param name="data">The font file's bytes.</param>
    /// <returns>The family name it was registered under.</returns>
    public string RegisterFont(byte[] data) => _fonts.RegisterFont(data);

    /// <summary>Registers a font from its bytes under a family name of the caller's.</summary>
    /// <param name="data">The font file's bytes.</param>
    /// <param name="familyNameOverride">The family name, or null.</param>
    /// <returns>The family name it was registered under.</returns>
    public string RegisterFont(byte[] data, string familyNameOverride) => _fonts.RegisterFont(data, familyNameOverride);

    /// <summary>Registers a variable font from its bytes at axis values.</summary>
    /// <param name="data">The font file's bytes.</param>
    /// <param name="familyNameOverride">The family name, or null.</param>
    /// <param name="variations">The axis values, or null.</param>
    /// <returns>The family name it was registered under.</returns>
    public string RegisterFont(byte[] data, string familyNameOverride, IEnumerable<FontVariation> variations)
        => _fonts.RegisterFont(data, familyNameOverride, variations);

    /// <summary>Registers a font from a stream.</summary>
    /// <param name="stream">The stream.</param>
    /// <returns>The family name it was registered under.</returns>
    public string RegisterFont(Stream stream) => _fonts.RegisterFont(stream);

    /// <summary>Registers a font from a stream under a family name of the caller's.</summary>
    /// <param name="stream">The stream.</param>
    /// <param name="familyNameOverride">The family name, or null.</param>
    /// <returns>The family name it was registered under.</returns>
    public string RegisterFont(Stream stream, string familyNameOverride) => _fonts.RegisterFont(stream, familyNameOverride);

    /// <summary>Registers a variable font from a stream at axis values.</summary>
    /// <param name="stream">The stream.</param>
    /// <param name="familyNameOverride">The family name, or null.</param>
    /// <param name="variations">The axis values, or null.</param>
    /// <returns>The family name it was registered under.</returns>
    public string RegisterFont(Stream stream, string familyNameOverride, IEnumerable<FontVariation> variations)
        => _fonts.RegisterFont(stream, familyNameOverride, variations);

    /// <summary>The variation axes a registered font offers.</summary>
    /// <param name="familyName">The family, or null for the first registered.</param>
    /// <returns>The axes.</returns>
    public IReadOnlyList<FontVariationAxis> GetVariationAxes(string familyName = null) => _fonts.GetVariationAxes(familyName);

    /// <summary>The named instances a registered font offers.</summary>
    /// <param name="familyName">The family, or null for the first registered.</param>
    /// <returns>The instances.</returns>
    public IReadOnlyList<FontNamedInstance> GetNamedInstances(string familyName = null) => _fonts.GetNamedInstances(familyName);

    /// <summary>The axis values a family was registered at.</summary>
    /// <param name="familyName">The family, or null for the first registered.</param>
    /// <returns>The values.</returns>
    public IReadOnlyList<FontVariation> GetVariations(string familyName = null) => _fonts.GetVariations(familyName);

    /// <summary>The names the fonts were registered under, in order.</summary>
    /// <returns>The names.</returns>
    public IReadOnlyList<string> GetRegisteredFamilyNames() => _fonts.GetRegisteredFamilyNames();

    /// <summary>Finds a registered family by name (without regard to case).</summary>
    /// <param name="familyName">The name.</param>
    /// <param name="family">The family, or the default value.</param>
    /// <returns><c>true</c> if a registered family matched; otherwise, <c>false</c>.</returns>
    public bool TryFindFamily(string familyName, out FontFamily family)
    {
        family = default;
        if (familyName == null || !_fonts.TryGetRegistration(familyName, out FontRegistry.Registration r)) { return false; }
        family = r.Family;
        return true;
    }

    /// <summary>The bytes of the font a family name resolves to (null: the first registered).</summary>
    /// <param name="familyName">The family, or null.</param>
    /// <param name="data">The font file's bytes (a copy), or null.</param>
    /// <param name="resolvedFamilyName">The name it was registered under, or null.</param>
    /// <returns><c>true</c> when a font was resolved; <c>false</c> when nothing matched.</returns>
    public bool TryGetFontData(string familyName, out byte[] data, out string resolvedFamilyName)
    {
        data = null;
        resolvedFamilyName = null;
        if (!_fonts.TryGetRegistration(familyName, out FontRegistry.Registration r)) { return false; }
        data = (byte[])r.Data.Clone();
        resolvedFamilyName = r.Name;
        return true;
    }

    /// <summary>The first registered family.</summary>
    /// <param name="family">The family, or the default value.</param>
    /// <returns><c>true</c> if at least one font is registered; otherwise, <c>false</c>.</returns>
    public bool TryGetFirstFamily(out FontFamily family)
    {
        family = default;
        if (!_fonts.TryGetRegistration(null, out FontRegistry.Registration r)) { return false; }
        family = r.Family;
        return true;
    }

    /// <summary>Every registered family, in registration order.</summary>
    /// <returns>The list of registered families.</returns>
    public IReadOnlyList<FontFamily> GetFamilies()
    {
        var list = new List<FontFamily>();
        foreach (FontRegistry.Registration r in _fonts.GetRegistrations()) { list.Add(r.Family); }
        return list;
    }

    //The registry underneath (what crosses with the document)
    internal FontRegistry Registry => _fonts;
}
