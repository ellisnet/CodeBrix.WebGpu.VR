using System;
using CodeBrix.Imaging;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests;

public class DrawingSessionImageFactoryTests
{

    [Fact]
    public void CreateForImage_rejects_null_bytes()
    {
        //Arrange
        Action act = () => DrawingSession.CreateForImage((byte[])null, CalibrationSizing.DeriveFromBackgroundImage);

        //Act + Assert
        act.Should().Throw<ArgumentNullException>();
    }

    [Fact]
    public void CreateForImage_rejects_undecodable_bytes()
    {
        //Arrange
        Action act = () => DrawingSession.CreateForImage(
            new byte[] { 9, 9, 9 }, CalibrationSizing.DeriveFromBackgroundImage);

        //Act + Assert
        act.Should().Throw<ArgumentException>();
    }

    [Fact]
    public void DefaultExportSize_falls_back_to_calibration_size()
    {
        //Arrange
        using var session = new DrawingSession(new DrawingSessionOptions
        {
            CalibrationSize = new Size(800, 600),
        });

        //Act + Assert
        session.DefaultExportSize.Should().Be(new Size(800, 600));
    }

}
