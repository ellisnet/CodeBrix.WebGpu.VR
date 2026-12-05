using System;
using System.Collections.Generic;
using System.Runtime.CompilerServices;
using System.Text;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Cbds;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Lottie;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.SafeAreas;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Svg;
using CodeBrix.WebGpu.VR.Animation.Text;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Animation.Native.Linked;

/// <summary>
/// The 2D contract's native services answered by the native library (installed as <see cref="DrawingNative.Current"/>
/// when the assembly loads): every call runs on the CALLING thread against the library's thread-safe state and never
/// waits for a session's frame. Text, geometry and maps are CPU work; renders (exports, masks) WAIT for the library's
/// own GPU device (made at the first render, separate from every session's: an export never touches a frame).
/// </summary>
internal sealed class LinkedDrawingNative : IDrawingNative
{
    /// <summary>Installs the native services when the assembly loads (the native library itself loads at the first call).</summary>
#pragma warning disable CA2255 // A module initializer in a library: it only installs an object, and loads nothing.
    [ModuleInitializer]
#pragma warning restore CA2255
    internal static void Install()
    {
        DrawingNative.Current = new LinkedDrawingNative();
        NativeSessionDrawings.Install();
    }

    // ---- calls with answers of unknown length

    private unsafe delegate int AnswerCall(byte* request, uint len, byte* output, uint cap, uint* outputLen);

    private static unsafe byte[] Ask(byte[] request, AnswerCall call, string what)
    {
        NativeLibraryLoader.EnsureLoaded();
        byte[] output = new byte[Math.Max(4096, request.Length * 2)];
        for (int attempt = 0; attempt < 2; attempt++)
        {
            uint len = 0;
            int status;
            fixed (byte* req = request)
            fixed (byte* o = output)
            {
                status = call(req, (uint)request.Length, o, (uint)output.Length, &len);
            }
            if (status == (int)VrStatus.BufferTooSmall && attempt == 0)
            {
                output = new byte[len];
                continue;
            }
            Check(status, what);
            return output.AsSpan(0, (int)len).ToArray();
        }
        throw new InvalidOperationException(what + ": the native library asked for a larger buffer twice.");
    }

    // A failure of the native engine on an argument the contract passed is the caller's argument (the message says
    //  what): the contract's own exceptions, not the interop's
    private static void Check(int status, string what)
    {
        if (status == (int)VrStatus.Ok) { return; }
        string why = NativeCall.LastError();
        throw status switch
        {
            (int)VrStatus.InvalidArgument => new ArgumentException(what + ": " + why),
            (int)VrStatus.Unsupported => new NotSupportedException(what + ": " + why),
            _ => new VrException((VrStatus)status, what + ": " + why),
        };
    }

    // ---- text (#110)

    private static RecordWriter TextRequest(ushort operation, FontRegistry fonts)
    {
        if (fonts == null || fonts.Count == 0)
        {
            throw new InvalidOperationException("No font is registered: register a font file before drawing text (system fonts are never used).");
        }
        var w = new RecordWriter();
        w.Header(RecordWriter.TextMagic, operation);
        w.Handles(NativeDrawingFonts.Of(fonts));
        return w;
    }

    private static unsafe byte[] AskText(RecordWriter w, string what)
        => Ask(w.ToArray(), (req, len, o, cap, outLen) => NativeMethods.cbhmd_drawing_text(req, len, o, cap, outLen), what);

    private static MissingCharacter[] ReadMissing(ref RecordReader r, Utf8Offsets offsets)
    {
        int n = r.Count(8);
        var missing = new MissingCharacter[n];
        for (int i = 0; i < n; i++)
        {
            int index = offsets[r.U32()];
            missing[i] = new MissingCharacter(index, new Rune((int)r.U32()));
        }
        return missing;
    }

    private static (byte[] Verbs, float[] Points) ReadPath(ref RecordReader r)
    {
        int verbs = r.Count(1);
        byte[] v = r.Bytes(verbs);
        int count = r.Count(4);
        var p = new float[count];
        for (int i = 0; i < count; i++) { p[i] = r.F32(); }
        return (v, p);
    }

