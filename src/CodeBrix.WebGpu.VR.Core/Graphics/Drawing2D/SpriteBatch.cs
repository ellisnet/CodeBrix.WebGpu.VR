using System;
using System.Collections.Generic;
using System.Drawing;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics.Text;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A batched 2D renderer for sprites and shapes that draws into a PANEL's picture: textured quads (whole textures or atlas
/// regions), animated textures, rectangles, lines, circles, triangles, quads and text, with a transform stack and
/// per-item colours. Coordinates are the panel picture's pixels with the origin at its top-left corner and y pointing
/// down. Everything between <see cref="Begin" /> and <see cref="End" /> is collected in C#; <see cref="End" /> sends the
/// list (one command), and the native side draws it into the panel's texture whenever the list changes or an animated
/// texture in it advances (the frames follow native time).
/// </summary>
/// <remarks>Not thread-safe.</remarks>
public sealed partial class SpriteBatch
{
    private readonly Stack<Matrix3x2> transforms = new Stack<Matrix3x2>();
    private bool drawing;

    /// <summary>Sample textures with nearest-texel filtering (pixel art, exact atlases) instead of linear. Default false. Read at <see cref="End" />.</summary>
    public bool UseNearestFiltering { get; set; }

    /// <summary>True between <see cref="Begin" /> and <see cref="End" />.</summary>
    public bool IsDrawing => drawing;

    /// <summary>The current transform (applied to every position).</summary>
    public Matrix3x2 Transform => transforms.Count == 0 ? Matrix3x2.Identity : transforms.Peek();

    /// <summary>The canvas of the list being collected (from <see cref="Begin" />).</summary>
    internal System.Drawing.Size Canvas { get; private set; }

    /// <summary>The panel the list is drawn into (from <see cref="Begin" />).</summary>
    internal Panel Panel { get; private set; }

    /// <summary>How the list blends (from <see cref="Begin" />).</summary>
    internal BlendPreset Blend { get; private set; } = BlendPreset.AlphaBlend;

    /// <summary>The list collected since <see cref="Begin" /> (after <see cref="End" />: the list sent, until the next Begin).</summary>
    internal List<SpriteRecord> Records { get; } = new List<SpriteRecord>();

    /// <summary>
    /// Starts collecting a new list for a panel's picture, a canvas of <see cref="CanvasSize"/> pixels (or, while that
    /// is empty, <see cref="DefaultPixelsPerMetre"/> pixels per metre of the panel's size).
    /// </summary>
    /// <param name="panel">The panel the list is drawn into at <see cref="End" />.</param>
    /// <param name="transform">An initial transform (default identity).</param>
    /// <param name="blendPreset">How items blend (default straight alpha).</param>
    /// <exception cref="InvalidOperationException">The batch is already drawing.</exception>
    public void Begin(Panel panel, Matrix3x2? transform = null, BlendPreset blendPreset = BlendPreset.AlphaBlend)
    {
        ArgumentNullException.ThrowIfNull(panel);
        Canvas = CanvasSize.IsEmpty ? DefaultCanvas(panel.Placement.Size) : CanvasSize;
        if (drawing) throw new InvalidOperationException("Begin was called twice without End.");
        drawing = true;
        Panel = panel;
        Blend = blendPreset;
        transforms.Clear();
        transforms.Push(transform ?? Matrix3x2.Identity);
        Records.Clear();
    }

    /// <summary>Pushes a transform, combined with the current one (the new one applies first).</summary>
    /// <param name="transform">The transform.</param>
    public void PushTransform(Matrix3x2 transform)
    {
        ThrowIfNotDrawing();
        transforms.Push(transform * transforms.Peek());
    }

    /// <summary>Pops the last pushed transform.</summary>
    /// <exception cref="InvalidOperationException">Only the initial transform is left.</exception>
    public void PopTransform()
    {
        ThrowIfNotDrawing();
        if (transforms.Count <= 1) throw new InvalidOperationException("PopTransform without a matching PushTransform.");
        transforms.Pop();
    }

    /// <summary>Draws a whole texture into a rectangle.</summary>
    /// <param name="texture">The texture.</param>
    /// <param name="destination">The rectangle, in pixels.</param>
    /// <param name="tint">Multiplies the texture (white = unchanged).</param>
    public void Draw(GpuTexture texture, RectangleF destination, Color4 tint)
    {
        ArgumentNullException.ThrowIfNull(texture);
        Draw(texture, destination, new RectangleF(0, 0, texture.Width, texture.Height), tint);
    }

