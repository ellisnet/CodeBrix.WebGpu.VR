using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using CodeBrix.WebGpu.VR.Animation.Images;
using System.Text.Json;
using System.Threading;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Native;

namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>
/// A Lottie animation document. Its header (size, frame rate, in and out points, markers, image assets) is read
/// here from its JSON; the animation itself is read and drawn by the NATIVE library (velato), from the same JSON,
/// which crosses once as a resource when a drawing that uses the document is committed. Put it in a
/// session with <see cref="DrawingLottieSessionExtensions.DrawLottie"/> (a
/// <see cref="DrawingLottieShape"/>), where it plays as a function of the session's time.
/// <para>
/// READING IS TOLERANT (natively): what a document uses that is not drawn, or not drawn as written, is listed in
/// <see cref="Warnings"/> (one line each in <see cref="GetReport"/>) rather than refusing the file:
/// text layers and other unsupported layer types are kept as null layers (so their children still
/// move), unknown shape items are removed, expressions use their keyframes, and so on. A document
/// that is not a Lottie animation at all (not JSON, no frame rate, nothing to play, no layers) is
/// refused with a <see cref="FormatException"/> that says what is wrong. dotLottie archives
/// (<c>.lottie</c>, a zip) are not read: unpack them and pass the animation JSON inside.
/// </para>
/// <para>
/// IMAGES: <see cref="Images"/> lists the image assets; an image embedded as a <c>data:</c> URL is
/// decoded when the document is read (the document owns that picture; dispose the document to
/// release it), other images are supplied per asset id by the application
/// (<see cref="DrawingLottieShape.SetImage"/>). Thread-safe.
/// </para>
/// </summary>
public sealed class DrawingLottie : IDisposable
{
    private static long s_lastId;

    private readonly Dictionary<string, ImageSource> _embedded = new Dictionary<string, ImageSource>(StringComparer.Ordinal);
    private readonly List<LottieMarker> _markerList = new List<LottieMarker>();
    private readonly List<LottieImageAsset> _imageList = new List<LottieImageAsset>();
    private readonly LottieMarker[] _markers;
    private readonly LottieImageAsset[] _images;
    private DrawingLottieWarning[] _warnings;

    //Reads the document's header here (size, frame rate, in and out points, markers, image assets and the images
    //  embedded as data: URLs - decoding pictures is this side's work); the animation itself is read and drawn by
    //  the native library (velato), from the same JSON
    private DrawingLottie(string json, DrawingLottieOptions options)
    {
        Json = json;
        Options = options;
        JsonDocument document;
        try
        {
            document = JsonDocument.Parse(json, new JsonDocumentOptions { AllowTrailingCommas = true, CommentHandling = JsonCommentHandling.Skip, MaxDepth = 512 });
        }
        catch (JsonException e)
        {
            throw new FormatException($"The Lottie document is not valid JSON ({e.Message}): pass the animation's JSON text as it was exported.", e);
        }
        using (document)
        {
            try
            {
                ReadHeader(document.RootElement);
            }
            catch
            {
                foreach (ImageSource image in _embedded.Values) { image.Dispose(); }
                throw;
            }
        }
        _markers = _markerList.ToArray();
        _images = _imageList.ToArray();
    }

    //The document's JSON (what crosses to the native library)
    internal string Json { get; }

    //The options it was read with
    internal DrawingLottieOptions Options { get; }

    //A number unique to this document in the process: how a description names it
    internal long Id { get; } = Interlocked.Increment(ref s_lastId);

    /// <summary>Reads a document from its JSON text.</summary>
    /// <param name="json">The animation's JSON, as exported.</param>
    /// <param name="options">How it is read; <c>null</c> for the defaults.</param>
    /// <returns>The document.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="json"/> is null.</exception>
    /// <exception cref="FormatException">Thrown when the text is not a Lottie animation; the message says what is wrong.</exception>
    public static DrawingLottie FromJson(string json, DrawingLottieOptions options = null)
    {
        if (json == null) { throw new ArgumentNullException(nameof(json)); }
        return new DrawingLottie(json, options ?? new DrawingLottieOptions());
    }

