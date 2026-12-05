using System;
using System.IO;
using CodeBrix.Imaging;
using CodeBrix.Imaging.Formats.Jxl;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.Imaging.Processing;

namespace CodeBrix.WebGpu.VR.Graphics.Loading;

/// <summary>
/// Decodes an encoded image with CodeBrix.Imaging to tightly packed RGBA8 pixels (rows top to bottom), straight
/// alpha: JPEG XL through a decoder that converts to sRGB for a 255-nit display (RGBA8 textures are taken as
/// sRGB-encoded), every other format through the default decoders; an image larger than the size limit is halved on
/// both sides until it fits. Used by the glTF loader (<see cref="GltfModelLoader" />).
/// </summary>
internal static class TextureDecoder
{
    private static readonly Configuration Decoding = CreateDecodingConfiguration();

    private static readonly JxlDecoder JxlTextureDecoder = new JxlDecoder { TargetColor = JxlTargetColor.Srgb, TargetDisplayLuminance = 255 };

    private static readonly JxlImageFormatDetector JxlDetector = new JxlImageFormatDetector();

    /// <summary>Decodes an image.</summary>
    /// <param name="encoded">The file bytes.</param>
    /// <param name="what">What is decoded (for messages).</param>
    /// <param name="maxSize">The largest side allowed (0: any); a larger image is halved until it fits.</param>
    /// <param name="width">The width in pixels.</param>
    /// <param name="height">The height in pixels.</param>
    /// <returns>The RGBA8 pixels, width x height x 4 bytes.</returns>
    /// <exception cref="InvalidDataException">The bytes are not an image CodeBrix.Imaging can decode.</exception>
    public static byte[] Decode(ReadOnlyMemory<byte> encoded, string what, int maxSize, out int width, out int height)
    {
        try
        {
            using Image<Rgba32> image = IsJpegXl(encoded.Span) ? DecodeJpegXl(encoded) : Image.Load<Rgba32>(Decoding, encoded.Span);
            if (maxSize > 0 && (image.Width > maxSize || image.Height > maxSize))
            {
                int targetWidth = image.Width;
                int targetHeight = image.Height;
                while ((targetWidth > maxSize || targetHeight > maxSize) && targetWidth > 1 && targetHeight > 1)
                {
                    targetWidth = Math.Max(1, targetWidth / 2);
                    targetHeight = Math.Max(1, targetHeight / 2);
                }

                image.Mutate(Decoding, context => context.Resize(targetWidth, targetHeight));
            }

            ImageFrame<Rgba32> frame = image.Frames.RootFrame;
            width = frame.Width;
            height = frame.Height;
            byte[] pixels = new byte[checked(width * height * 4)];
            frame.CopyPixelDataTo(pixels);
            return pixels;
        }
        catch (Exception exception) when (exception is not OutOfMemoryException)
        {
            throw new InvalidDataException("The image " + what + " could not be decoded: " + exception.Message, exception);
        }
    }

    /// <summary>Decodes every frame of an encoded image (an animated GIF or JPEG XL, or any image CodeBrix.Imaging reads).</summary>
    /// <param name="encoded">The file's bytes.</param>
    /// <param name="what">What it is, for the message.</param>
    /// <returns>The image (dispose it).</returns>
    /// <exception cref="InvalidDataException">The bytes are not a readable image.</exception>
    public static Image<Rgba32> DecodeFrames(byte[] encoded, string what)
    {
        try
        {
            return IsJpegXl(encoded) ? DecodeJpegXl(encoded) : Image.Load<Rgba32>(Decoding, encoded);
        }
        catch (Exception ex) when (ex is not OutOfMemoryException and not InvalidDataException)
        {
            throw new InvalidDataException(what + " is not an image CodeBrix.Imaging can decode: " + ex.Message, ex);
        }
    }

    private static bool IsJpegXl(ReadOnlySpan<byte> data) => JxlDetector.DetectFormat(data) != null;

    private static Image<Rgba32> DecodeJpegXl(ReadOnlyMemory<byte> encoded)
    {
        using MemoryStream stream = new MemoryStream(encoded.ToArray(), false);
        return JxlTextureDecoder.Decode<Rgba32>(Decoding, stream, default);
    }

    private static Configuration CreateDecodingConfiguration()
    {
        Configuration configuration = Configuration.Default.Clone();
        configuration.PreferContiguousImageBuffers = true;
        return configuration;
    }
}
