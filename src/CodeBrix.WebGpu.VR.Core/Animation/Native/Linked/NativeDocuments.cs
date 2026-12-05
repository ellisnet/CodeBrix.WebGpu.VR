using System;
using System.Collections.Generic;
using System.Numerics;
using System.Text;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Lottie;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Svg;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Animation.Native.Linked;

/// <summary>
/// SVG and Lottie documents and pictures as the native engine reads them: an SVG document's facts (its box, its node
/// tree, its warnings, its animation facts: #113a) and its own animations at a time, a part's bounds as its shape
/// draws it (#113b), a Lottie document's warnings (#115a), a picture's edge detail (#120a), and an SVG document drawn
/// into a PNG (a one-element drawing, #109).
/// </summary>
internal static class NativeDocuments
{
    private const uint SvgMagic = 0x56534243; // "CBSV"

    private static unsafe byte[] AskSvg(DrawingSvg svg, ushort operation, double time)
    {
        var w = new RecordWriter();
        w.Header(SvgMagic, operation);
        w.U64(0);
        w.Str(svg.Markup ?? throw new InvalidOperationException("Load an SVG document first."));
        w.U32((uint)svg.Features);
        w.Handles(NativeDrawingFonts.Of(svg.Fonts.Registry));
        string family = null;
        foreach (Text.FontRegistry.Registration r in svg.Fonts.Registry.GetRegistrations())
        {
            family = r.Name;
            break;
        }
        w.Str(family);
        if (operation == 1) { w.F64(time); }
        //The separate SVG documents the document names (read at its load), after everything else: a document that names
        //  none sends nothing more, as before they could be named
        SvgExternalDocuments external = svg.ExternalDocuments;
        if (!external.IsEmpty)
        {
            byte[] documents = external.EncodeDocuments();
            w.U32((uint)documents.Length);
            w.Bytes(documents);
        }
        byte[] request = w.ToArray();
        NativeLibraryLoader.EnsureLoaded();
        byte[] output = new byte[64 * 1024];
        for (int attempt = 0; attempt < 2; attempt++)
        {
            uint len = 0;
            int status;
            fixed (byte* q = request)
            fixed (byte* o = output)
            {
                status = NativeMethods.cbhmd_svg_info(q, (uint)request.Length, o, (uint)output.Length, &len);
            }
            if (status == (int)VrStatus.BufferTooSmall && attempt == 0)
            {
                output = new byte[len];
                continue;
            }
            if (status == (int)VrStatus.InvalidArgument) { throw new ArgumentException("Reading an SVG document natively: " + NativeCall.LastError()); }
            NativeCall.Check(status, "Reading an SVG document natively");
            return output.AsSpan(0, (int)len).ToArray();
        }
        throw new InvalidOperationException("The native library asked for a larger buffer twice.");
    }

    private static Matrix3x2 Matrix(ref RecordReader r) => new Matrix3x2(r.F32(), r.F32(), r.F32(), r.F32(), r.F32(), r.F32());

    private static DrawingRect ToDrawingRect(RectangleF r) => new DrawingRect(r.Left, r.Top, r.Right, r.Bottom);

    // An SVG node's hit-test clips (u32 count; per clip u32 shape count, per shape its outline and its own clips),
    //  nested at most 64 deep
    private static IReadOnlyList<SvgHitClip> ReadHitClips(ref RecordReader r, int depth)
    {
        if (depth > 64) { throw new InvalidOperationException("The native answer nests clips too deeply."); }
        int count = r.Count(4);
        var clips = new SvgHitClip[count];
        for (int i = 0; i < count; i++)
        {
            int shapeCount = r.Count(12);
            var shapes = new SvgHitClipShape[shapeCount];
            for (int k = 0; k < shapeCount; k++)
            {
                Paths.PathGeometry outline = LinkedDrawingNative.ReadGeometry(ref r);
                shapes[k] = new SvgHitClipShape(outline, ReadHitClips(ref r, depth + 1));
            }
            clips[i] = new SvgHitClip(shapes);
        }
        return clips;
    }

