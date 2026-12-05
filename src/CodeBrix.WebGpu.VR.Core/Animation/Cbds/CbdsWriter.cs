using System;
using System.Buffers.Binary;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Effects;
using CodeBrix.WebGpu.VR.Animation.Fills;
using CodeBrix.WebGpu.VR.Animation.Formations;
using CodeBrix.WebGpu.VR.Animation.Captions;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Layout;
using CodeBrix.WebGpu.VR.Animation.Lottie;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.SafeAreas;
using CodeBrix.WebGpu.VR.Animation.Strokes;
using CodeBrix.WebGpu.VR.Animation.Svg;
using CodeBrix.WebGpu.VR.Animation.Text;
using CodeBrix.WebGpu.VR.Animation.Water;

namespace CodeBrix.WebGpu.VR.Animation.Cbds;

/// <summary>
/// Writes a <see cref="DrawingSession"/> as a CBDS drawing description (version 1.2; the format is specified in
/// hmd-native-tools/specs/cbds-format.md). The same session in the same state always gives the same bytes. Element
/// ids are this process's ids of the session's elements (stable across commits, so the native side can keep its
/// caches). What a description cannot carry is refused with an <see cref="InvalidOperationException"/>
/// that names it - never written approximately.
/// </summary>
/// <summary>How one resource of a description crosses: its RSRC record's values and its contents (made on demand).</summary>
/// <param name="Key">The resource object (a picture, an SVG or Lottie document, a stroke set, brush tips, a live picture).</param>
/// <param name="Kind">The RSRC kind (<see cref="CbdsFormat.ResourcePicture"/> and the others).</param>
/// <param name="Flags">The kind's flags or count.</param>
/// <param name="Id">The id it is named by (process-unique on this side).</param>
/// <param name="Width">Width (the kind says of what).</param>
/// <param name="Height">Height.</param>
/// <param name="Contents">Its contents as the RSRC record would embed them.</param>
internal sealed record CbdsResourceSlot(object Key, uint Kind, uint Flags, long Id, int Width, int Height, Func<byte[]> Contents);

internal sealed class CbdsWriter
{
    private readonly CbdsTable[] _tables;
    private readonly Dictionary<object, int> _tracks = new Dictionary<object, int>(ReferenceEqualityComparer.Instance);
    private readonly Dictionary<object, int> _resources = new Dictionary<object, int>(ReferenceEqualityComparer.Instance);
    private readonly Dictionary<DrawingElement, uint> _written = new Dictionary<DrawingElement, uint>(ReferenceEqualityComparer.Instance);
    private readonly List<object> _resourceList = new List<object>();
    private readonly List<CbdsResourceSlot> _slots = new List<CbdsResourceSlot>();
    private readonly List<DrawingLayer> _externalMattes = new List<DrawingLayer>();
    private readonly Dictionary<object, int> _svgDocuments = new Dictionary<object, int>(ReferenceEqualityComparer.Instance);
    private readonly Dictionary<object, int> _lottieDocuments = new Dictionary<object, int>(ReferenceEqualityComparer.Instance);
    private readonly List<FontRegistry.Registration> _extraFonts = new List<FontRegistry.Registration>();
    private readonly bool _embed;
    private DrawingSession _session;

    // The colour an element without its own draws in: its layer's, or its group's content colour
    private DrawingColor _inheritedColor;

    private CbdsWriter(bool embedResources)
    {
        _embed = embedResources;
        _tables = new CbdsTable[CbdsFormat.Tags.Length];
        for (int i = 0; i < _tables.Length; i++) { _tables[i] = new CbdsTable(CbdsFormat.Tags[i], CbdsFormat.RecordSizes[i]); }
    }

    /// <summary>Writes a session's description.</summary>
    /// <param name="session">The session.</param>
    /// <param name="embedResources">
    /// True to embed the resources' contents (pictures' pixels) in the blob's BLOB section: a self-contained blob
    /// (tests, fixtures, a headless replay). False: resources are named by handle only and cross separately.
    /// </param>
    /// <param name="resources">The resources the description names, in RSRC order.</param>
    /// <returns>The blob.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="session"/> is null.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the drawing holds something a description cannot carry (the message says what).</exception>
    public static byte[] Write(DrawingSession session, bool embedResources, out IReadOnlyList<object> resources)
    {
        if (session == null) { throw new ArgumentNullException(nameof(session)); }
        var writer = new CbdsWriter(embedResources) { _session = session };
        writer.WriteSession();
        resources = writer._resourceList.ToArray();
        return writer.Assemble();
    }

    /// <summary>
    /// Writes a session's description with its resources named by id (not embedded), and says how each resource
    /// crosses (its RSRC record's kind, flags, id, size and contents) so that the native layer can upload each one
    /// once, by its id.
    /// </summary>
    /// <param name="session">The session.</param>
    /// <param name="slots">The resources the description names, in RSRC order.</param>
    /// <returns>The blob.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="session"/> is null.</exception>
    /// <exception cref="InvalidOperationException">Thrown when the drawing holds something a description cannot carry (the message says what).</exception>
    internal static byte[] WriteWithSlots(DrawingSession session, out IReadOnlyList<CbdsResourceSlot> slots)
        => WriteWithSlots(session, out slots, out _);

    /// <summary>
    /// As <see cref="WriteWithSlots(DrawingSession, out IReadOnlyList{CbdsResourceSlot})"/>, and says which font
    /// registrations the FONT records name, in their order (the session's, then the ones its SVG documents and text
    /// blocks laid out with other registries use): the font files the native side must have under those names.
    /// </summary>
    /// <param name="session">The session.</param>
    /// <param name="slots">The resources the description names, in RSRC order.</param>
    /// <param name="fonts">The registrations its FONT records name, in FONT order.</param>
    /// <returns>The blob.</returns>
    internal static byte[] WriteWithSlots(DrawingSession session, out IReadOnlyList<CbdsResourceSlot> slots, out IReadOnlyList<FontRegistry.Registration> fonts)
    {
        if (session == null) { throw new ArgumentNullException(nameof(session)); }
        var writer = new CbdsWriter(false) { _session = session };
        writer.WriteSession();
        slots = writer._slots.ToArray();
        var all = new List<FontRegistry.Registration>(session.Fonts.GetRegistrations());
        all.AddRange(writer._extraFonts);
        fonts = all;
        return writer.Assemble();
    }

    // The id an element has in every description of its session (1 or more; assigned on first use, in writing
    //  order, so a new session's first description numbers its elements 1, 2, 3, ... whatever else the process did)
    private uint IdOf(DrawingElement element) => _session.ElementIdOf(element);

    private CbdsTable T(string tag) => _tables[CbdsFormat.IndexOf(tag)];

    // ---- strings and pools

    private void Str(CbdsTable table, string value)
    {
        if (value == null)
        {
            table.U32(CbdsFormat.None);
            table.U32(0);
            return;
        }
        CbdsTable strings = T("STRG");
        int start = strings.Utf8(value);
        table.U32((uint)start);
        table.U32((uint)(strings.Length - start));
    }

    private (int First, int Count) Floats(IReadOnlyList<float> values)
    {
        CbdsTable pool = T("F32S");
        int first = pool.Count;
        foreach (float v in values) { pool.F32(v); }
        return (first, values.Count);
    }

    private (int First, int Count) Uints(IReadOnlyList<uint> values)
    {
        CbdsTable pool = T("U32S");
        int first = pool.Count;
        foreach (uint v in values) { pool.U32(v); }
        return (first, values.Count);
    }

    // Per-cluster shaping crosses as its mode and the native text engine applies the earlier font stack's rules. The
    //  one thing those rules cannot be given is a registry made with UseLegacyEmptyGlyphLayout: its empty glyphs took
    //  boxes that depended on which glyphs the process had looked up before, which no description can carry
    private static void CheckPerCluster(TextShapingMode shaping, FontRegistry fonts)
    {
        if (shaping == TextShapingMode.PerCluster && fonts != null && fonts.UseLegacyEmptyGlyphLayout)
        {
            throw Cannot("Per-cluster text shaping with a FontRegistry made with UseLegacyEmptyGlyphLayout (its empty glyphs' boxes depended on the "
                + "order glyphs were looked up in the process; register the fonts without it)");
        }
    }

    private static InvalidOperationException Cannot(string what)
        => new InvalidOperationException(what + " cannot cross to the native library in a drawing description of version "
            + CbdsFormat.MajorVersion + "." + CbdsFormat.MinorVersion + " (see hmd-native-tools/specs/cbds-format.md).");

    // ---- the session

    private void WriteSession()
    {
        DrawingSession s = _session;
        SessionState state = s.State;
        // Everything the session record points at is written first, so its indexes are known.
        int camera = state.Camera == null ? -1 : WriteCamera(state.Camera);
        int timeline = -1;
        int debug = state.DebugOverlay == null ? -1 : WriteDebugOverlay(state.DebugOverlay, out timeline);
        int background = state.BackgroundImage == null ? -1 : Resource(state.BackgroundImage);
        int safeArea = state.SafeAreaOverlay == null ? -1 : WriteSafeAreaOverlay(state.SafeAreaOverlay);

        var layerIndexes = new List<int>();
        foreach (DrawingLayer layer in s.Layers) { layerIndexes.Add(WriteLayer(layer)); }
        // Layers that serve as a matte without being on the session (DrawingMask.FromLayer of a layer of their own)
        //  cross as hidden layers after the session's (a hidden layer still serves as a matte)
        for (int i = 0; i < _externalMattes.Count; i++) { layerIndexes.Add(WriteLayer(_externalMattes[i], hidden: true)); }
        int transition = state.LayerTransition == null ? -1 : WriteTransition(state.LayerTransition);
        WriteBindings();
        WriteFonts();

        CbdsTable t = T("SESN");
        int start = t.Length;
        DrawingSizeI size = state.CalibrationSizeValue;
        t.U32((uint)size.Width);
        t.U32((uint)size.Height);
        t.Color(state.BackgroundFillColorValue);
        t.Color(state.SurfaceClearColorValue);
        t.U32(state.LayerOpacity);
        t.U32(state.ActiveStrokeOpacity);
        t.F32(state.Opacity);
        t.F64(state.Time);
        t.Index(camera);
        t.Index(transition);
        t.Index(timeline);
        t.Index(debug);
        t.Index(background);
        t.Index(safeArea);
        t.U32(0);
        t.EndRecord(start);
    }

    // ---- layers and elements

