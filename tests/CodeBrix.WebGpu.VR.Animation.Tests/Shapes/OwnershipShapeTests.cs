using System;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Shapes;

/// <summary>
/// OwnershipShape: an ownership map drawn as an element - owners' colours, the unowned colour,
/// the soft 3 x 3 seams (the reference renderer's owners_color) and the flat look's colour.
/// </summary>
public class OwnershipShapeTests
{
    //A 10 x 6 map: a rectangle owns columns 0..3, another columns 4..6, nobody 7..9
    private static DrawingOwnershipMap CreateMap()
    {
        using var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(10, 6) });
        session.AddLayer("Owners", Color.Black);
        session.DrawRectangle(0, 0, 4, 6, filled: true);
        session.DrawRectangle(4, 0, 3, 6, filled: true);
        return session.ExportOwnershipMap(new Size(10, 6));
    }

    private static readonly Color[] Colors = { Color.FromRgb(255, 0, 0), Color.FromRgb(0, 0, 255) };

    private static Rgba32 At(byte[] rgba, int width, int x, int y) => TestAssets.PixelAt(rgba, width, x, y);

    [Fact]
    public void Invalid_arguments_are_rejected()
    {
        //Arrange
        DrawingOwnershipMap map = CreateMap();

        //Act
        Action few = () => new OwnershipShape(map, new[] { Color.Red }, new RectangleF(0, 0, 10, 6));
        Action empty = () => new OwnershipShape(map, Colors, new RectangleF(0, 0, 10, 0));
        Action strength = () => new OwnershipShapeOptions { SeamStrength = -1f };

        //Assert
        few.Should().Throw<ArgumentException>();
        empty.Should().Throw<ArgumentOutOfRangeException>();
        strength.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void Without_seams_the_map_is_coloured_by_ApplyColors_over_the_unowned_colour()
    {
        //Arrange
        DrawingOwnershipMap map = CreateMap();
        var expected = new byte[10 * 6 * 4];
        for (int i = 0; i < expected.Length; i += 4) { expected[i + 1] = 255; expected[i + 3] = 255; }
        map.ApplyColors(expected, Colors);

        //Act
        byte[] rgba = new OwnershipShape(map, Colors, new RectangleF(0, 0, 10, 6), new OwnershipShapeOptions { Unowned = Color.FromRgb(0, 255, 0) }).ToRgba();

        //Assert
        rgba.Should().Equal(expected);
    }

    [Fact]
    public void Seams_mix_the_seam_colour_in_by_the_softened_boundary()
    {
        //Arrange - black seams at strength 2 on a white/blue/transparent map
        DrawingOwnershipMap map = CreateMap();
        var options = new OwnershipShapeOptions { SeamColor = Color.Black, SeamStrength = 2f, Unowned = Color.White };

        //Act
        byte[] rgba = new OwnershipShape(map, Colors, new RectangleF(0, 0, 10, 6), options).ToRgba();

        //Assert - columns 4 and 7 are boundaries (their owner differs from the left); on column 4
        //  b = 0.5611 x (0.2195 + 0.5611 + 0.2195) and k = min(1, 2b) = 1: pure seam colour. Beside it
        //  (column 3) only the right-hand column of the 3 x 3 counts: b = 0.2195 x the same sum
        const float w0 = 0.2195f, w1 = 0.5611f;
        float b = 0f;
        b += w0 * w0 * 1f;
        b += w0 * w1 * 1f;
        b += w0 * w0 * 1f;
        float k = Math.Min(1f, b * 2f);
        float keep = 1f - k;
        float red = (1f * keep) + (0f * k);
        float alpha = (1f * keep) + (1f * k);
        At(rgba, 10, 4, 3).Should().Be(new Rgba32(0, 0, 0, 255));
        At(rgba, 10, 3, 3).Should().Be(new Rgba32(PlaneKernels.UnitToByte(red / alpha), 0, 0, PlaneKernels.UnitToByte(alpha)));
        At(rgba, 10, 2, 3).Should().Be(new Rgba32(255, 0, 0, 255));
        At(rgba, 10, 7, 0).Should().Be(new Rgba32(0, 0, 0, 255));
        At(rgba, 10, 9, 5).Should().Be(new Rgba32(255, 255, 255, 255));
    }

    [Fact]
    public void The_flat_look_colour_weighs_the_owners_colours_by_their_pixels()
    {
        //Arrange - 24 red, 18 blue and 18 white pixels
        DrawingOwnershipMap map = CreateMap();

        //Act
        Color color = new OwnershipShape(map, Colors, new RectangleF(0, 0, 10, 6), new OwnershipShapeOptions { Unowned = Color.White }).RepresentativeColor;

        //Assert
        Rgba32 c = color.ToRgba32();
        c.R.Should().Be((byte)MathF.Round((24f + 18f) / 60f * 255f, MidpointRounding.AwayFromZero));
        c.G.Should().Be((byte)MathF.Round(18f / 60f * 255f, MidpointRounding.AwayFromZero));
        c.B.Should().Be((byte)MathF.Round((18f + 18f) / 60f * 255f, MidpointRounding.AwayFromZero));
        c.A.Should().Be(255);
    }

    [Fact]
    public void The_map_is_drawn_stretched_over_its_destination_one_block_per_map_pixel()
    {
        //Arrange - the 10 x 6 map over a 100 x 60 frame
        DrawingOwnershipMap map = CreateMap();
        using var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(100, 60), LayerOpacity = 255 });
        session.AddLayer("Map", Color.Black);
        session.DrawShape(new OwnershipShape(map, Colors, new RectangleF(0, 0, 100, 60)));

        //Act
        byte[] frame = session.ExportPixels(new Size(100, 60), false);

        //Assert
        At(frame, 100, 15, 30).Should().Be(new Rgba32(255, 0, 0, 255));
        At(frame, 100, 55, 30).Should().Be(new Rgba32(0, 0, 255, 255));
        At(frame, 100, 85, 30).A.Should().Be(0);
    }

    [Fact]
    public void WithColors_recolours_the_same_map()
    {
        //Arrange
        DrawingOwnershipMap map = CreateMap();
        var shape = new OwnershipShape(map, Colors, new RectangleF(0, 0, 10, 6));

        //Act
        OwnershipShape green = shape.WithFloatColors(new[] { new Vector4(0f, 1f, 0f, 1f), new Vector4(0f, 1f, 0f, 1f) });

        //Assert
        green.Map.Should().BeSameAs(map);
        At(green.ToRgba(), 10, 5, 2).Should().Be(new Rgba32(0, 255, 0, 255));
        green.GetColors().Length.Should().Be(2);
    }
}
