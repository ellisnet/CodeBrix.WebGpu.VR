using System;
using System.Buffers.Binary;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Xml;
using System.Xml.Linq;
using CodeBrix.WebGpu.VR.Animation.Images;

namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>
/// The separate SVG documents an SVG document's <c>&lt;image&gt;</c> and <c>&lt;feImage&gt;</c> elements name by href
/// (<c>href="badge.svg"</c>), read here when the document is loaded, and which href of which document names which -
/// and the raster pictures they name by href (<c>href="photo.png"</c>), decoded here. THE NATIVE SIDE READS NO FILES:
/// the texts cross with the document (a CBDS SVG document set, hmd-native-tools/specs/cbds-format.md section 7) and
/// the native renderer draws each as a nested SVG picture, exactly as a <c>data:</c> URL one; the pictures cross as
/// the document's pictures do (decoded pixels, by <see cref="PictureKey"/>).
/// <para>
/// THE RULES ARE THE MIRRORED LIBRARY'S (CodeBrix.Imaging.Drawing's SVG renderer, which reads these files itself when
/// it compiles a document): an href is made absolute against the referring document's location with every
/// <c>xml:base</c> on the element and its ancestors applied; a document loaded from a file is at that file, one loaded
/// from a stream or markup has no location, so only absolute hrefs resolve for it. An href whose path ends in
/// <c>.svg</c> or <c>.svgz</c> is read as an SVG document (gzip-compressed or not), and that document's own hrefs
/// resolve against ITS location - the recursion. A document already read is not read again (each file is one
/// document, named by its URI without the fragment), so a document that names a document it is drawn inside makes a
/// link back, which the native renderer leaves undrawn, as the mirrored library does. Anything that cannot be read
/// (no such file, no access) is simply not supplied: the native renderer reports the href.
/// </para>
/// <para>
/// WHERE THIS DIFFERS, and why: only <c>file:</c> URIs are read - the mirrored library also fetches <c>http:</c> and
/// <c>https:</c> URIs, but a VR library must never block a load on the network; such an href is reported as not
/// supplied. Any other path is read as a raster picture, decoded through CodeBrix.Imaging (the mirrored library decodes
/// it through its asset loader); one that cannot be decoded is not supplied. At most <see cref="MaxDocuments"/>
/// documents, <see cref="MaxLinks"/> links and <see cref="MaxPictures"/> pictures are read for one load (the native
/// reader's limits for the first two).
/// </para>
/// </summary>
internal sealed class SvgExternalDocuments
{
    /// <summary>The most separate documents read for one load (the native reader's limit).</summary>
    public const int MaxDocuments = 256;

    /// <summary>The most links one set holds (the native reader's limit).</summary>
    public const int MaxLinks = 4096;

    private const string SvgNamespace = "http://www.w3.org/2000/svg";
    private const string XlinkNamespace = "http://www.w3.org/1999/xlink";

    private readonly List<string> _texts = new List<string>();
    private readonly List<(int From, string Href, int To)> _links = new List<(int, string, int)>();
    private readonly List<(string Key, ImageSource Picture)> _pictures = new List<(string, ImageSource)>();

    /// <summary>The most raster pictures read for one load.</summary>
    public const int MaxPictures = 256;

    /// <summary>
    /// The raster pictures the documents name by a file href (<c>&lt;image&gt;</c> and <c>&lt;feImage&gt;</c>),
    /// decoded at the load, by their <see cref="PictureKey"/>: they cross as the document's pictures do (LIMG records).
    /// </summary>
    public IReadOnlyList<(string Key, ImageSource Picture)> Pictures => _pictures;

    /// <summary>A set that names nothing.</summary>
    public static SvgExternalDocuments Empty { get; } = new SvgExternalDocuments();

    /// <summary>Whether the set has neither documents nor links (the document crosses as its markup alone).</summary>
    public bool IsEmpty => _texts.Count == 0 && _links.Count == 0;

    /// <summary>The separate documents' texts; document <c>n</c> (1, 2, 3 ...) is <c>Texts[n - 1]</c>; document 0 is the loaded document.</summary>
    public IReadOnlyList<string> Texts => _texts;

    /// <summary>The links: <c>Href</c> written in document <c>From</c> names document <c>To</c> (0: the loaded document).</summary>
    public IReadOnlyList<(int From, string Href, int To)> Links => _links;

