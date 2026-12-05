using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Captions;
using CodeBrix.WebGpu.VR.Animation.Effects;
using CodeBrix.WebGpu.VR.Animation.Fills;
using CodeBrix.WebGpu.VR.Animation.Formations;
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

namespace CodeBrix.WebGpu.VR.Animation.Tests.Cbds;

// The representative drawings of the CBDS fixtures (tests/assets/cbds). THIS FILE IS WRITTEN AGAINST THE SHAPE OF THE
// SOURCE LIBRARY'S API ONLY: the CPU reference renderer (a console project outside the repository) compiles a copy
// of it against CodeBrix.Imaging.Drawing.NoSkia with nothing changed but the namespaces - the proof that drawing code
// ports by fixing namespaces. Each method builds a whole drawing on a new session; the caller registers the fonts.
internal static class CbdsDrawings
{
    /// <summary>The drawings, by fixture name.</summary>
    public static readonly string[] Names =
    {
        "basic-shapes", "tracks-camera-timeline", "pictures-effects-transition", "text-trains-staggers", "noise-brushstrokes",
        "looks-water-safe-areas", "svg-lottie-captions", "formations", "iris-morphs-pieces", "angled-wipe", "per-cluster-text",
        "background-clear", "svg-node-tree", "water-picture",
    };

    /// <summary>
    /// The repository's tests/assets folder (fonts, documents): found from this file's place by default; a copy of this
    /// file compiled elsewhere sets it.
    /// </summary>
    public static string AssetsFolder { get; set; } = DefaultAssetsFolder();

    /// <summary>Builds a drawing by name.</summary>
    /// <param name="name">The fixture name.</param>
    /// <param name="fonts">The fonts (Roboto registered first).</param>
    /// <returns>The session.</returns>
    public static DrawingSession Build(string name, FontRegistry fonts) => name switch
    {
        "basic-shapes" => BasicShapes(fonts),
        "tracks-camera-timeline" => TracksCameraTimeline(fonts),
        "pictures-effects-transition" => PicturesEffectsTransition(fonts),
        "text-trains-staggers" => TextTrainsStaggers(fonts),
        "noise-brushstrokes" => NoiseBrushStrokes(fonts),
        "looks-water-safe-areas" => LooksWaterSafeAreas(fonts),
        "svg-lottie-captions" => SvgLottieCaptions(fonts),
        "formations" => Formations(fonts),
        "iris-morphs-pieces" => IrisMorphsPieces(fonts),
        "angled-wipe" => AngledWipe(fonts),
        "per-cluster-text" => PerClusterText(fonts),
        "background-clear" => BackgroundClear(fonts),
        "svg-node-tree" => SvgNodeTree(fonts),
        "water-picture" => WaterPicture(fonts),
        _ => throw new ArgumentException("No drawing named " + name, nameof(name)),
    };

    /// <summary>The times each drawing is rendered at for the proofs, seconds.</summary>
    /// <param name="name">The fixture name.</param>
    /// <returns>The times.</returns>
    public static double[] ProofTimes(string name) => name switch
    {
        "basic-shapes" => new[] { 0.0 },
        "tracks-camera-timeline" => new[] { 0.0, 1.0, 2.0, 3.0 },
        "pictures-effects-transition" => new[] { 0.5, 1.5, 2.5 },
        "noise-brushstrokes" => new[] { 0.3, 1.2, 3.0 },
        "looks-water-safe-areas" => new[] { 0.5, 1.5, 2.5 },
        "svg-lottie-captions" => new[] { 0.5, 1.2, 2.6 },
        "formations" => new[] { 0.6, 1.4, 3.5 },
        "iris-morphs-pieces" => new[] { 0.6, 1.0, 2.4 },
        "angled-wipe" => new[] { 0.5, 1.5, 2.5 },
        "per-cluster-text" => new[] { 0.5 },
        "background-clear" => new[] { 0.0 },
        "svg-node-tree" => new[] { 0.0 },
        "water-picture" => new[] { 0.0 },
        _ => new[] { 0.2, 1.0, 2.5 },
    };

    // Layers, transforms, the basic shapes, fills, strokes, paths, text, a freehand stroke.
    // The background as the source library composes it: a picture stretched over the drawing rectangle, over the
    //  background fill, under the layers; and the surface clear colour (a translucent green) where the drawing rectangle
    //  leaves margins in a wider output. (An opaque camera-style frame: CreateForImage declares BGRA frames opaque. The
    //  native proof also draws a translucent picture over the fill.)
    private static DrawingSession BackgroundClear(FontRegistry fonts)
    {
        const int W = 16, H = 12;
        var bgra = new byte[W * H * 4];
        for (int y = 0; y < H; y++)
        {
            for (int x = 0; x < W; x++)
            {
                int o = (y * W + x) * 4;
                bgra[o] = (byte)(40 + (y * 200 / (H - 1)));
                bgra[o + 1] = (byte)(220 - (x * 180 / (W - 1)));
                bgra[o + 2] = (byte)(60 + (x * 190 / (W - 1)));
                bgra[o + 3] = 255;
            }
        }
        var options = new DrawingSessionOptions
        {
            Fonts = fonts,
            LayerOpacity = 255,
            BackgroundFillColor = Color.FromRgb(40, 50, 80),
            SurfaceClearColor = Color.FromRgba(0, 160, 90, 160),
        };
        DrawingSession session = DrawingSession.CreateForImage(bgra, W, H, new Size(400, 300), options);
        DrawingLayer marks = session.AddLayer("marks", Color.White);
        session.ActiveLayer = marks;
        session.DrawCircle(200, 150, 60, 10, Color.FromRgb(255, 240, 120));
        session.DrawText("BACKGROUND", 60, 270, 36, Color.White);
        return session;
    }

