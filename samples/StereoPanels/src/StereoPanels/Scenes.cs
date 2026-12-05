using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using Color = CodeBrix.Imaging.Color;
using PointF = CodeBrix.Imaging.PointF;

namespace StereoPanels;

/// <summary>
/// The content of the panels: one LAYERED little scene - a starry sky far behind, hills, a ball travelling to and fro,
/// a frame on the surface and a diamond in front of it - as a 2D drawing (whose layers' parallax is their depth when it
/// is drawn per eye; each part is drawn on ITS layer - <c>ActiveLayer</c> - or it would take another layer's depth), as a hand-made pair of drawings (the same scene with each layer moved by hand per eye), and as a
/// pair of RGBA pictures.
/// </summary>
internal static class Scenes
{
    /// <summary>The drawings' calibrated size, units.</summary>
    public static readonly Size Calibration = new Size(640, 360);

    /// <summary>The layers: name, parallax (= depth when drawn per eye; 0 on the surface, negative in front).</summary>
    public static readonly (string Name, float Parallax)[] Layers =
    {
        ("sky", 2.0f),
        ("hills", 1.2f),
        ("ball", 0.6f),
        ("frame", 0f),
        ("diamond", -0.5f),
    };

    /// <summary>How long the ball takes to cross and come back, seconds.</summary>
    public const double Period = 4.0;

    /// <summary>
    /// The layered scene as one drawing. <paramref name="eyeShift"/> moves every layer by hand by its parallax times
    /// the shift (calibrated units; 0 for the drawing the library draws per eye itself).
    /// </summary>
    public static DrawingSession Build(float eyeShift = 0f, string eyeMark = null)
    {
        var s = new DrawingSession(new DrawingSessionOptions { CalibrationSize = Calibration, LayerOpacity = 255 });
        float Dx(float parallax) => eyeShift * parallax;

        DrawingLayer sky = s.AddLayer("sky", Color.White);
        sky.Parallax = Layers[0].Parallax;
        s.ActiveLayer = sky;
        float dx = Dx(sky.Parallax);
        s.DrawRectangle(-80 + dx, -20, 800, 400, color: Color.FromRgb(16, 22, 52), filled: true);
        var random = new Random(7);
        for (int i = 0; i < 70; i++)
        {
            s.DrawCircle(random.Next(-60, 700) + dx, random.Next(0, 230), 1.5f + (float)random.NextDouble() * 2f, color: Color.FromRgb(230, 232, 255), filled: true);
        }

        DrawingLayer hills = s.AddLayer("hills", Color.White);
        hills.Parallax = Layers[1].Parallax;
        s.ActiveLayer = hills;
        dx = Dx(hills.Parallax);
        for (int i = 0; i < 6; i++)
        {
            s.DrawCircle(-40 + i * 140 + dx, 400, 150 + (i % 2) * 40, color: Color.FromRgb(40, (byte)(110 + i * 12), 70), filled: true);
        }

        DrawingLayer ballLayer = s.AddLayer("ball", Color.White);
        ballLayer.Parallax = Layers[2].Parallax;
        s.ActiveLayer = ballLayer;
        dx = Dx(ballLayer.Parallax);
        DrawingShape ball = s.DrawCircle(120 + dx, 200, 34, color: Color.FromRgb(250, 150, 40), filled: true);
        var travel = new PointTrack { LoopMode = TrackLoopMode.PingPong };
        travel.Add(0, new PointF(0, 0), EasingKind.SineInOut);
        travel.Add(Period / 2, new PointF(400, 0), EasingKind.SineInOut);
        s.Animations.Bind(ball, AnimatedProperty.Position, travel);

        DrawingLayer frame = s.AddLayer("frame", Color.White);
        frame.Parallax = Layers[3].Parallax;
        s.ActiveLayer = frame;
        s.DrawRectangle(8, 8, 624, 344, thickness: 6, color: Color.FromRgb(240, 240, 240));
        if (eyeMark != null)
        {
            // A small mark that names the eye's own drawing (a pair: each eye sees its own).
            float x = eyeMark == "L" ? 24 : 600;
            s.DrawRectangle(x, 24, 16, 16, color: Color.FromRgb(255, 255, 255), filled: true);
        }

        DrawingLayer diamond = s.AddLayer("diamond", Color.White);
        diamond.Parallax = Layers[4].Parallax;
        s.ActiveLayer = diamond;
        dx = Dx(diamond.Parallax);
        s.DrawPolyline(new (float X, float Y)[] { (320 + dx, 140), (360 + dx, 180), (320 + dx, 220), (280 + dx, 180) }, color: Color.FromRgb(80, 230, 255), closed: true, filled: true);
        return s;
    }

    /// <summary>
    /// One eye's PICTURE (form 1): <paramref name="width"/> x <paramref name="height"/> RGBA - a backdrop of dots far
    /// behind, a red disc behind the surface, a white frame on it, a cyan bar in front - each moved sideways by its depth
    /// times <paramref name="shiftPixels"/> (negative for the left eye, positive for the right).
    /// </summary>
    public static byte[] Picture(int width, int height, float shiftPixels)
    {
        var p = new byte[width * height * 4];
        void Put(int x, int y, byte r, byte g, byte b)
        {
            if (x < 0 || y < 0 || x >= width || y >= height) { return; }
            int i = (y * width + x) * 4;
            p[i] = r; p[i + 1] = g; p[i + 2] = b; p[i + 3] = 255;
        }
        // Backdrop (depth 2): dark with a grid of dots.
        int back = (int)MathF.Round(shiftPixels * 2f);
        for (int y = 0; y < height; y++)
        {
            for (int x = 0; x < width; x++)
            {
                int u = x - back;
                bool dot = ((u % 24) + 24) % 24 < 3 && y % 24 < 3;
                Put(x, y, (byte)(dot ? 200 : 20), (byte)(dot ? 200 : 26), (byte)(dot ? 220 : 50));
            }
        }
        // A disc (depth 1).
        int disc = (int)MathF.Round(shiftPixels);
        int cx = width / 3 + disc, cy = height / 2, radius = height / 4;
        for (int y = cy - radius; y <= cy + radius; y++)
        {
            for (int x = cx - radius; x <= cx + radius; x++)
            {
                if ((x - cx) * (x - cx) + (y - cy) * (y - cy) <= radius * radius) { Put(x, y, 220, 50, 50); }
            }
        }
        // A frame on the surface (depth 0).
        for (int x = 0; x < width; x++)
        {
            for (int t = 0; t < 4; t++) { Put(x, t, 240, 240, 240); Put(x, height - 1 - t, 240, 240, 240); }
        }
        for (int y = 0; y < height; y++)
        {
            for (int t = 0; t < 4; t++) { Put(t, y, 240, 240, 240); Put(width - 1 - t, y, 240, 240, 240); }
        }
        // A bar in front (depth -0.5).
        int front = (int)MathF.Round(-shiftPixels * 0.5f);
        for (int y = height / 2 - 8; y < height / 2 + 8; y++)
        {
            for (int x = width * 2 / 3 - 40 + front; x < width * 2 / 3 + 40 + front; x++) { Put(x, y, 80, 230, 255); }
        }
        return p;
    }
}