    /// <summary>Draws a region of a texture (an atlas cell, in texels) into a rectangle.</summary>
    /// <param name="texture">The texture.</param>
    /// <param name="destination">The rectangle, in pixels.</param>
    /// <param name="source">The region, in texels.</param>
    /// <param name="tint">Multiplies the texture.</param>
    public void Draw(GpuTexture texture, RectangleF destination, RectangleF source, Color4 tint)
    {
        ArgumentNullException.ThrowIfNull(texture);
        ThrowIfNotDrawing();
        AddTextured(SpriteRecordKind.Textured, texture, destination, source, tint);
    }

    /// <summary>
    /// Draws text in <paramref name="font" /> at <paramref name="size" /> pixels per em, its origin (the first line's pen
    /// start, on its baseline) at <paramref name="origin" />, tinted. The native text renderer shapes and draws it with the
    /// font (what <see cref="Font.MeasureText" /> measures is what is drawn); missing characters are drawn as the font's
    /// .notdef glyph. For crisp text put the origin on a whole pixel and draw with no scaling transform.
    /// </summary>
    /// <param name="font">The font.</param>
    /// <param name="text">The text.</param>
    /// <param name="size">The size in pixels per em.</param>
    /// <param name="origin">Where the text's origin goes, in pixels.</param>
    /// <param name="tint">The colour.</param>
    /// <exception cref="ArgumentNullException"><paramref name="font" /> or <paramref name="text" /> is null.</exception>
    /// <exception cref="ArgumentException"><paramref name="font" /> is the built-in dot font.</exception>
    /// <exception cref="InvalidOperationException">The batch is not drawing.</exception>
    public void DrawText(Font font, string text, float size, Vector2 origin, Color4 tint)
    {
        ArgumentNullException.ThrowIfNull(font);
        ArgumentNullException.ThrowIfNull(text);
        if (font.IsBuiltInDot)
        {
            throw new ArgumentException("A sprite batch draws text in a font made from bytes (Font.FromBytes); the built-in dot font is for text panels.", nameof(font));
        }
        ThrowIfNotDrawing();
        SpriteRecord record = NewRecord(SpriteRecordKind.Text, tint);
        record.Font = font;
        record.Text = text;
        record.TextSize = size;
        record.Points[0] = origin;
        record.Dest = new RectangleF(origin.X, origin.Y, 0f, 0f);
        Records.Add(record);
    }

    /// <summary>Draws a region of a texture positioned, rotated and scaled about an origin.</summary>
    /// <param name="texture">The texture.</param>
    /// <param name="position">Where the origin lands, in pixels.</param>
    /// <param name="source">The region, in texels.</param>
    /// <param name="tint">Multiplies the texture.</param>
    /// <param name="rotation">Clockwise rotation in radians (y points down).</param>
    /// <param name="origin">The pivot within the region, in texels from its top-left corner.</param>
    /// <param name="scale">The scale.</param>
    public void Draw(GpuTexture texture, Vector2 position, RectangleF source, Color4 tint, float rotation, Vector2 origin, Vector2 scale)
    {
        ArgumentNullException.ThrowIfNull(texture);
        ThrowIfNotDrawing();
        AddRotated(SpriteRecordKind.Textured, texture, position, source, tint, rotation, origin, scale);
    }

    /// <summary>Draws an animated texture into a rectangle: the frame shown follows the native scene time.</summary>
    /// <param name="texture">The animated texture.</param>
    /// <param name="destination">The rectangle, in pixels.</param>
    /// <param name="tint">Multiplies the texture.</param>
    public void Draw(AnimatedTexture texture, RectangleF destination, Color4 tint)
    {
        ArgumentNullException.ThrowIfNull(texture);
        ThrowIfNotDrawing();
        AddTextured(SpriteRecordKind.Animated, texture, destination, new RectangleF(0, 0, texture.Width, texture.Height), tint);
    }

