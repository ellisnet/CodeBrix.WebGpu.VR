using System;
using System.IO;
using System.Linq;
using CodeBrix.Imaging.Fonts;
using CodeBrix.WebGpu.VR.Graphics.Text;
using SilverAssertions;
using Xunit;
using Font = CodeBrix.WebGpu.VR.Graphics.Text.Font;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Text;

/// <summary>
/// Font variations through the native engine: Doto's variable font (axes ROND and wght) made at a location measures and
/// draws as the static instance the family ships for that location (tests/assets/fonts/Doto/static).
/// </summary>
public class FontVariationTests
{
    private static string Static(string name) => Path.Combine(Path.GetDirectoryName(TextAssets.DotoVariablePath), "static", name);

    [Fact]
    public void The_variable_font_lists_its_axes_and_a_static_font_none()
    {
        //Act
        Font variable = Font.FromFile(TextAssets.DotoVariablePath);
        Font fixedBlack = Font.FromFile(Static("Doto-Black.ttf"));

        //Assert
        variable.VariationAxes.Select(a => a.Tag).Should().Contain("wght").And.Contain("ROND");
        FontAxis weight = variable.VariationAxes.First(a => a.Tag == "wght");
        weight.MinValue.Should().BeLessThanOrEqualTo(100f);
        weight.MaxValue.Should().BeGreaterThanOrEqualTo(900f);
        variable.Variations.Should().BeEmpty();
        fixedBlack.VariationAxes.Should().BeEmpty();
    }

    [Theory]
    [InlineData(900f, 0f, "Doto-Black.ttf")]
    [InlineData(900f, 100f, "Doto_Rounded-Black.ttf")]
    [InlineData(100f, 0f, "Doto-Thin.ttf")]
    public void At_a_static_instances_location_the_variable_font_measures_and_outlines_as_that_instance(float wght, float rond, string file)
    {
        //Arrange
        Font varied = Font.FromFile(TextAssets.DotoVariablePath, FontVariation.Weight(wght), new FontVariation("ROND", rond));
        Font fixedFont = Font.FromFile(Static(file));

        //Act
        TextMetrics a = varied.MeasureText("HELLO, WORLD", 30f);
        TextMetrics b = fixedFont.MeasureText("HELLO, WORLD", 30f);
        GlyphOutline oa = varied.GetGlyphOutline(varied.GlyphForChar('O').Value);
        GlyphOutline ob = fixedFont.GetGlyphOutline(fixedFont.GlyphForChar('O').Value);

        //Assert
        varied.Variations.Should().HaveCount(2);
        a.Width.Should().BeApproximately(b.Width, 0.01f);
        oa.Commands.Count.Should().Be(ob.Commands.Count);
        (oa.Bounds.Value.MaxX - oa.Bounds.Value.MinX).Should().BeApproximately(ob.Bounds.Value.MaxX - ob.Bounds.Value.MinX, 1f);
        (oa.Bounds.Value.MaxY - oa.Bounds.Value.MinY).Should().BeApproximately(ob.Bounds.Value.MaxY - ob.Bounds.Value.MinY, 1f);
    }

    [Fact]
    public void Variations_that_cannot_be_honoured_are_refused_with_what_to_pass()
    {
        //Act
        Action unknown = () => Font.FromFile(TextAssets.DotoVariablePath, FontVariation.Width(100f));
        Action outside = () => Font.FromFile(TextAssets.DotoVariablePath, FontVariation.Weight(1000f));
        Action notVariable = () => Font.FromFile(Static("Doto-Black.ttf"), FontVariation.Weight(900f));

        //Assert
        unknown.Should().Throw<InvalidDataException>().WithMessage("*no variation axis \"wdth\"*wght*");
        outside.Should().Throw<InvalidDataException>().WithMessage("*outside its range*");
        notVariable.Should().Throw<InvalidDataException>().WithMessage("*not a variable font*");
    }
}
