using System;
using System.IO;
using CodeBrix.Imaging;
using CodeBrix.Imaging.Formats.Png;
using CodeBrix.Imaging.PixelFormats;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;

/// <summary>
/// Capture PNGs of the feature tests, written ONLY when the environment variable CODEBRIX_VR_CAPTURE_DIR names a
/// folder (tests never write anywhere else), and pixel measures of captured eye images.
/// </summary>
internal static class Captures
{
    /// <summary>The capture folder, or null when CODEBRIX_VR_CAPTURE_DIR is not set.</summary>
    public static string Folder
    {
        get
        {
            string named = Environment.GetEnvironmentVariable("CODEBRIX_VR_CAPTURE_DIR");
            return string.IsNullOrWhiteSpace(named) ? null : named;
        }
    }

    /// <summary>Captures both eyes side by side and writes them as <paramref name="name"/> when a folder is named.</summary>
    /// <param name="vr">The session.</param>
    /// <param name="name">The file name (a .png).</param>
    /// <returns>The path written, or null.</returns>
    public static string Save(VrSession vr, string name) => Save(vr.CaptureEyes(EyeSelection.SideBySide), name);

    /// <summary>Writes an image as <paramref name="name"/> when a folder is named.</summary>
    /// <param name="image">The image.</param>
    /// <param name="name">The file name (a .png).</param>
    /// <returns>The path written, or null.</returns>
    public static string Save(RgbaImage image, string name)
    {
        string folder = Folder;
        if (folder == null)
        {
            return null;
        }

        Directory.CreateDirectory(folder);
        string path = Path.Combine(folder, name);
        using (Image<Rgba32> png = Image.LoadPixelData<Rgba32>(image.Pixels, image.Width, image.Height, PngFormat.Instance))
        {
            png.SaveAsPng(path);
        }

        return path;
    }

    /// <summary>The mean of (R + G + B) / 3 over a rectangle of the image given as fractions (0..1).</summary>
    public static double Mean(RgbaImage image, float x0, float y0, float x1, float y1) => MeanChannel(image, x0, y0, x1, y1, -1);

    /// <summary>The mean of one channel (0 R, 1 G, 2 B; -1 the grey mean) over a rectangle given as fractions.</summary>
    public static double MeanChannel(RgbaImage image, float x0, float y0, float x1, float y1, int channel)
    {
        int left = (int)(x0 * image.Width);
        int right = Math.Max(left + 1, (int)(x1 * image.Width));
        int top = (int)(y0 * image.Height);
        int bottom = Math.Max(top + 1, (int)(y1 * image.Height));
        double sum = 0;
        int count = 0;
        for (int y = top; y < bottom; y++)
        {
            for (int x = left; x < right; x++)
            {
                int i = ((y * image.Width) + x) * 4;
                sum += channel < 0 ? (image.Pixels[i] + image.Pixels[i + 1] + image.Pixels[i + 2]) / 3.0 : image.Pixels[i + channel];
                count++;
            }
        }

        return sum / count;
    }

    /// <summary>The largest difference of any channel of any pixel between two images of the same size.</summary>
    public static int MaxDifference(RgbaImage a, RgbaImage b)
    {
        int most = 0;
        for (int i = 0; i < a.Pixels.Length; i++)
        {
            most = Math.Max(most, Math.Abs(a.Pixels[i] - b.Pixels[i]));
        }

        return most;
    }
}