    private int WriteLayer(DrawingLayer layer, bool hidden = false)
    {
        DrawingElement[] elements = layer.GetElements();
        int first = ReserveElements(elements.Length);
        int effects = layer.Effects == null ? -1 : WriteEffects(layer.Effects);
        int mask = layer.Mask == null ? -1 : WriteMask(layer.Mask);
        int frameOperations = layer.FrameOperations == null || layer.FrameOperations.IsEmpty ? -1 : WriteFrameOperations(layer.FrameOperations);
        int finish = layer.SurfaceFinish == null ? -1 : WriteSurfaceFinish(layer.SurfaceFinish);
        int refraction = layer.Refraction == null ? -1 : WriteRefraction(layer.Refraction);
        int reflection = layer.Reflection == null ? -1 : WriteReflection(layer.Reflection);

        CbdsTable t = T("LAYR");
        int index = t.Count;
        int start = t.Length;
        Str(t, layer.Name);
        t.Color(layer.Color);
        t.F32(Rest(layer, "Opacity", layer.Opacity));
        t.Bool(layer.IsVisible && !hidden);
        t.F32(layer.Parallax);
        t.Window(layer.StartTime, layer.EndTime);
        t.Transform(RestTransform(layer, layer.Transform));
        t.U32((uint)layer.BlendMode);
        t.Index(effects);
        t.Index(mask);
        t.Bool(layer.IsSafeAreaChecked);
        t.Range(first, elements.Length);
        t.Index(frameOperations);
        t.Index(finish);
        t.Index(refraction);
        t.Index(reflection);
        t.EndRecord(start);
        _inheritedColor = GraphicsInterop.ToGraphics(layer.Color);
        for (int i = 0; i < elements.Length; i++) { WriteElement(elements[i], first + i, CbdsFormat.None); }
        return index;
    }

    // ELEM records are written in place: a layer's (or group's) elements take a contiguous range, reserved first
    private int ReserveElements(int count)
    {
        CbdsTable t = T("ELEM");
        int first = t.Count;
        Span<byte> zero = stackalloc byte[88];
        for (int i = 0; i < count; i++) { t.Raw(zero); }
        return first;
    }

    private void WriteElement(DrawingElement element, int slot, uint parent)
    {
        if (_written.ContainsKey(element))
        {
            throw Cannot("The same element object appearing twice in the drawing");
        }
        uint id = IdOf(element);
        _written[element] = id;

        CbdsElementKind kind;
        int payload;
        int childFirst = 0, childCount = 0;
        int mask = -1;
        switch (element)
        {
            case ImageShape { Source.IsDisposed: true }:
            {
                // A picture disposed after it was drawn draws nothing (the source library's rule): an empty group
                //  keeps the element's place, id and bindings
                kind = CbdsElementKind.Group;
                CbdsTable g = T("KGRP");
                payload = g.Count;
                int gs = g.Length;
                g.OptionalColor((DrawingColor?)null);
                g.EndRecord(gs);
                break;
            }
            case Stroke stroke:
                kind = CbdsElementKind.Path;
                payload = WriteFreehand(stroke);
                break;
            case DrawingGroup group:
            {
                kind = CbdsElementKind.Group;
                CbdsTable g = T("KGRP");
                payload = g.Count;
                int gs = g.Length;
                g.OptionalColor(group.ContentColor);
                g.EndRecord(gs);
                if (group.Mask != null) { mask = WriteMask(group.Mask); }
                DrawingElement[] children = group.GetChildren();
                childFirst = ReserveElements(children.Length);
                childCount = children.Length;
                DrawingColor outer = _inheritedColor;
                if (group.ContentColor.HasValue) { _inheritedColor = GraphicsInterop.ToGraphics(group.ContentColor.Value); }
                for (int i = 0; i < children.Length; i++) { WriteElement(children[i], childFirst + i, (uint)slot); }
                _inheritedColor = outer;
                break;
            }
            case DrawingShape shape:
                (kind, payload) = WriteShape(shape);
                break;
            default:
                throw Cannot($"An element of type {element.GetType().Name}");
        }
        int effects = element.Effects == null ? -1 : WriteEffects(element.Effects);

        var record = new CbdsTable("ELEM", 88);
        record.U32(id);
        record.U32((uint)kind);
        record.Index(payload);
        record.U32(parent);
        record.Transform(RestTransform(element, element.Transform));
        record.F32(Rest(element, "Opacity", element.Opacity));
        record.U32((uint)element.BlendMode);
        record.Window(element.StartTime, element.EndTime);
        record.Index(effects);
        record.Index(mask);
        record.Bool(element.IsSafeAreaChecked);
        record.Range(childFirst, childCount);
        record.EndRecord(0);
        Patch(T("ELEM"), slot, record.Bytes);
    }

    private static void Patch(CbdsTable table, int slot, ReadOnlySpan<byte> record) => table.Overwrite(slot, record);

    // The resting value of a slot an Add or Multiply binding combines into (else the value as it stands)
    private float Rest(object target, string slot, float value)
        => _session.Animations.TryGetRestValue(target, slot, out float rest) ? rest : value;

    private DrawingTransform RestTransform(object target, DrawingTransform t)
    {
        float tx = Rest(target, "TranslationX", t.Translation.X), ty = Rest(target, "TranslationY", t.Translation.Y);
        float rotation = Rest(target, "Rotation", t.Rotation);
        float sx = Rest(target, "ScaleX", t.ScaleX), sy = Rest(target, "ScaleY", t.ScaleY);
        return t.WithTranslation(new PointF(tx, ty)).WithRotation(rotation).WithScale(sx, sy);
    }

    private (CbdsElementKind, int) WriteShape(DrawingShape shape)
    {
        switch (shape)
        {
            case LineShape line:
            {
                CbdsTable t = T("KLIN");
                int index = t.Count, start = t.Length;
                t.Point(new PointF(line.X1, line.Y1));
                t.Point(new PointF(line.X2, line.Y2));
                t.F32(line.StrokeThickness);
                t.OptionalColor(line.ColorValue);
                t.EndRecord(start);
                return (CbdsElementKind.Line, index);
            }
            case ArrowShape arrow:
            {
                CbdsTable t = T("KARR");
                int index = t.Count, start = t.Length;
                t.Point(new PointF(arrow.X1, arrow.Y1));
                t.Point(new PointF(arrow.X2, arrow.Y2));
                t.F32(arrow.StrokeThickness);
                t.OptionalColor(arrow.ColorValue);
                t.F32(arrow.HeadLength);
                t.EndRecord(start);
                return (CbdsElementKind.Arrow, index);
            }
            case CircleShape circle:
            {
                int fill = circle.Fill == null ? -1 : WriteFill(circle.Fill);
                CbdsTable t = T("KCIR");
                int index = t.Count, start = t.Length;
                t.Point(new PointF(circle.CenterX, circle.CenterY));
                t.F32(circle.Radius);
                t.F32(circle.StrokeThickness);
                t.OptionalColor(circle.ColorValue);
                t.Bool(circle.IsFilled);
                t.Index(fill);
                t.EndRecord(start);
                return (CbdsElementKind.Circle, index);
            }
            case EllipseShape ellipse:
            {
                int fill = ellipse.Fill == null ? -1 : WriteFill(ellipse.Fill);
                CbdsTable t = T("KELL");
                int index = t.Count, start = t.Length;
                t.Point(new PointF(ellipse.CenterX, ellipse.CenterY));
                t.F32(ellipse.RadiusX);
                t.F32(ellipse.RadiusY);
                t.F32(ellipse.StrokeThickness);
                t.OptionalColor(ellipse.ColorValue);
                t.Bool(ellipse.IsFilled);
                t.Index(fill);
                t.EndRecord(start);
                return (CbdsElementKind.Ellipse, index);
            }
            case RectangleShape rect:
            {
                int fill = rect.Fill == null ? -1 : WriteFill(rect.Fill);
                CbdsTable t = T("KREC");
                int index = t.Count, start = t.Length;
                t.Rect(new RectangleF(rect.X, rect.Y, rect.Width, rect.Height));
                t.F32(rect.CornerRadius);
                t.F32(rect.StrokeThickness);
                t.OptionalColor(rect.ColorValue);
                t.Bool(rect.IsFilled);
                t.Index(fill);
                t.EndRecord(start);
                return (CbdsElementKind.Rectangle, index);
            }
            case PolylineShape polyline:
            {
                int fill = polyline.Fill == null ? -1 : WriteFill(polyline.Fill);
                PointF[] points = polyline.GetPoints();
                var coords = new float[points.Length * 2];
                for (int i = 0; i < points.Length; i++) { coords[2 * i] = points[i].X; coords[(2 * i) + 1] = points[i].Y; }
                (int first, _) = Floats(coords);
                CbdsTable t = T("KPLY");
                int index = t.Count, start = t.Length;
                t.Range(first, points.Length);
                t.F32(polyline.StrokeThickness);
                t.OptionalColor(polyline.ColorValue);
                t.Bool(polyline.IsClosed);
                t.Bool(polyline.IsFilled);
                t.Index(fill);
                t.EndRecord(start);
                return (CbdsElementKind.Polyline, index);
            }
            case PathShape path:
                return (CbdsElementKind.Path, WritePathShape(path));
            case TextShape text:
            {
                CheckPerCluster(text.Shaping, _session.Fonts);
                int fill = text.Fill == null ? -1 : WriteFill(text.Fill);
                CbdsTable t = T("KTXT");
                int index = t.Count, start = t.Length;
                Str(t, text.Text);
                t.Point(new PointF(text.X, text.Y));
                t.F32(text.Size);
                t.OptionalColor(text.ColorValue);
                t.Index(fill);
                t.U32((uint)text.Align);
                t.F32(text.Tracking);
                Str(t, text.FamilyName);
                t.Bool(text.Kerning);
                t.U32((uint)text.MissingCharacterMode);
                t.U32((uint)text.Shaping);
                t.EndRecord(start);
                return (CbdsElementKind.Text, index);
            }
            case TextBlockShape block:
                return (CbdsElementKind.TextBlock, WriteTextBlock(block));
            case ImageShape image:
            {
                int resource = Resource(image.Source);
                CbdsTable t = T("KIMG");
                int index = t.Count, start = t.Length;
                t.Index(resource);
                t.Rect(image.Destination);
                Rectangle part = image.SourceRectangle ?? default;
                t.Bool(image.SourceRectangle.HasValue);
                t.I32(part.X);
                t.I32(part.Y);
                t.I32(part.Width);
                t.I32(part.Height);
                t.U32((uint)image.Sampling);
                t.OptionalColor(image.Tint);
                t.EndRecord(start);
                return (CbdsElementKind.Image, index);
            }
            case SpriteShape sprite:
            {
                var frames = new List<uint>();
                for (int i = 0; i < sprite.Sheet.FrameCount; i++) { frames.Add((uint)Resource(sprite.Sheet.GetFrame(i))); }
                (int ffirst, int fcount) = Uints(frames);
                CbdsTable sheet = T("SPSH");
                int sheetIndex = sheet.Count, ss = sheet.Length;
                sheet.Range(ffirst, fcount);
                sheet.U32(0);
                sheet.EndRecord(ss);
                CbdsTable t = T("KSPR");
                int index = t.Count, start = t.Length;
                t.Index(sheetIndex);
                t.Rect(sprite.Destination);
                t.F64(sprite.FramesPerSecond);
                t.U32((uint)sprite.Playback);
                t.U32((uint)sprite.Sampling);
                t.EndRecord(start);
                return (CbdsElementKind.Sprite, index);
            }
            case ParticlesShape particles:
            {
                int system = WriteParticleSystem(particles.ParticleSystem);
                CbdsTable t = T("KPAR");
                int index = t.Count, start = t.Length;
                t.Index(system);
                t.F32(particles.Softness);
                t.U32((uint)particles.EdgeMode);
                t.EndRecord(start);
                return (CbdsElementKind.Particles, index);
            }
            case NoiseShape noise:
                return (CbdsElementKind.Noise, WriteNoise(noise));
            case OwnershipShape ownership:
            {
                DrawingOwnershipMap map = ownership.Map;
                var owners = new uint[map.Width * map.Height];
                ReadOnlySpan<int> source = map.Owners;
                for (int i = 0; i < owners.Length; i++) { owners[i] = unchecked((uint)source[i]); }
                (int of, int oc) = Uints(owners);
                var colors = new List<uint>();
                foreach (Color c in ownership.GetColors())
                {
                    CodeBrix.Imaging.PixelFormats.Rgba32 x = c.ToRgba32();
                    colors.Add(x.R | ((uint)x.G << 8) | ((uint)x.B << 16) | ((uint)x.A << 24));
                }
                (int cf, int cc) = Uints(colors);
                OwnershipShapeOptions o = ownership.GetOptions();
                CbdsTable t = T("KOWN");
                int index = t.Count, start = t.Length;
                t.U32((uint)map.Width);
                t.U32((uint)map.Height);
                t.Range(of, oc);
                t.U32((uint)map.ElementCount);
                t.Range(cf, cc);
                t.Rect(ownership.Destination);
                t.Color(o.Unowned);
                t.OptionalColor(o.SeamColor);
                t.F32(o.SeamStrength);
                t.EndRecord(start);
                return (CbdsElementKind.Ownership, index);
            }
            case BrushStrokeShape brush:
            {
                int fill = brush.Fill == null ? -1 : WriteFill(brush.Fill);
                CbdsTable t = T("KBST");
                int index = t.Count, start = t.Length;
                t.Point(new PointF(brush.CenterX, brush.CenterY));
                t.F32(brush.Length);
                t.F32(brush.Width);
                t.F32(brush.Angle);
                t.F32(brush.Bend);
                t.F32(brush.Profile);
                t.OptionalColor(brush.Fill == null ? brush.ColorValue : null);
                t.Index(fill);
                t.F32(Rest(brush, "Progress", brush.Progress));
                t.EndRecord(start);
                return (CbdsElementKind.BrushStroke, index);
            }
            case BrushStrokesShape strokes:
                return (CbdsElementKind.BrushStrokes, WriteBrushStrokes(strokes));
            case DrawingSvgShape svg:
                return (CbdsElementKind.Svg, WriteSvg(svg));
            case DrawingLottieShape lottie:
                return (CbdsElementKind.Lottie, WriteLottie(lottie));
            case AnimatedShape animated when animated.Captions != null:
                return (CbdsElementKind.Captions, WriteCaptions(animated.Captions));
            case AnimatedShape:
                throw Cannot("An animated shape made by a factory (AnimatedShape's Func<double, DrawingShape>: application code that runs every frame; describe the changing parts with keyframe tracks and bindings instead)");
            default:
                throw Cannot($"An element of type {shape.GetType().Name}");
        }
    }

