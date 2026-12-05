using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests;

/// <summary>
/// Transitions between two layers of a session (the reference crate's layer transitions): the
/// planes' formulas on the incoming layer (dissolve, wipes of every shape, fade through a colour),
/// whole-pixel slides and pushes, fractions fixed or following the session's time.
/// </summary>
public class DrawingSessionLayerTransitionTests
{
    private static readonly Size Frame = new Size(100, 60);

    private static Rgba32 At(byte[] rgba, int x, int y) => TestAssets.PixelAt(rgba, Frame.Width, x, y);

    [Fact]
    public void A_push_moves_both_layers()
    {
        //Arrange - B blue on its left half only; A red with a green right half
        using var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = Frame, LayerOpacity = 255, BackgroundFillColor = Color.Black });
        session.AddLayer("A", Color.FromRgb(255, 0, 0));
        session.DrawRectangle(0, 0, 50, 60, filled: true);
        session.DrawRectangle(50, 0, 50, 60, filled: true, color: Color.FromRgb(0, 255, 0));
        session.ActiveLayer = session.AddLayer("B", Color.FromRgb(0, 0, 255));
        session.DrawRectangle(0, 0, 100, 60, filled: true);
        session.SetLayerTransition("A", "B", DrawingTransition.Push(DrawingTransitionDirection.Left), 0.3f);

        //Act
        byte[] frame = session.ExportPixels(Frame);

        //Assert - A moved 30 pixels left (its green half now starts at 20), B entered from the right edge
        At(frame, 10, 30).Should().Be(new Rgba32(255, 0, 0, 255));
        At(frame, 25, 30).Should().Be(new Rgba32(0, 255, 0, 255));
        At(frame, 80, 30).Should().Be(new Rgba32(0, 0, 255, 255));
    }

}
