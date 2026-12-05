using System;
using System.Threading;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Images;

/// <summary>
/// A picture whose pixels CHANGE IN PLACE - a video frame, a camera image, a simulation's colours, the frames of a
/// <see cref="CodeBrix.WebGpu.VR.Animation.Painting.KeyframePlayer"/> - drawn on a panel without a new description
/// and a new upload of a new picture every time (not in CodeBrix.Imaging.Drawing: a VR addition). Its
/// <see cref="ImageSource"/> is a stand-in that goes wherever a picture goes (an image shape, the picture a stroke set
/// picks its colours from); a description names the live picture once, and every <see cref="Write"/> or
/// <see cref="WriteRegion"/> afterwards sends only the changed pixels to the native library, which keeps ONE texture
/// for the picture and updates it in place. The stand-in's pixels are this picture's buffer: what a write changes, an
/// export of the drawing shows.
/// <para>
/// WHAT FOLLOWS THE WRITES: everything a VR panel shows - the picture drawn as an image, as the colours a stroke set
/// picks, and as WATER heights (<see cref="Water.WaterSource.Picture"/> of the stand-in), in the drawing itself and in a
/// panel look's refraction (<see cref="SessionRenderOptions.Refraction"/>): each write draws the panels that show it
/// again, with no new description. A SYNCHRONOUS SERVICE - an export (<see cref="DrawingSession.ExportPng(Size, bool)"/>
/// and the other exports), a mask, an ownership map, a render without a session - takes the pixels AS THEY ARE AT THE
/// CALL: it renders one picture and returns, so a later write has nothing to change in it (the snapshot is uploaded
/// once per call and released with the picture).
/// </para>
/// </summary>
public sealed class LivePicture : IDisposable
{
    private static long s_lastId;
    private readonly byte[] _rgba;
    private readonly object _locker = new object();

    /// <summary>A live picture of this size, transparent until written.</summary>
    /// <param name="width">The width, pixels (1..16384).</param>
    /// <param name="height">The height, pixels (1..16384).</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a side is outside 1..16384.</exception>
    public LivePicture(int width, int height)
    {
        if (width < 1 || width > 16384) { throw new ArgumentOutOfRangeException(nameof(width)); }
        if (height < 1 || height > 16384) { throw new ArgumentOutOfRangeException(nameof(height)); }
        Width = width;
        Height = height;
        _rgba = new byte[width * height * 4];
        ImageSource = ImageSource.ForLive(this, _rgba, width, height);
    }

    /// <summary>The width, pixels.</summary>
    public int Width { get; }

    /// <summary>The height, pixels.</summary>
    public int Height { get; }

    /// <summary>The stand-in drawn wherever a picture goes; it always shows the picture's current pixels.</summary>
    public ImageSource ImageSource { get; }

    //A number unique to this picture in the process: the handle the native library keeps its texture by
    internal long Id { get; } = Interlocked.Increment(ref s_lastId);

    /// <summary>
    /// Raised after every write with the region written (the native link sends those pixels to the picture's texture).
    /// </summary>
    internal static event Action<LivePicture, Rectangle> Written;

    /// <summary>Replaces every pixel.</summary>
    /// <param name="rgba">Straight-alpha RGBA, rows top first; at least width x height x 4 bytes.</param>
    /// <exception cref="ArgumentException">Thrown when the buffer is too small.</exception>
    public void Write(ReadOnlySpan<byte> rgba) => WriteRegion(new Rectangle(0, 0, Width, Height), rgba);

    /// <summary>Replaces the pixels of a region.</summary>
    /// <param name="area">The region, whole pixels inside the picture.</param>
    /// <param name="rgba">The region's straight-alpha RGBA, rows top first; at least its width x height x 4 bytes.</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the region is empty or not inside the picture.</exception>
    /// <exception cref="ArgumentException">Thrown when the buffer is too small.</exception>
    public void WriteRegion(Rectangle area, ReadOnlySpan<byte> rgba)
    {
        if (area.Width < 1 || area.Height < 1 || area.X < 0 || area.Y < 0 || area.X + area.Width > Width || area.Y + area.Height > Height)
        {
            throw new ArgumentOutOfRangeException(nameof(area));
        }
        int row = area.Width * 4;
        if (rgba.Length < row * area.Height) { throw new ArgumentException("The buffer is shorter than the region's width x height x 4 bytes.", nameof(rgba)); }
        lock (_locker)
        {
            for (int y = 0; y < area.Height; y++)
            {
                rgba.Slice(y * row, row).CopyTo(_rgba.AsSpan((((area.Y + y) * Width) + area.X) * 4, row));
            }
        }
        Written?.Invoke(this, area);
    }

    /// <summary>A copy of the current pixels (straight-alpha RGBA, rows top first).</summary>
    /// <returns>The pixels.</returns>
    public byte[] ToRgba()
    {
        lock (_locker) { return (byte[])_rgba.Clone(); }
    }

    /// <summary>
    /// Releases at once every copy of the picture the native library holds: each VR session's live copy and any
    /// snapshot uploaded for a render (drawings already made keep showing what they last had). A picture collected
    /// without being disposed is let go the same way, later (at the next send of its sessions' changes, or by the
    /// finalizer of its snapshot).
    /// </summary>
    public void Dispose()
    {
        Native.DrawingNative.Current.Release(this);
    }
}