    private int WriteNoise(NoiseShape noise)
    {
        NoiseShapeOptions o = noise.GetOptions();
        ColorRamp ramp = o.Ramp ?? new ColorRamp(Color.Black, Color.White);
        int firstStop = WriteStops(ramp.GetStops());
        CbdsTable t = T("KNOI");
        int index = t.Count, start = t.Length;
        t.Rect(noise.Area);
        t.U32((uint)noise.Kind);
        t.I64(noise.Seed);
        t.F32(noise.Frequency);
        t.F64(noise.Z ?? Double.NaN);
        t.U32((uint)o.Octaves);
        t.F64(o.Lacunarity);
        t.F64(o.Gain);
        t.F64(o.OffsetX);
        t.F64(o.OffsetY);
        t.Range(firstStop, ramp.StopCount);
        t.U32((uint)ramp.Interpolation);
        t.EndRecord(start);
        return index;
    }

    private int WriteStops(IReadOnlyList<ColorStop> stops)
    {
        int first = T("STOP").Count;
        foreach (ColorStop stop in stops)
        {
            CbdsTable s = T("STOP");
            int ss = s.Length;
            s.F32(stop.Position);
            s.Color(stop.Color);
            s.EndRecord(ss);
        }
        return first;
    }

    private int WriteBrushStrokes(BrushStrokesShape shape)
    {
        BrushStrokesOptions o = shape.GetOptions();
        int set = StrokesResource(shape.Set);
        int tips = shape.Tips == null ? -1 : TipsResource(shape.Tips);
        int firstAnchor = T("BSAN").Count;
        foreach (StrokeAnchor anchor in shape.Anchors)
        {
            CbdsTable a = T("BSAN");
            int s = a.Length;
            bool follows = anchor.Kind == StrokeAnchorKind.FollowElement;
            a.U32(follows ? 1u : 0u);
            a.U32(follows ? IdOf(anchor.Element) : 0u);
            a.Transform(follows ? DrawingTransform.Identity : anchor.Transform);
            a.EndRecord(s);
        }
        int pickup = -1;
        StrokePickup p = shape.Pickup;
        if (p != null)
        {
            int source = ColorSourceResource(p.Source);
            int rules = p.Rules == null ? -1 : WriteColorRules(p.Rules);
            CbdsTable q = T("PICK");
            pickup = q.Count;
            int qs = q.Length;
            q.Index(source);
            q.Rect(p.Place);
            q.U32((uint)p.Taps);
            q.F32(p.OwnWeight);
            q.Index(rules);
            q.EndRecord(qs);
        }
        int transition = -1;
        BrushStrokeMorph morph = shape.Transition;
        if (morph != null)
        {
            int from = StrokesResource(morph.From), to = StrokesResource(morph.To);
            var pairs = new List<uint>();
            foreach (StrokePair pair in morph.Pairs)
            {
                pairs.Add(pair.From.HasValue ? (uint)pair.From.Value : CbdsFormat.None);
                pairs.Add(pair.To.HasValue ? (uint)pair.To.Value : CbdsFormat.None);
            }
            (int pf, _) = Uints(pairs);
            var delays = new List<float>();
            if (shape.Spread != 0f) { foreach (float d in shape.Delays) { delays.Add(d); } }
            (int df, int dc) = Floats(delays);
            CbdsTable m = T("BMOR");
            transition = m.Count;
            int ms = m.Length;
            m.Index(from);
            m.Index(to);
            m.Range(pf, morph.Count);
            m.I64(morph.Seed);
            m.F32(shape.Spread);
            m.Range(df, dc);
            m.F32(Rest(shape, "MorphFraction", shape.MorphFraction));
            m.EndRecord(ms);
        }
        CbdsTable t = T("KBSS");
        int index = t.Count, start = t.Length;
        t.Index(set);
        t.Index(tips);
        t.F64(o.TimeOffset);
        t.F32(o.HeadSoftness);
        t.Bool(o.TipMirroring);
        StrokeBoil boil = o.Boil ?? new StrokeBoil();
        t.Bool(o.Boil != null);
        t.F32(boil.Rate);
        t.F32(boil.Offset);
        t.F32(boil.Turn);
        t.F32(boil.Size);
        t.U32(boil.Seed);
        StrokeFlow flow = o.Flow ?? new StrokeFlow();
        t.Bool(o.Flow != null);
        t.U32(flow.Seed);
        t.F32(flow.Frequency);
        t.F32(flow.Speed);
        t.F32(flow.Turn);
        t.Range(firstAnchor, shape.Anchors.Count);
        t.Index(pickup);
        t.Index(transition);
        t.EndRecord(start);
        return index;
    }

    private int WriteColorRules(ColorRules rules)
    {
        var pigments = new List<uint>();
        PaintPalette palette = rules.Palette;
        if (palette?.Pigments != null)
        {
            foreach (Color c in palette.Pigments)
            {
                CodeBrix.Imaging.PixelFormats.Rgba32 x = c.ToRgba32();
                pigments.Add(x.R | ((uint)x.G << 8) | ((uint)x.B << 16) | ((uint)x.A << 24));
            }
        }
        (int pf, int pc) = Uints(pigments);
        BrokenColor broken = rules.Broken ?? new BrokenColor();
        CbdsTable t = T("RULE");
        int index = t.Count, start = t.Length;
        t.Bool(palette != null);
        t.Range(pf, pc);
        t.F32(palette?.Snap ?? 1f);
        t.U32((uint)(palette?.Mode ?? default));
        t.Bool(rules.Broken != null);
        t.F32(broken.Hue);
        t.F32(broken.Chroma);
        t.F32(broken.Lightness);
        t.U32(broken.Seed);
        t.EndRecord(start);
        return index;
    }

    // ---- layer looks

    private int WriteFrameOperations(DrawingFrameOperations o)
    {
        CbdsTable t = T("FROP");
        int index = t.Count, start = t.Length;
        t.Bool(o.ToneCurve.HasValue);
        t.F32(o.ToneCurve?.K ?? 0f);
        t.F32(o.ToneCurve?.Gain ?? 0f);
        t.Bool(o.Gamma.HasValue);
        t.F32(o.Gamma ?? 1f);
        FrameVignette v = o.Vignette ?? default;
        t.Bool(o.Vignette.HasValue);
        t.F32(v.CenterX);
        t.F32(v.CenterY);
        t.F32(v.RadiusX);
        t.F32(v.RadiusY);
        t.F32(v.Strength);
        t.F32(v.Minimum);
        t.Bool(o.Bloom.HasValue);
        t.F32(o.Bloom?.Sigma ?? 0f);
        t.F32(o.Bloom?.Gain ?? 0f);
        t.EndRecord(start);
        return index;
    }