    // A native warning kind by its name: the two enumerations correspond one to one (the contract's tests check it), so
    //  a name this build does not know means the native library is newer than the managed one
    private static T WarningKind<T>(string name) where T : struct, Enum
    {
        if (name != null && Enum.TryParse(name, false, out T kind) && Enum.IsDefined(kind)) { return kind; }
        throw new InvalidOperationException("The native library reported a " + typeof(T).Name + " '" + name +
            "' that this version of the managed library does not have: the native library and the managed one do not belong together.");
    }

    /// <summary>An SVG document's facts as the native engine read it.</summary>
    public static SvgDocumentInfo ParseSvg(DrawingSvg svg)
    {
        byte[] answer = AskSvg(svg, 0, 0);
        var r = new RecordReader(answer);
        r.Header(SvgMagic);
        RectangleF bounds = r.Rect();
        bool declaresSize = r.Bool();
        bool hasDrawn = r.Bool();
        RectangleF drawn = r.Rect();
        bool hasNatural = r.Bool();
        RectangleF natural = r.Rect();
        bool hasAnimations = r.Bool();
        double duration = r.F64();
        int smil = (int)r.U32();
        int css = (int)r.U32();
        int warningCount = r.Count(8);
        var warnings = new List<DrawingSvgWarning>(warningCount);
        for (int i = 0; i < warningCount; i++)
        {
            string kind = r.Str();
            string message = r.Str();
            warnings.Add(new DrawingSvgWarning(WarningKind<DrawingSvgWarningKind>(kind), message));
        }
        // The node tree as the mirrored library compiles the document, answered natively (parents before children)
        int count = r.Count(123);
        int root = (int)r.U32();
        var nodes = new DrawingSvgNode[count];
        var parents = new int[count];
        for (int i = 0; i < count; i++)
        {
            parents[i] = r.I32();
            byte kind = r.U8();
            string id = r.Str();
            string element = r.Str();
            string href = r.Str();
            string target = r.Str();
            string title = r.Str();
            bool visible = r.Bool();
            bool displayed = r.Bool();
            bool renderable = r.Bool();
            bool hasGeometry = r.Bool();
            RectangleF geometry = r.Rect();
            bool hasDocument = r.Bool();
            RectangleF document = r.Rect();
            Matrix3x2 own = Matrix(ref r);
            Matrix3x2 total = Matrix(ref r);
            bool fillHit = r.Bool();
            bool strokeHit = r.Bool();
            float strokeWidth = r.F32();
            Paths.PathGeometry outline = r.Bool() ? LinkedDrawingNative.ReadGeometry(ref r) : null;
            var pointerEvents = (SvgPointerEvents)r.U8();
            if (!Enum.IsDefined(pointerEvents)) { throw new InvalidOperationException("The native library reported a pointer-events value " + (byte)pointerEvents + " that this version of the managed library does not have."); }
            IReadOnlyList<SvgHitClip> clips = ReadHitClips(ref r, 0);
            SvgHitMask mask = null;
            if (r.Bool())
            {
                bool hasMaskRect = r.Bool();
                RectangleF maskRect = r.Rect();
                int shapeCount = r.Count(14);
                var shapes = new SvgHitShape[shapeCount];
                for (int k = 0; k < shapeCount; k++)
                {
                    Paths.PathGeometry shapeOutline = LinkedDrawingNative.ReadGeometry(ref r);
                    bool fill = r.Bool();
                    bool stroke = r.Bool();
                    shapes[k] = new SvgHitShape(shapeOutline, fill, stroke, r.F32());
                }
                mask = new SvgHitMask(hasMaskRect ? maskRect : null, shapes);
            }
            if (!Enum.IsDefined((DrawingSvgNodeKind)kind))
            {
                throw new InvalidOperationException("The native library reported an SVG node kind " + kind + " that this version of the managed library does not have.");
            }
            nodes[i] = new DrawingSvgNode((DrawingSvgNodeKind)kind, id, element, href, target, title,
                hasGeometry ? ToDrawingRect(geometry) : DrawingRect.Empty, hasDocument ? ToDrawingRect(document) : DrawingRect.Empty, own, total, visible, renderable)
            {
                IsDisplayed = displayed,
                HitsFill = fillHit,
                HitsStroke = strokeHit,
                StrokeWidth = strokeWidth,
                Outline = outline,
                PointerEvents = pointerEvents,
                Clips = clips,
                Mask = mask,
            };
        }
        for (int i = 0; i < count; i++)
        {
            if (parents[i] >= 0 && parents[i] < i) { nodes[parents[i]].AddChild(nodes[i]); }
        }
        return new SvgDocumentInfo
        {
            Bounds = ToDrawingRect(bounds),
            Scene = count > 0 && root < count ? new DrawingSvgScene(nodes[root]) : null,
            Warnings = warnings,
            HasAnimations = hasAnimations,
            AnimationDuration = Double.IsNaN(duration) ? null : duration,
            SmilAnimationCount = smil,
            CssAnimationCount = css,
            DeclaresSize = declaresSize,
            DrawnBounds = hasDrawn ? drawn : null,
            NaturalSource = hasNatural ? natural : null,
        };
    }

