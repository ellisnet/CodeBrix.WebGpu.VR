using System;
using System.Linq;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Water;

/// <summary>Wave masks from functions, pictures and discs (ported from the WebPlatform graphics crate's water/tests.rs).</summary>
public class WaveMaskTests
{
    [Fact]
    public void FromPicture_reads_a_channel_and_resamples_it()
    {
        //Arrange - 2 x 1 pixels: alpha 0 then 255; resampled to 4 x 2 cells the alpha ramps across
        using Image<Rgba32> picture = new Image<Rgba32>(2, 1);
        picture[0, 0] = new Rgba32(0, 0, 0, 0);
        picture[1, 0] = new Rgba32(255, 0, 0, 255);
        Action badChannel = () => WaveMask.FromPicture(picture, 4, 4, 2);
        Action badBytes = () => WaveMask.FromRgba(new byte[8], 2, 2, 0, 4, 2);

        //Act
        WaveMask alpha = WaveMask.FromPicture(picture, 3, 4, 2);
        WaveMask red = WaveMask.FromPicture(picture, 0, 4, 2);

        //Assert
        Enumerable.Range(0, 4).Select(i => alpha.Get(i, 1)).Should().Equal(0f, 0.25f, 0.75f, 1f);
        red.Get(3, 0).Should().Be(1f);
        badChannel.Should().Throw<ArgumentOutOfRangeException>();
        badBytes.Should().Throw<ArgumentException>();
    }

    [Fact]
    public void AddDisc_raises_the_cells_inside_and_Set_clamps()
    {
        //Arrange
        WaveMask disc = new WaveMask(10, 10);

        //Act
        disc.AddDisc(new Vector2(0.5f), 0.2f, 1f);
        float centre = disc.Get(5, 5);
        float corner = disc.Get(0, 0);
        disc.Set(0, 0, 7f);

        //Assert
        centre.Should().Be(1f);
        corner.Should().Be(0f);
        disc.Get(0, 0).Should().Be(1f);
        disc.Get(-1, 3).Should().Be(0f);
        new WaveMask(0, -3).Cells.Length.Should().Be(1);
    }
}