    private int WriteSurfaceFinish(SurfaceFinish f)
    {
        CanvasWeave w = f.Weave ?? new CanvasWeave();
        CbdsTable t = T("SFIN");
        int index = t.Count, start = t.Length;
        t.F32(f.LightAngle);
        t.F32(f.LightElevation);
        t.F32(f.Relief);
        t.F32(f.Impasto);
        t.F32(f.Gloss);
        t.Bool(f.Weave != null);
        t.F32(w.Spacing);
        t.F32(w.Depth);
        t.F32(w.Irregularity);
        t.F32(w.Angle);
        t.U32(w.Seed);
        t.EndRecord(start);
        return index;
    }

    private int WriteWaterSource(WaterSource source)
    {
        int field = source.Kind == WaterSourceKind.Ripples ? WriteRippleField(source.Field) : -1;
        int picture = source.Kind == WaterSourceKind.Picture ? HeightPictureResource(source) : -1;
        CbdsTable t = T("WSRC");
        int index = t.Count, start = t.Length;
        t.U32(source.Kind == WaterSourceKind.Ripples ? 1u : 2u);
        t.Index(field);
        t.Index(picture);
        t.Rect(source.Place);
        t.F32(source.Height);
        t.EndRecord(start);
        return index;
    }

    private int WriteRippleField(RippleField field)
    {
        int firstDrop = T("RDRP").Count;
        foreach (RippleDrop drop in field.Drops)
        {
            CbdsTable d = T("RDRP");
            int ds = d.Length;
            d.Point(drop.Center);
            d.F64(drop.Time);
            d.F32(drop.Strength);
            d.F32(drop.Size);
            d.EndRecord(ds);
        }
        int firstWave = T("SWEL").Count;
        RippleSwell swell = field.Swell;
        int waveCount = swell?.Waves.Count ?? 0;
        if (swell != null)
        {
            foreach (SwellWave wave in swell.Waves)
            {
                CbdsTable w = T("SWEL");
                int ws = w.Length;
                w.F32(wave.Angle);
                w.F32(wave.Wavelength);
                w.F32(wave.Height);
                w.F32(wave.Speed);
                w.F32(wave.Phase);
                w.EndRecord(ws);
            }
        }
        RippleOptions o = field.Options;
        RippleRain rain = field.Rain;
        RippleRain r = rain ?? new RippleRain();
        CbdsTable t = T("RIPL");
        int index = t.Count, start = t.Length;
        t.Rect(field.Place);
        t.F32(o.Speed);
        t.F32(o.Wavelength);
        t.F32(o.Rings);
        t.F32(o.Decay);
        t.F32(o.Height);
        t.Bool(o.Walls);
        t.Range(firstDrop, field.Drops.Count);
        t.Bool(rain != null);
        t.F32(r.Rate);
        t.F64(r.Start);
        t.F64(r.End ?? Double.NaN);
        t.F32(r.MinStrength);
        t.F32(r.MaxStrength);
        t.F32(r.MinSize);
        t.F32(r.MaxSize);
        t.Bool(r.Area.HasValue);
        t.Rect(r.Area ?? default);
        t.I64(r.Seed);
        t.Bool(swell != null);
        t.Range(firstWave, waveCount);
        t.EndRecord(start);
        return index;
    }

    private int WriteRefraction(WaterRefraction w)
    {
        int source = WriteWaterSource(w.Source);
        WaterGlints g = w.Glints ?? new WaterGlints();
        CausticLight c = w.Caustics ?? new CausticLight();
        CbdsTable t = T("WREF");
        int index = t.Count, start = t.Length;
        t.Index(source);
        t.F32(w.Strength);
        t.F32(w.Shading);
        t.F32(w.LightAngle);
        t.F32(w.LightElevation);
        t.Bool(w.Glints != null);
        t.F32(g.Amount);
        t.F32(g.Sharpness);
        t.Color(g.Color);
        t.Bool(w.Caustics != null);
        t.F32(c.Strength);
        t.F32(c.Frequency);
        t.F32(c.Speed);
        t.F32(c.Focus);
        t.I64(c.Seed);
        t.Color(c.Color);
        t.Bool(w.FollowsLayer);
        t.EndRecord(start);
        return index;
    }

    private int WriteReflection(WaterReflection w)
    {
        int water = w.Water == null ? -1 : WriteWaterSource(w.Water);
        CbdsTable t = T("WRFL");
        int index = t.Count, start = t.Length;
        t.F32(w.Line);
        t.F32(w.Gap);
        t.F32(w.Opacity);
        t.F32(w.FadeDistance);
        t.Color(w.Tint);
        t.F32(w.Streak);
        t.Index(water);
        t.F32(w.WaterStrength);
        t.Bool(w.FollowsLayer);
        t.EndRecord(start);
        return index;
    }

    // ---- the safe-area overlay

    private int WriteSafeAreaOverlay(SafeAreaOverlay overlay)
    {
        int guide = WriteGuide(overlay.Guide);
        CbdsTable t = T("SAFE");
        int index = t.Count, start = t.Length;
        t.Index(guide);
        t.Color(overlay.MaskColor);
        t.F32(overlay.Opacity);
        t.Color(overlay.OutlineColor);
        t.F32(overlay.OutlineWidth);
        t.F64(overlay.Time ?? Double.NaN);
        t.F64(overlay.Duration ?? Double.NaN);
        t.EndRecord(start);
        return index;
    }

    // A guide's parts are written before it (a reader refuses a guide that contains itself)
    private int WriteGuide(SafeAreaGuide guide)
    {
        var parts = new List<uint>();
        foreach (SafeAreaGuide part in guide.Parts) { parts.Add((uint)WriteGuide(part)); }
        int firstCrop = T("SCRP").Count;
        foreach (SafeAreaCrop crop in guide.Crops)
        {
            CbdsTable c = T("SCRP");
            int cs = c.Length;
            Str(c, crop.Name);
            c.F32(crop.AspectWidth);
            c.F32(crop.AspectHeight);
            c.EndRecord(cs);
        }
        (int pf, int pc) = Uints(parts);
        SafeAreaTimeRule rule = guide.TimeRule;
        CbdsTable t = T("SGDE");
        int index = t.Count, start = t.Length;
        Str(t, guide.Name);
        Str(t, guide.Source);
        t.F32(guide.Margins.Top);
        t.F32(guide.Margins.Bottom);
        t.F32(guide.Margins.Left);
        t.F32(guide.Margins.Right);
        t.Range(firstCrop, guide.Crops.Count);
        t.U32(rule == null ? 0u : rule.IsFinalSeconds ? 2u : 1u);
        t.F64(rule == null ? 0.0 : rule.IsFinalSeconds ? rule.Duration : rule.StartTime);
        t.F64(rule == null || rule.IsFinalSeconds ? 0.0 : rule.EndTime);
        t.Range(pf, pc);
        t.EndRecord(start);
        return index;
    }

    // ---- SVG, Lottie and captions

    // The document of an SVG element: its markup (RSRC kind 2; the handle is the document's id and load version, so a
    //  reload crosses again), its feature switches and the font files its text uses (FONT records after the session's).
    //  A document whose <image> elements name separate SVG documents (read when it was loaded from its file) crosses as
    //  an SVG document set - its markup and those documents' texts in one resource - so that wherever the native side
    //  parses it (a description, an upload, the synchronous services) it has every document it needs at once
    private int WriteSvgDocument(DrawingSvg svg)
    {
        if (_svgDocuments.TryGetValue(svg, out int existing)) { return existing; }
        if (svg.Markup == null) { throw Cannot("An SVG document that was never loaded"); }
        string text = svg.Markup;
        SvgExternalDocuments external = svg.ExternalDocuments;
        uint flags = external.IsEmpty ? 0u : CbdsFormat.SvgDocumentSet;
        int markup = Slot(svg, CbdsFormat.ResourceSvg, flags, (svg.Id << 32) | (uint)svg.LoadVersion, 0, 0,
            () => external.IsEmpty ? System.Text.Encoding.UTF8.GetBytes(text) : external.EncodeSet(text));
        var fonts = new List<uint>();
        string first = null;
        foreach (FontRegistry.Registration r in svg.Fonts.Registry.GetRegistrations())
        {
            fonts.Add((uint)ExtraFont(r));
            first ??= r.Name;
        }
        (int ff, int fc) = Uints(fonts);
        CbdsTable t = T("SVGD");
        int index = t.Count, start = t.Length;
        t.Index(markup);
        t.U32((uint)svg.Features);
        t.Range(ff, fc);
        Str(t, first);
        t.EndRecord(start);
        _svgDocuments[svg] = index;
        return index;
    }

    private int WriteSvg(DrawingSvgShape shape)
    {
        int document = WriteSvgDocument(shape.Svg);
        bool bound = false;
        foreach (AnimationBinding b in _session.Animations.GetBindings())
        {
            if (b.Description is SvgClockDescription clock && ReferenceEquals(clock.Shape, shape)) { bound = true; }
        }
        int firstPart = T("SPRT").Count;
        IReadOnlyList<DrawingSvgPart> parts = shape.Parts;
        foreach (DrawingSvgPart part in parts)
        {
            CbdsTable s = T("SPRT");
            int ss = s.Length;
            Str(s, part.Id);
            s.Point(part.Translation);
            s.F32(part.Rotation);
            s.F32(part.ScaleX);
            s.F32(part.ScaleY);
            s.Bool(part.Pivot.HasValue);
            s.Point(part.Pivot ?? default);
            s.F32(part.Opacity);
            s.Bool(part.IsVisible);
            s.F32(part.TrimStart);
            s.F32(part.TrimEnd);
            s.EndRecord(ss);
        }
        int firstImage = T("LIMG").Count;
        int images = 0;
        foreach ((string href, ImageSource picture) in shape.Svg.EmbeddedImages)
        {
            int resource = Resource(picture);
            CbdsTable l = T("LIMG");
            int ls = l.Length;
            Str(l, href);
            l.Index(resource);
            l.EndRecord(ls);
            images++;
        }
        CbdsTable t = T("KSVG");
        int index = t.Count, start = t.Length;
        t.Index(document);
        t.Rect(shape.Destination);
        t.U32((uint)shape.Aspect);
        t.Bool(shape.Source.HasValue);
        t.Rect(shape.Source ?? default);
        t.Bool(shape.ClipToDocument);
        t.Bool(shape.PlayDocumentAnimations);
        bool ownClock = shape.ClockTaken && !bound;
        t.Bool(ownClock);
        t.F64(ownClock ? shape.Time : 0.0);
        t.F64(shape.DocumentTimeOffset);
        t.F64(shape.DocumentTimeScale);
        t.Bool(shape.LoopDocumentAnimations);
        t.F64(shape.DocumentTimeHold ?? Double.NaN);
        t.Range(firstPart, parts.Count);
        t.Range(firstImage, images);
        t.EndRecord(start);
        return index;
    }

