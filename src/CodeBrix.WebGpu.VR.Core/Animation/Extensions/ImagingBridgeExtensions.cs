using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;

namespace CodeBrix.WebGpu.VR.Animation.Extensions;

/// <summary>
/// Extension methods that bridge the rendering backend's image types to CodeBrix.Imaging
/// <see cref="Image{TPixel}"/> instances, so a drawing produced by this library can flow
/// into any CodeBrix.Imaging processing pipeline (resize, crop, format conversion, etc.).
/// </summary>
public static class ImagingBridgeExtensions
{

    /// <summary>
    /// Renders the completed drawing of a <see cref="DrawingSession"/> directly to a
    /// CodeBrix.Imaging <see cref="Image{TPixel}"/> with <see cref="Rgba32"/> pixels.
    /// </summary>
    /// <param name="session">The drawing session to export.</param>
    /// <param name="outputSize">The pixel size of the image to produce.</param>
    /// <param name="includeBackground">When <c>true</c> (the default), the background renders behind the layers.</param>
    /// <returns>A new <see cref="Image{TPixel}"/> that the caller must dispose.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="session"/> is null.</exception>
    public static Image<Rgba32> ExportImagingImage(this DrawingSession session, DrawingSizeI outputSize, bool includeBackground = true)
    {
        if (session == null) { throw new ArgumentNullException(nameof(session)); }

        byte[] rgba = session.ExportPixels(outputSize, includeBackground);
        return Image.LoadPixelData<Rgba32>(rgba, outputSize.Width, outputSize.Height, null);
    }

    /// <summary>
    /// Renders the completed drawing of a <see cref="DrawingSession"/> directly to a
    /// CodeBrix.Imaging <see cref="Image{TPixel}"/> with <see cref="Rgba32"/> pixels.
    /// </summary>
    /// <param name="session">The drawing session to export.</param>
    /// <param name="outputSize">The pixel size of the image to produce.</param>
    /// <param name="includeBackground">When <c>true</c> (the default), the background renders behind the layers.</param>
    /// <returns>A new <see cref="Image{TPixel}"/> that the caller must dispose.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="session"/> is null.</exception>
    public static Image<Rgba32> ExportImagingImage(this DrawingSession session, Size outputSize, bool includeBackground = true)
    {
        if (session == null) { throw new ArgumentNullException(nameof(session)); }

        byte[] rgba = session.ExportPixels(outputSize, includeBackground);
        return Image.LoadPixelData<Rgba32>(rgba, outputSize.Width, outputSize.Height, null);
    }
}