    /// <summary>
    /// Reads a document from the bytes of its JSON (UTF-8, with or without a byte-order mark). A
    /// dotLottie archive (<c>.lottie</c>, a zip) is refused with a message that says what to do.
    /// </summary>
    /// <param name="bytes">The JSON's bytes.</param>
    /// <param name="options">How it is read; <c>null</c> for the defaults.</param>
    /// <returns>The document.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="bytes"/> is null.</exception>
    /// <exception cref="FormatException">Thrown when the bytes are not a Lottie animation's JSON.</exception>
    public static DrawingLottie Load(byte[] bytes, DrawingLottieOptions options = null)
    {
        if (bytes == null) { throw new ArgumentNullException(nameof(bytes)); }
        if (bytes.Length >= 4 && bytes[0] == (byte)'P' && bytes[1] == (byte)'K' && bytes[2] == 3 && bytes[3] == 4)
        {
            throw new FormatException("These bytes are a zip archive - a dotLottie (.lottie) file - which is not read: unpack it and pass the animation JSON inside it (the file under animations/ named in its manifest.json); its images can be handed to the shape as pictures.");
        }
        int start = bytes.Length >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF ? 3 : 0;
        string text;
        try
        {
            text = new UTF8Encoding(false, true).GetString(bytes, start, bytes.Length - start);
        }
        catch (DecoderFallbackException e)
        {
            throw new FormatException($"The Lottie document is not UTF-8 text ({e.Message}): pass the animation's JSON as it was exported.", e);
        }
        return FromJson(text, options);
    }

    /// <summary>Reads a document from a stream holding its JSON (read to its end; not disposed).</summary>
    /// <param name="stream">The stream.</param>
    /// <param name="options">How it is read; <c>null</c> for the defaults.</param>
    /// <returns>The document.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="stream"/> is null.</exception>
    /// <exception cref="FormatException">Thrown when the data is not a Lottie animation's JSON.</exception>
    public static DrawingLottie Load(Stream stream, DrawingLottieOptions options = null)
    {
        if (stream == null) { throw new ArgumentNullException(nameof(stream)); }
        using var buffer = new MemoryStream();
        stream.CopyTo(buffer);
        return Load(buffer.ToArray(), options);
    }

    /// <summary>Reads a document from a JSON file.</summary>
    /// <param name="path">The file's path.</param>
    /// <param name="options">How it is read; <c>null</c> for the defaults.</param>
    /// <returns>The document.</returns>
    /// <exception cref="ArgumentException">Thrown when <paramref name="path"/> is null or empty.</exception>
    /// <exception cref="IOException">Thrown when the file cannot be read.</exception>
    /// <exception cref="FormatException">Thrown when the file is not a Lottie animation's JSON.</exception>
    public static DrawingLottie Load(string path, DrawingLottieOptions options = null)
    {
        if (string.IsNullOrEmpty(path)) { throw new ArgumentException("A file path is required.", nameof(path)); }
        return Load(File.ReadAllBytes(path), options);
    }

    /// <summary>The width in document units (Lottie "w").</summary>
    public double Width { get; private set; }

    /// <summary>The height in document units (Lottie "h").</summary>
    public double Height { get; private set; }

    /// <summary>Frames per second (Lottie "fr").</summary>
    public double FrameRate { get; private set; }

    /// <summary>The first frame (Lottie "ip").</summary>
    public double InPoint { get; private set; }

    /// <summary>The frame playback stops before (Lottie "op", exclusive).</summary>
    public double OutPoint { get; private set; }

    /// <summary>The number of frames, <see cref="OutPoint"/> - <see cref="InPoint"/>.</summary>
    public double FrameCount => OutPoint - InPoint;

    /// <summary>The length in seconds, <see cref="FrameCount"/> / <see cref="FrameRate"/>.</summary>
    public double Duration => FrameCount / FrameRate;

    /// <summary>The markers, in document order.</summary>
    public IReadOnlyList<LottieMarker> Markers => _markers;

    /// <summary>The image assets (what image commands name).</summary>
    public IReadOnlyList<LottieImageAsset> Images => _images;

    /// <summary>What is not drawn, or not drawn as written, each once.</summary>
    public IReadOnlyList<DrawingLottieWarning> Warnings
    {
        get
        {
            DrawingLottieWarning[] warnings = Volatile.Read(ref _warnings);
            if (warnings == null)
            {
                warnings = DrawingNative.Current.ReadLottieWarnings(this);
                Volatile.Write(ref _warnings, warnings);
            }
            return warnings;
        }
    }

    /// <summary>The marker of that name; <c>null</c> when there is none.</summary>
    /// <param name="name">The name.</param>
    /// <returns>The marker.</returns>
    public LottieMarker GetMarker(string name) => _markers.FirstOrDefault(m => m.Name == name);