    /// <inheritdoc />
    public TextOutline ShapeLine(FontRegistry fonts, string text, float size, string familyName, float tracking, bool kerning,
        MissingCharacterMode missingCharacters, TextShapingMode shaping)
    {
        RecordWriter w = TextRequest(1, fonts);
        w.Str(text);
        w.F32(size);
        w.Str(familyName);
        w.F32(tracking);
        w.Bool(kerning);
        w.U32((uint)missingCharacters);
        w.U32((uint)shaping);
        byte[] answer = AskText(w, "Shaping a line of text");
        var r = new RecordReader(answer);
        r.Header(RecordWriter.TextAnswerMagic);
        float advance = r.F32();
        string family = r.Str();
        bool rightToLeft = r.Bool();
        bool hasInk = r.Bool();
        RectangleF ink = r.Rect();
        (byte[] verbs, float[] points) = ReadPath(ref r);
        MissingCharacter[] missing = ReadMissing(ref r, new Utf8Offsets(text));
        return new TextOutline(verbs, points, advance, family, hasInk ? ink : null, missing, rightToLeft);
    }

    /// <inheritdoc />
    public MissingCharacter[] FindMissingCharacters(FontRegistry fonts, string text, string familyName)
    {
        RecordWriter w = TextRequest(2, fonts);
        w.Str(text);
        w.Str(familyName);
        byte[] answer = AskText(w, "Finding the characters a font lacks");
        var r = new RecordReader(answer);
        r.Header(RecordWriter.TextAnswerMagic);
        return ReadMissing(ref r, new Utf8Offsets(text));
    }

    /// <inheritdoc />
    public TextLayoutResult LayoutText(FontRegistry fonts, TextRunDescriptor[] runs, TextLayoutOptions options)
    {
        RecordWriter w = TextRequest(0, fonts);
        w.F32(options.MaxWidth ?? Single.NaN);
        w.F32(options.MaxHeight ?? Single.NaN);
        w.U32((uint)Math.Max(0, options.MaxLines));
        w.U32((uint)options.Align);
        w.U32((uint)options.VerticalAlign);
        w.F32(options.LineSpacing);
        w.F32(options.LineHeight);
        w.U32((uint)options.Trimming);
        w.Str(options.Ellipsis ?? String.Empty);
        w.Bool(options.Kerning);
        w.U32((uint)options.MissingCharacters);
        w.U32((uint)options.Shaping);
        w.U32((uint)runs.Length);
        foreach (TextRunDescriptor run in runs)
        {
            w.Str(run.Text ?? String.Empty);
            w.Str(run.FamilyName);
            w.F32(run.Size);
            w.F32(run.Tracking);
        }
        byte[] answer = AskText(w, "Laying out text");
        var r = new RecordReader(answer);
        r.Header(RecordWriter.TextAnswerMagic);
        string text = r.Str() ?? String.Empty;
        var at = new Utf8Offsets(text);
        var size = new SizeF(r.F32(), r.F32());
        int wordCount = (int)r.U32();
        bool truncated = r.Bool();
        int shownEnd = at[r.U32()];
        int lineCount = r.Count(45);
        var lines = new TextLineMetrics[lineCount];
        for (int i = 0; i < lineCount; i++)
        {
            uint start = r.U32();
            uint length = r.U32();
            float top = r.F32(), height = r.F32(), baseline = r.F32(), left = r.F32(), width = r.F32(), ascent = r.F32(), descent = r.F32();
            int first = (int)r.U32();
            int count = (int)r.U32();
            bool endsParagraph = r.Bool();
            int s16 = at[start];
            lines[i] = new TextLineMetrics(i, s16, at[start + length] - s16, top, height, baseline, left, width, ascent, descent, first, count, endsParagraph);
        }
        int clusterCount = r.Count(60);
        var clusters = new TextCluster[clusterCount];
        for (int i = 0; i < clusterCount; i++)
        {
            uint start = r.U32();
            uint length = r.U32();
            string clusterText = r.Str() ?? String.Empty;
            int line = (int)r.U32();
            int word = r.I32();
            int run = (int)r.U32();
            bool white = r.Bool();
            bool ellipsis = r.Bool();
            var origin = new PointF(r.F32(), r.F32());
            float advance = r.F32();
            RectangleF bounds = r.Rect();
            bool hasInk = r.Bool();
            RectangleF ink = r.Rect();
            (byte[] verbs, float[] points) = ReadPath(ref r);
            int s16 = at[start];
            clusters[i] = new TextCluster(i, s16, ellipsis ? 0 : at[start + length] - s16, clusterText, line, word, run, white, ellipsis, origin, advance,
                bounds, verbs, points, hasInk ? ink : null);
        }
        MissingCharacter[] missing = ReadMissing(ref r, at);
        return new TextLayoutResult(text, runs, options, size, lines, clusters, wordCount, truncated, shownEnd, missing);
    }

