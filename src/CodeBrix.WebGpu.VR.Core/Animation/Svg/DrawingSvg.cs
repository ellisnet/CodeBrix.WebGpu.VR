using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Text;
using System.Threading;
using System.Xml;
using System.Xml.Linq;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Native;

namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>
/// An SVG document for a drawing. Load it from a stream, a file (plain or gzip-compressed) or markup; draw it
/// with <see cref="DrawingSvgSessionExtensions.DrawSvg"/>. THE DOCUMENT IS PARSED AND DRAWN BY THE NATIVE LIBRARY
/// (usvg): this object keeps the document's TEXT, which crosses to the native side once (as a
/// resource named by the document) when a drawing that uses it is committed, together with the fonts registered
/// through <see cref="Fonts"/>. What only the parse knows - <see cref="Bounds"/>, <see cref="Scene"/>,
/// <see cref="Warnings"/>, the document's own animations - is answered by the native library and needs its link.
/// <para>
/// <c>Load</c> and <see cref="FromSvg"/> check here that the text is well-formed XML with an <c>svg</c> root and
/// return false otherwise; a document the native parser then refuses is reported in <see cref="Warnings"/>.
/// The document's coordinate space is CSS pixels at 96 DPI, the space <see cref="Bounds"/> and every node's
/// <see cref="DrawingSvgNode.DocumentBounds"/> are expressed in.
/// </para>
/// <para>
/// An <c>&lt;image&gt;</c> whose picture is itself an SVG document is drawn as that document's vector content in the
/// element's box: a <c>data:</c> URL one, and one that names a SEPARATE document (<c>href="parts/badge.svg"</c>). As in
/// the mirrored library, a separate document is read when the document is loaded - relative to the file
/// <see cref="Load(string)"/> loaded (and any <c>xml:base</c>), or by an absolute <c>file:</c> href from any load -
/// and its own <c>&lt;image&gt;</c> hrefs are read relative to it in turn; a document never draws a document it is
/// itself drawn inside. The raster pictures the documents name by a file href (<c>&lt;image href="photo.png"&gt;</c>,
/// <c>&lt;feImage href="photo.png"&gt;</c>) are read and decoded at the load in the same way. The texts and the
/// decoded pixels cross with the document (the native library reads no files). An href that cannot be read (no such
/// file, a web address: nothing is fetched from the network) is reported in <see cref="Warnings"/> by its href, and
/// not drawn. An <c>image-rendering</c> of <c>optimizeSpeed</c> or <c>pixelated</c> is honoured natively (the picture
/// sampled nearest), where the mirrored library's CPU renderer smooths it.
/// </para>
/// </summary>
public sealed class DrawingSvg : IDisposable
{
    /// <summary>
    /// The prefix of the ids the loader gives to elements without one that it must address (the targets of the
    /// document's own animations, and with <see cref="Features"/> the elements the static additions apply to).
    /// Never write ids with this prefix in a document.
    /// </summary>
    public const string SyntheticIdPrefix = "__cbsvg_";

    private static long s_lastId;

    private readonly SvgFontRegistry _fonts = new SvgFontRegistry();
    private string _markup;
    private SvgExternalDocuments _external = SvgExternalDocuments.Empty;
    private string[] _ids = Array.Empty<string>();
    private SvgDocumentInfo _info;

    /// <summary>Creates an empty document; call a <c>Load</c> method (or <see cref="FromSvg"/>).</summary>
    public DrawingSvg()
    {
    }

    /// <summary>
    /// The fonts SVG text may use. Register the font files the document's text needs BEFORE the drawing that
    /// uses the document is committed (system fonts are never used); they cross with the document.
    /// </summary>
    public SvgFontRegistry Fonts => _fonts;

    /// <summary>How the document's text is laid out natively: as whole runs (the default) or glyph by glyph.</summary>
    public DrawingSvgTextEmission TextEmission { get; set; } = DrawingSvgTextEmission.Runs;

    /// <summary>
    /// The static features that change how an existing document draws, switched on by the consumer:
    /// <see cref="DrawingSvgFeatures.MixBlendModes"/> and <see cref="DrawingSvgFeatures.NonScalingStrokes"/>.
    /// Default <see cref="DrawingSvgFeatures.None"/>. Set it BEFORE the document is first used in a drawing.
    /// </summary>
    public DrawingSvgFeatures Features { get; set; }