    /// <summary>
    /// The report of what this document uses that is not drawn or drawn in an approximated way:
    /// <see cref="Warnings"/> one line each, "Kind: message". Empty when everything is drawn as written.
    /// </summary>
    /// <returns>The lines.</returns>
    public IReadOnlyList<string> GetReport() => Warnings.Select(w => w.Kind + ": " + w.Message).ToArray();

    /// <summary>The picture decoded from an image asset embedded as a <c>data:</c> URL; <c>null</c> when the asset is not one (or did not decode).</summary>
    /// <param name="assetId">The asset's id.</param>
    /// <returns>The picture, owned by this document.</returns>
    public ImageSource GetEmbeddedImage(string assetId)
    {
        if (assetId == null) { return null; }
        lock (_embedded)
        {
            return _embedded.TryGetValue(assetId, out ImageSource image) ? image : null;
        }
    }

    /// <summary>
    /// The frames a range plays, as (start, end) with the end exclusive, clamped to the document's in
    /// and out points.
    /// </summary>
    /// <param name="range">The range; <c>null</c> for the whole document.</param>
    /// <returns>The first frame and the frame playback stops before.</returns>
    /// <exception cref="ArgumentException">Thrown for an unknown marker name, or a range that holds no frames (the message says which).</exception>
    public (double Start, double End) ResolveRange(LottieRange range)
    {
        range ??= LottieRange.Whole;
        double ip = InPoint, op = OutPoint;
        double start, end;
        switch (range.Kind)
        {
            case LottieRangeKind.Frames:
                start = range.Start;
                end = range.End;
                break;
            case LottieRangeKind.Marker:
            {
                LottieMarker marker = GetMarker(range.MarkerName);
                if (marker == null)
                {
                    string names = _markers.Length == 0 ? "none" : string.Join(", ", _markers.Select(m => m.Name));
                    throw new ArgumentException($"The Lottie document has no marker named '{range.MarkerName}' (its markers: {names}).", nameof(range));
                }
                start = marker.Frame;
                end = marker.Duration > 0d ? marker.EndFrame : op;
                break;
            }
            default:
                start = ip;
                end = op;
                break;
        }
        start = Math.Clamp(start, ip, op);
        end = Math.Clamp(end, ip, op);
        if (double.IsNaN(start) || double.IsNaN(end) || end <= start)
        {
            throw new ArgumentException($"The range {range} holds no frames of this document (frames {ip} to {op}): give an end after its start.", nameof(range));
        }
        return (start, end);
    }

    /// <summary>The Lottie frame shown at session time <paramref name="time"/> under these play options.</summary>
    /// <param name="options">The play options; <c>null</c> for the defaults.</param>
    /// <param name="time">The session time, seconds.</param>
    /// <returns>The frame.</returns>
    /// <exception cref="ArgumentException">Thrown when the options' range is unknown or empty.</exception>
    public double GetFrameAt(LottiePlayOptions options, double time)
    {
        options ??= new LottiePlayOptions();
        (double start, double end) = ResolveRange(options.Range);
        return options.FrameIn(start, end, FrameRate, time);
    }