    // ---- geometry (#111)

    private static void WriteGeometry(RecordWriter w, PathGeometry g)
    {
        w.U32((uint)g.FillRule);
        w.U32((uint)g.Contours.Count);
        foreach (PathContour c in g.Contours)
        {
            w.F32(c.StartPoint.X);
            w.F32(c.StartPoint.Y);
            w.Bool(c.IsClosed);
            w.U32((uint)c.SegmentCount);
            for (int i = 0; i < c.SegmentCount; i++)
            {
                PathSegment s = c[i];
                switch (s.Kind)
                {
                    case PathSegmentKind.Line:
                        w.U8(0);
                        break;
                    case PathSegmentKind.Quadratic:
                        w.U8(1);
                        w.F32(s.Control1.X);
                        w.F32(s.Control1.Y);
                        break;
                    default:
                        w.U8(2);
                        w.F32(s.Control1.X);
                        w.F32(s.Control1.Y);
                        w.F32(s.Control2.X);
                        w.F32(s.Control2.Y);
                        break;
                }
                w.F32(s.End.X);
                w.F32(s.End.Y);
            }
        }
    }

    internal static PathGeometry ReadGeometry(ref RecordReader r)
    {
        var rule = (PathFillRule)r.U32();
        int contours = r.Count(13);
        var list = new PathContour[contours];
        for (int c = 0; c < contours; c++)
        {
            var start = new PointF(r.F32(), r.F32());
            bool closed = r.Bool();
            int n = r.Count(9);
            var segments = new PathSegment[n];
            PointF previous = start;
            for (int i = 0; i < n; i++)
            {
                byte kind = r.U8();
                switch (kind)
                {
                    case 0:
                        {
                            var end = new PointF(r.F32(), r.F32());
                            segments[i] = PathSegment.Line(previous, end);
                            previous = end;
                            break;
                        }
                    case 1:
                        {
                            var control = new PointF(r.F32(), r.F32());
                            var end = new PointF(r.F32(), r.F32());
                            segments[i] = PathSegment.Quadratic(previous, control, end);
                            previous = end;
                            break;
                        }
                    default:
                        {
                            var c1 = new PointF(r.F32(), r.F32());
                            var c2 = new PointF(r.F32(), r.F32());
                            var end = new PointF(r.F32(), r.F32());
                            segments[i] = PathSegment.Cubic(previous, c1, c2, end);
                            previous = end;
                            break;
                        }
                }
            }
            list[c] = new PathContour(start, segments, closed, trusted: true);
        }
        return new PathGeometry(list, rule);
    }

    private static unsafe PathGeometry AskGeometry(ushort operation, double tolerance, IReadOnlyList<PathGeometry> geometries, Action<RecordWriter> parameters, string what)
    {
        var w = new RecordWriter();
        w.Header(RecordWriter.GeometryMagic, operation);
        w.F64(tolerance);
        w.U32((uint)geometries.Count);
        foreach (PathGeometry g in geometries) { WriteGeometry(w, g); }
        parameters?.Invoke(w);
        byte[] answer = Ask(w.ToArray(), (req, len, o, cap, outLen) => NativeMethods.cbhmd_geometry(req, len, o, cap, outLen), what);
        var r = new RecordReader(answer);
        r.Header(RecordWriter.GeometryMagic);
        return ReadGeometry(ref r);
    }

    /// <inheritdoc />
    public PathGeometry Combine(PathGeometry first, PathGeometry second, PathBooleanOperation operation, double tolerance)
        => AskGeometry(3, tolerance, new[] { first, second }, w => w.U32((uint)operation), "Combining two paths");

    /// <inheritdoc />
    public PathGeometry CombineAll(PathBooleanOperation operation, IReadOnlyList<PathGeometry> geometries, double tolerance)
        => geometries.Count == 0 ? PathGeometry.Empty : AskGeometry(3, tolerance, geometries, w => w.U32((uint)operation), "Combining paths");

    /// <inheritdoc />
    public PathGeometry Simplify(PathGeometry geometry, double tolerance)
        => AskGeometry(8, tolerance, new[] { geometry }, null, "Simplifying a path");

