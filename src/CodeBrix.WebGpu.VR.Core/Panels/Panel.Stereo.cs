using System;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// STEREO PANELS: a panel that shows a DIFFERENT picture to the left eye and to the right eye on the same rectangle,
/// so that what it shows seems to lie in front of or behind the panel's surface (as on a 3D television, or as a scene
/// seen through a window).
/// </summary>
/// <remarks>
/// <para>
/// THREE WAYS to give a panel its two pictures:
/// </para>
/// <list type="number">
/// <item><description>TWO PICTURES: <see cref="SetStereoPixels"/> (and <see cref="SetEyePixels"/> for one eye) - RGBA
/// pixels for each eye, made however the application likes.</description></item>
/// <item><description>TWO DRAWINGS: <see cref="AttachStereo"/> (or a <see cref="StereoPairPanel"/>) - a
/// <c>DrawingSession</c> per eye that the application builds to differ (for example by moving some parts of an
/// animated scene a little to the side in one of them); each eye is drawn again only when ITS drawing
/// changed.</description></item>
/// <item><description>ONE DRAWING DRAWN TWICE: <c>Attach(session, new StereoDrawingOptions { ... })</c> - the drawing is
/// drawn once per eye with the view stepped sideways, so each layer's PARALLAX becomes its depth (see
/// <see cref="StereoDrawingOptions"/> for the convention, the default and the comfort limit).</description></item>
/// </list>
/// <para>
/// WHAT STAYS THE SAME: placement and anchors, <see cref="Visible"/>, ray hits (they report the point on the panel's
/// SURFACE - for a drawing drawn twice, the point of the drawing as it is drawn without depth), a drawing's look options
/// (paint, dashes, effects, blend, opacity, water refraction: applied to both eyes alike) and wipes between drawings
/// (between two stereo drawings too: <see cref="AttachStereoWipe"/>, or <c>AttachWipe</c> with
/// <see cref="StereoDrawingOptions"/>). Text panels (<c>SetText</c>), textures (<c>SetTexture</c>), sprite lists and
/// <see cref="SetPixels"/> are ONE picture: giving one of them makes the panel mono again (they have no second picture
/// to give).
/// </para>
/// <para>
/// COST: both stereo rendering modes of the library show a stereo panel (a pass per eye: each eye binds its picture; one
/// multiview pass: a pipeline of its own samples the eye's picture). A panel's two pictures take twice the texture memory;
/// a drawing drawn twice costs two redraws, but only in frames where it changed - an unchanged stereo panel costs
/// nothing per frame, and a MONO panel costs exactly what it did. A consumer with only one view (a capture of one eye)
/// gets that eye's picture.
/// </para>
/// </remarks>
public sealed partial class Panel
{
    private StereoContent _stereoContent;

    /// <summary>What the panel shows each eye (<see cref="StereoContent.None"/>: one picture for both).</summary>
    public StereoContent StereoContent => _stereoContent;

    /// <summary>Whether the panel shows each eye its own picture.</summary>
    public bool IsStereo => _stereoContent != StereoContent.None;

    /// <summary>
    /// The panel's content becomes a picture PER EYE (form 1 of the stereo panels): <paramref name="left"/> for the left
    /// eye and <paramref name="right"/> for the right, both <paramref name="width"/> x <paramref name="height"/> RGBA8
    /// pixels in the convention of <see cref="SetPixels"/> (sRGB colour, straight alpha, rows top first,
    /// <paramref name="stride"/> bytes a row, 0 packed). With a dirty rectangle an eye's span holds only that rectangle and
    /// only it is uploaded. The pixels are copied before this returns (a command).
    /// </summary>
    /// <param name="left">The left eye's picture (or its dirty rectangle).</param>
    /// <param name="right">The right eye's picture (or its dirty rectangle).</param>
    /// <param name="width">The pictures' width, 1 to 8192.</param>
    /// <param name="height">The pictures' height, 1 to 8192.</param>
    /// <param name="leftDirty">The part of the left picture that changed, or null for all of it.</param>
    /// <param name="rightDirty">The part of the right picture that changed, or null for all of it.</param>
    /// <param name="stride">Bytes a row of both spans (0: packed).</param>
    /// <exception cref="VrException">The sizes do not fit (<see cref="VrStatus.InvalidArgument"/>) or the panel is
    /// destroyed (<see cref="VrStatus.InvalidHandle"/>).</exception>
    /// <example>
    /// <code>
    /// // Two pictures made by the application, the right one with its near things moved a little to the left:
    /// panel.SetStereoPixels(leftRgba, rightRgba, 512, 256);
    /// // Later only the right eye's top-left corner changes:
    /// panel.SetEyePixels(StereoEye.Right, cornerRgba, 512, 256, new PixelRect(0, 0, 64, 32));
    /// </code>
    /// </example>
    public unsafe void SetStereoPixels(ReadOnlySpan<byte> left, ReadOnlySpan<byte> right, int width, int height, PixelRect? leftDirty = null, PixelRect? rightDirty = null, int stride = 0)
    {
        CheckPictureSize(width, height, stride);
        NPixelRect l = Rect(leftDirty), r = Rect(rightDirty);
        OnOtherContent();
        fixed (byte* lp = left)
        fixed (byte* rp = right)
        {
            NativeCall.Check(
                NativeMethods.cbhmd_panel_pixels_stereo_set(session.Native, Handle, (uint)width, (uint)height, leftDirty.HasValue ? &l : null, lp, (ulong)left.Length,
                    rightDirty.HasValue ? &r : null, rp, (ulong)right.Length, (uint)stride),
                "Setting a stereo panel's pictures");
        }
        _stereoContent = StereoContent.Pictures;
    }

