using System;
using System.IO;
using System.Linq;
using CodeBrix.Imaging;
using CodeBrix.Imaging.Fonts;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using CodeBrix.WebGpu.VR.Animation.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Text;

/// <summary>
/// Variable fonts in the registry (several cases port the reference crate's tests): a font
/// registered at axis values shapes, measures and draws as that instance; its axes and named
/// instances are listed; values the font cannot take are refused with its axes named; no values
/// register the default instance exactly as before. Also: each registration keeps its own file
/// (the variable Roboto declares the same family and style as the static one), and the
/// pass-through switch for CodeBrix.Imaging's legacy empty-glyph layout (refused with per-cluster
/// text, which the native engine draws).
/// </summary>
public class FontRegistryVariationTests
{
    private static byte[] VariableRoboto() => File.ReadAllBytes(TestAssets.RobotoVariablePath);

    [Fact]
    public void GetVariationAxes_reports_a_variable_fonts_real_axes_and_none_for_a_static_font()
    {
        //Arrange
        var fonts = new FontRegistry();
        fonts.RegisterFont(TestAssets.RobotoVariablePath, "Variable");
        fonts.RegisterFont(TestAssets.RobotoPath, "Static");

        //Act
        var axes = fonts.GetVariationAxes("Variable");

        //Assert
        axes.Select(a => a.ToString()).Should().Equal("wght 100..900 (default 400)", "wdth 75..100 (default 100)");
        axes.Select(a => a.Name).Should().Equal("Weight", "Width");
        axes.All(a => !a.IsHidden).Should().BeTrue();
        fonts.GetVariationAxes("Static").Should().BeEmpty();
        fonts.GetNamedInstances("Static").Should().BeEmpty();
        fonts.GetVariationAxes().Should().HaveCount(2);
    }

    [Fact]
    public void An_unknown_axis_a_value_outside_its_range_and_an_axis_given_twice_are_refused_with_the_fonts_axes()
    {
        //Arrange
        var fonts = new FontRegistry();

        //Act
        string Refused(params FontVariation[] values)
        {
            Action register = () => fonts.RegisterFont(VariableRoboto(), "Refused", values);
            return register.Should().Throw<ArgumentException>().Which.Message;
        }
        string unknown = Refused(FontVariation.OpticalSize(14));
        string tooLight = Refused(FontVariation.Weight(50));
        string tooWide = Refused(FontVariation.Width(125));
        Action notANumber = () => FontVariation.Width(Single.NaN);
        string twice = Refused(FontVariation.Weight(500), FontVariation.Weight(600));

        //Assert
        unknown.Should().StartWith("The font has no 'opsz' axis; its axes are wght 100..900 (default 400), wdth 75..100 (default 100).");
        tooLight.Should().StartWith("The value 50 is outside the font's 'wght' axis, which runs from 100 to 900 (default 400): pass a value in that range.");
        tooWide.Should().StartWith("The value 125 is outside the font's 'wdth' axis, which runs from 75 to 100 (default 100): pass a value in that range.");
        notANumber.Should().Throw<ArgumentException>();
        twice.Should().StartWith("The 'wght' axis is given more than once");
        fonts.Count.Should().Be(0);
    }

    [Fact]
    public void An_axis_value_for_a_font_that_is_not_variable_is_refused_and_registers_nothing()
    {
        //Arrange
        var fonts = new FontRegistry();

        //Act
        Action register = () => fonts.RegisterFont(TestAssets.RobotoPath, "Bold", new[] { FontVariation.Weight(700) });

        //Assert
        register.Should().Throw<ArgumentException>().Which.Message
            .Should().StartWith("The font has no 'wght' axis; it has no variation axes (it is not a variable font): register it without axis values.");
        fonts.Count.Should().Be(0);
    }


    [Fact]
    public void A_variable_font_registers_from_a_path_and_a_stream()
    {
        //Arrange
        var fonts = new FontRegistry();
        using var stream = new MemoryStream(VariableRoboto());

        //Act
        string fromPath = fonts.RegisterFont(TestAssets.RobotoVariablePath, "From path", new[] { FontVariation.Weight(900) });
        string fromStream = fonts.RegisterFont(stream, "From stream", new[] { FontVariation.Weight(900) });

        //Assert
        fromPath.Should().Be("From path");
        fromStream.Should().Be("From stream");
        fonts.MeasureText("Wave", 50, 0f, "From stream").Should().Be(fonts.MeasureText("Wave", 50, 0f, "From path"));
    }