    /// <inheritdoc />
    public PathGeometry StrokeOutline(PathGeometry geometry, PathStrokeStyle style, double tolerance)
        => AskGeometry(4, tolerance, new[] { geometry }, w =>
        {
            w.F32(style.Width);
            w.U32((uint)style.Cap);
            w.U32((uint)style.Join);
            w.F32(style.MiterLimit);
            w.F32(style.DashOffset);
            w.U32((uint)style.WidthMode);
            float[] dashes = style.GetDashPattern();
            w.U32((uint)dashes.Length);
            foreach (float d in dashes) { w.F32(d); }
        }, "Outlining a stroke");

    /// <inheritdoc />
    public PathGeometry Inflate(PathGeometry geometry, float distance, PathStrokeJoin join, float miterLimit, double tolerance)
        => AskGeometry(5, tolerance, new[] { geometry }, w =>
        {
            w.F32(distance);
            w.U32((uint)join);
            w.F32(miterLimit);
        }, "Inflating a path");

    // ---- renders (#109) and maps (#121)

    // A session's description for a render outside a session: its resources uploaded (live pictures as snapshots)
    internal static (byte[] Blob, ulong[] Fonts) Describe(DrawingSession session)
    {
        DrawingDescription d = DrawingDescription.Capture(session);
        NativeDrawingResources.Upload(d.Slots, liveSnapshots: true);
        return (d.Blob, NativeDrawingFonts.Of(d.Fonts));
    }

    private static unsafe void Render(byte[] blob, ulong[] fonts, uint what, uint meaning, DrawingSizeI size, bool includeBackground,
        bool overlays, string layer, Span<byte> destination, string action)
    {
        var request = new NDrawingRender
        {
            Size = (uint)sizeof(NDrawingRender),
            Width = (uint)size.Width,
            Height = (uint)size.Height,
            What = what,
            Meaning = meaning,
            IncludeBackground = includeBackground ? (byte)1 : (byte)0,
            SafeAreaOverlay = overlays ? (byte)1 : (byte)0,
            DebugOverlay = overlays ? (byte)1 : (byte)0,
        };
        byte[] layerBytes = layer == null ? Array.Empty<byte>() : Encoding.UTF8.GetBytes(layer);
        NativeLibraryLoader.EnsureLoaded();
        int status;
        fixed (byte* b = blob)
        fixed (ulong* f = fonts)
        fixed (byte* l = layerBytes)
        fixed (byte* o = destination)
        {
            status = NativeMethods.cbhmd_drawing_render_alone(0, b, (ulong)blob.Length, f, (uint)fonts.Length, &request, l, (uint)layerBytes.Length, o, (ulong)destination.Length);
        }
        Check(status, action);
    }

    /// <inheritdoc />
    public void RenderPixels(DrawingSession session, Span<byte> destination, DrawingSizeI size, bool includeBackground,
        SafeAreaOverlay safeAreaOverlay, DebugOverlay debugOverlay)
    {
        // The overlays asked for are written into the description in place of the session's own, for this render only.
        SessionState state = session.State;
        SafeAreaOverlay ownSafe = state.SafeAreaOverlay;
        DebugOverlay ownDebug = state.DebugOverlay;
        (byte[] blob, ulong[] fonts) description;
        try
        {
            state.SafeAreaOverlay = safeAreaOverlay;
            state.DebugOverlay = debugOverlay;
            description = Describe(session);
        }
        finally
        {
            state.SafeAreaOverlay = ownSafe;
            state.DebugOverlay = ownDebug;
        }
        Render(description.blob, description.fonts, 0, 0, size, includeBackground, true, null, destination, "Rendering a drawing");
    }

    /// <inheritdoc />
    public float[] RenderMask(DrawingSession session, DrawingLayer layer, Size size, MaskMeaning meaning)
    {
        (byte[] blob, ulong[] fonts) = Describe(session);
        var bytes = new byte[size.Width * size.Height * 4];
        Render(blob, fonts, 1, (uint)meaning, new DrawingSizeI(size.Width, size.Height), false, false, layer?.Name, bytes, "Rendering a drawing's mask");
        var values = new float[size.Width * size.Height];
        Buffer.BlockCopy(bytes, 0, values, 0, bytes.Length);
        return values;
    }