    // A drawing made FROM an SVG document's node tree (the scene facade): the document drawn, then over it the hit box of
    //  every visible renderable node (document bounds mapped through the fit; anchors in orange with their link and
    //  tooltip written beside them, use instances in cyan, shapes in white) and a marker where a hit test at a fixed
    //  point lands - what an application builds for link regions and tooltips over a drawn picture.
    private static DrawingSession SvgNodeTree(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(28, 30, 36), LayerOpacity = 255 });
        var svg = new DrawingSvg();
        svg.FromSvg(
@"<svg xmlns=""http://www.w3.org/2000/svg"" xmlns:xlink=""http://www.w3.org/1999/xlink"" width=""300"" height=""200"" viewBox=""0 0 300 200"">
  <defs><g id=""pair""><rect width=""18"" height=""18"" fill=""#7fd""/><rect x=""22"" width=""18"" height=""18"" fill=""#4ab""/></g></defs>
  <a id=""link"" xlink:href=""textedit://file.tex:12"" xlink:title=""Go to source"" target=""_blank"">
    <path id=""tri"" d=""M10 10 L60 10 L60 40 Z"" fill=""green""/>
    <rect id=""box"" x=""100"" y=""60"" width=""80"" height=""30"" fill=""orange"" transform=""rotate(30 140 75)""/>
  </a>
  <use id=""twice"" xlink:href=""#pair"" x=""200"" y=""140""/>
  <circle id=""dot"" cx=""60"" cy=""150"" r=""25"" fill=""#c4f"" stroke=""white"" stroke-width=""4""/>
</svg>");
        var place = new RectangleF(40, 60, 750, 500);
        DrawingLayer picture = session.AddLayer("svg", Color.White);
        session.ActiveLayer = picture;
        session.DrawSvg(svg, place);
        DrawingRect bounds = svg.Bounds;
        float scale = place.Width / bounds.Width;
        DrawingLayer boxes = session.AddLayer("boxes", Color.White);
        session.ActiveLayer = boxes;
        foreach (DrawingSvgNode node in svg.Scene.Traverse())
        {
            if (!node.IsVisible || !node.IsRenderable || node.Kind == DrawingSvgNodeKind.Fragment) { continue; }
            DrawingRect b = node.DocumentBounds;
            if (b.Width <= 0 || b.Height <= 0) { continue; }
            Color color = node.Kind == DrawingSvgNodeKind.Anchor ? Color.FromRgb(255, 150, 40) : node.Kind == DrawingSvgNodeKind.Use ? Color.FromRgb(60, 220, 255) : Color.White;
            float x = place.X + (b.Left * scale), y = place.Y + (b.Top * scale);
            session.DrawRectangle(x, y, b.Width * scale, b.Height * scale, node.Kind == DrawingSvgNodeKind.Anchor ? 6 : 3, color);
            if (node.Kind == DrawingSvgNodeKind.Anchor)
            {
                session.DrawText(node.Href, 820, 100, 26, color);
                session.DrawText("title \"" + node.Title + "\", target " + node.Target, 820, 135, 22, color);
            }
            else if (node.Id != null && node.Kind != DrawingSvgNodeKind.Group)
            {
                session.DrawText(node.Kind + " " + node.Id, x + 4, y - 8, 20, color);
            }
        }
        DrawingSvgNode hit = svg.Scene.HitTestTopmost(new DrawingPoint(55f, 20f));
        session.DrawText("hit at (55, 20): " + (hit == null ? "nothing" : hit.Id), 820, 200, 26, Color.FromRgb(120, 255, 160));
        DrawingSvgNode miss = svg.Scene.HitTestTopmost(new DrawingPoint(15f, 35f));
        session.DrawText("hit at (15, 35): " + (miss == null ? "nothing" : miss.Id), 820, 245, 26, Color.FromRgb(120, 255, 160));
        session.DrawCircle(place.X + (55 * scale), place.Y + (20 * scale), 6, 3, Color.FromRgb(120, 255, 160), filled: true);
        session.DrawCircle(place.X + (15 * scale), place.Y + (35 * scale), 6, 3, Color.FromRgb(255, 80, 80), filled: true);
        return session;
    }

    // A layer seen through water whose heights are a PICTURE (its red channel): the state a live height picture is in
    //  after the VR proof's write (the same waves), drawn by both renderers from a plain picture.
    private static DrawingSession WaterPicture(FontRegistry fonts)
    {
        const int W = 64, H = 36;
        var rgba = new byte[W * H * 4];
        for (int i = 0; i < W * H; i++)
        {
            byte v = (byte)(128 + (120 * Math.Sin((i % W) * 0.6) * Math.Cos((i / W) * 0.5)));
            rgba[i * 4] = v; rgba[(i * 4) + 1] = v; rgba[(i * 4) + 2] = v; rgba[(i * 4) + 3] = 255;
        }
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, LayerOpacity = 255, BackgroundFillColor = Color.FromRgb(24, 28, 40) });
        DrawingLayer pool = session.AddLayer("pool", Color.White);
        session.ActiveLayer = pool;
        for (int x = 80; x < 1200; x += 80) { session.DrawLine(x, 60, x, 660, 8, Color.FromRgb(120, 200, 255)); }
        session.DrawText("WATER FROM A PICTURE", 200, 400, 80, Color.White);
        pool.Refraction = new WaterRefraction(WaterSource.Picture(ImageSource.FromRgba(rgba, W, H), new RectangleF(0, 0, 1280, 720), 6f)) { Strength = 40 };
        return session;
    }

    private static DrawingSession BasicShapes(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(24, 28, 40) });
        DrawingLayer back = session.AddLayer("back", Color.FromRgb(90, 160, 255));
        session.ActiveLayer = back;
        session.DrawShape(new RectangleShape(60, 60, 360, 220, new LinearGradientFill(new PointF(60, 60), new PointF(420, 280), Color.FromRgb(255, 120, 40), Color.FromRgb(120, 40, 200)), 28));
        session.DrawShape(new CircleShape(640, 170, 110, new RadialGradientFill(new PointF(600, 130), 140, Color.White, Color.FromRgb(30, 120, 220))));
        session.DrawEllipse(1000, 170, 180, 90, 10, Color.FromRgb(120, 230, 160));
        session.DrawLine(60, 340, 420, 340, 6, Color.FromRgb(240, 240, 240));
        session.DrawArrow(60, 400, 420, 460, 8, Color.FromRgb(255, 210, 60));
        session.DrawPolyline(new List<(float X, float Y)> { (560, 330), (640, 300), (720, 330), (720, 410), (640, 440), (560, 410) }, 4, Color.FromRgb(255, 90, 120), closed: true, filled: true);

        DrawingLayer front = session.AddLayer("front", Color.FromRgb(250, 250, 250));
        session.ActiveLayer = front;
        var curve = new PathGeometryBuilder();
        curve.MoveTo(new PointF(820, 330));
        curve.CubicTo(new PointF(900, 240), new PointF(1040, 520), new PointF(1200, 380));
        session.DrawShape(new PathShape(curve.Build(), new PathStrokeStyle(10, PathStrokeCap.Round, PathStrokeJoin.Round, 4f, new float[] { 30, 20 }), Color.FromRgb(160, 220, 255)));
        var star = new PathShape(PathGeometry.Star(new PointF(0, 0), 90, 40, 5), new PathStrokeStyle(5), Color.FromRgb(40, 20, 0),
            null, new LinearGradientFill(new PointF(-90, -90), new PointF(90, 90), Color.FromRgb(255, 240, 80), Color.FromRgb(255, 120, 0)));
        star.Transform = DrawingTransform.Identity.WithTranslation(new PointF(200, 590)).WithRotation(15).WithScale(1.2f, 1.2f);
        star.Effects = DrawingEffects.DropShadow(new PointF(8, 8), 6, Color.FromRgba(0, 0, 0, 160));
        session.DrawShape(star);
        session.DrawShape(new TextShape("CBDS 1.0", 420, 640, 96, fonts, new LinearGradientFill(new PointF(420, 560), new PointF(900, 640), Color.FromRgb(120, 255, 200), Color.FromRgb(60, 140, 255))));
        session.DrawText("Roboto, left aligned", 900, 690, 32, Color.White);
        session.PointerPressedNormalized(0.75f, 0.70f);
        session.PointerMovedNormalized(0.80f, 0.78f);
        session.PointerMovedNormalized(0.88f, 0.72f);
        session.PointerMovedNormalized(0.95f, 0.80f);
        session.PointerReleased();
        return session;
    }

    // Keyframe tracks (a sampled custom curve, ping-pong), a colour track on a group, travel along a path,
    // a draw-on line, the camera, a parallax-0 layer, a timeline with cues and the debug overlay.
    private static DrawingSession TracksCameraTimeline(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(16, 20, 30) });
        DrawingLayer stage = session.AddLayer("stage", Color.FromRgb(200, 200, 200));
        session.ActiveLayer = stage;
        DrawingShape ball = session.DrawCircle(0, 0, 40, 4, Color.FromRgb(255, 200, 60), filled: true);
        var position = new PointTrack { LoopMode = TrackLoopMode.PingPong };
        position.Add(0, new PointF(160, 200)).Add(2, new PointF(1120, 200), t => t * t * (3 - (2 * t)));
        session.Animations.Bind(ball, AnimatedProperty.Position, position);

        var group = new DrawingGroup(Color.FromRgb(255, 255, 255));
        group.Add(new RectangleShape(480, 300, 120, 120, 6, null, isFilled: true));
        group.Add(new CircleShape(680, 360, 60, 6, null, isFilled: true));
        session.DrawShape(group);
        var colour = new ColorTrack();
        colour.Add(0, Color.FromRgb(255, 80, 80)).Add(1.5, Color.FromRgb(80, 255, 120)).Add(3, Color.FromRgb(80, 120, 255));
        session.Animations.Bind(group, AnimatedProperty.Color, colour);

        var road = new PathGeometryBuilder();
        road.MoveTo(new PointF(120, 560));
        road.CubicTo(new PointF(400, 420), new PointF(800, 700), new PointF(1160, 520));
        PathGeometry path = road.Build();
        session.DrawShape(new PathShape(path, 3, Color.FromRgb(90, 90, 110)));
        DrawingShape box = session.DrawRectangle(-30, -20, 60, 40, 4, Color.FromRgb(120, 220, 255), filled: true);
        var progress = new FloatTrack();
        progress.Add(0, 0f).Add(3, 1f, EasingKind.CubicInOut);
        session.Animations.BindAlongPath(box, path, progress, orientToPath: true);

        var drawOn = new PathShape(PathGeometry.FromPoints(new[] { new PointF(120, 660), new PointF(1160, 660) }, false), 8, Color.FromRgb(255, 255, 255));
        session.DrawShape(drawOn);
        var trim = new FloatTrack();
        trim.Add(0, 0f).Add(2.5, 1f);
        session.Animations.Bind(drawOn, AnimatedProperty.TrimEnd, trim);

        var camera = new DrawingCamera();
        session.Camera = camera;
        var zoom = new FloatTrack();
        zoom.Add(0, 1f).Add(3, 1.25f, EasingKind.SineInOut);
        session.Animations.Bind(camera, AnimatedProperty.Scale, zoom);

        DrawingLayer hud = session.AddLayer("hud", Color.FromRgb(255, 255, 255));
        hud.Parallax = 0f;
        session.ActiveLayer = hud;
        session.DrawLine(40, 40, 400, 40, 6, Color.FromRgb(255, 255, 255));

        var timeline = new AnimationTimeline(3, 30);
        timeline.AddCue("intro", 0, 1);
        timeline.AddCue("arrive", 1, 2.5, EasingKind.CubicOut);
        timeline.AddMarker("end", 3);
        session.DebugOverlay = new DebugOverlay(fonts, timeline) { TextSize = 22 };
        return session;
    }

    // A picture with a shadow, a sprite sheet, a glowing star, a layer masked inside a star, a wipe
    // between two layers driven by a track, a particle fountain.
    private static DrawingSession PicturesEffectsTransition(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(30, 30, 36) });
        ImageSource picture = Checkerboard(64, 64, 8, Color.FromRgb(240, 200, 60), Color.FromRgb(40, 120, 200));
        ImageSource frames = SpriteStrip(48, 48, 4);
        DrawingLayer one = session.AddLayer("one", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = one;
        DrawingShape image = session.DrawImage(picture, new RectangleF(80, 80, 256, 256), ImageSampling.Nearest);
        image.Effects = DrawingEffects.DropShadow(new PointF(10, 10), 8, Color.FromRgba(0, 0, 0, 180));
        session.DrawSprite(SpriteSheet.FromGrid(frames, 4, 1), new RectangleF(420, 120, 192, 192), 2);
        var star = new PathShape(PathGeometry.Star(new PointF(860, 220), 110, 50, 5), Color.FromRgb(255, 230, 90));
        star.Effects = DrawingEffects.Glow(18, Color.FromRgb(255, 160, 40));
        session.DrawShape(star);
        session.DrawText("ONE", 80, 620, 120, Color.White);

        DrawingLayer two = session.AddLayer("two", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = two;
        session.DrawRectangle(0, 0, 1280, 720, 1, Color.FromRgb(70, 20, 90), filled: true);
        session.DrawText("TWO", 820, 620, 120, Color.FromRgb(255, 220, 255));
        two.Mask = DrawingMask.Inside(PathGeometry.Star(new PointF(640, 360), 380, 170, 6));
        var system = new DrawingParticleSystem(7);
        system.AddEmitter(new DrawingParticleEmitter { X = 640, Y = 600, Rate = 120, Lifetime = 1.6, Direction = -90, Spread = 30, Speed = 320, GravityY = 260, StartSize = 10, EndSize = 2, StartColor = Color.FromRgb(255, 255, 160), EndColor = Color.FromRgba(255, 80, 0, 0) });
        session.DrawParticles(system, 0);

        var wipe = new FloatTrack();
        wipe.Add(0.5, 0f).Add(2.5, 1f, EasingKind.QuadInOut);
        session.SetLayerTransition("one", "two", DrawingTransition.Wipe(DrawingTransitionDirection.Right, 0.1f), wipe);
        return session;
    }

    // A text block of styled runs, a stagger of six boxes, a train of five dots on a wave.
    private static DrawingSession TextTrainsStaggers(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(250, 248, 240) });
        DrawingLayer text = session.AddLayer("text", Color.FromRgb(30, 30, 30));
        session.ActiveLayer = text;
        TextLayoutResult layout = session.LayoutText(new[]
        {
            new TextRunDescriptor("A drawing ", 40),
            new TextRunDescriptor("described ", 40) { Color = Color.FromRgb(200, 40, 60) },
            new TextRunDescriptor("in C# and drawn natively, wrapped to a width.", 40),
        }, new TextLayoutOptions { MaxWidth = 560, LineSpacing = 1.2f });
        session.DrawTextBlock(layout, 60, 60);
        TextLayoutResult title = session.LayoutText("OUTLINED, REVEALED", 56);
        var outlined = new TextBlockShape(title, 60, 260, new PathStrokeStyle(3), Color.FromRgb(20, 60, 160), Color.FromRgb(255, 210, 80));
        outlined.RevealCount = 12;
        session.DrawShape(outlined);

        DrawingLayer shapes = session.AddLayer("shapes", Color.FromRgb(40, 120, 220));
        session.ActiveLayer = shapes;
        var boxes = new List<DrawingElement>();
        for (int i = 0; i < 6; i++) { boxes.Add(session.DrawRectangle(700 + (i * 90), 80, 70, 70, 4, null, filled: true)); }
        session.Animations.BindStagger(boxes, new StaggerOptions { StartTime = 0.2, Interval = 0.15, Duration = 0.6, FromOffset = new PointF(0, -60), FromScale = 0.3f });

        var wave = new PathGeometryBuilder();
        wave.MoveTo(new PointF(80, 520));
        wave.CubicTo(new PointF(380, 320), new PointF(680, 720), new PointF(1200, 480));
        PathGeometry path = wave.Build();
        session.DrawShape(new PathShape(path, 2, Color.FromRgb(160, 160, 160)));
        var dots = new List<DrawingElement>();
        for (int i = 0; i < 5; i++) { dots.Add(session.DrawCircle(0, 0, 18, 4, Color.FromRgb(240, 100, 40), filled: true)); }
        var progress = new FloatTrack();
        progress.Add(0, 0f).Add(3, 1f);
        session.Animations.BindTrainAlongPath(dots, path, progress, new PathTrainOptions { Spacing = 50, AnchorAtCenter = false });
        return session;
    }

    // CBDS 1.1: noise (a fractal gradient noise and caustics with a linear-light ramp), single brushstrokes (one
    // painted on by a Progress track, one with a gradient fill), and two stroke sets: one painting itself on with a
    // brush tip, colours picked from a picture with broken colour and own weights; one boiling and flowing, half of
    // it anchored to a moving element.
    private static DrawingSession NoiseBrushStrokes(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(236, 230, 214) });
        DrawingLayer noise = session.AddLayer("noise", Color.FromRgb(0, 0, 0));
        session.ActiveLayer = noise;
        session.DrawShape(new NoiseShape(new RectangleF(40, 40, 380, 300), DrawingNoiseKind.Gradient, 11, 0.012f,
            new NoiseShapeOptions { Octaves = 4, Z = 0.5, Ramp = new ColorRamp(Color.FromRgb(20, 40, 90), Color.FromRgb(40, 160, 150), Color.FromRgb(250, 240, 170)) }));
        session.DrawShape(new NoiseShape(new RectangleF(40, 380, 380, 300), DrawingNoiseKind.Caustics, 5, 0.02f,
            new NoiseShapeOptions { Octaves = 2, Ramp = new ColorRamp(Color.FromRgb(10, 40, 90), Color.FromRgb(255, 255, 255)).WithInterpolation(ColorInterpolation.LinearRgb) }));

        DrawingLayer brush = session.AddLayer("brush", Color.FromRgb(40, 40, 40));
        session.ActiveLayer = brush;
        var painted = new BrushStrokeShape(640, 90, 300, 46, 8, 0.25f, 4f, Color.FromRgb(190, 40, 50));
        session.DrawShape(painted);
        var progress = new FloatTrack();
        progress.Add(0, 0f).Add(2, 1f);
        session.Animations.Bind(painted, AnimatedProperty.Progress, progress);
        session.DrawShape(new BrushStrokeShape(1040, 100, 300, 60, -12, -0.2f, 3f,
            new LinearGradientFill(new PointF(890, 100), new PointF(1190, 100), Color.FromRgb(40, 90, 200), Color.FromRgb(240, 180, 40))));

        // Set A: 12 x 8 strokes painting on from the left, tip from a picture, colours picked from a gradient picture
        var records = new List<BrushStrokeRecord>();
        var weights = new List<float>();
        for (int row = 0; row < 8; row++)
        {
            for (int col = 0; col < 12; col++)
            {
                float start = col * 0.2f;
                records.Add(new BrushStrokeRecord(new PointF(500 + (col * 34), 200 + (row * 30)), 46, 16, 20 + (row * 7), Color.FromRgb(90, 90, 90))
                {
                    Bend = 0.1f, Tip = 1, StartTime = start, EndTime = start + 0.5f, Seed = (uint)((row * 12) + col),
                });
                weights.Add(row < 4 ? 1f : 0.25f);
            }
        }
        var setA = new BrushStrokesShape(new BrushStrokeSet(records).WithOwnWeights(weights), new BrushStrokesOptions { HeadSoftness = 0.2f });
        setA.Tips = new BrushTips(64, 32, new[] { BrushTip.FromImage(TipPicture(64, 32), true) });
        setA.Pickup = new StrokePickup(StrokeColorSource.FromImage(Gradient2D(64, 64)), new RectangleF(480, 180, 420, 260))
        {
            Taps = 3, OwnWeight = 0.4f, Rules = new ColorRules { Broken = new BrokenColor { Hue = 18, Chroma = 0.05f, Seed = 3 } },
        };
        session.DrawShape(setA);

        // Set B: two rows, the second following a box that moves; boil and flow
        DrawingShape handle = session.DrawRectangle(-6, -6, 12, 12, 2, Color.FromRgb(200, 30, 30), filled: true);
        var travel = new PointTrack();
        travel.Add(0, new PointF(940, 520)).Add(3, new PointF(1120, 600), EasingKind.SineInOut);
        session.Animations.Bind(handle, AnimatedProperty.Position, travel);
        var recordsB = new List<BrushStrokeRecord>();
        for (int i = 0; i < 10; i++)
        {
            recordsB.Add(new BrushStrokeRecord(new PointF(520 + (i * 40), 520), 50, 14, 80, Color.FromRgb(30, (byte)(110 + (i * 10)), 60)));
            recordsB.Add(new BrushStrokeRecord(new PointF(-90 + (i * 20), 40), 40, 12, 0, Color.FromRgb(60, 60, 170)) { FirstAnchor = 1, SecondAnchor = 1 });
        }
        var setB = new BrushStrokesShape(new BrushStrokeSet(recordsB),
            new BrushStrokesOptions { Boil = new StrokeBoil { Rate = 6, Offset = 2, Turn = 4, Seed = 9 }, Flow = new StrokeFlow { Seed = 4, Speed = 0.3f, Turn = 20 } });
        setB.Anchors = new[] { StrokeAnchor.Fixed(DrawingTransform.Identity), StrokeAnchor.FollowElement(handle) };
        session.DrawShape(setB);
        return session;
    }

    // CBDS 1.1: the layer looks (frame operations: vignette, tone curve, bloom; a surface finish over painted
    // strokes), 2D water (a pool refracted by a ripple field with drops, rain and a swell, with glints and
    // caustics; a mirror below a waterline), and the safe-area overlay of a combined guide.
    private static DrawingSession LooksWaterSafeAreas(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(20, 24, 36) });
        DrawingLayer scene = session.AddLayer("scene", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = scene;
        session.DrawShape(new RectangleShape(0, 0, 640, 360, new LinearGradientFill(new PointF(0, 0), new PointF(0, 360), Color.FromRgb(40, 70, 150), Color.FromRgb(250, 170, 90))));
        session.DrawCircle(470, 150, 60, 2, Color.FromRgb(255, 245, 200), filled: true);
        session.DrawPolyline(new List<(float X, float Y)> { (0, 300), (160, 230), (330, 290), (520, 220), (640, 280), (640, 360), (0, 360) }, 2, Color.FromRgb(30, 60, 40), closed: true, filled: true);
        scene.FrameOperations = DrawingFrameOperations.None.WithVignette(new FrameVignette(320, 180, 380, 260, 0.9f, 0.2f)).WithToneCurve(0.4f, 1.2f).WithBloom(6, 0.6f);

        DrawingLayer painted = session.AddLayer("painted", Color.FromRgb(40, 40, 40));
        session.ActiveLayer = painted;
        for (int i = 0; i < 9; i++)
        {
            session.DrawShape(new BrushStrokeShape(700 + (i * 60), 120 + ((i % 3) * 60), 150, 42, 30 + (i * 15), 0.2f, 4f, Color.FromRgb((byte)(200 - (i * 15)), (byte)(80 + (i * 15)), (byte)(60 + (i * 20)))));
        }
        painted.SurfaceFinish = new SurfaceFinish { Relief = 0.8f, Gloss = 0.3f, Weave = new CanvasWeave { Spacing = 4, Seed = 2 } };

        DrawingLayer pool = session.AddLayer("pool", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = pool;
        for (int y = 0; y < 6; y++)
        {
            for (int x = 0; x < 10; x++)
            {
                session.DrawRectangle(20 + (x * 60), 390 + (y * 50), 60, 50, 1, (x + y) % 2 == 0 ? Color.FromRgb(40, 150, 190) : Color.FromRgb(220, 240, 245), filled: true);
            }
        }
        var field = new RippleField(new RectangleF(20, 390, 600, 300), new RippleOptions { Wavelength = 22, Rings = 3 })
            .WithDrops(new[] { new RippleDrop(new PointF(200, 500), 0.2) { Strength = 1, Size = 1 }, new RippleDrop(new PointF(450, 600), 0.9) { Strength = 0.8f, Size = 1.2f } })
            .WithRain(new RippleRain(3, 7))
            .WithSwell(RippleSwell.Gentle(5, 180, 0.4f));
        pool.Refraction = new WaterRefraction(WaterSource.Ripples(field)) { Strength = 14, Glints = new WaterGlints(), Caustics = new CausticLight { Strength = 0.4f, Seed = 3 } };

        DrawingLayer mirror = session.AddLayer("mirror", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = mirror;
        session.DrawRectangle(700, 400, 520, 140, 1, Color.FromRgb(60, 50, 80), filled: true);
        session.DrawText("REFLECTED", 730, 500, 72, Color.FromRgb(255, 220, 120));
        mirror.Reflection = new WaterReflection(545) { Gap = 4, Opacity = 0.7f, FadeDistance = 160, Water = WaterSource.Ripples(new RippleField(new RectangleF(700, 545, 520, 175)).WithSwell(RippleSwell.Gentle(2, 90, 0.6f))), WaterStrength = 8 };

        var phone = new SafeAreaGuide("phone", new SafeAreaMargins(0.08f, 0.12f, 0.04f, 0.04f), "a test guide", new[] { new SafeAreaCrop("square", 1, 1) });
        var end = new SafeAreaGuide("end card", new SafeAreaMargins(0.2f, 0.2f, 0.1f, 0.1f), null, null, SafeAreaTimeRule.FinalSeconds(1.5));
        session.SafeAreaOverlay = new SafeAreaOverlay(SafeAreaGuide.Combine("both", phone, end)) { Duration = 3, OutlineWidth = 3 };
        return session;
    }

    // CBDS 1.1: an SVG document (SMIL animation looped at another speed on the drawing's clock, a part override, part
    // bindings, an embedded picture, text in the document's own font, a blend mode switched on), the same document
    // again on its own fixed clock with a source rectangle and the document clip, two Lottie files (a marker range;
    // an image asset supplied by the application) and burned-in captions in a layout's safe area.
    private static DrawingSession SvgLottieCaptions(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(240, 240, 235) });
        DrawingLayer docs = session.AddLayer("documents", Color.FromRgb(0, 0, 0));
        session.ActiveLayer = docs;
        var svg = new DrawingSvg { Features = DrawingSvgFeatures.MixBlendModes };
        svg.Fonts.RegisterFont(System.IO.Path.Combine(AssetsFolder, "fonts", "Roboto", "Roboto-Regular.ttf"));
        svg.Load(System.IO.Path.Combine(AssetsFolder, "documents", "parts-and-clock.svg"));
        DrawingSvgShape main = session.DrawSvg(svg, new RectangleF(20, 20, 600, 450));
        main.BindDocumentAnimations(session.Animations);
        main.LoopDocumentAnimations = true;
        main.DocumentTimeScale = 1.5;
        main.GetPart("dot").ScaleX = 1.4f;
        var trim = new FloatTrack();
        trim.Add(0, 0f).Add(2.5, 1f);
        main.BindPart(session.Animations, "line", AnimatedProperty.TrimEnd, trim);
        var slide = new PointTrack();
        slide.Add(0, new PointF(0, 0)).Add(2.5, new PointF(-80, 60));
        main.BindPart(session.Animations, "dot", AnimatedProperty.Position, slide);
        var still = new DrawingSvgShape(svg, new RectangleF(660, 20, 300, 225), DrawingSvgAspect.Meet) { Time = 1.0, Source = new RectangleF(0, 0, 220, 300), ClipToDocument = true };
        session.DrawShape(still);

        DrawingLottie features = DrawingLottie.Load(System.IO.Path.Combine(AssetsFolder, "documents", "lottie-features.json"));
        session.DrawLottie(features, new RectangleF(660, 270, 300, 225), DrawingLottieAspect.Meet, new LottiePlayOptions { Range = LottieRange.Marker("wave") });
        DrawingLottie imageLayer = DrawingLottie.Load(System.IO.Path.Combine(AssetsFolder, "documents", "lottie-image-layer.json"));
        DrawingLottieShape badge = session.DrawLottie(imageLayer, new RectangleF(980, 270, 280, 210));
        badge.SetImage("badge", Checkerboard(128, 128, 16, Color.FromRgb(255, 200, 40), Color.FromRgb(200, 40, 120)));

        DrawingLayer captions = session.AddLayer("captions", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = captions;
        var track = new CaptionTrack(new[]
        {
            new CaptionCue(0, 1.5, "The first caption, at the bottom of the safe area"),
            new CaptionCue(1.0, 3.0, "A cue with a place of its own") { Position = new LayoutPosition(LayoutAnchor.TopCenter, LayoutReference.Frame, 0, 20) },
        });
        var layout = new DrawingLayout(new Size(1280, 720), new SafeAreaGuide("captions", SafeAreaMargins.Uniform(0.06f)));
        session.DrawCaptions(track, layout, new CaptionStyle { Size = 30, OutlineColor = Color.Black, BackgroundColor = Color.FromRgba(20, 20, 60, 200) });
        return session;
    }

    private static string DefaultAssetsFolder([System.Runtime.CompilerServices.CallerFilePath] string thisFile = null)
        => System.IO.Path.GetFullPath(System.IO.Path.Combine(System.IO.Path.GetDirectoryName(thisFile) ?? ".", "..", "..", "assets"));

    // CBDS 1.1: a formation whose members arrive by each of the library's ways in (straight, curved, spiral,
    // swaying fall with an air offset) and by an application's own way in (a wave, sampled when it crosses): the
    // resting dots appear at their arrivals, the travelling squares are posed along the paths in between.
    private static DrawingSession Formations(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(18, 22, 34) });
        DrawingLayer rest = session.AddLayer("rest", Color.FromRgb(255, 255, 255));
        DrawingLayer travel = session.AddLayer("travel", Color.FromRgb(255, 255, 255));
        var random = new DrawingRandom(42);
        var members = new List<FormationMember>();
        for (int i = 0; i < 40; i++)
        {
            int column = i / 8, row = i % 8;
            var target = new FormationPose(140 + (column * 250), 120 + (row * 64));
            double arrive = 1.0 + (row * 0.25);
            IArrivalPath path = column switch
            {
                0 => new StraightArrival(new FormationPose(140, 760, 90, 2, 2), target, arrive - 1.0, arrive),
                1 => new CurvedArrival(new FormationPose(390, -40), target, arrive - 1.2, arrive, 0.5f, EasingKind.QuadInOut),
                2 => new SpiralArrival(target, arrive - 1.5, arrive, 160, row * 45f, 1.25f, 0.4f, true),
                3 => new SwayingFallArrival(random, target, arrive + 1.0, -40, t => 30 * Math.Sin(t * 2)),
                _ => new WaveArrival(new FormationPose(1300, target.Y), target, arrive - 1.0, arrive),
            };
            members.Add(new FormationMember(path));
        }
        session.Animations.BindFormation(members, rest, travel,
            i => new CircleShape(members[i].Path.Target.X, members[i].Path.Target.Y, 14, 2, Color.FromRgb((byte)(80 + (i * 4)), 200, 255), isFilled: true),
            i => new DrawingElement[] { new RectangleShape(-12, -12, 24, 24, 2, Color.FromRgb(255, 190, 60), isFilled: true) });
        return session;
    }

    // An application's own way in: a horizontal wave whose height dies out at the arrival, turning with its slope
    private sealed class WaveArrival : IArrivalPath
    {
        private readonly FormationPose _start;

        public WaveArrival(FormationPose start, FormationPose target, double startTime, double arrivalTime)
        {
            _start = start;
            Target = target;
            StartTime = startTime;
            ArrivalTime = arrivalTime;
        }

        public FormationPose Target { get; }

        public double StartTime { get; }

        public double ArrivalTime { get; }

        public FormationPose GetPoseAt(double seconds)
        {
            double u = Math.Clamp((seconds - StartTime) / (ArrivalTime - StartTime), 0.0, 1.0);
            float x = (float)(_start.X + ((Target.X - _start.X) * u));
            float y = (float)(_start.Y + ((Target.Y - _start.Y) * u) + (40 * Math.Sin(u * Math.PI * 3) * (1 - u)));
            return new FormationPose(x, y, (float)(30 * Math.Cos(u * Math.PI * 3) * (1 - u)));
        }
    }

    // CBDS 1.1: an iris transition with a smooth band between two layers; a path morphing from a star to a circle; a
    // stroke-level transition between two stroke sets spread by a directional arrival order; a hairline in output
    // pixels under a zooming camera; particles with the falloff edge at 60 % opacity (C# draws them at 1.0 s, the
    // native side at the drawing's clock).
    private static DrawingSession IrisMorphsPieces(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(10, 10, 10) });
        DrawingLayer before = session.AddLayer("before", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = before;
        session.DrawRectangle(0, 0, 1280, 720, 1, Color.FromRgb(30, 60, 130), filled: true);
        session.DrawText("BEFORE", 60, 680, 90, Color.FromRgb(200, 220, 255));
        DrawingLayer after = session.AddLayer("after", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = after;
        session.DrawRectangle(0, 0, 1280, 720, 1, Color.FromRgb(150, 70, 20), filled: true);
        session.DrawText("AFTER", 900, 680, 90, Color.FromRgb(255, 230, 200));
        var iris = new FloatTrack();
        iris.Add(0.3, 0f).Add(2.7, 1f);
        session.SetLayerTransition("before", "after", DrawingTransition.Iris(new PointF(640, 360), 60, DrawingWipeProfile.Smooth), iris);

        DrawingLayer top = session.AddLayer("top", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = top;
        var morph = new PathMorph(PathGeometry.Star(new PointF(180, 180), 120, 50, 5), PathGeometry.Circle(new PointF(180, 180), 100));
        var morphing = new PathShape(morph, 0f, new PathStrokeStyle(6), Color.FromRgb(255, 255, 255), Color.FromRgb(240, 200, 60));
        session.DrawShape(morphing);
        var fraction = new FloatTrack();
        fraction.Add(0, 0f).Add(3, 1f, EasingKind.SineInOut);
        session.Animations.Bind(morphing, AnimatedProperty.MorphFraction, fraction);

        var from = new List<BrushStrokeRecord>();
        var to = new List<BrushStrokeRecord>();
        for (int i = 0; i < 40; i++)
        {
            from.Add(new BrushStrokeRecord(new PointF(420 + ((i % 8) * 40), 80 + ((i / 8) * 50)), 40, 14, 90, Color.FromRgb(230, 60, 60)));
            float a = i * MathF.PI * 2 / 40;
            to.Add(new BrushStrokeRecord(new PointF(580 + (150 * MathF.Cos(a)), 200 + (150 * MathF.Sin(a))), 44, 14, (a * 180 / MathF.PI) + 90, Color.FromRgb(60, 120, 240)));
        }
        BrushStrokesShape strokes = BrushStrokesShape.Morph(BrushStrokeMorph.Pair(new BrushStrokeSet(from), new BrushStrokeSet(to)), null, new DirectionalArrivalOrder(0), 0.5f);
        session.DrawShape(strokes);
        var strokeFraction = new FloatTrack();
        strokeFraction.Add(0, 0f).Add(2.5, 1f);
        session.Animations.Bind(strokes, AnimatedProperty.MorphFraction, strokeFraction);

        session.DrawShape(new PathShape(PathGeometry.Rectangle(new RectangleF(820, 60, 400, 260)), new PathStrokeStyle(3, PathStrokeCap.Butt, PathStrokeJoin.Miter, 4f, null, 0f, StrokeWidthMode.OutputPixels), Color.FromRgb(255, 255, 255)));
        var camera = new DrawingCamera();
        session.Camera = camera;
        var zoom = new FloatTrack();
        zoom.Add(0, 1f).Add(3, 1.3f);
        session.Animations.Bind(camera, AnimatedProperty.Scale, zoom);

        var system = new DrawingParticleSystem(3);
        system.AddEmitter(new DrawingParticleEmitter { X = 1020, Y = 300, Rate = 80, Lifetime = 1.5, Direction = -90, Spread = 60, Speed = 160, StartSize = 40, EndSize = 20, StartColor = Color.FromRgb(255, 255, 255), EndColor = Color.FromRgba(255, 200, 0, 0) });
        var dots = new ParticlesShape(system, 1.0, 1f, ParticleEdgeMode.Falloff) { Opacity = 0.6f };
        session.DrawShape(dots);

        return session;
    }

    // CBDS 1.1: an angled wipe at 30 degrees with a linear soft band between two layers of shapes.
    private static DrawingSession AngledWipe(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(0, 0, 0) });
        DrawingLayer one = session.AddLayer("one", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = one;
        session.DrawRectangle(0, 0, 1280, 720, 1, Color.FromRgb(20, 110, 70), filled: true);
        for (int i = 0; i < 8; i++) { session.DrawCircle(100 + (i * 150), 360, 60, 6, Color.FromRgb(240, 240, 200), filled: false); }
        DrawingLayer two = session.AddLayer("two", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = two;
        session.DrawRectangle(0, 0, 1280, 720, 1, Color.FromRgb(110, 20, 90), filled: true);
        for (int i = 0; i < 8; i++) { session.DrawRectangle(50 + (i * 150), 300, 100, 120, 6, Color.FromRgb(255, 210, 120), filled: false); }
        var wipe = new FloatTrack();
        wipe.Add(0.2, 0f).Add(2.8, 1f);
        session.SetLayerTransition("one", "two", DrawingTransition.AngledWipe(30, 40), wipe);
        return session;
    }

    // The two text shaping modes side by side - whole paragraph on the left, per cluster (the earlier text layout) on
    // the right: untracked and tracked lines with combining marks typed as characters of their own and a letter taller
    // than the ascender, a justified block with soft hyphens, marks and a Hebrew word (scrambled per cluster), and a
    // caption cue in each mode.
    private static DrawingSession PerClusterText(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(246, 244, 236) });
        DrawingLayer guides = session.AddLayer("guides", Color.FromRgb(200, 196, 186));
        session.ActiveLayer = guides;
        session.DrawLine(640, 20, 640, 700, 2, null);
        foreach (float baseline in new[] { 140f, 240f, 360f })
        {
            session.DrawLine(30, baseline, 610, baseline, 1, Color.FromRgb(240, 150, 150));
            session.DrawLine(670, baseline, 1250, baseline, 1, Color.FromRgb(240, 150, 150));
        }
        DrawingLayer text = session.AddLayer("text", Color.FromRgb(24, 24, 32));
        session.ActiveLayer = text;
        session.DrawText("WholeParagraph", 40, 60, 26, Color.FromRgb(90, 90, 110));
        session.DrawText("PerCluster", 680, 60, 26, Color.FromRgb(90, 90, 110));
        const string Hebrew = "\u05E9\u05DC\u05D5\u05DD";
        var modes = new[] { TextShapingMode.WholeParagraph, TextShapingMode.PerCluster };
        for (int m = 0; m < 2; m++)
        {
            float left = m == 0 ? 40 : 680;
            TextShapingMode shaping = modes[m];
            session.DrawShape(new TextShape("AVATAR e\u0301x\u0301 \u00C5 office", left, 140, 64, fonts, (Color?)null, TextAlign.Left, 0f, "Open Sans", true,
                MissingCharacterMode.FontDefault, shaping));
            session.DrawShape(new TextShape("Wave x\u0301\u0323y \u00C5\u00C5", left, 240, 72, fonts, new LinearGradientFill(new PointF(left, 180), new PointF(left + 560, 240),
                Color.FromRgb(200, 60, 40), Color.FromRgb(40, 60, 200)), TextAlign.Left, 0.06f, "Roboto", true, MissingCharacterMode.FontDefault, shaping));
            TextLayoutResult block = session.LayoutText(new[]
            {
                new TextRunDescriptor("Per\u00ADcluster lay\u00ADout keeps the earlier ", 30, "Open Sans"),
                new TextRunDescriptor("caf\u00E9 / cafe\u0301 ", 30, "Open Sans") { Color = Color.FromRgb(200, 40, 60) },
                new TextRunDescriptor("text: " + Hebrew + " and AVATAR Type, justified and trimmed to three lines of text here.", 30, "Roboto"),
            }, new TextLayoutOptions { MaxWidth = 540, Align = TextAlign.Justify, MaxLines = 3, Trimming = TextTrimming.WordEllipsis, LineSpacing = 1.15f, Shaping = shaping });
            session.DrawTextBlock(block, left, 330);
        }
        DrawingLayer captions = session.AddLayer("captions", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = captions;
        var whole = new CaptionTrack(new[] { new CaptionCue(0, 3, "Whole: e\u0301x\u0301 " + Hebrew) { Position = new LayoutPosition(LayoutAnchor.BottomCenter, LayoutReference.Frame, -320, -40) } });
        var perCluster = new CaptionTrack(new[] { new CaptionCue(0, 3, "Per cluster: e\u0301x\u0301 " + Hebrew) { Position = new LayoutPosition(LayoutAnchor.BottomCenter, LayoutReference.Frame, 320, -40) } });
        session.DrawCaptions(whole, null, new CaptionStyle { Size = 30, FamilyName = "Open Sans", BackgroundColor = Color.FromRgba(30, 30, 60, 220) });
        session.DrawCaptions(perCluster, null, new CaptionStyle { Size = 30, FamilyName = "Open Sans", BackgroundColor = Color.FromRgba(30, 30, 60, 220), Shaping = TextShapingMode.PerCluster });
        return session;
    }

    // A brush tip picture: a soft-edged bar of bristles (alpha = coverage, luminance = height)
    private static ImageSource TipPicture(int width, int height)
    {
        var rgba = new byte[width * height * 4];
        for (int y = 0; y < height; y++)
        {
            for (int x = 0; x < width; x++)
            {
                float across = Math.Abs((y - ((height - 1) / 2f)) / (height / 2f));
                float along = Math.Min(x, width - 1 - x) / 6f;
                byte cover = (byte)(255 * Math.Clamp(Math.Min(1f - (across * across), along), 0f, 1f));
                byte bristle = (byte)(((y * 7) + (x / 5)) % 3 == 0 ? 120 : 255);
                int o = ((y * width) + x) * 4;
                rgba[o] = bristle;
                rgba[o + 1] = bristle;
                rgba[o + 2] = bristle;
                rgba[o + 3] = cover;
            }
        }
        return ImageSource.FromRgba(rgba, width, height);
    }

    // A two-way colour gradient picture (red to blue across, dark to light down)
    private static ImageSource Gradient2D(int width, int height)
    {
        var rgba = new byte[width * height * 4];
        for (int y = 0; y < height; y++)
        {
            for (int x = 0; x < width; x++)
            {
                int o = ((y * width) + x) * 4;
                rgba[o] = (byte)(255 - (x * 255 / (width - 1)));
                rgba[o + 1] = (byte)(60 + (y * 160 / (height - 1)));
                rgba[o + 2] = (byte)(x * 255 / (width - 1));
                rgba[o + 3] = 255;
            }
        }
        return ImageSource.FromRgba(rgba, width, height);
    }

    // A test picture made in code (no file): a checkerboard of two colours, straight RGBA
    private static ImageSource Checkerboard(int width, int height, int cell, Color a, Color b)
    {
        var rgba = new byte[width * height * 4];
        for (int y = 0; y < height; y++)
        {
            for (int x = 0; x < width; x++)
            {
                CodeBrix.Imaging.PixelFormats.Rgba32 c = (((x / cell) + (y / cell)) % 2 == 0 ? a : b).ToRgba32();
                int o = ((y * width) + x) * 4;
                rgba[o] = c.R;
                rgba[o + 1] = c.G;
                rgba[o + 2] = c.B;
                rgba[o + 3] = c.A;
            }
        }
        return ImageSource.FromRgba(rgba, width, height);
    }

    // A strip of square frames, each a disc of another hue on transparency
    private static ImageSource SpriteStrip(int frameWidth, int frameHeight, int frames)
    {
        int width = frameWidth * frames;
        var rgba = new byte[width * frameHeight * 4];
        for (int f = 0; f < frames; f++)
        {
            byte r = (byte)(60 + (f * 60)), g = (byte)(220 - (f * 40)), bl = (byte)(120 + (f * 30));
            for (int y = 0; y < frameHeight; y++)
            {
                for (int x = 0; x < frameWidth; x++)
                {
                    float dx = x - ((frameWidth - 1) / 2f), dy = y - ((frameHeight - 1) / 2f);
                    float radius = (frameWidth / 2f) * (0.5f + (0.15f * f));
                    if ((dx * dx) + (dy * dy) > radius * radius) { continue; }
                    int o = ((y * width) + (f * frameWidth) + x) * 4;
                    rgba[o] = r;
                    rgba[o + 1] = g;
                    rgba[o + 2] = bl;
                    rgba[o + 3] = 255;
                }
            }
        }
        return ImageSource.FromRgba(rgba, width, frameHeight);
    }
}