    [Fact]
    public void GetNamedInstances_lists_the_fonts_named_instances_ready_to_register()
    {
        //Arrange
        var fonts = new FontRegistry();
        fonts.RegisterFont(VariableRoboto(), "Variable");
        FontNamedInstance bold = fonts.GetNamedInstances().First(i => i.Name == "Bold");

        //Act
        fonts.RegisterFont(VariableRoboto(), "Bold", bold.Coordinates);
        fonts.RegisterFont(VariableRoboto(), "Weight 700", new[] { FontVariation.Weight(700) });

        //Assert
        fonts.GetNamedInstances().Count.Should().Be(18);
        bold.Coordinates.Select(c => c.ToString()).Should().Equal("wght=700", "wdth=100");
        fonts.MeasureText("Animate", 100, 0f, "Bold").Should().Be(fonts.MeasureText("Animate", 100, 0f, "Weight 700"));
    }

    [Fact]
    public void No_axis_values_register_a_font_exactly_as_the_plain_overload()
    {
        //Arrange
        var fonts = new FontRegistry();
        fonts.RegisterFont(TestAssets.RobotoPath);
        string name = fonts.RegisterFont(File.ReadAllBytes(TestAssets.RobotoPath), "Plain", Array.Empty<FontVariation>());
        string none = fonts.RegisterFont(File.ReadAllBytes(TestAssets.RobotoPath), "None", null);

        //Act
        var byDefault = new TextShape("AV Animate", 0, 0, 100, fonts);
        var plain = new TextShape("AV Animate", 0, 0, 100, fonts, familyName: "Plain");

        //Assert
        name.Should().Be("Plain");
        none.Should().Be("None");
        plain.Width.Should().Be(byDefault.Width);
        plain.GetOutline().ToSvgPathData().Should().Be(byDefault.GetOutline().ToSvgPathData());
        fonts.MeasureText("AV Animate", 2048, 0f, "Plain").Should().Be(fonts.MeasureText("AV Animate", 2048));
    }

    [Fact]
    public void Text_measured_laid_out_and_drawn_uses_the_same_instance()
    {
        //Arrange
        var fonts = new FontRegistry();
        fonts.RegisterFont(VariableRoboto(), "Plain");
        fonts.RegisterFont(VariableRoboto(), "Narrow Bold", new[] { FontVariation.Weight(700), FontVariation.Width(75) });

        //Act
        float measured = fonts.MeasureText("Animate", 60, 0.05f, "Narrow Bold");
        var drawn = new TextShape("Animate", 0, 0, 60, fonts, tracking: 0.05f, familyName: "Narrow Bold");
        var plain = new TextShape("Animate", 0, 0, 60, fonts, tracking: 0.05f, familyName: "Plain");
        TextLayoutResult layout = TextLayoutEngine.Layout(fonts, new[] { new TextRunDescriptor("Animate", 60, "Narrow Bold") { Tracking = 0.05f } });

        //Assert
        drawn.Width.Should().Be(measured);
        drawn.Width.Should().NotBe(plain.Width);
        layout.Lines[0].Width.Should().Be(measured);
        drawn.GetOutline().GetBounds().Right.Should().BeLessThanOrEqualTo(drawn.Width + 1f);
    }

    [Fact]
    public void The_default_registration_of_a_variable_font_is_its_default_instance()
    {
        //Arrange
        var fonts = new FontRegistry();
        fonts.RegisterFont(VariableRoboto(), "Plain");
        fonts.RegisterFont(VariableRoboto(), "Defaults", new[] { FontVariation.Weight(400), FontVariation.Width(100) });
        fonts.RegisterFont(VariableRoboto(), "Bold", new[] { FontVariation.Weight(700) });
        TextShape Shape(string family) => new TextShape("Wave", 0, 0, 100, fonts, familyName: family);

        //Act
        TextShape plain = Shape("Plain");
        TextShape defaults = Shape("Defaults");
        TextShape bold = Shape("Bold");

        //Assert
        defaults.Width.Should().Be(plain.Width);
        defaults.GetOutline().ToSvgPathData().Should().Be(plain.GetOutline().ToSvgPathData());
        fonts.MeasureText("Wave", 100, 0f, "Defaults").Should().Be(fonts.MeasureText("Wave", 100, 0f, "Plain"));
        bold.GetOutline().ToSvgPathData().Should().NotBe(plain.GetOutline().ToSvgPathData());
        fonts.GetVariations("Plain").Should().BeEmpty();
    }