    private int WriteLottie(DrawingLottieShape shape)
    {
        DrawingLottie lottie = shape.Lottie;
        if (!_lottieDocuments.TryGetValue(lottie, out int document))
        {
            int json = Slot(lottie, CbdsFormat.ResourceLottie, 0, lottie.Id, 0, 0, () => System.Text.Encoding.UTF8.GetBytes(lottie.Json));
            CbdsTable d = T("LOTD");
            document = d.Count;
            int ds = d.Length;
            DrawingLottieOptions options = lottie.Options ?? new DrawingLottieOptions();
            d.Index(json);
            d.U32((uint)options.MaxRepeaterCopies);
            d.Bool(options.DrawSolidLayers);
            d.EndRecord(ds);
            _lottieDocuments[lottie] = document;
        }
        int firstImage = T("LIMG").Count;
        int images = 0;
        foreach (LottieImageAsset asset in lottie.Images)
        {
            ImageSource picture = shape.ResolveImage(asset.Id);
            if (picture == null) { continue; }
            int resource = Resource(picture);
            CbdsTable l = T("LIMG");
            int ls = l.Length;
            Str(l, asset.Id);
            l.Index(resource);
            l.EndRecord(ls);
            images++;
        }
        LottiePlayOptions o = shape.PlayOptions;
        LottieRange range = o.Range ?? LottieRange.Whole;
        CbdsTable t = T("KLOT");
        int index = t.Count, start = t.Length;
        t.Index(document);
        t.Rect(shape.Destination);
        t.U32((uint)shape.Aspect);
        t.U32((uint)o.Playback);
        t.F64(o.Speed);
        t.U32((uint)range.Kind);
        t.F64(range.Start);
        t.F64(range.End);
        Str(t, range.MarkerName);
        t.F64(o.BeginTime);
        t.F64(o.StartOffset);
        t.Bool(o.WholeFrames);
        t.Range(firstImage, images);
        t.EndRecord(start);
        return index;
    }

    private void Position(CbdsTable t, LayoutPosition p)
    {
        t.F32(p.Anchor.X);
        t.F32(p.Anchor.Y);
        t.U32((uint)p.Reference);
        t.Point(p.Offset);
        t.Point(p.FractionOffset);
    }

    private int WriteCaptionStyle(CaptionStyle s)
    {
        CheckPerCluster(s.Shaping, _session.Fonts);
        int fill = s.TextFill == null ? -1 : WriteFill(s.TextFill);
        CbdsTable t = T("CSTY");
        int index = t.Count, start = t.Length;
        Str(t, s.FamilyName);
        t.F32(s.Size);
        t.Color(s.TextColor);
        t.Index(fill);
        t.OptionalColor(s.OutlineColor);
        t.F32(s.OutlineWidth);
        t.OptionalColor(s.BackgroundColor);
        t.F32(s.PaddingX);
        t.F32(s.PaddingY);
        t.F32(s.CornerRadius);
        t.F32(s.MaxWidthFraction);
        t.U32((uint)s.Align);
        t.F32(s.LineSpacing);
        t.U32((uint)Math.Max(0, s.MaxLines));
        Position(t, s.Position);
        t.F32(s.CueSpacing);
        t.U32((uint)s.Placement);
        t.F32(s.Margin);
        t.U32((uint)s.Shaping);
        t.U32((uint)s.MissingCharacters);
        t.EndRecord(start);
        return index;
    }

    private int WriteCaptions(CaptionSource captions)
    {
        var styles = new int[captions.Track.Count];
        for (int i = 0; i < styles.Length; i++) { styles[i] = captions.Track.Cues[i].Style == null ? -1 : WriteCaptionStyle(captions.Track.Cues[i].Style); }
        int style = captions.Style == null ? -1 : WriteCaptionStyle(captions.Style);
        int firstCue = T("CCUE").Count;
        for (int i = 0; i < styles.Length; i++)
        {
            CaptionCue cue = captions.Track.Cues[i];
            CbdsTable c = T("CCUE");
            int cs = c.Length;
            c.F64(cue.StartTime);
            c.F64(cue.EndTime);
            Str(c, cue.Text);
            Str(c, cue.Identifier);
            c.Bool(cue.Position.HasValue);
            Position(c, cue.Position ?? new LayoutPosition(LayoutAnchor.TopLeft));
            c.Bool(cue.Align.HasValue);
            c.U32((uint)(cue.Align ?? TextAlign.Left));
            c.Index(styles[i]);
            Str(c, cue.Settings);
            c.EndRecord(cs);
        }
        DrawingLayout layout = captions.Layout;
        CbdsTable t = T("KCAP");
        int index = t.Count, start = t.Length;
        t.Range(firstCue, styles.Length);
        t.Index(style);
        t.Bool(layout != null);
        t.U32((uint)(layout?.CalibrationSize.Width ?? 0));
        t.U32((uint)(layout?.CalibrationSize.Height ?? 0));
        t.Rect(layout?.SafeArea ?? default);
        t.EndRecord(start);
        return index;
    }

    // ---- formations

    private void WriteFormation(FormationElements formation)
    {
        int first = T("FMEM").Count;
        int count = 0;
        for (int i = 0; i < formation.Count; i++)
        {
            FormationMember member = formation.Members[i];
            IReadOnlyList<DrawingElement> parts = formation.GetTravelling(i);
            if (member.Path == null || parts.Count == 0) { continue; }
            var ids = new List<uint>();
            foreach (DrawingElement part in parts)
            {
                if (!_written.TryGetValue(part, out uint id)) { throw Cannot("A formation's travelling element that is not in the drawing"); }
                ids.Add(id);
            }
            WriteFormationMember(member.Path, ids);
            count++;
        }
        CbdsTable t = T("FORM");
        int start = t.Length;
        t.Range(first, count);
        t.EndRecord(start);
    }

    private static int SampleCount(double seconds) => Math.Clamp((int)Math.Ceiling(Math.Max(0.0, seconds) * CbdsFormat.PathSamplesPerSecond) + 1, 64, 1024);

    private static void Pose(CbdsTable t, FormationPose p)
    {
        t.F32(p.X);
        t.F32(p.Y);
        t.F32(p.Rotation);
        t.F32(p.ScaleX);
        t.F32(p.ScaleY);
    }

    private void WriteFormationMember(IArrivalPath path, List<uint> travelling)
    {
        uint kind;
        FormationPose start = default, target = path.Target;
        EasingKind easing = EasingKind.Linear;
        float a = 0f, startAngle = 0f, turns = 0f, startScale = 1f;
        bool spins = false;
        int fall = -1;
        (int First, int Count) poses = (0, 0);
        switch (path)
        {
            case StraightArrival s:
                kind = 1;
                (start, easing) = (s.Start, s.Easing);
                break;
            case CurvedArrival c:
                kind = 2;
                (start, easing, a) = (c.Start, c.Easing, c.Bend);
                break;
            case SpiralArrival s:
                kind = 3;
                (easing, a, startAngle, turns, startScale, spins) = (s.Easing, s.StartRadius, s.StartAngle, s.Turns, s.StartScale, s.SpinsWithPath);
                break;
            case SwayingFallArrival f:
            {
                kind = 4;
                var air = new List<float>();
                if (f.AirOffset != null)
                {
                    int n = SampleCount(f.ArrivalTime - f.StartTime);
                    for (int k = 0; k < n; k++) { air.Add((float)f.AirOffset(f.StartTime + ((f.ArrivalTime - f.StartTime) * k / (n - 1)))); }
                }
                (int af, int ac) = Floats(air);
                CbdsTable w = T("FSWY");
                fall = w.Count;
                int ws = w.Length;
                foreach (double v in new[] { f.SinkSpeed, f.Sway, f.SwingPeriod, f.Bob, f.Rock, f.Spin, f.FlipRate, f.FlipPhase, f.Drift, f.Flutter, f.FlutterRate, f.Phase }) { w.F64(v); }
                w.Range(af, ac);
                w.EndRecord(ws);
                break;
            }
            default:
            {
                // An application's way in: its poses at evenly spaced times, sampled once
                kind = 5;
                int n = SampleCount(path.ArrivalTime - path.StartTime);
                var values = new List<float>(n * 5);
                for (int k = 0; k < n; k++)
                {
                    FormationPose p = path.GetPoseAt(path.StartTime + ((path.ArrivalTime - path.StartTime) * k / (n - 1)));
                    values.Add(p.X);
                    values.Add(p.Y);
                    values.Add(p.Rotation);
                    values.Add(p.ScaleX);
                    values.Add(p.ScaleY);
                }
                (int pf, _) = Floats(values);
                poses = (pf, n);
                break;
            }
        }
        (int tf, int tc) = Uints(travelling);
        CbdsTable t = T("FMEM");
        int start0 = t.Length;
        t.U32(kind);
        t.F64(path.StartTime);
        t.F64(path.ArrivalTime);
        Pose(t, start);
        Pose(t, target);
        t.U32((uint)easing);
        t.F32(a);
        t.F32(startAngle);
        t.F32(turns);
        t.F32(startScale);
        t.Bool(spins);
        t.Index(fall);
        t.Range(poses.First, poses.Count);
        t.Range(tf, tc);
        t.EndRecord(start0);
    }

    private int WritePathShape(PathShape path)
    {
        int geometry = WritePath(path.Morph != null ? path.Morph.From : path.Geometry);
        int morphTo = path.Morph == null ? -1 : WritePath(path.Morph.To);
        int stroke = path.StrokeStyle == null ? -1 : WriteStroke(path.StrokeStyle);
        int fill = path.Fill == null ? -1 : WriteFill(path.Fill);
        CbdsTable t = T("KPTH");
        int index = t.Count, start = t.Length;
        t.Index(geometry);
        t.Index(stroke);
        t.OptionalColor(path.IsStroked ? path.ColorValue : null);
        // A path filled by the simple constructor fills in its own colour, else in the inherited one
        DrawingColor? fillColor = path.FillColor.HasValue ? GraphicsInterop.ToGraphics(path.FillColor.Value)
            : path.IsFilled && path.Fill == null ? path.ColorValue ?? _inheritedColor : null;
        t.OptionalColor(fillColor);
        t.Index(fill);
        t.F32(path.TrimStart);
        t.F32(path.TrimEnd);
        t.F32(path.TrimOffset);
        t.Bool(path.Morph != null);
        t.Index(morphTo);
        t.U32((uint)(path.Morph?.SampleCount ?? 0));
        t.F32(path.Morph == null ? 0f : Rest(path, "MorphFraction", path.MorphFraction));
        t.EndRecord(start);
        return index;
    }