    /// <summary>
    /// Reads the separate documents a document names (and theirs, recursively), by the mirrored library's rules.
    /// </summary>
    /// <param name="document">The loaded document, parsed.</param>
    /// <param name="location">Where it was loaded from (an absolute <c>file:</c> URI), or null for a stream or markup.</param>
    /// <param name="decode">Turns a file's bytes into its text (plain or gzip-compressed SVG); null when they are neither.</param>
    /// <returns>The set; <see cref="Empty"/> when the document names no separate document that could be read.</returns>
    public static SvgExternalDocuments Resolve(XDocument document, Uri location, Func<byte[], string> decode)
    {
        var set = new SvgExternalDocuments();
        // Each document is known by its URI without the fragment (the mirrored library's document key)
        var numbers = new Dictionary<string, int>(StringComparer.Ordinal);
        //Each raster file is decoded once, however many hrefs name it (one picture crosses)
        var pictures = new Dictionary<string, ImageSource>(StringComparer.Ordinal);
        if (location != null) { numbers[DocumentKey(location)] = 0; }
        var pending = new Queue<(int Number, XDocument Document, Uri Location)>();
        pending.Enqueue((0, document, location));
        while (pending.Count > 0)
        {
            (int from, XDocument current, Uri currentLocation) = pending.Dequeue();
            if (current.Root == null) { continue; }
            var named = new HashSet<string>(StringComparer.Ordinal);
            foreach (XElement element in current.Root.DescendantsAndSelf())
            {
                if ((element.Name.LocalName != "image" && element.Name.LocalName != "feImage") || element.Name.NamespaceName != SvgNamespace) { continue; }
                string href = (string)element.Attribute("href") ?? (string)element.Attribute(XName.Get("href", XlinkNamespace));
                //A data: URL crosses in the markup; "#id" names an element of the same document (an feImage's)
                if (String.IsNullOrWhiteSpace(href) || href.StartsWith("data:", StringComparison.Ordinal) || href.StartsWith('#') || !named.Add(href)) { continue; }
                Uri uri = ImageUri(href, element, currentLocation);
                if (uri == null || !uri.IsAbsoluteUri || !uri.IsFile) { continue; }
                if (!NamesSvgDocument(uri))
                {
                    //A raster picture: decoded here and supplied by its key (the mirrored library loads it the same way)
                    if (set._pictures.Count >= MaxPictures) { continue; }
                    string pictureKey = DocumentKey(uri);
                    if (!pictures.TryGetValue(pictureKey, out ImageSource picture))
                    {
                        picture = ReadPicture(uri);
                        pictures[pictureKey] = picture;
                    }
                    if (picture != null) { set._pictures.Add((PictureKey(from, href), picture)); }
                    continue;
                }
                if (set._links.Count >= MaxLinks) { return set; }
                string key = DocumentKey(uri);
                if (numbers.TryGetValue(key, out int known))
                {
                    set._links.Add((from, href, known));
                    continue;
                }
                if (set._texts.Count >= MaxDocuments) { continue; }
                string text = ReadDocument(uri, decode);
                if (text == null) { continue; }
                set._texts.Add(text);
                int number = set._texts.Count;
                numbers[key] = number;
                set._links.Add((from, href, number));
                XDocument parsed = TryParse(text);
                if (parsed != null) { pending.Enqueue((number, parsed, new Uri(key))); }
            }
        }
        return set.IsEmpty && set._pictures.Count == 0 ? Empty : set;
    }

    /// <summary>
    /// The key a picture named by <paramref name="href"/> in document <paramref name="document"/> crosses under (a
    /// CBDS LIMG key; the native <c>SvgExternalDocuments::picture_key</c>): in the loaded document (0) the href as
    /// written; in separate document n, U+0001, n, U+0001 and the href - an href is relative to the document that
    /// writes it, so the same text in two documents can name two files (U+0001 cannot occur in an XML attribute).
    /// </summary>
    /// <param name="document">The document that writes the href (0: the loaded document).</param>
    /// <param name="href">The href as written.</param>
    /// <returns>The key.</returns>
    public static string PictureKey(int document, string href)
        => document == 0 ? href : "\u0001" + document.ToString(System.Globalization.CultureInfo.InvariantCulture) + "\u0001" + href;

    //A raster file decoded through CodeBrix.Imaging (the first frame), or null when it cannot be read or decoded
    private static ImageSource ReadPicture(Uri uri)
    {
        try
        {
            return ImageSource.FromFile(uri.LocalPath);
        }
        catch (Exception ex) when (ex is IOException || ex is UnauthorizedAccessException || ex is ArgumentException || ex is NotSupportedException)
        {
            return null;
        }
    }

