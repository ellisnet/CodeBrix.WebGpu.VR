using System;
using System.Drawing;
using System.Numerics;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;

/// <summary>Headless sessions WITH a GPU (synthetic optics, small eyes); tests skip on a machine without one.</summary>
internal static class GpuSession
{
    /// <summary>A headless GPU session of <paramref name="eye"/> pixels a side, or a skip.</summary>
    public static VrSession Open(int eye = 256)
    {
        try
        {
            return VrSession.OpenHeadless(new HeadlessOptions { Gpu = true, EyeSize = new Size(eye, eye), RenderScale = 1f });
        }
        catch (VrException ex)
        {
            Assert.Skip("No GPU on this machine: " + ex.Message);
            return null;
        }
    }

    /// <summary>A frame with the head at the room origin looking ahead.</summary>
    public static ScriptedFrame Ahead() => new ScriptedFrame { HeadRoom = new Pose(Quaternion.Identity, Vector3.Zero), HeadPositionTracked = true };

    /// <summary>
    /// Steps until <paramref name="done"/> (for at most 60 s of wall time - a loaded machine uploads slowly - sleeping a
    /// little between steps so loading threads run).
    /// </summary>
    public static bool StepUntil(VrSession vr, Func<bool> done)
    {
        ScriptedFrame frame = Ahead();
        System.Diagnostics.Stopwatch clock = System.Diagnostics.Stopwatch.StartNew();
        while (clock.Elapsed.TotalSeconds < 60)
        {
            vr.Step(frame);
            if (done())
            {
                return true;
            }

            System.Threading.Thread.Sleep(3);
        }

        return false;
    }

    /// <summary>The RGBA of the left eye's pixel at (x, y) as fractions of the image.</summary>
    public static byte[] LeftPixel(RgbaImage image, float fx, float fy)
    {
        int x = (int)(fx * image.Width);
        int y = (int)(fy * image.Height);
        int i = (y * image.Width + x) * 4;
        return new[] { image.Pixels[i], image.Pixels[i + 1], image.Pixels[i + 2], image.Pixels[i + 3] };
    }
}