    // A freehand stroke crosses as a path of its points stroked with round caps and joins (its width), in the layer's
    //  colour (a one-point stroke: a filled dot)
    private int WriteFreehand(Stroke stroke)
    {
        StrokePoint[] points = stroke.GetPoints();
        PathGeometry line = points.Length == 1
            ? PathGeometry.Circle(new PointF(points[0].X, points[0].Y), stroke.Width / 2f)
            : stroke.GetOutline() ?? PathGeometry.Empty;
        int geometry = WritePath(line);
        int style = points.Length == 1 ? -1 : WriteStroke(new PathStrokeStyle(stroke.Width, PathStrokeCap.Round, PathStrokeJoin.Round));
        CbdsTable t = T("KPTH");
        int index = t.Count, start = t.Length;
        t.Index(geometry);
        t.Index(style);
        t.OptionalColor((DrawingColor?)null);
        t.OptionalColor(points.Length == 1 ? _inheritedColor : null);
        t.Index(-1);
        t.F32(0f);
        t.F32(1f);
        t.F32(0f);
        t.Bool(false);
        t.Index(-1);
        t.U32(0);
        t.F32(0f);
        t.EndRecord(start);
        return index;
    }

    private int WriteTextBlock(TextBlockShape block)
    {
        int fill = block.Fill == null ? -1 : WriteFill(block.Fill);
        int stroke = block.StrokeStyle == null ? -1 : WriteStroke(block.StrokeStyle);
        TextLayoutResult layout = block.Layout;
        // A block laid out with another registry than the session's: its fonts cross too (FONT records after the
        //  session's), and a run naming no family names the one that registry resolves it to
        FontRegistry layoutFonts = layout.Fonts;
        bool ownFonts = layoutFonts != null && !ReferenceEquals(layoutFonts, _session.Fonts) && layoutFonts.Count > 0;
        if (ownFonts)
        {
            foreach (FontRegistry.Registration registration in layoutFonts.GetRegistrations()) { ExtraFont(registration); }
        }
        var runIndexes = new List<int>();
        foreach (TextRunDescriptor run in layout.Runs)
        {
            int runFill = run.Fill == null ? -1 : WriteFill(run.Fill);
            CbdsTable r = T("TRUN");
            runIndexes.Add(r.Count);
            int rs = r.Length;
            Str(r, run.Text);
            Str(r, ownFonts ? layoutFonts.ResolveFamilyName(run.FamilyName) : run.FamilyName);
            r.F32(run.Size);
            r.OptionalColor(run.Color);
            r.F32(run.Tracking);
            r.Index(runFill);
            r.EndRecord(rs);
        }
        TextLayoutOptions o = layout.Options;
        CheckPerCluster(o.Shaping, ownFonts ? layoutFonts : _session.Fonts);
        CbdsTable l = T("TLOP");
        int options = l.Count, ls = l.Length;
        l.F32(o.MaxWidth ?? Single.NaN);
        l.F32(o.MaxHeight ?? Single.NaN);
        l.U32((uint)Math.Max(0, o.MaxLines));
        l.U32((uint)o.Align);
        l.U32((uint)o.VerticalAlign);
        l.F32(o.LineSpacing);
        l.F32(o.LineHeight);
        l.U32((uint)o.Trimming);
        Str(l, o.Ellipsis ?? String.Empty);
        l.Bool(o.Kerning);
        l.U32((uint)o.MissingCharacters);
        l.U32((uint)o.Shaping);
        l.EndRecord(ls);

        CbdsTable t = T("KTBK");
        int index = t.Count, start = t.Length;
        t.Range(runIndexes.Count == 0 ? 0 : runIndexes[0], runIndexes.Count);
        t.Index(options);
        t.Point(new PointF(block.X, block.Y));
        t.OptionalColor(block.ColorValue);
        t.Index(fill);
        t.Index(stroke);
        t.OptionalColor(block.IsStroked ? block.FillColor : null);
        t.I32(block.RequestedFirst);
        t.I32(block.RequestedCount);
        t.U32((uint)block.RevealUnit);
        t.F32(block.HasReveal ? block.RevealCount : Single.PositiveInfinity);
        t.F32(block.RevealSoftness);
        t.U32((uint)block.StrokePlacement);
        t.U32(block.MergeOverlaps ? 1u : 0u);
        t.EndRecord(start);
        return index;
    }

    // ---- shared records

    private int WritePath(PathGeometry geometry)
    {
        var verbs = new List<uint>();
        var coords = new List<float>();
        foreach (PathContour contour in geometry.Contours)
        {
            verbs.Add(0);
            coords.Add(contour.StartPoint.X);
            coords.Add(contour.StartPoint.Y);
            foreach (PathSegment segment in contour.GetSegments())
            {
                switch (segment.Kind)
                {
                    case PathSegmentKind.Line:
                        verbs.Add(1);
                        break;
                    case PathSegmentKind.Quadratic:
                        verbs.Add(2);
                        coords.Add(segment.Control1.X);
                        coords.Add(segment.Control1.Y);
                        break;
                    default:
                        verbs.Add(3);
                        coords.Add(segment.Control1.X);
                        coords.Add(segment.Control1.Y);
                        coords.Add(segment.Control2.X);
                        coords.Add(segment.Control2.Y);
                        break;
                }
                coords.Add(segment.End.X);
                coords.Add(segment.End.Y);
            }
            if (contour.IsClosed) { verbs.Add(4); }
        }
        (int vf, int vc) = Uints(verbs);
        (int cf, int cc) = Floats(coords);
        CbdsTable t = T("PATH");
        int index = t.Count, start = t.Length;
        t.U32((uint)geometry.FillRule);
        t.Range(vf, vc);
        t.Range(cf, cc);
        t.EndRecord(start);
        return index;
    }

    private int WriteStroke(PathStrokeStyle style)
    {
        float[] dashes = style.GetDashPattern();
        (int df, int dc) = Floats(dashes);
        CbdsTable t = T("STRK");
        int index = t.Count, start = t.Length;
        t.F32(style.Width);
        t.U32((uint)style.Cap);
        t.U32((uint)style.Join);
        t.F32(style.MiterLimit);
        t.Range(df, dc);
        t.F32(style.DashOffset);
        t.U32((uint)style.WidthMode);
        t.U32(0);
        t.EndRecord(start);
        return index;
    }

    private int WriteFill(ShapeFill fill)
    {
        var gradient = fill as GradientFill ?? throw Cannot($"A fill of type {fill.GetType().Name}");
        int firstStop = T("STOP").Count;
        foreach (ColorStop stop in gradient.GetStops())
        {
            CbdsTable s = T("STOP");
            int ss = s.Length;
            s.F32(stop.Position);
            s.Color(stop.Color);
            s.EndRecord(ss);
        }
        CbdsTable t = T("FILL");
        int index = t.Count, start = t.Length;
        switch (gradient)
        {
            case LinearGradientFill linear:
                t.U32(1);
                t.Point(linear.Start);
                t.Point(linear.End);
                break;
            case RadialGradientFill radial:
                t.U32(2);
                t.Point(radial.Center);
                t.Point(new PointF(radial.Radius, 0f));
                break;
            default:
                throw Cannot($"A gradient of type {gradient.GetType().Name}");
        }
        t.U32((uint)gradient.Spread);
        t.U32((uint)gradient.Interpolation);
        t.Range(firstStop, gradient.StopCount);
        t.EndRecord(start);
        return index;
    }

    private int WriteEffects(DrawingEffects e)
    {
        CbdsTable t = T("EFCT");
        int index = t.Count, start = t.Length;
        t.F32(e.BlurRadius);
        t.Color(e.ShadowColor);
        t.Point(e.ShadowOffset);
        t.U32((uint)e.ShadowDirection);
        t.F32(e.ShadowBlurRadius);
        t.Color(e.GlowColor);
        t.F32(e.GlowRadius);
        t.F32(e.GlowStrength);
        t.EndRecord(start);
        return index;
    }

    private int WriteMask(DrawingMask mask)
    {
        int path = mask.Geometry == null ? -1 : WritePath(mask.Geometry);
        if (mask.Layer != null && !ContainsLayer(_session.Layers, mask.Layer) && !_externalMattes.Contains(mask.Layer)) { _externalMattes.Add(mask.Layer); }
        float[] values = mask.PlaneValues ?? Array.Empty<float>();
        (int vf, int vc) = Floats(values);
        CbdsTable t = T("MASK");
        int index = t.Count, start = t.Length;
        t.U32((uint)mask.Kind);
        t.Index(path);
        Str(t, mask.Layer?.Name);
        t.Bool(mask.IsInverted);
        t.Bool(mask.IsAntialiased);
        t.Rect(mask.Destination);
        t.U32((uint)mask.PlaneWidth);
        t.U32((uint)mask.PlaneHeight);
        t.Range(vf, vc);
        t.EndRecord(start);
        return index;
    }

    private static bool ContainsLayer(IReadOnlyList<DrawingLayer> layers, DrawingLayer layer)
    {
        foreach (DrawingLayer l in layers) { if (ReferenceEquals(l, layer)) { return true; } }
        return false;
    }

    private int WriteParticleSystem(DrawingParticleSystem system)
    {
        int first = T("PEMT").Count;
        foreach (DrawingParticleEmitter e in system.Emitters)
        {
            CbdsTable p = T("PEMT");
            int ps = p.Length;
            p.F32(e.X);
            p.F32(e.Y);
            p.F32(e.SpawnRadius);
            p.F32(e.Rate);
            p.U32((uint)Math.Max(0, e.Burst));
            p.F64(e.StartTime);
            p.F64(e.EndTime);
            p.F64(e.Lifetime);
            p.F64(e.LifetimeVariation);
            p.F32(e.Direction);
            p.F32(e.Spread);
            p.F32(e.Speed);
            p.F32(e.SpeedVariation);
            p.F32(e.GravityX);
            p.F32(e.GravityY);
            p.F32(e.DriftX);
            p.F32(e.DriftY);
            p.F32(e.StartSize);
            p.F32(e.EndSize);
            p.F32(e.SizeVariation);
            p.F32(e.StartOpacity);
            p.F32(e.EndOpacity);
            p.Color(e.StartColor);
            p.Color(e.EndColor);
            p.EndRecord(ps);
        }
        CbdsTable t = T("PSYS");
        int index = t.Count, start = t.Length;
        t.I64(system.Seed);
        t.Range(first, system.Emitters.Count);
        t.EndRecord(start);
        return index;
    }

