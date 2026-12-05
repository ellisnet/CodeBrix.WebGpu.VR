using System.IO;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;

public class TextureLoadOptionsTests
{
    private static byte[] Png(int width, int height)
    {
        using var image = new Image<Rgba32>(width, height, new Rgba32(200, 120, 40, 255));
        using var stream = new MemoryStream();
        image.SaveAsPng(stream);
        return stream.ToArray();
    }

    [Fact]
    public void MaxSize_halves_an_encoded_image_until_it_fits()
    {
        //Arrange
        using VrSession vr = VrSession.OpenHeadless(new HeadlessOptions());
        byte[] png = Png(64, 32);

        //Act
        GpuTexture fitted = vr.Graphics.CreateTextureFromEncoded(png, new TextureLoadOptions { MaxSize = 16 });
        GpuTexture whole = vr.Graphics.CreateTextureFromEncoded(png);
        GpuTexture data = vr.Graphics.CreateTextureFromEncoded(png, new TextureLoadOptions { MaxSize = 20, ColorSpace = TextureColorSpace.Linear });

        //Assert
        (fitted.Width, fitted.Height).Should().Be((16, 8));
        (whole.Width, whole.Height).Should().Be((64, 32));
        (data.Width, data.Height, data.ColorSpace).Should().Be((16, 8, TextureColorSpace.Linear));
    }
}