    /// <summary>Draws an animated texture positioned, rotated and scaled about an origin: the frame shown follows the native scene time.</summary>
    /// <param name="texture">The animated texture.</param>
    /// <param name="position">Where the origin lands, in pixels.</param>
    /// <param name="tint">Multiplies the texture.</param>
    /// <param name="rotation">Clockwise rotation in radians (y points down).</param>
    /// <param name="origin">The pivot, in texels from the frame's top-left corner.</param>
    /// <param name="scale">The scale.</param>
    public void Draw(AnimatedTexture texture, Vector2 position, Color4 tint, float rotation, Vector2 origin, Vector2 scale)
    {
        ArgumentNullException.ThrowIfNull(texture);
        ThrowIfNotDrawing();
        AddRotated(SpriteRecordKind.Animated, texture, position, new RectangleF(0, 0, texture.Width, texture.Height), tint, rotation, origin, scale);
    }

    /// <summary>Fills a rectangle.</summary>
    /// <param name="rectangle">The rectangle, in pixels.</param>
    /// <param name="color">The colour.</param>
    public void FillRectangle(RectangleF rectangle, Color4 color)
    {
        ThrowIfNotDrawing();
        SpriteRecord record = NewRecord(SpriteRecordKind.FillRectangle, color);
        record.Dest = rectangle;
        SetCorners(ref record, rectangle);
        Records.Add(record);
    }

    /// <summary>Outlines a rectangle (the outline lies inside it).</summary>
    /// <param name="rectangle">The rectangle, in pixels.</param>
    /// <param name="color">The colour.</param>
    /// <param name="thickness">The line thickness in pixels.</param>
    public void DrawRectangle(RectangleF rectangle, Color4 color, float thickness = 1f)
    {
        ThrowIfNotDrawing();
        SpriteRecord record = NewRecord(SpriteRecordKind.RectangleOutline, color);
        record.Dest = rectangle;
        record.Thickness = Math.Min(thickness, Math.Min(rectangle.Width, rectangle.Height) / 2f);
        SetCorners(ref record, rectangle);
        Records.Add(record);
    }

    /// <summary>Draws a line segment (one of length 0 draws nothing).</summary>
    /// <param name="from">The start, in pixels.</param>
    /// <param name="to">The end, in pixels.</param>
    /// <param name="color">The colour.</param>
    /// <param name="thickness">The thickness in pixels.</param>
    public void DrawLine(Vector2 from, Vector2 to, Color4 color, float thickness = 1f)
    {
        ThrowIfNotDrawing();
        if ((to - from).Length() <= float.Epsilon) return;
        SpriteRecord record = NewRecord(SpriteRecordKind.Line, color);
        record.Points[0] = from;
        record.Points[1] = to;
        record.Thickness = thickness;
        Records.Add(record);
    }

    /// <summary>Fills a triangle.</summary>
    /// <param name="a">A corner.</param>
    /// <param name="b">A corner.</param>
    /// <param name="c">A corner.</param>
    /// <param name="color">The colour.</param>
    public void FillTriangle(Vector2 a, Vector2 b, Vector2 c, Color4 color)
    {
        ThrowIfNotDrawing();
        SpriteRecord record = NewRecord(SpriteRecordKind.Triangle, color);
        record.Points[0] = a;
        record.Points[1] = b;
        record.Points[2] = c;
        record.Points[3] = c;
        Records.Add(record);
    }

    /// <summary>Fills a convex quadrilateral (corners in order around it).</summary>
    /// <param name="a">The first corner.</param>
    /// <param name="b">The second corner.</param>
    /// <param name="c">The third corner.</param>
    /// <param name="d">The fourth corner.</param>
    /// <param name="color">The colour.</param>
    public void FillQuad(Vector2 a, Vector2 b, Vector2 c, Vector2 d, Color4 color)
    {
        ThrowIfNotDrawing();
        SpriteRecord record = NewRecord(SpriteRecordKind.Quad, color);
        record.Points[0] = a;
        record.Points[1] = b;
        record.Points[2] = c;
        record.Points[3] = d;
        Records.Add(record);
    }

    /// <summary>Fills a circle.</summary>
    /// <param name="center">The centre, in pixels.</param>
    /// <param name="radius">The radius, in pixels.</param>
    /// <param name="color">The colour.</param>
    /// <param name="segments">The number of segments (0 = chosen from the radius).</param>
    public void FillCircle(Vector2 center, float radius, Color4 color, int segments = 0)
    {
        ThrowIfNotDrawing();
        Records.Add(Circle(SpriteRecordKind.FillCircle, center, radius, color, 0f, segments));
    }