    private int WriteCamera(DrawingCamera camera)
    {
        CbdsTable t = T("CAMR");
        int index = t.Count, start = t.Length;
        t.Point(new PointF(Rest(camera, "PanX", camera.Pan.X), Rest(camera, "PanY", camera.Pan.Y)));
        t.F32(Rest(camera, "Zoom", camera.Zoom));
        t.F32(Rest(camera, "Rotation", camera.Rotation));
        t.Bool(camera.Pivot.HasValue);
        t.Point(camera.Pivot ?? default);
        t.EndRecord(start);
        return index;
    }

    private int WriteTransition(LayerTransitionSetting setting)
    {
        int track = setting.FractionTrack == null ? -1 : Track(setting.FractionTrack);
        DrawingTransition tr = setting.Transition;
        CbdsTable t = T("TRAN");
        int index = t.Count, start = t.Length;
        Str(t, setting.OutgoingLayer);
        Str(t, setting.IncomingLayer);
        t.U32((uint)tr.Kind);
        t.U32((uint)tr.Direction);
        t.F32(tr.Softness);
        t.Color(tr.Color);
        t.F32(setting.Fraction);
        t.Index(track);
        t.F32(tr.AngleDegrees);
        t.Point(tr.Center);
        t.U32((uint)tr.Profile);
        t.EndRecord(start);
        return index;
    }

    private int WriteDebugOverlay(DebugOverlay overlay, out int timeline)
    {
        timeline = overlay.Timeline == null ? -1 : WriteTimeline(overlay.Timeline);
        CbdsTable t = T("DBGO");
        int index = t.Count, start = t.Length;
        Str(t, overlay.FamilyName);
        t.U32((uint)overlay.Corner);
        t.Bool(overlay.ShowTimecode);
        t.Bool(overlay.ShowFrameNumber);
        t.Bool(overlay.ShowCues);
        t.F32(overlay.TextSize);
        t.Color(overlay.TextColor);
        t.Color(overlay.PlateColor);
        t.EndRecord(start);
        return index;
    }

    private int WriteTimeline(AnimationTimeline timeline)
    {
        int first = T("CUES").Count;
        foreach (TimelineCue cue in timeline.Cues)
        {
            int curve = cue.HasCustomCurve ? WriteCurve(cue.Curve) : -1;
            CbdsTable c = T("CUES");
            int cs = c.Length;
            Str(c, cue.Name);
            c.F64(cue.StartTime);
            c.F64(cue.EndTime);
            WriteEasing(c, cue.HasCustomCurve ? 4u : 0u, cue.Easing, curve);
            c.EndRecord(cs);
        }
        CbdsTable t = T("TIML");
        int index = t.Count, start = t.Length;
        t.F64(timeline.Duration);
        t.F64(timeline.FramesPerSecond);
        t.Range(first, timeline.Cues.Count);
        t.EndRecord(start);
        return index;
    }

    // easing: type (0 named kind, 1 hold, 2 cubic Bezier, 3 steps, 4 sampled curve), kind, 4 Bezier parameters,
    //  steps, step position, curve index
    private static void WriteEasing(CbdsTable t, uint type, EasingKind kind, int curve)
    {
        t.U32(type);
        t.U32((uint)kind);
        t.F32(0f);
        t.F32(0f);
        t.F32(0f);
        t.F32(0f);
        t.I32(0);
        t.U32(0);
        t.Index(curve);
    }

    private int WriteCurve(Func<double, double> function)
    {
        var samples = new float[CbdsFormat.CurveSamples];
        for (int i = 0; i < samples.Length; i++) { samples[i] = (float)function(i / (double)(samples.Length - 1)); }
        (int first, int count) = Floats(samples);
        CbdsTable t = T("CURV");
        int index = t.Count, start = t.Length;
        t.Range(first, count);
        t.EndRecord(start);
        return index;
    }

    // ---- tracks and bindings

    private int Track(object track)
    {
        if (_tracks.TryGetValue(track, out int existing)) { return existing; }
        int index = track switch
        {
            KeyframeTrack<bool> b => WriteTrack(b, 0, v => (v ? 1f : 0f, 0f, 0f, 0f)),
            KeyframeTrack<float> f => WriteTrack(f, 1, v => (v, 0f, 0f, 0f)),
            KeyframeTrack<PointF> p => WriteTrack(p, 2, v => (v.X, v.Y, 0f, 0f)),
            KeyframeTrack<Color> c => WriteTrack(c, 3, v =>
            {
                CodeBrix.Imaging.PixelFormats.Rgba32 x = v.ToRgba32();
                return (x.R, x.G, x.B, x.A);
            }),
            _ => throw Cannot($"A keyframe track of type {track.GetType().Name}"),
        };
        _tracks[track] = index;
        return index;
    }

    private int WriteTrack<TValue>(KeyframeTrack<TValue> track, uint kind, Func<TValue, (float, float, float, float)> value)
    {
        Keyframe<TValue>[] keys = track.GetKeyframes();
        var curves = new int[keys.Length];
        for (int i = 0; i < keys.Length; i++) { curves[i] = keys[i].HasCustomCurve ? WriteCurve(keys[i].Curve) : -1; }
        int first = T("KEYF").Count;
        for (int i = 0; i < keys.Length; i++)
        {
            Keyframe<TValue> key = keys[i];
            CbdsTable k = T("KEYF");
            int ks = k.Length;
            k.F64(key.Time);
            (float a, float b, float c, float d) = value(key.Value);
            k.F32(a);
            k.F32(b);
            k.F32(c);
            k.F32(d);
            WriteEasing(k, key.IsHold ? 1u : key.HasCustomCurve ? 4u : 0u, key.Easing, curves[i]);
            k.EndRecord(ks);
        }
        CbdsTable t = T("TRCK");
        int index = t.Count, start = t.Length;
        t.U32(kind);
        t.U32((uint)track.LoopMode);
        t.Range(first, keys.Length);
        t.EndRecord(start);
        return index;
    }

    private void WriteBindings()
    {
        foreach (AnimationBinding binding in _session.Animations.GetBindings())
        {
            switch (binding.Description)
            {
                case null when binding.Track != null && binding.Property.HasValue:
                    WriteTrackBinding(binding);
                    break;
                case PathTravelDescription travel:
                    WriteTravelBinding(binding, travel);
                    break;
                case PathTrain train:
                    WriteTrainBinding(train);
                    break;
                case SvgPartDescription part:
                    BindRecord(4, Target(part.Shape), binding.Property.Value, Track(binding.Track), BindingMode.Replace, -1, -1, (0, 0), part.PartId);
                    break;
                case SvgClockDescription:
                    // The SVG element's record says its clock is the drawing's (KSVG)
                    break;
                case FormationElements formation:
                    WriteFormation(formation);
                    break;
                default:
                    throw Cannot($"A binding driving {binding.Target?.GetType().Name ?? "a callback"}");
            }
        }
    }

    private (uint Kind, uint Id, string Layer) Target(object target)
    {
        switch (target)
        {
            case DrawingElement element:
                if (!_written.TryGetValue(element, out uint id)) { throw Cannot("A binding of an element that is not in the drawing"); }
                return (0, id, null);
            case DrawingLayer layer:
                return (1, 0, layer.Name);
            case DrawingCamera:
                return (2, 0, null);
            default:
                throw Cannot($"A binding of a {target?.GetType().Name}");
        }
    }

    private void BindRecord(uint kind, (uint Kind, uint Id, string Layer) target, AnimatedProperty property, int track, BindingMode mode,
        int path, int options, (int First, int Count) elements, string part = null)
    {
        CbdsTable t = T("BIND");
        int start = t.Length;
        t.U32(kind);
        t.U32(target.Kind);
        t.U32(target.Id);
        Str(t, target.Layer);
        t.U32((uint)property);
        t.Index(track);
        t.U32((uint)mode);
        t.Index(path);
        t.Index(options);
        t.Range(elements.First, elements.Count);
        Str(t, part);
        t.EndRecord(start);
    }

    private void WriteTrackBinding(AnimationBinding binding)
    {
        if (binding.Target is DrawingCamera && binding.Property == AnimatedProperty.Scale && binding.Track is KeyframeTrack<PointF>)
        {
            throw Cannot("A point track on the camera's scale");
        }
        BindRecord(0, Target(binding.Target), binding.Property.Value, Track(binding.Track), binding.Mode, -1, -1, (0, 0));
    }

    private void WriteTravelBinding(AnimationBinding binding, PathTravelDescription travel)
    {
        int path = WritePath(travel.Path);
        PathTravelOptions o = travel.Options;
        CbdsTable p = T("PTRV");
        int options = p.Count, ps = p.Length;
        p.Bool(o.OrientToPath);
        p.F32(o.RotationOffset);
        p.Bool(o.ExtendBeyondEnds);
        p.F32(o.RollRadius);
        p.F32(o.UprightAtProgress);
        p.EndRecord(ps);
        BindRecord(1, Target(binding.Target), AnimatedProperty.Position, Track(binding.Track), BindingMode.Replace, path, options, (0, 0));
    }

    private void WriteTrainBinding(PathTrain train)
    {
        var ids = new List<uint>();
        foreach (PathTrainCar car in train.Cars)
        {
            if (!_written.TryGetValue(car.Element, out uint id)) { throw Cannot("A train car that is not in the drawing"); }
            ids.Add(id);
        }
        int path = WritePath(train.Path);
        PathTrainOptions o = train.Options;
        int spacing = o.SpacingScale == null ? -1 : Track(o.SpacingScale);
        int scale = o.ScaleAlongPath == null ? -1 : Track(o.ScaleAlongPath);
        int opacity = o.OpacityAlongPath == null ? -1 : Track(o.OpacityAlongPath);
        CbdsTable p = T("PTRN");
        int options = p.Count, ps = p.Length;
        p.F32(o.Spacing);
        p.Index(spacing);
        p.F64(o.Stagger);
        p.U32((uint)o.Order);
        p.Bool(o.OrientToPath);
        p.F32(o.RotationOffset);
        p.Bool(o.ExtendBeyondEnds);
        p.F32(o.RollRadius);
        p.Bool(o.RollOnBaseline);
        p.F32(o.UprightAtProgress);
        p.Index(scale);
        p.Index(opacity);
        p.Bool(o.AnchorAtCenter);
        p.Bool(o.SettleInPlace);
        p.EndRecord(ps);
        BindRecord(3, (0, 0, null), AnimatedProperty.Position, Track(train.Progress), BindingMode.Replace, path, options, Uints(ids));
    }