    /// <summary>
    /// The separate documents in the layout of a CBDS SVG document set AFTER its markup (cbds-format.md section 7): u32
    /// document count, each document's u32 byte length and UTF-8 text; u32 link count, each link's u32 from, u32 href
    /// byte length and UTF-8 href, u32 to. The synchronous SVG service takes these bytes after a document's markup too.
    /// </summary>
    /// <returns>The bytes.</returns>
    public byte[] EncodeDocuments()
    {
        using var stream = new MemoryStream();
        U32(stream, (uint)_texts.Count);
        foreach (string text in _texts) { Text(stream, text); }
        U32(stream, (uint)_links.Count);
        foreach ((int from, string href, int to) in _links)
        {
            U32(stream, (uint)from);
            Text(stream, href);
            U32(stream, (uint)to);
        }
        return stream.ToArray();
    }

    /// <summary>
    /// The contents of an SVG resource with <see cref="Cbds.CbdsFormat.SvgDocumentSet"/>: u32 byte length and the
    /// document's own UTF-8 markup, then <see cref="EncodeDocuments"/>.
    /// </summary>
    /// <param name="markup">The loaded document's markup.</param>
    /// <returns>The bytes.</returns>
    public byte[] EncodeSet(string markup)
    {
        using var stream = new MemoryStream();
        Text(stream, markup);
        byte[] documents = EncodeDocuments();
        stream.Write(documents, 0, documents.Length);
        return stream.ToArray();
    }

    // The mirrored library's GetImageUri: an absolute href as it is (a very long one cut at the length a URI may have),
    //  a relative one made absolute against the element's base; null when it cannot be (no base, or not a URI)
    private static Uri ImageUri(string href, XElement element, Uri location)
    {
        string safe = href.Length > 65519 ? href.Substring(0, 65519) : href;
        if (!Uri.TryCreate(safe, UriKind.RelativeOrAbsolute, out Uri uri)) { return null; }
        if (uri.IsAbsoluteUri) { return uri; }
        Uri baseUri = BaseUri(element, location);
        if (baseUri == null) { return null; }
        return Uri.TryCreate(baseUri, uri, out Uri resolved) ? resolved : null;
    }

    // The mirrored library's TryGetBaseUri: the document's location with every xml:base from the outermost ancestor in
    //  to the element applied in turn; null when a relative xml:base has nothing to resolve against
    private static Uri BaseUri(XElement element, Uri location)
    {
        var fragments = new Stack<string>();
        for (XElement current = element; current != null; current = current.Parent)
        {
            string value = (string)current.Attribute(XNamespace.Xml + "base");
            if (!String.IsNullOrWhiteSpace(value)) { fragments.Push(value.Trim()); }
        }
        Uri resolved = location;
        while (fragments.Count > 0)
        {
            if (!Uri.TryCreate(fragments.Pop(), UriKind.RelativeOrAbsolute, out Uri next)) { return null; }
            if (!next.IsAbsoluteUri)
            {
                if (resolved == null || !Uri.TryCreate(resolved, next, out next)) { return null; }
            }
            resolved = next;
        }
        return resolved;
    }

    // The mirrored library reads a file as an SVG document when its path ends in .svg or .svgz
    private static bool NamesSvgDocument(Uri uri)
    {
        string path = uri.LocalPath;
        return path.EndsWith(".svg", StringComparison.OrdinalIgnoreCase) || path.EndsWith(".svgz", StringComparison.OrdinalIgnoreCase);
    }

    // A document's key: its absolute URI without the fragment (the mirrored library's GetImageDocumentUri)
    private static string DocumentKey(Uri uri) => new UriBuilder(uri) { Fragment = String.Empty }.Uri.AbsoluteUri;

    private static string ReadDocument(Uri uri, Func<byte[], string> decode)
    {
        try
        {
            return decode(File.ReadAllBytes(uri.LocalPath));
        }
        catch (Exception ex) when (ex is IOException || ex is UnauthorizedAccessException || ex is ArgumentException || ex is NotSupportedException)
        {
            return null;
        }
    }

    // The document's own hrefs are looked for only when it is well-formed (a document that is not is still supplied:
    //  the native renderer then reports why it cannot be drawn)
    private static XDocument TryParse(string text)
    {
        try
        {
            return XDocument.Parse(text, LoadOptions.None);
        }
        catch (XmlException)
        {
            return null;
        }
    }

    private static void U32(Stream stream, uint value)
    {
        Span<byte> b = stackalloc byte[4];
        BinaryPrimitives.WriteUInt32LittleEndian(b, value);
        stream.Write(b);
    }

    private static void Text(Stream stream, string text)
    {
        byte[] bytes = Encoding.UTF8.GetBytes(text);
        U32(stream, (uint)bytes.Length);
        stream.Write(bytes, 0, bytes.Length);
    }
}
