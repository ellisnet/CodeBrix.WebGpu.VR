using System;
using System.Threading;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Images;

namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>
/// The water a <see cref="WaterRefraction"/> or a <see cref="WaterReflection"/> is seen through: a
/// <see cref="RippleField"/> (a formula of the time, evaluated per pixel with the same arithmetic as
/// its height and slope queries) or a HEIGHT PICTURE (a picture's red channel). Its coordinates are
/// the layer's DRAWING space - calibrated units under the camera at the layer's parallax (the
/// layer's own transform does not move the water unless the refraction or reflection follows the
/// layer) - so one field can serve one layer's refraction and another layer's reflection and both
/// line up. Both kinds are exact in time: seeking shows exactly the water playing shows. Immutable.
/// </summary>
public sealed class WaterSource
{
    private static long s_lastId;
    private readonly byte[] _red;

    private WaterSource(WaterSourceKind kind, RippleField field, byte[] red, int width, int height, RectangleF place, float heightScale)
    {
        Kind = kind;
        Field = field;
        _red = red;
        PictureWidth = width;
        PictureHeight = height;
        Place = place;
        Height = heightScale;
        Id = Interlocked.Increment(ref s_lastId);
    }

    //A process-wide identity (what a layer's cache stamp records of its water)
    internal long Id { get; }

    //A height picture's red channel as given (Picture kind; null otherwise); a live picture's as it is now
    internal byte[] RedChannel => Live == null ? _red : RedOf(Live.ToRgba(), Live.Width * Live.Height);

    //The live picture a height picture follows (VR; null for a copied picture)
    internal LivePicture Live { get; private set; }

    private static byte[] RedOf(byte[] rgba, int count)
    {
        var red = new byte[count];
        for (int i = 0; i < red.Length; i++) { red[i] = rgba[i * 4]; }
        return red;
    }

    /// <summary>Water from a ripple field.</summary>
    /// <param name="field">The field.</param>
    /// <returns>The source.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="field"/> is null.</exception>
    public static WaterSource Ripples(RippleField field)
        => new WaterSource(WaterSourceKind.Ripples, field ?? throw new ArgumentNullException(nameof(field)), null, 0, 0, field.Place, 0f);

    /// <summary>
    /// Water from a HEIGHT PICTURE: heights from the picture's RED channel as stored (byte 128 = still
    /// water; 0 and 255 = <c>-height</c> and <c>+height</c>), stretched over <paramref name="place"/>
    /// (bilinear, clamped to its edge). The red channel is copied now; the picture may be disposed
    /// afterwards - except for a LIVE picture's (<see cref="LivePicture.ImageSource"/>, VR): that water FOLLOWS the
    /// picture's writes (on panels, in the drawing and in a look's refraction, as a live picture drawn as an image does;
    /// a render or export without a session takes the heights as they are at the call).
    /// </summary>
    /// <param name="picture">The height picture (only its red channel is read).</param>
    /// <param name="place">Where it lies, in the water's coordinates.</param>
    /// <param name="height">Water units at the channel's extremes.</param>
    /// <returns>The source.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="picture"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when the place is not a finite rectangle with an area, or the height is not finite.</exception>
    public static WaterSource Picture(ImageSource picture, RectangleF place, float height)
    {
        if (picture == null) { throw new ArgumentNullException(nameof(picture)); }
        if (!RippleField.IsUsablePlace(place))
        {
            throw new ArgumentException("A water picture's place must be a finite rectangle with an area (where the picture lies in the water's coordinates).", nameof(place));
        }
        if (!Single.IsFinite(height)) { throw new ArgumentException($"A water picture's height must be a finite number (it is {height}).", nameof(height)); }
        byte[] red = RedOf(picture.ToRgba(), picture.Width * picture.Height);
        return new WaterSource(WaterSourceKind.Picture, null, red, picture.Width, picture.Height, place, height) { Live = picture.Live };
    }

    /// <summary>What the water comes from.</summary>
    public WaterSourceKind Kind { get; }

    /// <summary>The ripple field (<see cref="WaterSourceKind.Ripples"/>); otherwise <c>null</c>.</summary>
    public RippleField Field { get; }

    /// <summary>Where the water lies, in the water's coordinates (a field's place, or the picture's place).</summary>
    public RectangleF Place { get; }

    /// <summary>A height picture's water units at the channel's extremes (0 for ripples).</summary>
    public float Height { get; }

    /// <summary>A height picture's width, pixels (0 for ripples).</summary>
    public int PictureWidth { get; }

    /// <summary>A height picture's height, pixels (0 for ripples).</summary>
    public int PictureHeight { get; }

    //True when both read the same water (the same field or the same picture)
    internal bool SameWaterAs(WaterSource other)
        => other != null && Kind == other.Kind && ReferenceEquals(Field, other.Field) && ReferenceEquals(_red, other._red)
            && ReferenceEquals(Live, other.Live) && Place.Equals(other.Place) && Height.Equals(other.Height);

    //The water for one time: a packed field, or the picture's taps
    internal WaterTap CreateTap(double seconds)
        => Kind == WaterSourceKind.Ripples
            ? new WaterTap(Field.Pack(seconds))
            : new WaterTap(RedChannel, PictureWidth, PictureHeight, Place, 2f * Height, 0.5f);

    /// <summary>
    /// Releases at once the copy of the source's picture the native library holds (uploaded once, the first time a drawing or a render
    /// named it; drawings already made keep their own). The object stays usable: naming it again uploads it again.
    /// (The contract mirrors a type that is not disposable, so this is an explicit member; without it the copy is
    /// released when the object is collected.)
    /// </summary>
    public void ReleaseNativeResources() => Native.DrawingNative.Current.Release(this);
}