    // ---- resources and fonts

    private int Resource(ImageSource image)
    {
        if (image == null) { throw Cannot("A picture that is null"); }
        if (image.IsDisposed) { throw Cannot("A disposed picture (ImageSource)"); }
        if (image.Live != null)
        {
            // A live picture is named by its handle; its pixels cross separately, by writes (embedded: as they are now)
            LivePicture live = image.Live;
            return Slot(live, CbdsFormat.ResourceLive, 0, live.Id, live.Width, live.Height, live.ToRgba);
        }
        return Slot(image, CbdsFormat.ResourcePicture, 0, image.Id, image.Width, image.Height, () => image.Pixels);
    }

    // A stroke colour source crosses as a picture (its pixels as straight sRGB-encoded bytes)
    private int ColorSourceResource(StrokeColorSource source)
        => Slot(source, CbdsFormat.ResourcePicture, 0, source.Id, source.Width, source.Height, source.ToRgbaBytes);

    // A water height picture crosses as a picture whose red channel is the height (grey, opaque); water from a LIVE
    //  picture names the live picture itself (its red channel is the height), so the native water follows its writes
    private int HeightPictureResource(WaterSource source)
        => source.Live != null
            ? Slot(source.Live, CbdsFormat.ResourceLive, 0, source.Live.Id, source.Live.Width, source.Live.Height, source.Live.ToRgba)
            : Slot(source, CbdsFormat.ResourcePicture, 0, source.Id, source.PictureWidth, source.PictureHeight, () =>
        {
            byte[] red = source.RedChannel;
            var rgba = new byte[red.Length * 4];
            for (int i = 0; i < red.Length; i++)
            {
                rgba[i * 4] = red[i];
                rgba[(i * 4) + 1] = red[i];
                rgba[(i * 4) + 2] = red[i];
                rgba[(i * 4) + 3] = 255;
            }
            return rgba;
        });

    // A stroke set crosses as its records (64 bytes each), then its own weights (one byte each) when it has them
    private int StrokesResource(BrushStrokeSet set)
        => Slot(set, CbdsFormat.ResourceStrokes, set.HasOwnWeights ? 1u : 0u, set.Id, set.Count, 1, () =>
        {
            BrushStrokeRecord[] records = set.RecordArray;
            var bytes = new byte[(records.Length * CbdsFormat.StrokeRecordSize) + (set.HasOwnWeights ? records.Length : 0)];
            Span<byte> span = bytes;
            for (int i = 0; i < records.Length; i++)
            {
                BrushStrokeRecord r = records[i];
                Span<byte> b = span.Slice(i * CbdsFormat.StrokeRecordSize, CbdsFormat.StrokeRecordSize);
                BinaryPrimitives.WriteSingleLittleEndian(b, r.Center.X);
                BinaryPrimitives.WriteSingleLittleEndian(b.Slice(4), r.Center.Y);
                BinaryPrimitives.WriteSingleLittleEndian(b.Slice(8), r.Length);
                BinaryPrimitives.WriteSingleLittleEndian(b.Slice(12), r.Width);
                BinaryPrimitives.WriteSingleLittleEndian(b.Slice(16), r.Angle);
                BinaryPrimitives.WriteSingleLittleEndian(b.Slice(20), r.Bend);
                BinaryPrimitives.WriteSingleLittleEndian(b.Slice(24), r.Profile);
                CodeBrix.Imaging.PixelFormats.Rgba32 c = r.Color.ToRgba32();
                b[28] = c.R;
                b[29] = c.G;
                b[30] = c.B;
                b[31] = c.A;
                BinaryPrimitives.WriteSingleLittleEndian(b.Slice(32), r.Load);
                BinaryPrimitives.WriteUInt16LittleEndian(b.Slice(36), r.Tip);
                BinaryPrimitives.WriteUInt16LittleEndian(b.Slice(38), r.FirstAnchor);
                BinaryPrimitives.WriteUInt16LittleEndian(b.Slice(40), r.SecondAnchor);
                BinaryPrimitives.WriteSingleLittleEndian(b.Slice(44), r.AnchorBlend);
                BinaryPrimitives.WriteSingleLittleEndian(b.Slice(48), r.StartTime);
                BinaryPrimitives.WriteSingleLittleEndian(b.Slice(52), r.EndTime);
                BinaryPrimitives.WriteUInt32LittleEndian(b.Slice(56), r.Seed);
            }
            if (set.HasOwnWeights)
            {
                for (int i = 0; i < records.Length; i++) { bytes[(records.Length * CbdsFormat.StrokeRecordSize) + i] = set.OwnWeightBits(i); }
            }
            return bytes;
        });

    // Brush tips cross as every mip level's texels, as this side made them
    private int TipsResource(BrushTips tips)
        => Slot(tips, CbdsFormat.ResourceTips, (uint)tips.Count, tips.Id, tips.Size.Width, tips.Size.Height, () =>
        {
            var bytes = new List<byte>();
            for (int level = 0; level < tips.MipLevels; level++) { bytes.AddRange(tips.LevelBytes(level)); }
            return bytes.ToArray();
        });

    // An RSRC record: its contents embedded in BLOB (self-contained blobs) or named by handle (they cross separately,
    //  once, by the handle; the caller of Write gets the objects in RSRC order)
    private int Slot(object key, uint kind, uint flags, long id, int width, int height, Func<byte[]> contents)
    {
        if (_resources.TryGetValue(key, out int existing)) { return existing; }
        // Pictures come from three types (ImageSource, StrokeColorSource, WaterSource) that each number their own
        //  objects, so their ids could meet in one handle: a picture's handle is a number unique to its object instead
        if (kind == CbdsFormat.ResourcePicture) { id = PictureHandle(key); }
        (int first, int count) = (0, 0);
        if (_embed)
        {
            byte[] bytes = contents();
            CbdsTable blob = T("BLOB");
            first = blob.Length;
            blob.Raw(bytes);
            count = bytes.Length;
        }
        CbdsTable t = T("RSRC");
        int index = t.Count, start = t.Length;
        t.U32(kind);
        t.U32(flags);
        t.U64(_embed ? 0UL : (ulong)id);
        t.U32((uint)width);
        t.U32((uint)height);
        t.Range(first, count);
        t.EndRecord(start);
        _resources[key] = index;
        _resourceList.Add(key);
        _slots.Add(new CbdsResourceSlot(key, kind, flags, id, width, height, contents));
        return index;
    }

    private static readonly System.Runtime.CompilerServices.ConditionalWeakTable<object, object> s_pictureHandles =
        new System.Runtime.CompilerServices.ConditionalWeakTable<object, object>();
    private static long s_lastPictureHandle;

    // The handle a picture resource crosses by: one number per picture object for the process's lifetime
    private static long PictureHandle(object key)
        => (long)s_pictureHandles.GetValue(key, _ => System.Threading.Interlocked.Increment(ref s_lastPictureHandle));

    // The session's registered fonts by name (the font files cross separately, as process-wide native fonts; a
    //  reader checks that every family named here is registered with it)
    private void WriteFonts()
    {
        var all = new List<FontRegistry.Registration>(_session.Fonts.GetRegistrations());
        all.AddRange(_extraFonts);
        foreach (FontRegistry.Registration r in all)
        {
            var variations = new List<uint>();
            foreach (CodeBrix.Imaging.Fonts.FontVariation v in r.Variations)
            {
                string tag = v.Tag.ToString();
                variations.Add(tag.Length == 4 ? CbdsFormat.TagValue(tag) : 0u);
                variations.Add(BitConverter.SingleToUInt32Bits(v.Value));
            }
            (int vf, int vc) = Uints(variations);
            CbdsTable t = T("FONT");
            int start = t.Length;
            Str(t, r.Name);
            Str(t, r.DeclaredFamily);
            t.Index(-1);
            t.Range(vf, vc / 2);
            t.EndRecord(start);
        }
    }

    // A font file another registry holds (an SVG document's): a FONT record after the session's, once per file and name
    private int ExtraFont(FontRegistry.Registration r)
    {
        FontRegistry.Registration[] session = _session.Fonts.GetRegistrations();
        for (int i = 0; i < session.Length; i++)
        {
            if (ReferenceEquals(session[i].Data, r.Data) && session[i].Name == r.Name) { return i; }
        }
        for (int i = 0; i < _extraFonts.Count; i++)
        {
            if (ReferenceEquals(_extraFonts[i].Data, r.Data) && _extraFonts[i].Name == r.Name) { return session.Length + i; }
        }
        _extraFonts.Add(r);
        return session.Length + _extraFonts.Count - 1;
    }

    // ---- the container

    private byte[] Assemble()
    {
        int position = CbdsFormat.HeaderSize + (CbdsFormat.Tags.Length * CbdsFormat.TableEntrySize);
        var offsets = new int[_tables.Length];
        for (int i = 0; i < _tables.Length; i++)
        {
            position = CbdsFormat.Align(position);
            offsets[i] = position;
            position += _tables[i].Length;
        }
        int total = CbdsFormat.Align(position);
        var blob = new byte[total];
        Span<byte> span = blob;
        CbdsFormat.Magic.CopyTo(span);
        BinaryPrimitives.WriteUInt16LittleEndian(span.Slice(4), CbdsFormat.MajorVersion);
        BinaryPrimitives.WriteUInt16LittleEndian(span.Slice(6), CbdsFormat.MinorVersion);
        BinaryPrimitives.WriteUInt32LittleEndian(span.Slice(8), (uint)_tables.Length);
        BinaryPrimitives.WriteUInt32LittleEndian(span.Slice(16), (uint)total);
        for (int i = 0; i < _tables.Length; i++)
        {
            Span<byte> entry = span.Slice(CbdsFormat.HeaderSize + (i * CbdsFormat.TableEntrySize));
            BinaryPrimitives.WriteUInt32LittleEndian(entry, CbdsFormat.TagValue(_tables[i].Tag));
            BinaryPrimitives.WriteUInt32LittleEndian(entry.Slice(4), (uint)_tables[i].RecordSize);
            BinaryPrimitives.WriteUInt32LittleEndian(entry.Slice(8), (uint)_tables[i].Count);
            BinaryPrimitives.WriteUInt32LittleEndian(entry.Slice(16), (uint)offsets[i]);
            BinaryPrimitives.WriteUInt32LittleEndian(entry.Slice(20), (uint)_tables[i].Length);
            _tables[i].Bytes.CopyTo(span.Slice(offsets[i]));
        }
        return blob;
    }
}