    /// <summary>
    /// Changes ONE eye's picture of a stereo panel (a command; the other eye's stays): as
    /// <see cref="SetStereoPixels"/> for that eye alone. On a panel that does not show stereo pictures of this size, the
    /// other eye starts transparent.
    /// </summary>
    /// <param name="eye">Which eye's picture.</param>
    /// <param name="rgba">The pixels (or the dirty rectangle's).</param>
    /// <param name="width">The pictures' width, 1 to 8192.</param>
    /// <param name="height">The pictures' height, 1 to 8192.</param>
    /// <param name="dirty">The part that changed, or null for all of it.</param>
    /// <param name="stride">Bytes a row (0: packed).</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="eye"/> is not defined.</exception>
    /// <exception cref="VrException">The sizes do not fit or the panel is destroyed.</exception>
    public unsafe void SetEyePixels(StereoEye eye, ReadOnlySpan<byte> rgba, int width, int height, PixelRect? dirty = null, int stride = 0)
    {
        if (!Enum.IsDefined(eye)) { throw new ArgumentOutOfRangeException(nameof(eye)); }
        CheckPictureSize(width, height, stride);
        if (rgba.IsEmpty) { throw new VrException(VrStatus.InvalidArgument, "An eye's picture needs its pixels."); }
        NPixelRect d = Rect(dirty);
        OnOtherContent();
        fixed (byte* p = rgba)
        {
            NPixelRect* rect = dirty.HasValue ? &d : null;
            int status = eye == StereoEye.Left
                ? NativeMethods.cbhmd_panel_pixels_stereo_set(session.Native, Handle, (uint)width, (uint)height, rect, p, (ulong)rgba.Length, null, null, 0, (uint)stride)
                : NativeMethods.cbhmd_panel_pixels_stereo_set(session.Native, Handle, (uint)width, (uint)height, null, null, 0, rect, p, (ulong)rgba.Length, (uint)stride);
            NativeCall.Check(status, "Setting a stereo panel's picture");
        }
        _stereoContent = StereoContent.Pictures;
    }

    // Something that is one picture (sprites) is shown now: what the panel showed of drawings is let go
    internal void OtherContentShown() => OnOtherContent();

    private static void CheckPictureSize(int width, int height, int stride)
    {
        if (width <= 0 || height <= 0 || stride < 0)
        {
            throw new VrException(VrStatus.InvalidArgument, "A panel picture's width and height must be above 0 and its stride 0 or more.");
        }
    }

    private static NPixelRect Rect(PixelRect? dirty)
    {
        if (!dirty.HasValue) { return default; }
        PixelRect d = dirty.Value;
        if (d.X < 0 || d.Y < 0 || d.Width <= 0 || d.Height <= 0)
        {
            throw new VrException(VrStatus.InvalidArgument, "The dirty rectangle must have a positive size inside the picture.");
        }
        return new NPixelRect { X = (uint)d.X, Y = (uint)d.Y, Width = (uint)d.Width, Height = (uint)d.Height };
    }
}

/// <summary>An eye of a stereo panel.</summary>
public enum StereoEye
{
    /// <summary>The left eye.</summary>
    Left = 0,

    /// <summary>The right eye.</summary>
    Right = 1,
}

/// <summary>What a panel shows each eye (<see cref="Panel.StereoContent"/>).</summary>
public enum StereoContent
{
    /// <summary>One picture for both eyes (a mono panel).</summary>
    None = 0,

    /// <summary>A picture per eye given as pixels (<see cref="Panel.SetStereoPixels"/>).</summary>
    Pictures = 1,

    /// <summary>A drawing per eye (<see cref="Panel.AttachStereo"/>).</summary>
    DrawingPair = 2,

    /// <summary>One drawing drawn per eye with its layers' parallax as depth (<see cref="StereoDrawingOptions"/>).</summary>
    DrawingWithDepth = 3,
}

/// <summary>How the clocks of a stereo pair of drawings run (<see cref="Panel.AttachStereo"/>).</summary>
public enum StereoClocks
{
    /// <summary>
    /// TOGETHER (the default): the right eye's drawing takes the LEFT eye's clock natively every frame, so the eyes never
    /// show different times - drive the left drawing's <c>Time</c> or <c>Playback</c> (one call drives both); what the
    /// right drawing's own clock says is ignored while it is shown so.
    /// </summary>
    Together = 0,

    /// <summary>SEPARATELY: each drawing runs its own clock (for pairs whose eyes are meant to differ in time).</summary>
    Separate = 1,
}