    /// <summary>Indicates whether a document was loaded.</summary>
    public bool IsLoaded => _markup != null;

    /// <summary>What each part of the document means (the native parse's node tree).</summary>
    public DrawingSvgScene Scene => Info.Scene;

    /// <summary>The document's box, document coordinates (its viewBox, or its declared or drawn size).</summary>
    public DrawingRect Bounds => _markup == null ? DrawingRect.Empty : Info.Bounds;

    /// <summary>Everything the document asked for that the native renderer could not do exactly, each once.</summary>
    public IReadOnlyList<DrawingSvgWarning> Warnings => _markup == null ? Array.Empty<DrawingSvgWarning>() : Info.Warnings;

    /// <summary>Indicates whether the document animates itself (SMIL or CSS <c>@keyframes</c> animations that are played).</summary>
    public bool HasAnimations => _markup != null && Info.HasAnimations;

    /// <summary>
    /// The document time (seconds) by which every one of its own animations has reached its final state;
    /// <c>null</c> when one never does, 0 for a document without animations.
    /// </summary>
    public double? AnimationDuration => _markup == null ? 0.0 : Info.AnimationDuration;

    /// <summary>The number of SMIL animation elements that are played.</summary>
    public int SmilAnimationCount => _markup == null ? 0 : Info.SmilAnimationCount;

    /// <summary>The number of CSS animations that are played (one per element and animation name).</summary>
    public int CssAnimationCount => _markup == null ? 0 : Info.CssAnimationCount;

    /// <summary>Indicates whether the document's root fixes its box itself (a viewBox, or a width and a height that are lengths).</summary>
    public bool DeclaresSize => _markup != null && Info.DeclaresSize;

    /// <summary>The box of what the document DRAWS as loaded, document coordinates; <c>null</c> when nothing is drawn.</summary>
    public RectangleF? DrawnBounds => _markup == null ? null : Info.DrawnBounds;

    /// <summary>The rectangle to show a document by that does not declare its size; <c>null</c> when it declares it or draws nothing.</summary>
    public RectangleF? NaturalSource => _markup == null ? null : Info.NaturalSource;

    /// <summary>The rectangle the document is shown by: <see cref="NaturalSource"/> when there is one, else <see cref="Bounds"/>.</summary>
    public RectangleF NaturalBounds
    {
        get
        {
            if (NaturalSource is RectangleF source) { return source; }
            DrawingRect b = Bounds;
            return new RectangleF(b.Left, b.Top, b.Width, b.Height);
        }
    }

    /// <summary>
    /// Loads an SVG document from a stream (plain or gzip-compressed). The document has no location, so only the
    /// separate SVG documents its <c>&lt;image&gt;</c> elements name by an absolute <c>file:</c> href are read.
    /// </summary>
    /// <param name="stream">The stream holding the document.</param>
    /// <returns><c>true</c> when it is well-formed SVG; otherwise, <c>false</c>.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="stream"/> is null.</exception>
    public bool Load(Stream stream)
    {
        if (stream == null) { throw new ArgumentNullException(nameof(stream)); }
        using var buffer = new MemoryStream();
        stream.CopyTo(buffer);
        return Accept(DecodeText(buffer.ToArray()), null);
    }

    /// <summary>
    /// Loads an SVG document from a file (plain or gzip-compressed SVG), and the separate SVG documents its
    /// <c>&lt;image&gt;</c> elements name - relative to this file - and theirs in turn, as the mirrored library reads
    /// them (see the class remarks).
    /// </summary>
    /// <param name="path">The path of the SVG file.</param>
    /// <returns><c>true</c> when it is well-formed SVG; otherwise, <c>false</c>.</returns>
    /// <exception cref="ArgumentException">Thrown when <paramref name="path"/> is null or whitespace.</exception>
    public bool Load(string path)
    {
        if (String.IsNullOrWhiteSpace(path)) { throw new ArgumentException("A file path is required.", nameof(path)); }
        string full = Path.GetFullPath(path);
        return Accept(DecodeText(File.ReadAllBytes(full)), new Uri(full));
    }

