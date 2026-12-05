using System;
using System.Linq;
using System.Text;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using CodeBrix.WebGpu.VR.Animation.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Text;

/// <summary>
/// Characters a font does not have: the query, the reports on text shapes and layouts, and the
/// three drawing modes (the font's own .notdef by default, a box always, or nothing). Open Sans's
/// .notdef has no ink; Roboto's is a box. Neither has CJK or Georgian; Roboto has no Hebrew.
/// </summary>
public class MissingCharacterTests
{
    private static FontRegistry Create(string path)
    {
        var fonts = new FontRegistry();
        fonts.RegisterFont(path);
        return fonts;
    }

    private static int CountContours(PathGeometry geometry) => geometry.Contours.Count;

    [Fact]
    public void Undefined_modes_are_rejected()
    {
        //Arrange
        FontRegistry fonts = Create(TestAssets.OpenSansPath);

        //Act
        Action shape = () => _ = new TextShape("A", 0, 0, 10, fonts, (Color?)null, TextAlign.Left, 0f, null, true, (MissingCharacterMode)9);
        Action layout = () => TextLayoutEngine.Layout(fonts, "A", 10f, null, new TextLayoutOptions { MissingCharacters = (MissingCharacterMode)9 });

        //Assert
        shape.Should().Throw<ArgumentOutOfRangeException>();
        layout.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void A_character_outside_the_basic_plane_is_one_missing_character_at_its_utf16_index()
    {
        //Arrange
        FontRegistry fonts = Create(TestAssets.OpenSansPath);

        //Act
        var missing = fonts.GetMissingCharacters("x\U0001F600y");

        //Assert
        missing.Count.Should().Be(1);
        missing[0].TextIndex.Should().Be(1);
        missing[0].Character.Value.Should().Be(0x1F600);
        missing[0].ToString().Should().Be("U+1F600 '\U0001F600' at 1");
    }

    [Fact]
    public void A_layout_reports_missing_characters_and_draws_by_its_options_mode()
    {
        //Arrange
        FontRegistry fonts = Create(TestAssets.OpenSansPath);
        var tofuOptions = new TextLayoutOptions { MissingCharacters = MissingCharacterMode.ShowTofu };

        //Act
        TextLayoutResult plain = TextLayoutEngine.Layout(fonts, "one \u65E5\ntwo \u10D0", 20f);
        TextLayoutResult tofu = TextLayoutEngine.Layout(fonts, "one \u65E5\ntwo \u10D0", 20f, null, tofuOptions);

        //Assert
        plain.HasMissingCharacters.Should().BeTrue();
        plain.MissingCharacters.Select(m => m.TextIndex).Should().Equal(4, 10);
        tofu.MissingCharacters.Select(m => m.TextIndex).Should().Equal(4, 10);
        tofu.Clusters.Count.Should().Be(plain.Clusters.Count);
        tofu.Clusters[4].Origin.Should().Be(plain.Clusters[4].Origin);
        tofu.Clusters[4].HasInk.Should().BeTrue();
        plain.Clusters[4].HasInk.Should().BeFalse();
        new TextLayoutOptions().MissingCharacters.Should().Be(MissingCharacterMode.FontDefault);
    }

    [Fact]
    public void A_text_shape_reports_its_missing_characters_in_every_mode_and_keeps_its_advance()
    {
        //Arrange
        FontRegistry fonts = Create(TestAssets.RobotoPath);

        //Act
        var plain = new TextShape("A\u65E5B", 0, 100, 100, fonts);
        var tofu = new TextShape("A\u65E5B", 0, 100, 100, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.ShowTofu);
        var blank = new TextShape("A\u65E5B", 0, 100, 100, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.Blank);

        //Assert
        plain.MissingCharacterMode.Should().Be(MissingCharacterMode.FontDefault);
        foreach (TextShape shape in new[] { plain, tofu, blank })
        {
            shape.HasMissingCharacters.Should().BeTrue();
            shape.MissingCharacters.Count.Should().Be(1);
            shape.MissingCharacters[0].TextIndex.Should().Be(1);
            shape.Width.Should().Be(plain.Width);
        }
        new TextShape("AB", 0, 0, 10, fonts).HasMissingCharacters.Should().BeFalse();
    }

    [Fact]
    public void GetMissingCharacters_names_the_characters_a_font_lacks_in_text_order()
    {
        //Arrange
        FontRegistry fonts = Create(TestAssets.RobotoPath);

        //Act
        var missing = fonts.GetMissingCharacters("A\u65E5B \u05E9\u05DC\u05D5\u05DD");

        //Assert
        string.Concat(missing.Select(m => m.Character.ToString())).Should().Be("\u65E5\u05E9\u05DC\u05D5\u05DD");
        missing[0].TextIndex.Should().Be(1);
        missing[0].Character.Should().Be(new Rune(0x65E5));
        fonts.GetMissingCharacters("Hello, world").Should().BeEmpty();
        fonts.GetMissingCharacters(null).Should().BeEmpty();
    }

    [Fact]
    public void Ignorable_and_control_characters_are_never_missing()
    {
        //Arrange
        FontRegistry fonts = Create(TestAssets.OpenSansPath);

        //Assert - a zero-width non-joiner and a tab draw nothing in any font
        fonts.GetMissingCharacters("of\u200Cfice").Should().BeEmpty();
        fonts.GetMissingCharacters("a\tb").Should().BeEmpty();
    }

    [Fact]
    public void The_default_mode_draws_exactly_what_text_always_drew()
    {
        //Arrange
        FontRegistry fonts = Create(TestAssets.RobotoPath);

        //Act
        var before = new TextShape("A\u65E5B kerning AV", 0, 100, 40, fonts, (Color?)null, TextAlign.Left, 0f, null, true);
        var mode = new TextShape("A\u65E5B kerning AV", 0, 100, 40, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.FontDefault);

        //Assert
        mode.GetOutline().ToSvgPathData().Should().Be(before.GetOutline().ToSvgPathData());
        mode.Width.Should().Be(before.Width);
    }

    [Fact]
    public void The_hollow_box_sits_inside_the_missing_advance_from_the_baseline_up()
    {
        //Arrange
        FontRegistry fonts = Create(TestAssets.OpenSansPath);
        var a = new TextShape("A", 0, 100, 100, fonts);
        var box = new TextShape("\u65E5", 0, 100, 100, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.ShowTofu);

        //Act
        RectangleF bounds = box.GetBounds().Value;

        //Assert
        bounds.Left.Should().BeGreaterThanOrEqualTo(0f);
        bounds.Right.Should().BeLessThanOrEqualTo(box.Width + 0.001f);
        bounds.Bottom.Should().BeApproximately(100f, 0.001f);
        bounds.Top.Should().BeLessThan(100f - 30f);
        a.Width.Should().BeGreaterThan(0f);
    }

    [Fact]
    public void The_three_modes_draw_the_font_box_the_crate_box_or_nothing()
    {
        //Arrange - Roboto's .notdef is a box (two contours); Open Sans's has no ink
        FontRegistry roboto = Create(TestAssets.RobotoPath);
        FontRegistry openSans = Create(TestAssets.OpenSansPath);
        TextShape Make(FontRegistry fonts, MissingCharacterMode mode)
            => new TextShape("A\u65E5B", 0, 100, 100, fonts, (Color?)null, TextAlign.Left, 0f, null, true, mode);
        int robotoAb = CountContours(new TextShape("AB", 0, 100, 100, roboto).GetOutline());
        int openSansAb = CountContours(new TextShape("AB", 0, 100, 100, openSans).GetOutline());

        //Act + Assert - Roboto: FontDefault and ShowTofu both draw the font's box; Blank leaves it out
        int robotoBox = CountContours(Make(roboto, MissingCharacterMode.FontDefault).GetOutline());
        robotoBox.Should().BeGreaterThan(robotoAb);
        CountContours(Make(roboto, MissingCharacterMode.ShowTofu).GetOutline()).Should().Be(robotoBox);
        CountContours(Make(roboto, MissingCharacterMode.Blank).GetOutline()).Should().Be(robotoAb);
        //Open Sans: FontDefault draws the font's (empty) glyph, ShowTofu the hollow box, Blank nothing
        CountContours(Make(openSans, MissingCharacterMode.FontDefault).GetOutline()).Should().Be(openSansAb);
        CountContours(Make(openSans, MissingCharacterMode.ShowTofu).GetOutline()).Should().Be(openSansAb + 2);
        CountContours(Make(openSans, MissingCharacterMode.Blank).GetOutline()).Should().Be(openSansAb);
    }

    [Fact]
    public void Tracked_text_draws_the_modes_too()
    {
        //Arrange
        FontRegistry fonts = Create(TestAssets.OpenSansPath);

        //Act
        var tofu = new TextShape("A\u65E5B", 0, 100, 100, fonts, (Color?)null, TextAlign.Left, 0.2f, null, true, MissingCharacterMode.ShowTofu);
        var plain = new TextShape("A\u65E5B", 0, 100, 100, fonts, (Color?)null, TextAlign.Left, 0.2f, null, true);

        //Assert
        CountContours(tofu.GetOutline()).Should().Be(CountContours(plain.GetOutline()) + 2);
        tofu.Width.Should().Be(plain.Width);
    }
}
