using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Extensions;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Extensions;

public class ImagingBridgeExtensionsTests
{

    [Fact]
    public void ExportImagingImage_rejects_null_session()
    {
        //Arrange
        Action act = () => ((DrawingSession)null).ExportImagingImage(new DrawingSizeI(10, 10));

        //Act + Assert
        act.Should().Throw<ArgumentNullException>();
    }

    [Fact]
    public void ExportImagingImage_renders_session_to_imaging_image()
    {
        //Arrange
        using var session = new DrawingSession();
        session.BackgroundFillColor = Color.White;
        session.AddLayer("Pain", DrawingColors.Red);

        //Act
        using Image<Rgba32> image = session.ExportImagingImage(new DrawingSizeI(64, 64));

        //Assert
        image.Width.Should().Be(64);
        image.Height.Should().Be(64);
        image[32, 32].R.Should().Be((byte)255);
    }
}