    /// <inheritdoc />
    public unsafe DrawingOwnershipMap CreateOwnershipMap(DrawingSession session, DrawingLayer layer, Size size)
    {
        (byte[] blob, ulong[] fonts) = Describe(session);
        byte[] layerBytes = layer == null ? Array.Empty<byte>() : Encoding.UTF8.GetBytes(layer.Name);
        byte[] answer = Ask(Array.Empty<byte>(), (req, len, o, cap, outLen) =>
        {
            fixed (byte* b = blob)
            fixed (ulong* f = fonts)
            fixed (byte* l = layerBytes)
            {
                return NativeMethods.cbhmd_drawing_ownership_map(b, (ulong)blob.Length, f, (uint)fonts.Length, l, (uint)layerBytes.Length, (uint)size.Width, (uint)size.Height, o, cap, outLen);
            }
        }, "Making a drawing's ownership map");
        // The session's elements by the ids their descriptions gave them, with their layers
        var byId = new Dictionary<uint, (DrawingElement Element, DrawingLayer Layer)>();
        foreach (DrawingLayer l in session.Layers)
        {
            foreach (DrawingElement e in l.GetElements()) { Index(session, e, l, byId); }
        }
        var r = new RecordReader(answer);
        int width = (int)r.U32();
        int height = (int)r.U32();
        int n = r.Count(60);
        var elements = new DrawingElement[n];
        var layers = new DrawingLayer[n];
        var matrices = new HardEdgeMatrix[n];
        for (int i = 0; i < n; i++)
        {
            uint id = r.U32();
            string layerName = r.Str();
            matrices[i] = new HardEdgeMatrix(r.F64(), r.F64(), r.F64(), r.F64(), r.F64(), r.F64());
            if (!byId.TryGetValue(id, out var found))
            {
                throw new InvalidOperationException("The native ownership map names element " + id + ", which the session does not have.");
            }
            elements[i] = found.Element;
            layers[i] = found.Layer ?? session.GetLayer(layerName);
        }
        var owners = new int[width * height];
        for (int i = 0; i < owners.Length; i++) { owners[i] = r.I32(); }
        return new DrawingOwnershipMap(width, height, owners, elements, layers, matrices);
    }

    private static void Index(DrawingSession session, DrawingElement e, DrawingLayer layer, Dictionary<uint, (DrawingElement, DrawingLayer)> byId)
    {
        byId[session.ElementIdOf(e)] = (e, layer);
        if (e is DrawingGroup g)
        {
            foreach (DrawingElement child in g.GetChildren()) { Index(session, child, layer, byId); }
        }
    }

    // ---- SVG, Lottie, pictures

    /// <inheritdoc />
    public SvgDocumentInfo ParseSvg(DrawingSvg svg) => NativeDocuments.ParseSvg(svg);

    /// <inheritdoc />
    public byte[] RasterizeSvg(DrawingSvg svg, float scale, DrawingColor background) => NativeDocuments.RasterizeSvg(svg, scale, background);

    /// <inheritdoc />
    public DrawingSvgAnimationFrame EvaluateSvgAnimations(DrawingSvg svg, double time) => NativeDocuments.EvaluateSvgAnimations(svg, time);

    /// <inheritdoc />
    public RectangleF? GetSvgPartBounds(DrawingSvgShape shape, string partId) => NativeDocuments.GetSvgPartBounds(shape, partId);

    /// <inheritdoc />
    public DrawingLottieWarning[] ReadLottieWarnings(DrawingLottie lottie) => NativeDocuments.ReadLottieWarnings(lottie);

    /// <inheritdoc />
    public DetailValues DetailFromPictureEdges(ImageSource picture, EdgeDetailOptions options) => NativeDocuments.DetailFromPictureEdges(picture, options);

    /// <inheritdoc />
    public void Release(object owner)
    {
        if (owner == null) { return; }
        NativeDrawingResources.Release(owner);
        if (owner is LivePicture live) { NativeSessionDrawings.ReleaseLive(live); }
    }

    /// <inheritdoc />
    public void ReleaseFonts(FontRegistry registry) => NativeDrawingFonts.Release(registry);

    /// <summary>The process's 2D objects held natively now (#121a; for leak checks).</summary>
    /// <returns>The counts.</returns>
    internal static unsafe NDrawingCounts DebugCounts()
    {
        NativeLibraryLoader.EnsureLoaded();
        var counts = new NDrawingCounts { Size = (uint)sizeof(NDrawingCounts) };
        NativeCall.Check(NativeMethods.cbhmd_drawing_debug_counts(&counts), "Reading the 2D object counts");
        return counts;
    }
}