    [Fact]
    public void Two_files_that_declare_the_same_family_each_keep_their_own_font()
    {
        //Arrange - the static and the variable Roboto both declare "Roboto", Regular
        var fonts = new FontRegistry();
        fonts.RegisterFont(TestAssets.RobotoPath, "Static");
        fonts.RegisterFont(TestAssets.RobotoVariablePath, "Variable");
        fonts.RegisterFont(TestAssets.RobotoVariablePath, "Black", new[] { FontVariation.Weight(900) });

        //Act
        var staticAxes = fonts.GetVariationAxes("Static");
        var variableAxes = fonts.GetVariationAxes("Variable");

        //Assert
        staticAxes.Should().BeEmpty();
        variableAxes.Should().HaveCount(2);
        fonts.MeasureText("Wave", 100, 0f, "Black").Should().BeGreaterThan(fonts.MeasureText("Wave", 100, 0f, "Static"));
        fonts.GetVariationAxes("Roboto").Should().BeEmpty();
    }

    [Fact]
    public void Two_weights_of_a_variable_font_give_different_advances_and_outlines()
    {
        //Arrange
        var fonts = new FontRegistry();
        fonts.RegisterFont(VariableRoboto(), "Light", new[] { FontVariation.Weight(300) });
        fonts.RegisterFont(VariableRoboto(), "Heavy", new[] { FontVariation.Weight(800) });

        //Act
        float lightWidth = fonts.MeasureText("Animate", 100, 0f, "Light");
        float heavyWidth = fonts.MeasureText("Animate", 100, 0f, "Heavy");
        var light = new TextShape("o", 0, 0, 100, fonts, familyName: "Light");
        var heavy = new TextShape("o", 0, 0, 100, fonts, familyName: "Heavy");

        //Assert
        heavyWidth.Should().BeGreaterThan(lightWidth);
        heavy.GetOutline().ToSvgPathData().Should().NotBe(light.GetOutline().ToSvgPathData());
        heavy.GetOutline().GetBounds().Width.Should().BeGreaterThan(light.GetOutline().GetBounds().Width);
        fonts.GetVariations("Heavy").Should().Equal(FontVariation.Weight(800));
    }

    [Fact]
    public void UseLegacyEmptyGlyphLayout_is_off_by_default_and_refuses_per_cluster_text_it_cannot_reproduce()
    {
        //Arrange - under the old rule a second kind of empty glyph (a no-break space after a space)
        //  took Roboto's whole box and lowered the line of per-cluster shaping, depending on the order
        //  the process had looked glyphs up in; the native text engine cannot be told that order, so
        //  the VR library refuses per-cluster text in such a registry (whole-paragraph shaping places
        //  every glyph on the baseline itself, so the old rule never moved it)
        var current = new FontRegistry();
        current.RegisterFont(TestAssets.RobotoPath);
        var legacy = new FontRegistry { UseLegacyEmptyGlyphLayout = true };
        legacy.RegisterFont(TestAssets.RobotoPath);
        const string Text = "a b\u00A0c";
        TextShape PerCluster(string text, FontRegistry fonts) => new TextShape(text, 0, 0, 2048, fonts, (Color?)null, TextAlign.Left, 0f, null, true,
            MissingCharacterMode.FontDefault, TextShapingMode.PerCluster);

        //Act
        float currentTop = PerCluster(Text, current).GetBounds().Value.Top;
        float plainTop = PerCluster("Hello world", current).GetBounds().Value.Top;
        float defaultLegacyTop = new TextShape(Text, 0, 0, 2048, legacy).GetBounds().Value.Top;
        float defaultCurrentTop = new TextShape(Text, 0, 0, 2048, current).GetBounds().Value.Top;
        Action shape = () => PerCluster(Text, legacy);
        Action layout = () => TextLayoutEngine.Layout(legacy, Text, 40, null, new TextLayoutOptions { Shaping = TextShapingMode.PerCluster });
        Action measure = () => legacy.MeasureText(Text, 40, 0f, null, true, TextShapingMode.PerCluster);

        //Assert
        new FontRegistry().UseLegacyEmptyGlyphLayout.Should().BeFalse();
        currentTop.Should().Be(plainTop);
        defaultLegacyTop.Should().Be(defaultCurrentTop);
        defaultCurrentTop.Should().BeApproximately(currentTop, 0.01f);
        shape.Should().Throw<InvalidOperationException>().WithMessage("*UseLegacyEmptyGlyphLayout*");
        layout.Should().Throw<InvalidOperationException>().WithMessage("*UseLegacyEmptyGlyphLayout*");
        measure.Should().Throw<InvalidOperationException>().WithMessage("*UseLegacyEmptyGlyphLayout*");
    }
}
