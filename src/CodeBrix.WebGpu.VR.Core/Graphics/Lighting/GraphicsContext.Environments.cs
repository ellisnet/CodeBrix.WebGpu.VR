using System;
using System.IO;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>Environments for image-based lighting, skyboxes and the water's reflection, and the default sky.</summary>
public sealed partial class GraphicsContext
{
    private readonly object defaultEnvironmentLock = new object();
    private EnvironmentMap defaultEnvironment;

    /// <summary>
    /// A procedural sky with the default <see cref="ProceduralSkyOptions"/>, made once per session at the first read
    /// (owned by the session: do not dispose it).
    /// </summary>
    public EnvironmentMap DefaultEnvironment
    {
        get
        {
            lock (defaultEnvironmentLock)
            {
                if (defaultEnvironment == null || defaultEnvironment.IsDisposed)
                {
                    defaultEnvironment = CreateProceduralSky();
                }

                return defaultEnvironment;
            }
        }
    }

    /// <summary>
    /// Builds an environment from an equirectangular (2:1 latitude-longitude) panorama file: Radiance <c>.hdr</c>
    /// (linear HDR, decoded by <see cref="RadianceHdrDecoder"/>; the usual HDRI download), or any other image
    /// CodeBrix.Imaging decodes (PNG, JPEG ...; treated as sRGB and linearised, so the light it gives is
    /// low-dynamic-range). OpenEXR is not supported. The panorama is decoded here and baked natively.
    /// </summary>
    /// <param name="path">The file.</param>
    /// <param name="options">The options (null for <see cref="EnvironmentOptions.Default" />).</param>
    /// <returns>The environment (dispose it).</returns>
    /// <exception cref="FileNotFoundException">The file does not exist.</exception>
    /// <exception cref="InvalidDataException">The file is not a readable image.</exception>
    public EnvironmentMap CreateEnvironment(string path, EnvironmentOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(path);
        ThrowIfClosed();
        if (!File.Exists(path)) throw new FileNotFoundException("The environment image does not exist.", path);
        return FromBytes(File.ReadAllBytes(path), options);
    }

    /// <summary>Builds an environment from a panorama in a stream (see <see cref="CreateEnvironment(string, EnvironmentOptions)" />).</summary>
    /// <param name="stream">The stream, positioned at the file's first byte (read to its end).</param>
    /// <param name="options">The options (null for the defaults).</param>
    /// <returns>The environment.</returns>
    /// <exception cref="InvalidDataException">The data is not a readable image.</exception>
    public EnvironmentMap CreateEnvironment(Stream stream, EnvironmentOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(stream);
        ThrowIfClosed();
        using MemoryStream copy = new MemoryStream();
        stream.CopyTo(copy);
        return FromBytes(copy.ToArray(), options);
    }

    /// <summary>Builds an environment from a linear equirectangular panorama in memory (for example from <see cref="RadianceHdrDecoder" />).</summary>
    /// <param name="panorama">The panorama (not modified).</param>
    /// <param name="options">The options (null for the defaults).</param>
    /// <returns>The environment.</returns>
    public unsafe EnvironmentMap CreateEnvironment(FloatImage panorama, EnvironmentOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(panorama);
        ThrowIfClosed();
        options ??= EnvironmentOptions.Default;
        float[] rgba = new float[panorama.Width * panorama.Height * 4];
        float[] rgb = panorama.Pixels;
        for (int source = 0, target = 0; source < rgb.Length; source += 3, target += 4)
        {
            rgba[target] = ToRadiance(rgb[source]);
            rgba[target + 1] = ToRadiance(rgb[source + 1]);
            rgba[target + 2] = ToRadiance(rgb[source + 2]);
            rgba[target + 3] = 1f;
        }

        NEnvironmentOptions n = Native(options);
        ulong handle;
        fixed (float* p = rgba)
        {
            NativeCall.Check(NativeMethods.cbhmd_environment_create(Session.Native, (uint)panorama.Width, (uint)panorama.Height, p, &n, out handle), "Creating an environment");
        }

        return new EnvironmentMap(Session, handle, options, false);
    }

    /// <summary>
    /// Builds an environment from a CodeBrix.Imaging image holding an equirectangular panorama (its first frame).
    /// Float pixel types (<c>RgbaVector</c>, <c>HalfVector4</c>) are taken as linear; every other pixel type is taken as
    /// sRGB-encoded and linearised. The image is not modified or disposed.
    /// </summary>
    /// <param name="panorama">The image.</param>
    /// <param name="options">The options (null for the defaults).</param>
    /// <returns>The environment.</returns>
    public EnvironmentMap CreateEnvironment(Image panorama, EnvironmentOptions options = null)
    {
        ArgumentNullException.ThrowIfNull(panorama);
        return CreateEnvironment(ToFloatImage(panorama), options);
    }