    private static Color FromPacked(uint c) => Color.FromRgba((byte)c, (byte)(c >> 8), (byte)(c >> 16), (byte)(c >> 24));

    private static float? Optional(float v) => Single.IsNaN(v) ? null : v;

    /// <summary>An SVG document's own animations at a document time.</summary>
    public static DrawingSvgAnimationFrame EvaluateSvgAnimations(DrawingSvg svg, double time)
    {
        byte[] answer = AskSvg(svg, 1, time);
        var r = new RecordReader(answer);
        r.Header(SvgMagic);
        double at = r.F64();
        int n = r.Count(8);
        var parts = new Dictionary<string, DrawingSvgPartOverride>(StringComparer.Ordinal);
        for (int i = 0; i < n; i++)
        {
            string id = r.Str();
            bool hasTransform = r.Bool();
            Matrix3x2 transform = Matrix(ref r);
            bool hasMotion = r.Bool();
            Matrix3x2 motion = Matrix(ref r);
            float opacity = r.F32();
            byte fillState = r.U8();
            uint fill = r.U32();
            float fillOpacity = r.F32();
            byte strokeState = r.U8();
            uint stroke = r.U32();
            float strokeOpacity = r.F32();
            float strokeWidth = r.F32();
            float dashOffset = r.F32();
            byte dashState = r.U8();
            float[] dashes = null;
            if (dashState == 2)
            {
                dashes = new float[r.Count(4)];
                for (int k = 0; k < dashes.Length; k++) { dashes[k] = r.F32(); }
            }
            byte visible = r.U8();
            byte visibility = r.U8();
            parts[id] = new DrawingSvgPartOverride
            {
                Transform = hasTransform ? transform : null,
                Motion = hasMotion ? motion : null,
                Opacity = Optional(opacity),
                HasFill = fillState != 0,
                Fill = fillState == 2 ? FromPacked(fill) : null,
                FillOpacity = Optional(fillOpacity),
                HasStroke = strokeState != 0,
                Stroke = strokeState == 2 ? FromPacked(stroke) : null,
                StrokeOpacity = Optional(strokeOpacity),
                StrokeWidth = Optional(strokeWidth),
                StrokeDashOffset = Optional(dashOffset),
                HasStrokeDashArray = dashState != 0,
                StrokeDashArray = dashes,
                Visible = visible == 0 ? null : visible == 2,
                Visibility = visibility == 0 ? null : visibility == 2,
            };
        }
        return new DrawingSvgAnimationFrame(at, parts);
    }

    /// <summary>
    /// An SVG part's bounds as its shape draws it now (calibrated units), answered natively: the shape is described
    /// alone (its own clock, its parts' overrides, its fit) and the native drawing measures the part.
    /// </summary>
    public static unsafe RectangleF? GetSvgPartBounds(DrawingSvgShape shape, string partId)
    {
        using var session = new DrawingSession(new DrawingSessionOptions());
        session.AddLayer("svg", default(DrawingColor)).AddShape(shape);
        uint element = session.ElementIdOf(shape);
        (byte[] blob, ulong[] fonts) = LinkedDrawingNative.Describe(session);
        byte[] part = Encoding.UTF8.GetBytes(partId);
        float* box = stackalloc float[4];
        byte found = 0;
        int status;
        fixed (byte* b = blob)
        fixed (ulong* f = fonts)
        fixed (byte* p = part)
        {
            status = NativeMethods.cbhmd_svg_part_bounds(b, (ulong)blob.Length, f, (uint)fonts.Length, element, p, (uint)part.Length, box, &found);
        }
        if (status == (int)VrStatus.InvalidArgument) { throw new ArgumentException("An SVG part's bounds: " + NativeCall.LastError()); }
        NativeCall.Check(status, "An SVG part's bounds");
        return found == 0 ? null : new RectangleF(box[0], box[1], box[2], box[3]);
    }