    /// <summary>
    /// Loads an SVG document from markup. The document has no location, so only the separate SVG documents its
    /// <c>&lt;image&gt;</c> elements name by an absolute <c>file:</c> href are read.
    /// </summary>
    /// <param name="svgMarkup">The SVG markup.</param>
    /// <returns><c>true</c> when it is well-formed SVG; otherwise, <c>false</c>.</returns>
    /// <exception cref="ArgumentException">Thrown when <paramref name="svgMarkup"/> is null or whitespace.</exception>
    public bool FromSvg(string svgMarkup)
    {
        if (String.IsNullOrWhiteSpace(svgMarkup)) { throw new ArgumentException("SVG markup is required.", nameof(svgMarkup)); }
        return Accept(svgMarkup, null);
    }

    /// <summary>Renders the document natively and encodes it as PNG at a scale (pixels per document unit).</summary>
    /// <param name="scale">The raster scale; must be positive.</param>
    /// <param name="backgroundColor">The colour behind the document; transparent when omitted.</param>
    /// <returns>The PNG bytes.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="scale"/> is not positive and finite.</exception>
    /// <exception cref="InvalidOperationException">Thrown when no document is loaded.</exception>
    public byte[] RasterizeToPng(float scale = 1f, DrawingColor? backgroundColor = null)
    {
        if (!Single.IsFinite(scale) || scale <= 0f) { throw new ArgumentOutOfRangeException(nameof(scale)); }
        if (_markup == null) { throw new InvalidOperationException("Load an SVG document first."); }
        return DrawingNative.Current.RasterizeSvg(this, scale, backgroundColor ?? DrawingColors.Transparent);
    }

    /// <summary>
    /// Evaluates the document's own animations at a document time - what each animated element shows then, as
    /// overrides of its attributes (answered natively). The same time always gives the same frame.
    /// </summary>
    /// <param name="time">The document time, seconds.</param>
    /// <returns>The frame; with no parts when the document does not animate itself.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="time"/> is not finite.</exception>
    public DrawingSvgAnimationFrame EvaluateAnimations(double time)
    {
        if (!Double.IsFinite(time)) { throw new ArgumentOutOfRangeException(nameof(time)); }
        if (_markup == null) { return new DrawingSvgAnimationFrame(time, new Dictionary<string, DrawingSvgPartOverride>()); }
        return DrawingNative.Current.EvaluateSvgAnimations(this, time);
    }

    /// <summary>
    /// Releases at once the copy of the document the native library holds (uploaded once for drawings and renders;
    /// drawings already made keep their own). The document stays loaded here: using it again uploads it again.
    /// </summary>
    public void Dispose()
    {
        Native.DrawingNative.Current.Release(this);
    }

    //The document's text (what crosses), or null before a load
    internal string Markup => _markup;

    //The separate SVG documents the loaded document's <image> elements name, read at the load (they cross with the
    //  markup as one SVG document set); empty when it names none, or before a load
    internal SvgExternalDocuments ExternalDocuments => _external;

    //A number unique to this document in the process: how a description names it
    internal long Id { get; } = Interlocked.Increment(ref s_lastId);

    //Increments on every load
    internal int LoadVersion { get; private set; }

    //The pictures of the document's <image> elements whose href is a data: URL, decoded here (decoding pictures is this
    //  side's work), with the href as written; made once per load. The separate SVG documents the document names are
    //  looked through too: the native renderer matches a data: picture by its decoded bytes, wherever it is written.
    //  Then the raster files the documents name (<image> and <feImage>), decoded at the load, by their picture keys
    //  (the href as written, or for an href inside a separate document SvgExternalDocuments.PictureKey)
    internal IReadOnlyList<(string Href, ImageSource Picture)> EmbeddedImages
    {
        get
        {
            string markup = _markup;
            if (markup == null) { return Array.Empty<(string, ImageSource)>(); }
            EmbeddedImageList cached = Volatile.Read(ref _embeddedImages);
            if (cached != null && ReferenceEquals(cached.Markup, markup)) { return cached.Images; }
            var list = new List<(string, ImageSource)>();
            var seen = new HashSet<string>(StringComparer.Ordinal);
            AddEmbeddedImages(markup, list, seen);
            foreach (string text in _external.Texts) { AddEmbeddedImages(text, list, seen); }
            foreach ((string key, ImageSource picture) in _external.Pictures)
            {
                if (seen.Add(key)) { list.Add((key, picture)); }
            }
            var images = list.ToArray();
            Volatile.Write(ref _embeddedImages, new EmbeddedImageList(markup, images));
            return images;
        }
    }