    /// <summary>
    /// Builds an analytic sky environment (gradient, ground, haze, sun glow and an optional sun disc) - the look of
    /// <see cref="DefaultEnvironment" />, with your parameters.
    /// </summary>
    /// <param name="sky">The sky (null for <see cref="ProceduralSkyOptions.Default" />).</param>
    /// <param name="options">The sizes (null for <see cref="EnvironmentOptions.Default" />).</param>
    /// <returns>The environment (dispose it).</returns>
    public unsafe EnvironmentMap CreateProceduralSky(ProceduralSkyOptions sky = null, EnvironmentOptions options = null)
    {
        ThrowIfClosed();
        sky ??= ProceduralSkyOptions.Default;
        options ??= EnvironmentOptions.Default;
        NProceduralSky p = new NProceduralSky
        {
            Size = (uint)sizeof(NProceduralSky),
            SunDirection = Interop.Native.FromVector3(sky.SunDirection),
            SunColor = Rgb(sky.SunColor),
            SunIntensity = sky.SunIntensity,
            SunAngularRadius = sky.SunAngularRadius,
            SunGlow = sky.SunGlow,
            Zenith = Rgb(sky.ZenithColor),
            Horizon = Rgb(sky.HorizonColor),
            Ground = Rgb(sky.GroundColor),
            Turbidity = sky.Turbidity,
            Intensity = sky.Intensity,
            Up = Interop.Native.FromVector3(sky.Up),
        };
        NEnvironmentOptions n = Native(options);
        NativeCall.Check(NativeMethods.cbhmd_environment_create_procedural(Session.Native, &p, &n, out ulong handle), "Creating a procedural sky");
        return new EnvironmentMap(Session, handle, options, true);
    }

    /// <summary>Converts an Imaging image to a linear float panorama.</summary>
    /// <param name="image">The image.</param>
    /// <returns>The panorama.</returns>
    internal static FloatImage ToFloatImage(Image image)
    {
        bool linear = image is Image<RgbaVector> || image is Image<HalfVector4>;
        Image<RgbaVector> vector = image as Image<RgbaVector>;
        Image<RgbaVector> converted = vector == null ? image.CloneAs<RgbaVector>() : null;
        try
        {
            Image<RgbaVector> source = vector ?? converted;
            int width = source.Width;
            int height = source.Height;
            RgbaVector[] pixels = new RgbaVector[width * height];
            source.Frames.RootFrame.CopyPixelDataTo(pixels);
            float[] rgb = new float[width * height * 3];
            for (int index = 0; index < pixels.Length; index++)
            {
                RgbaVector pixel = pixels[index];
                rgb[index * 3] = linear ? pixel.R : SrgbToLinear(pixel.R);
                rgb[(index * 3) + 1] = linear ? pixel.G : SrgbToLinear(pixel.G);
                rgb[(index * 3) + 2] = linear ? pixel.B : SrgbToLinear(pixel.B);
            }

            return new FloatImage(width, height, rgb);
        }
        finally
        {
            converted?.Dispose();
        }
    }

    private EnvironmentMap FromBytes(byte[] bytes, EnvironmentOptions options)
    {
        if (RadianceHdrDecoder.IsRadianceHdr(bytes))
        {
            return CreateEnvironment(RadianceHdrDecoder.Decode(bytes), options);
        }

        Image image;
        try
        {
            image = Image.Load(bytes);
        }
        catch (Exception ex) when (ex is not OutOfMemoryException)
        {
            throw new InvalidDataException("The environment image could not be decoded: " + ex.Message, ex);
        }

        using (image)
        {
            return CreateEnvironment(image, options);
        }
    }

    private static unsafe NEnvironmentOptions Native(EnvironmentOptions o) => new NEnvironmentOptions
    {
        Size = (uint)sizeof(NEnvironmentOptions),
        CubeSize = (uint)Math.Max(o.CubeSize, 0),
        IrradianceSize = (uint)Math.Max(o.IrradianceSize, 0),
        IrradianceSourceSize = (uint)Math.Max(o.IrradianceSourceSize, 0),
        PrefilteredSize = (uint)Math.Max(o.PrefilteredSize, 0),
        PrefilteredMipLevels = (uint)Math.Max(o.PrefilteredMipLevels, 0),
        SpecularSampleCount = (uint)Math.Max(o.SpecularSampleCount, 0),
        MaxSourceWidth = (uint)Math.Max(o.MaxSourceWidth, 0),
    };

    private static NVec3 Rgb(Color4 c) => new NVec3 { X = c.R, Y = c.G, Z = c.B };

    /// <summary>Clamps one linear sample into a radiance the half-float cubes hold (negative and NaN to 0, at most 65504).</summary>
    private static float ToRadiance(float linear) => linear > 0f ? Math.Min(linear, 65504f) : 0f;

    private static float SrgbToLinear(float value)
    {
        if (value <= 0.04045f) return Math.Max(value, 0f) / 12.92f;
        return MathF.Pow((Math.Min(value, 1f) + 0.055f) / 1.055f, 2.4f);
    }
}
