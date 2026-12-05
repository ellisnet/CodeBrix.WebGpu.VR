using System.Drawing;
using System.Numerics;
using System.Runtime.CompilerServices;
using CodeBrix.WebGpu.VR.Graphics.Text;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>What a <see cref="SpriteRecord" /> draws. The numeric values are the native sprite record's kinds.</summary>
internal enum SpriteRecordKind
{
    /// <summary>A region of a <see cref="GpuTexture" />: <see cref="SpriteRecord.Source" /> mapped onto the corners.</summary>
    Textured = 0,

    /// <summary>The current frame of an <see cref="AnimatedTexture" /> (the frame follows native time): the whole frame mapped onto the corners.</summary>
    Animated = 1,

    /// <summary>A filled rectangle (<see cref="SpriteRecord.Dest" />; the corners hold it too).</summary>
    FillRectangle = 2,

    /// <summary>A rectangle's outline inside <see cref="SpriteRecord.Dest" />, <see cref="SpriteRecord.Thickness" /> wide (already at most half the smaller side).</summary>
    RectangleOutline = 3,

    /// <summary>A line from corner 0 to corner 1, <see cref="SpriteRecord.Thickness" /> wide (never of length 0).</summary>
    Line = 4,

    /// <summary>A filled triangle: corners 0, 1, 2 (corner 3 repeats corner 2).</summary>
    Triangle = 5,

    /// <summary>A filled convex quadrilateral: corners 0 to 3 in order around it.</summary>
    Quad = 6,

    /// <summary>A filled circle: centre in corner 0, <see cref="SpriteRecord.Dest" /> its bounding square (the radius is half its width), <see cref="SpriteRecord.Segments" /> segments.</summary>
    FillCircle = 7,

    /// <summary>A circle's outline centred on the radius: as <see cref="FillCircle" />, <see cref="SpriteRecord.Thickness" /> wide.</summary>
    CircleOutline = 8,

    /// <summary>Text: <see cref="SpriteRecord.Text" /> in <see cref="SpriteRecord.Font" /> at <see cref="SpriteRecord.TextSize" />, its origin (the first line's pen start, on its baseline) in corner 0.</summary>
    Text = 9,
}

/// <summary>The four corners of a <see cref="SpriteRecord" />, in panel pixels before its transform.</summary>
[InlineArray(4)]
internal struct SpritePoints
{
    private Vector2 element;
}

/// <summary>
/// One call of a <see cref="SpriteBatch" />, as the native side draws it into the panel's picture: the fields mirror the
/// native sprite record. Every position is in panel pixels (origin top-left, y down) BEFORE <see cref="Transform" />, the
/// top of the batch's transform stack at the call. The kind says which fields are used; the others are zero (or null).
/// </summary>
internal struct SpriteRecord
{
    /// <summary>What it draws.</summary>
    public SpriteRecordKind Kind;

    /// <summary>The texture: a <see cref="GpuTexture" /> (<see cref="SpriteRecordKind.Textured" />), an <see cref="AnimatedTexture" /> (<see cref="SpriteRecordKind.Animated" />), or null.</summary>
    public object Texture;

    /// <summary>The destination rectangle (x, y, width, height): a plain draw's or a rectangle's; for a rotated draw the position and the source's size; a circle's bounding square.</summary>
    public RectangleF Dest;

    /// <summary>The source rectangle in texels (x, y, width, height): the region given, or the whole texture (or frame).</summary>
    public RectangleF Source;

    /// <summary>
    /// The corners. For a texture: top-left, top-right, bottom-right, bottom-left of the source as placed (the rotation,
    /// origin and scale already applied, as source A's batch places them); for a shape: as its kind says.
    /// </summary>
    public SpritePoints Points;

    /// <summary>The tint (textures) or the colour (shapes and text).</summary>
    public Color4 Color;

    /// <summary>A rotated draw's clockwise rotation in radians (y points down); 0 otherwise. Already applied to the corners.</summary>
    public float Rotation;

    /// <summary>A rotated draw's pivot within the region, in texels from its top-left corner. Already applied to the corners.</summary>
    public Vector2 Origin;

    /// <summary>A rotated draw's scale; (1, 1) otherwise. Already applied to the corners.</summary>
    public Vector2 Scale;

    /// <summary>The line or outline thickness in pixels.</summary>
    public float Thickness;

    /// <summary>A circle's segments (already resolved: 3 or more).</summary>
    public int Segments;

    /// <summary>The batch's transform at the call (applied to every position).</summary>
    public Matrix3x2 Transform;

    /// <summary>The font of a text record.</summary>
    public Font Font;

    /// <summary>The size of a text record, in pixels per em.</summary>
    public float TextSize;

    /// <summary>The text of a text record.</summary>
    public string Text;
}