    /// <summary>Outlines a circle (the outline is centred on the radius).</summary>
    /// <param name="center">The centre, in pixels.</param>
    /// <param name="radius">The radius, in pixels.</param>
    /// <param name="color">The colour.</param>
    /// <param name="thickness">The thickness in pixels.</param>
    /// <param name="segments">The number of segments (0 = chosen from the radius).</param>
    public void DrawCircle(Vector2 center, float radius, Color4 color, float thickness = 1f, int segments = 0)
    {
        ThrowIfNotDrawing();
        Records.Add(Circle(SpriteRecordKind.CircleOutline, center, radius, color, thickness, segments));
    }

    /// <summary>Sends everything collected since <see cref="Begin" /> (one command): it replaces what the panel showed.</summary>
    /// <exception cref="InvalidOperationException">The batch is not drawing.</exception>
    public void End()
    {
        ThrowIfNotDrawing();
        drawing = false;
        OnEnd();
    }

    /// <summary>The segments of a circle: the count given when above 2, else chosen from the radius (12 to 96).</summary>
    /// <param name="radius">The radius.</param>
    /// <param name="segments">The count asked for.</param>
    /// <returns>The segments.</returns>
    internal static int SegmentsFor(float radius, int segments) => segments > 2 ? segments : Math.Clamp((int)(radius * 0.75f), 12, 96);

    private static void SetCorners(ref SpriteRecord record, RectangleF rectangle)
    {
        record.Points[0] = new Vector2(rectangle.Left, rectangle.Top);
        record.Points[1] = new Vector2(rectangle.Right, rectangle.Top);
        record.Points[2] = new Vector2(rectangle.Right, rectangle.Bottom);
        record.Points[3] = new Vector2(rectangle.Left, rectangle.Bottom);
    }

    private SpriteRecord NewRecord(SpriteRecordKind kind, Color4 color) => new SpriteRecord
    {
        Kind = kind,
        Color = color,
        Scale = Vector2.One,
        Transform = transforms.Peek(),
    };

    private void AddTextured(SpriteRecordKind kind, object texture, RectangleF destination, RectangleF source, Color4 tint)
    {
        SpriteRecord record = NewRecord(kind, tint);
        record.Texture = texture;
        record.Dest = destination;
        record.Source = source;
        SetCorners(ref record, destination);
        Records.Add(record);
    }

    private void AddRotated(SpriteRecordKind kind, object texture, Vector2 position, RectangleF source, Color4 tint, float rotation, Vector2 origin, Vector2 scale)
    {
        Matrix3x2 local = Matrix3x2.CreateTranslation(-origin) * Matrix3x2.CreateScale(scale) * Matrix3x2.CreateRotation(rotation) * Matrix3x2.CreateTranslation(position);
        SpriteRecord record = NewRecord(kind, tint);
        record.Texture = texture;
        record.Dest = new RectangleF(position.X, position.Y, source.Width, source.Height);
        record.Source = source;
        record.Rotation = rotation;
        record.Origin = origin;
        record.Scale = scale;
        record.Points[0] = Vector2.Transform(Vector2.Zero, local);
        record.Points[1] = Vector2.Transform(new Vector2(source.Width, 0), local);
        record.Points[2] = Vector2.Transform(new Vector2(source.Width, source.Height), local);
        record.Points[3] = Vector2.Transform(new Vector2(0, source.Height), local);
        Records.Add(record);
    }

    private SpriteRecord Circle(SpriteRecordKind kind, Vector2 center, float radius, Color4 color, float thickness, int segments)
    {
        SpriteRecord record = NewRecord(kind, color);
        record.Points[0] = center;
        record.Dest = new RectangleF(center.X - radius, center.Y - radius, 2f * radius, 2f * radius);
        record.Thickness = thickness;
        record.Segments = SegmentsFor(radius, segments);
        return record;
    }

    private void ThrowIfNotDrawing()
    {
        if (!drawing) throw new InvalidOperationException("Call Begin first.");
    }

    /// <summary>Called by <see cref="End" /> with the list in <see cref="Records" /> (and <see cref="Panel" />, <see cref="Blend" />, <see cref="UseNearestFiltering" />): sends it.</summary>
    partial void OnEnd();
}
