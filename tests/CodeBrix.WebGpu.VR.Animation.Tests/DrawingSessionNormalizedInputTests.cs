using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Models;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests;

public class DrawingSessionNormalizedInputTests
{

    [Fact]
    public void Normalized_press_without_layers_is_ignored()
    {
        //Arrange
        using var session = new DrawingSession();

        //Act + Assert
        session.PointerPressedNormalized(0.5f, 0.5f).Should().BeFalse();
    }

    [Fact]
    public void Normalized_input_respects_non_square_calibration_spaces()
    {
        //Arrange - a 4:3 drawing space
        var session = new DrawingSession(new DrawingSessionOptions
        {
            CalibrationSize = new Size(800, 600),
        });
        session.AddLayer("Ink", DrawingColors.Red);

        //Act
        session.PointerPressedNormalized(0.5f, 0.5f);
        session.PointerReleased();

        //Assert
        StrokePoint center = session.ActiveLayer.GetStrokes()[0].GetPoints()[0];
        center.X.Should().Be(400);
        center.Y.Should().Be(300);
        session.Dispose();
    }
}
