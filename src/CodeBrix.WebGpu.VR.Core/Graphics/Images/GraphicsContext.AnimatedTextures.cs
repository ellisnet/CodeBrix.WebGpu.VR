using System;
using System.Collections.Generic;
using System.IO;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Graphics.Loading;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>Animated textures.</summary>
public sealed partial class GraphicsContext
{
    /// <summary>
    /// Creates an animated texture from an image file: every frame of an animated GIF or JPEG XL (or of any multi-frame
    /// image CodeBrix.Imaging decodes), with the file's frame durations. A single-frame image becomes a one-frame
    /// animation. Decoded here; every frame is uploaded natively once.
    /// </summary>
    /// <param name="path">The file.</param>
    /// <param name="options">The options (null for the defaults: looping, sRGB, no mipmaps).</param>
    /// <returns>The animated texture.</returns>
    /// <exception cref="FileNotFoundException">The file does not exist.</exception>
    /// <exception cref="InvalidDataException">The file is not an image CodeBrix.Imaging can decode.</exception>
    public AnimatedTexture CreateAnimatedTexture(string path, AnimatedTextureOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(path);
        ThrowIfClosed();
        if (!File.Exists(path)) throw new FileNotFoundException("The image file does not exist.", path);
        options ??= new AnimatedTextureOptions();
        using Image<Rgba32> image = TextureDecoder.DecodeFrames(File.ReadAllBytes(path), "'" + path + "'");
        return FromImage(image, options, options.Label ?? Path.GetFileName(path));
    }

    /// <summary>Creates an animated texture from an encoded image in a stream (see <see cref="CreateAnimatedTexture(string, AnimatedTextureOptions)" />).</summary>
    /// <param name="stream">The stream (read to its end).</param>
    /// <param name="options">The options, or null.</param>
    /// <returns>The animated texture.</returns>
    /// <exception cref="InvalidDataException">The data is not an image CodeBrix.Imaging can decode.</exception>
    public AnimatedTexture CreateAnimatedTexture(Stream stream, AnimatedTextureOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(stream);
        ThrowIfClosed();
        options ??= new AnimatedTextureOptions();
        using MemoryStream copy = new MemoryStream();
        stream.CopyTo(copy);
        using Image<Rgba32> image = TextureDecoder.DecodeFrames(copy.ToArray(), "The stream");
        return FromImage(image, options, options.Label);
    }

    /// <summary>
    /// Creates an animated texture from every frame of a CodeBrix.Imaging image you already have (GIF and JPEG XL timing
    /// is read from its frame metadata when the image was decoded from such a file). The image is not modified or
    /// disposed.
    /// </summary>
    /// <param name="image">The image.</param>
    /// <param name="options">The options, or null.</param>
    /// <returns>The animated texture.</returns>
    public AnimatedTexture CreateAnimatedTexture(Image image, AnimatedTextureOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(image);
        ThrowIfClosed();
        options ??= new AnimatedTextureOptions();
        if (image is Image<Rgba32> rgba)
        {
            return FromImage(rgba, options, options.Label);
        }

        using Image<Rgba32> converted = image.CloneAs<Rgba32>();
        return FromImage(converted, options, options.Label);
    }

    /// <summary>
    /// Creates an animated texture from separate, equally sized frames (the first frame of each image), shown for
    /// <see cref="AnimatedTextureOptions.FrameDurations" /> (or <see cref="AnimatedTextureOptions.DefaultFrameDuration" />).
    /// The frames are copied; the images are not disposed.
    /// </summary>
    /// <param name="frames">The frames (at least one).</param>
    /// <param name="options">The options, or null.</param>
    /// <returns>The animated texture.</returns>
    /// <exception cref="ArgumentException">There are no frames, or their sizes differ.</exception>
    public AnimatedTexture CreateAnimatedTexture(IReadOnlyList<Image> frames, AnimatedTextureOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(frames);
        ThrowIfClosed();
        if (frames.Count == 0) throw new ArgumentException("An animated texture needs at least one frame.", nameof(frames));
        options ??= new AnimatedTextureOptions();
        int width = frames[0].Width;
        int height = frames[0].Height;
        byte[] pixels = new byte[(long)width * height * 4 * frames.Count];
        TimeSpan[] durations = new TimeSpan[frames.Count];
        TimeSpan fallback = options.DefaultFrameDuration > TimeSpan.Zero ? options.DefaultFrameDuration : TimeSpan.FromMilliseconds(100);
        for (int index = 0; index < frames.Count; index++)
        {
            Image frame = frames[index] ?? throw new ArgumentException("Frame " + index + " is null.", nameof(frames));
            if (frame.Width != width || frame.Height != height)
            {
                throw new ArgumentException("Every frame must have the first frame's size: the first frame is " + width + " x " + height + ", frame " + index + " is " + frame.Width + " x " + frame.Height + ".", nameof(frames));
            }

            using Image<Rgba32> rgba = frame.CloneAs<Rgba32>();
            rgba.Frames.RootFrame.CopyPixelDataTo(new Span<byte>(pixels, index * width * height * 4, width * height * 4));
            TimeSpan duration = options.FrameDurations != null && options.FrameDurations.Length > 0 ? options.FrameDurations[Math.Min(index, options.FrameDurations.Length - 1)] : fallback;
            durations[index] = duration > TimeSpan.Zero ? duration : fallback;
        }

        return Create(pixels, width, height, durations, options, options.Label);
    }

    private AnimatedTexture FromImage(Image<Rgba32> image, AnimatedTextureOptions options, string label)
    {
        int width = image.Width;
        int height = image.Height;
        int count = image.Frames.Count;
        byte[] pixels = new byte[(long)width * height * 4 * count];
        for (int index = 0; index < count; index++)
        {
            image.Frames[index].CopyPixelDataTo(new Span<byte>(pixels, index * width * height * 4, width * height * 4));
        }

        return Create(pixels, width, height, AnimatedTexture.ReadDurations(image, options), options, label);
    }

    private unsafe AnimatedTexture Create(byte[] pixels, int width, int height, TimeSpan[] durations, AnimatedTextureOptions options, string label)
    {
        NImageDesc desc = new NImageDesc
        {
            Size = (uint)sizeof(NImageDesc),
            Width = (uint)width,
            Height = (uint)height,
            Format = 0,
            ColorSpace = options.ColorSpace == TextureColorSpace.Srgb ? 0u : 1u,
            Mipmaps = Interop.Native.Flag(options.Mipmaps),
            Premultiply = Interop.Native.Flag(options.PremultiplyAlpha),
        };
        float[] seconds = new float[durations.Length];
        for (int index = 0; index < seconds.Length; index++) seconds[index] = (float)durations[index].TotalSeconds;
        ulong handle;
        fixed (byte* p = pixels)
        fixed (float* d = seconds)
        {
            NativeCall.Check(NativeMethods.cbhmd_animated_texture_create(Session.Native, &desc, (uint)durations.Length, p, (ulong)pixels.Length, d, (uint)options.LoopMode, out handle), "Creating an animated texture");
        }

        AnimatedTexture texture = new AnimatedTexture(Session, handle, label);
        texture.InitializeFrames(width, height, durations, options.LoopMode);
        return texture;
    }
}