    private EmbeddedImageList _embeddedImages;

    //Adds the decoded data: pictures of one document's <image> elements not seen before (none when it is not
    //  well-formed: such a document draws nothing)
    private static void AddEmbeddedImages(string markup, List<(string, ImageSource)> list, HashSet<string> seen)
    {
        var found = new List<(string, ImageSource)>();
        try
        {
            XDocument doc = XDocument.Parse(markup, LoadOptions.None);
            XNamespace xlink = "http://www.w3.org/1999/xlink";
            foreach (XElement e in doc.Descendants())
            {
                if (e.Name.LocalName != "image") { continue; }
                string href = (string)e.Attribute("href") ?? (string)e.Attribute(xlink + "href");
                if (href == null || !href.StartsWith("data:", StringComparison.Ordinal) || seen.Contains(href)) { continue; }
                ImageSource picture = CodeBrix.WebGpu.VR.Animation.Lottie.DrawingLottie.TryDecodeDataUrl(href);
                if (picture != null)
                {
                    seen.Add(href);
                    found.Add((href, picture));
                }
            }
        }
        catch (XmlException)
        {
            return;
        }
        list.AddRange(found);
    }

    //The decoded pictures of one load's markup
    private sealed record EmbeddedImageList(string Markup, (string Href, ImageSource Picture)[] Images);

    //Whether an element of the document has this id (read from the XML here, so parts can be described without the native parse)
    internal bool HasElementId(string id) => Array.IndexOf(_ids, id) >= 0;

    //The element ids in document order, each once
    internal IReadOnlyList<string> ElementIds => _ids;

    private SvgDocumentInfo Info
    {
        get
        {
            SvgDocumentInfo info = Volatile.Read(ref _info);
            if (info != null) { return info; }
            info = DrawingNative.Current.ParseSvg(this);
            Volatile.Write(ref _info, info);
            return info;
        }
    }

    //Takes a loaded text; `location` is where it was loaded from (an absolute file: URI), or null for a stream or markup.
    //  The separate SVG documents it names are read now, as the mirrored library reads them when it compiles a document
    private bool Accept(string markup, Uri location)
    {
        if (markup == null) { return false; }
        XDocument document;
        try
        {
            document = XDocument.Parse(markup, LoadOptions.None);
        }
        catch (XmlException)
        {
            return false;
        }
        if (document.Root == null || document.Root.Name.LocalName != "svg") { return false; }
        var ids = new List<string>();
        var seen = new HashSet<string>(StringComparer.Ordinal);
        foreach (XElement element in document.Root.DescendantsAndSelf())
        {
            string id = (string)element.Attribute("id");
            if (!String.IsNullOrWhiteSpace(id) && seen.Add(id)) { ids.Add(id); }
        }
        _external = SvgExternalDocuments.Resolve(document, location, DecodeText);
        //The same text loaded again from another place can name other documents: the pictures are looked for again
        Volatile.Write(ref _embeddedImages, null);
        _markup = markup;
        _ids = ids.ToArray();
        Volatile.Write(ref _info, null);
        LoadVersion++;
        return true;
    }

    private static string DecodeText(byte[] bytes)
    {
        if (bytes.Length >= 2 && bytes[0] == 0x1F && bytes[1] == 0x8B)
        {
            try
            {
                using var gzip = new GZipStream(new MemoryStream(bytes, false), CompressionMode.Decompress);
                using var plain = new MemoryStream();
                gzip.CopyTo(plain);
                bytes = plain.ToArray();
            }
            catch (InvalidDataException)
            {
                return null;
            }
        }
        using var reader = new StreamReader(new MemoryStream(bytes, false), Encoding.UTF8, detectEncodingFromByteOrderMarks: true);
        return reader.ReadToEnd();
    }
}