    /// <summary>An SVG document drawn natively at a scale (pixels per document unit) over a colour, as PNG bytes.</summary>
    public static byte[] RasterizeSvg(DrawingSvg svg, float scale, DrawingColor background)
    {
        DrawingRect box = svg.Bounds;
        int width = Math.Max(1, (int)Math.Ceiling(box.Width * scale));
        int height = Math.Max(1, (int)Math.Ceiling(box.Height * scale));
        var options = new DrawingSessionOptions
        {
            CalibrationSize = new Size(width, height),
            BackgroundFillColor = GraphicsInterop.ToImaging(background),
            LayerOpacity = 255,
        };
        using var session = new DrawingSession(options);
        session.DrawSvg(svg, new RectangleF(0, 0, width, height));
        return session.ExportPng(new Size(width, height), true);
    }

    /// <summary>The warnings of reading a Lottie document natively.</summary>
    public static unsafe DrawingLottieWarning[] ReadLottieWarnings(DrawingLottie lottie)
    {
        DrawingLottieOptions options = lottie.Options ?? new DrawingLottieOptions();
        byte[] json = Encoding.UTF8.GetBytes(lottie.Json ?? String.Empty);
        NativeLibraryLoader.EnsureLoaded();
        byte[] output = new byte[16 * 1024];
        for (int attempt = 0; attempt < 2; attempt++)
        {
            uint len = 0;
            int status;
            fixed (byte* j = json)
            fixed (byte* o = output)
            {
                status = NativeMethods.cbhmd_lottie_warnings(j, (uint)json.Length, (uint)options.MaxRepeaterCopies, options.DrawSolidLayers ? (byte)1 : (byte)0, o, (uint)output.Length, &len);
            }
            if (status == (int)VrStatus.BufferTooSmall && attempt == 0)
            {
                output = new byte[len];
                continue;
            }
            if (status == (int)VrStatus.InvalidArgument) { throw new ArgumentException("Reading a Lottie document natively: " + NativeCall.LastError()); }
            NativeCall.Check(status, "Reading a Lottie document natively");
            var r = new RecordReader(output.AsSpan(0, (int)len));
            int n = r.Count(8);
            var warnings = new DrawingLottieWarning[n];
            for (int i = 0; i < n; i++)
            {
                string kind = r.Str();
                string message = r.Str();
                warnings[i] = new DrawingLottieWarning(WarningKind<DrawingLottieWarningKind>(kind), message);
            }
            return warnings;
        }
        throw new InvalidOperationException("The native library asked for a larger buffer twice.");
    }

    /// <summary>A picture's edge strength, 0..1, at its size (the painting planner's detail map).</summary>
    public static unsafe DetailValues DetailFromPictureEdges(ImageSource picture, EdgeDetailOptions options)
    {
        byte[] rgba = picture.ToRgba();
        var values = new float[picture.Width * picture.Height];
        NativeLibraryLoader.EnsureLoaded();
        int status;
        fixed (byte* p = rgba)
        fixed (float* v = values)
        {
            status = NativeMethods.cbhmd_detail_from_edges(p, (ulong)rgba.Length, (uint)picture.Width, (uint)picture.Height, options.Smoothing, options.FullDetailPercentile, v, (ulong)values.Length);
        }
        if (status == (int)VrStatus.InvalidArgument) { throw new ArgumentException("A picture's edge detail: " + NativeCall.LastError()); }
        NativeCall.Check(status, "A picture's edge detail");
        return new DetailValues(picture.Size, values);
    }
}