    private void ReadHeader(JsonElement root)
    {
        if (root.ValueKind != JsonValueKind.Object)
        {
            throw new FormatException("The Lottie document's JSON is not an object: pass the animation JSON itself (an object with \"v\", \"fr\", \"ip\", \"op\", \"w\", \"h\" and \"layers\").");
        }
        double fr = RequiredNumber(root, "fr", "the frame rate");
        double ip = RequiredNumber(root, "ip", "the in point");
        double op = RequiredNumber(root, "op", "the out point");
        double w = RequiredNumber(root, "w", "the width");
        double h = RequiredNumber(root, "h", "the height");
        if (double.IsNaN(fr) || fr <= 0d || !double.IsFinite(fr))
        {
            throw new FormatException($"The Lottie document's frame rate \"fr\" is {Number(fr)}: it must be greater than 0.");
        }
        if (double.IsNaN(op) || double.IsNaN(ip) || op <= ip)
        {
            throw new FormatException($"The Lottie document's out point \"op\" ({Number(op)}) is not after its in point \"ip\" ({Number(ip)}): there is nothing to play.");
        }
        if (!(w >= 0d && h >= 0d) || w != Math.Floor(w) || h != Math.Floor(h) || !double.IsFinite(w) || !double.IsFinite(h))
        {
            throw new FormatException($"The Lottie document's size \"w\" x \"h\" ({Number(w)} x {Number(h)}) must be whole numbers of 0 or more.");
        }
        if (!root.TryGetProperty("layers", out JsonElement layers) || layers.ValueKind != JsonValueKind.Array)
        {
            throw new FormatException("The Lottie document has no \"layers\" array: it is not a Lottie animation, or it is damaged.");
        }
        Width = w;
        Height = h;
        FrameRate = fr;
        InPoint = ip;
        OutPoint = op;

        if (root.TryGetProperty("markers", out JsonElement markers) && markers.ValueKind == JsonValueKind.Array)
        {
            foreach (JsonElement m in markers.EnumerateArray())
            {
                if (m.ValueKind != JsonValueKind.Object) { continue; }
                string name = m.TryGetProperty("cm", out JsonElement cm)
                    ? (cm.ValueKind == JsonValueKind.String ? cm.GetString() : cm.GetRawText())
                    : string.Empty;
                double frame = NumberOr(m, "tm", 0d);
                double duration = Math.Max(NumberOr(m, "dr", 0d), 0d);
                _markerList.Add(new LottieMarker(name, frame, duration));
            }
        }

        if (root.TryGetProperty("assets", out JsonElement assets) && assets.ValueKind == JsonValueKind.Array)
        {
            foreach (JsonElement asset in assets.EnumerateArray())
            {
                if (asset.ValueKind != JsonValueKind.Object || asset.TryGetProperty("layers", out _)) { continue; }
                if (!asset.TryGetProperty("p", out JsonElement p) || p.ValueKind != JsonValueKind.String) { continue; }
                string id = StringOr(asset, "id", string.Empty);
                string file = p.GetString();
                string directory = StringOr(asset, "u", string.Empty);
                bool isDataUrl = file.StartsWith("data:", StringComparison.Ordinal);
                double? aw = TryNumber(asset, "w");
                double? ah = TryNumber(asset, "h");
                _imageList.Add(new LottieImageAsset(id, aw.HasValue && ah.HasValue ? new SizeF((float)aw.Value, (float)ah.Value) : (SizeF?)null,
                    isDataUrl ? file : directory + file, isDataUrl));
                if (isDataUrl && !_embedded.ContainsKey(id) && TryDecodeDataUrl(file) is ImageSource embedded)
                {
                    _embedded[id] = embedded;
                }
            }
        }
    }

    //The picture of a data: URL; null when it is not base64 image data that decodes (SVG documents' images use it too)
    internal static ImageSource TryDecodeDataUrl(string location)
    {
        int comma = location.IndexOf(',');
        if (comma < 0) { return null; }
        string header = location.Substring(5, comma - 5);
        if (!header.EndsWith(";base64", StringComparison.OrdinalIgnoreCase)) { return null; }
        try
        {
            return ImageSource.FromEncoded(Convert.FromBase64String(location.Substring(comma + 1).Trim()));
        }
        catch (FormatException)
        {
            return null;
        }
        catch (ArgumentException)
        {
            return null;
        }
    }

    private static double RequiredNumber(JsonElement e, string name, string what)
    {
        if (!e.TryGetProperty(name, out JsonElement v) || v.ValueKind != JsonValueKind.Number)
        {
            throw new FormatException($"The Lottie document has no number \"{name}\" ({what}): it is not a Lottie animation, or it is damaged.");
        }
        return v.GetDouble();
    }

    private static double NumberOr(JsonElement e, string name, double fallback)
        => e.TryGetProperty(name, out JsonElement v) && v.ValueKind == JsonValueKind.Number ? v.GetDouble() : fallback;

    private static double? TryNumber(JsonElement e, string name)
        => e.TryGetProperty(name, out JsonElement v) && v.ValueKind == JsonValueKind.Number ? v.GetDouble() : null;

    private static string StringOr(JsonElement e, string name, string fallback)
        => e.TryGetProperty(name, out JsonElement v) && v.ValueKind == JsonValueKind.String ? v.GetString() : fallback;

    private static string Number(double value) => value.ToString(CultureInfo.InvariantCulture);

    /// <summary>
    /// Releases the pictures decoded from images embedded in the document, and at once the copy of the document the
    /// native library holds (drawings already made keep their own; using the document again uploads it again).
    /// </summary>
    public void Dispose()
    {
        lock (_embedded)
        {
            foreach (ImageSource image in _embedded.Values) { image.Dispose(); }
            _embedded.Clear();
        }
        Native.DrawingNative.Current.Release(this);
    }
}
