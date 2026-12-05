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
/// The two shaping modes: the default per-cluster mode keeps the original layout and outlines;
/// whole-paragraph shaping keeps every cluster's glyphs from its run's one shaping (a base with
/// its combining mark is one cluster, the mark placed on it), and places a run whose first strong
/// character is right to left from right to left - without reordering a run that mixes
/// directions. Several cases port the reference crate's text and layout tests. Roboto has no
/// Hebrew; Open Sans has.
/// </summary>
public class TextShapingModeTests
{
    private const string Hebrew = "\u05E9\u05DC\u05D5\u05DD";
    private const string HebrewTwoWords = "\u05E9\u05DC\u05D5\u05DD \u05E2\u05D5\u05DC\u05DD";

    private static FontRegistry CreateFonts()
    {
        var fonts = new FontRegistry();
        fonts.RegisterFont(TestAssets.RobotoPath);
        fonts.RegisterFont(TestAssets.OpenSansPath);
        return fonts;
    }

    private static TextLayoutResult Whole(FontRegistry fonts, string text, float size = 40f, string family = null, TextLayoutOptions options = null)
    {
        TextLayoutOptions settings = options ?? new TextLayoutOptions();
        settings.Shaping = TextShapingMode.WholeParagraph;
        return TextLayoutEngine.Layout(fonts, text, size, family, settings);
    }

    private static string Describe(TextLayoutResult layout)
    {
        var text = new StringBuilder();
        foreach (TextLineMetrics line in layout.Lines)
        {
            text.Append(line.TextIndex).Append('+').Append(line.TextLength).Append(' ').Append(line.Left.ToString("R")).Append(' ')
                .Append(line.Width.ToString("R")).Append(';');
        }
        foreach (TextCluster c in layout.Clusters)
        {
            text.Append(c.TextIndex).Append('+').Append(c.TextLength).Append(' ').Append(c.Origin.X.ToString("R")).Append(' ')
                .Append(c.Advance.ToString("R")).Append(' ').Append(c.GetOutline().ToSvgPathData()).Append(';');
        }
        return text.ToString();
    }

    private static TextLayoutResult PerCluster(FontRegistry fonts, string text, float size = 40f, string family = null, TextLayoutOptions options = null)
    {
        TextLayoutOptions settings = options ?? new TextLayoutOptions();
        settings.Shaping = TextShapingMode.PerCluster;
        return TextLayoutEngine.Layout(fonts, text, size, family, settings);
    }

    private static string Positions(TextLayoutResult layout)
    {
        var text = new StringBuilder();
        foreach (TextLineMetrics line in layout.Lines)
        {
            text.Append(line.TextIndex).Append('+').Append(line.TextLength).Append(' ').Append(line.Left.ToString("R")).Append(' ')
                .Append(line.Width.ToString("R")).Append(';');
        }
        foreach (TextCluster c in layout.Clusters)
        {
            text.Append(c.TextIndex).Append('+').Append(c.TextLength).Append(' ').Append(c.Origin.X.ToString("R")).Append(',')
                .Append(c.Origin.Y.ToString("R")).Append(' ').Append(c.Advance.ToString("R")).Append(' ').Append(c.HasInk).Append(';');
        }
        return text.ToString();
    }

    private static void InkWithin(TextLayoutResult a, TextLayoutResult b, float tolerance)
    {
        for (int i = 0; i < a.ClusterCount; i++)
        {
            RectangleF? x = a.Clusters[i].InkBounds;
            RectangleF? y = b.Clusters[i].InkBounds;
            x.HasValue.Should().Be(y.HasValue, "cluster " + i);
            if (!x.HasValue) { continue; }
            x.Value.Left.Should().BeApproximately(y.Value.Left, tolerance);
            x.Value.Top.Should().BeApproximately(y.Value.Top, tolerance);
            x.Value.Right.Should().BeApproximately(y.Value.Right, tolerance);
            x.Value.Bottom.Should().BeApproximately(y.Value.Bottom, tolerance);
        }
    }

    [Fact]
    public void Shaping_is_validated()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();

        //Act
        Action layout = () => TextLayoutEngine.Layout(fonts, "a", 10, null, new TextLayoutOptions { Shaping = (TextShapingMode)7 });
        Action shape = () => new TextShape("a", 0, 0, 10, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.FontDefault, (TextShapingMode)7);

        //Assert
        layout.Should().Throw<ArgumentOutOfRangeException>();
        shape.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void A_combining_mark_is_drawn_on_its_base_inside_the_bases_cluster()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();

        //Act
        TextLayoutResult plain = Whole(fonts, "xy");
        TextLayoutResult marked = Whole(fonts, "x\u0301y");
        TextCluster x = plain.Clusters[0];
        TextCluster xAcute = marked.Clusters[0];

        //Assert - the acute sits above the x, within its advance, and moves nothing after it
        marked.ClusterCount.Should().Be(2);
        xAcute.Text.Should().Be("x\u0301");
        xAcute.Advance.Should().Be(x.Advance);
        marked.Clusters[1].Origin.Should().Be(plain.Clusters[1].Origin);
        xAcute.GetOutline().Contours.Count.Should().Be(x.GetOutline().Contours.Count + 1);
        xAcute.InkBounds.Value.Top.Should().BeLessThan(x.InkBounds.Value.Top - 5f);
        xAcute.InkBounds.Value.Left.Should().BeGreaterThanOrEqualTo(x.InkBounds.Value.Left - 1f);
        xAcute.InkBounds.Value.Right.Should().BeLessThanOrEqualTo(x.Origin.X + x.Advance + 1f);
    }

    [Fact]
    public void A_glyph_taller_than_the_ascender_sits_on_the_baseline_in_whole_paragraph_shaping()
    {
        //Arrange - Roboto's A-ring reaches above the font's ascender; per-cluster shaping draws each
        //  cluster through a line box the font stack grows to fit it, which lowers that glyph
        FontRegistry fonts = CreateFonts();

        //Act
        TextLayoutResult whole = Whole(fonts, "A\u00C5", 2048, "Roboto");
        TextLayoutResult perCluster = PerCluster(fonts, "A\u00C5", 2048, "Roboto");

        //Assert - in font units at this size: both letters on the baseline; per cluster the ring's
        //  excess over the ascender (39 units) is the drop
        whole.Clusters[1].InkBounds.Value.Bottom.Should().BeApproximately(whole.Clusters[0].InkBounds.Value.Bottom, 0.01f);
        (perCluster.Clusters[1].InkBounds.Value.Bottom - perCluster.Clusters[0].InkBounds.Value.Bottom).Should().BeApproximately(39f, 0.5f);
        whole.Clusters[0].InkBounds.Value.Bottom.Should().BeApproximately(perCluster.Clusters[0].InkBounds.Value.Bottom, 0.01f);
    }

    [Fact]
    public void A_long_paragraph_keeps_every_position_and_glyph_where_per_cluster_shaping_puts_it()
    {
        //Arrange - about 2,000 characters in one paragraph: positions far from the run's start
        FontRegistry fonts = CreateFonts();
        var text = new StringBuilder();
        while (text.Length < 2000)
        {
            text.Append("In the late afternoon the office emptied, and the affluent avenue filled with traffic; Gr\u00F6\u00DFe, Stra\u00DFe, na\u00EFve caf\u00E9. ");
        }
        var options = new TextLayoutOptions { MaxWidth = 720 };

        //Act
        TextLayoutResult perCluster = PerCluster(fonts, text.ToString(), 24, "Open Sans", options);
        TextLayoutResult whole = Whole(fonts, text.ToString(), 24, "Open Sans", options);
        TextLayoutResult perClusterRoboto = PerCluster(fonts, text.ToString(), 24, "Roboto", options);
        TextLayoutResult wholeRoboto = Whole(fonts, text.ToString(), 24, "Roboto", options);

        //Assert
        Positions(whole).Should().Be(Positions(perCluster));
        Positions(wholeRoboto).Should().Be(Positions(perClusterRoboto));
        InkWithin(whole, perCluster, 0.0005f);
        InkWithin(wholeRoboto, perClusterRoboto, 0.0005f);
    }

    [Fact]
    public void A_reveal_of_one_cluster_shows_the_base_with_its_mark_and_a_right_to_left_reveal_starts_at_the_right()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();
        TextLayoutResult marked = Whole(fonts, "x\u0301y", 60);
        TextLayoutResult hebrew = Whole(fonts, Hebrew, 60, "Open Sans");

        //Act
        RectangleF? firstMarked = new TextBlockShape(marked, 0, 0) { RevealCount = 1 }.GetBounds();
        RectangleF? firstHebrew = new TextBlockShape(hebrew, 0, 0) { RevealCount = 1 }.GetBounds();

        //Assert - the acute comes with its x; the first Hebrew letter is the rightmost
        firstMarked.Value.Top.Should().BeApproximately(marked.Clusters[0].InkBounds.Value.Top, 0.001f);
        firstMarked.Value.Right.Should().BeLessThan(marked.Clusters[1].InkBounds.Value.Left + 1f);
        firstHebrew.Value.Right.Should().BeApproximately(hebrew.Clusters[0].InkBounds.Value.Right, 0.001f);
        firstHebrew.Value.Left.Should().BeGreaterThan(hebrew.Clusters[1].InkBounds.Value.Right - 1f);
    }

    [Fact]
    public void A_right_to_left_line_in_a_font_without_the_script_is_shaped_right_to_left_and_reported()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();

        //Act - Roboto has no Hebrew: shaped right to left all the same (and reported missing)
        var shape = new TextShape(Hebrew, 0, 0, 20, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.ShowTofu,
            TextShapingMode.WholeParagraph);
        var latin = new TextShape("abc", 0, 0, 20, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.FontDefault,
            TextShapingMode.WholeParagraph);
        var perCluster = new TextShape(Hebrew, 0, 0, 20, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.FontDefault,
            TextShapingMode.PerCluster);
        var byDefault = new TextShape(Hebrew, 0, 0, 20, fonts);
        var one = new TextShape(Hebrew.Substring(0, 1), 0, 0, 20, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.ShowTofu,
            TextShapingMode.WholeParagraph);

        //Assert
        shape.IsRightToLeft.Should().BeTrue();
        shape.Shaping.Should().Be(TextShapingMode.WholeParagraph);
        shape.MissingCharacters.Count.Should().Be(4);
        shape.GetOutline().Contours.Count.Should().Be(4 * one.GetOutline().Contours.Count);
        latin.IsRightToLeft.Should().BeFalse();
        perCluster.IsRightToLeft.Should().BeFalse();
        perCluster.Shaping.Should().Be(TextShapingMode.PerCluster);
        byDefault.IsRightToLeft.Should().BeTrue();
        byDefault.Shaping.Should().Be(TextShapingMode.WholeParagraph);
    }

    [Fact]
    public void A_right_to_left_run_is_placed_right_to_left_in_text_order()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();

        //Act - Open Sans has Hebrew. Clusters stay in text order; their x runs right to left
        TextLayoutResult layout = Whole(fonts, Hebrew, family: "Open Sans");
        var c = layout.Clusters;

        //Assert
        c.Count.Should().Be(4);
        for (int i = 1; i < c.Count; i++)
        {
            c[i].TextIndex.Should().BeGreaterThan(c[i - 1].TextIndex);
            c[i].Origin.X.Should().BeLessThan(c[i - 1].Origin.X);
        }
        c[3].Origin.X.Should().BeApproximately(0f, 0.001f);
        (c[0].Origin.X + c[0].Advance).Should().BeApproximately(layout.Lines[0].Width, 0.01f);
        layout.Clusters[0].InkBounds.Value.Left.Should().BeGreaterThan(layout.Clusters[3].InkBounds.Value.Right);
    }

    [Fact]
    public void A_run_that_mixes_directions_is_not_reordered()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();

        //Act - first strong left to right: the Hebrew word keeps text order left to right;
        //  first strong right to left: the whole run, Latin included, goes right to left
        TextLayoutResult latinFirst = Whole(fonts, "ab " + Hebrew + " cd", family: "Open Sans");
        TextLayoutResult hebrewFirst = Whole(fonts, Hebrew + " abc " + Hebrew, family: "Open Sans");

        //Assert
        for (int i = 1; i < latinFirst.ClusterCount; i++)
        {
            latinFirst.Clusters[i].Origin.X.Should().BeGreaterThan(latinFirst.Clusters[i - 1].Origin.X);
        }
        for (int i = 1; i < hebrewFirst.ClusterCount; i++)
        {
            hebrewFirst.Clusters[i].Origin.X.Should().BeLessThan(hebrewFirst.Clusters[i - 1].Origin.X);
        }
    }

    [Fact]
    public void A_soft_hyphen_draws_nothing_and_breaks_as_in_per_cluster_shaping()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();
        const string Text = "Silben\u00ADtrennung super\u00ADcali\u00ADfragilistic\u00ADexpialidocious and more";
        var options = new TextLayoutOptions { MaxWidth = 260 };

        //Act
        TextLayoutResult perCluster = PerCluster(fonts, Text, 30, null, options);
        TextLayoutResult whole = Whole(fonts, Text, 30, null, options);
        var shape = new TextShape("Silben\u00ADtrennung", 0, 0, 30, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.FontDefault,
            TextShapingMode.WholeParagraph);
        var plain = new TextShape("Silbentrennung", 0, 0, 30, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.FontDefault,
            TextShapingMode.WholeParagraph);

        //Assert - same lines, positions and ink; the soft hyphen is a cluster of its own with no ink and no width
        Positions(whole).Should().Be(Positions(perCluster));
        InkWithin(whole, perCluster, 0.001f);
        TextCluster softHyphen = whole.Clusters[6];
        softHyphen.Text.Should().Be("\u00AD");
        softHyphen.HasInk.Should().BeFalse();
        softHyphen.Advance.Should().Be(0f);
        shape.Width.Should().Be(plain.Width);
        shape.GetOutline().Contours.Count.Should().Be(plain.GetOutline().Contours.Count);
    }

    [Theory]
    [InlineData("Roboto")]
    [InlineData("Open Sans")]
    public void A_tab_takes_the_same_advance_and_places_the_text_after_it_as_in_per_cluster_shaping(string family)
    {
        //Arrange
        FontRegistry fonts = CreateFonts();
        const string Text = "a\tb c\t\td\nNumber\t12\tend";
        var options = new TextLayoutOptions { MaxWidth = 600, Align = TextAlign.Center };

        //Act
        TextLayoutResult perCluster = PerCluster(fonts, Text, 24, family, options);
        TextLayoutResult whole = Whole(fonts, Text, 24, family, options);
        var shapePer = new TextShape("a\tb c", 0, 0, 24, fonts, (Color?)null, TextAlign.Right, 0f, family, true, MissingCharacterMode.FontDefault,
            TextShapingMode.PerCluster);
        var shapeWhole = new TextShape("a\tb c", 0, 0, 24, fonts, (Color?)null, TextAlign.Right, 0f, family, true, MissingCharacterMode.FontDefault,
            TextShapingMode.WholeParagraph);

        //Assert - every line, position and advance exactly; the tab is wider than a space
        Positions(whole).Should().Be(Positions(perCluster));
        InkWithin(whole, perCluster, 0.001f);
        whole.Clusters[1].Advance.Should().BeGreaterThan(2f * whole.Clusters[3].Advance);
        shapeWhole.Width.Should().Be(shapePer.Width);
        shapeWhole.GetBounds().Value.Left.Should().BeApproximately(shapePer.GetBounds().Value.Left, 0.001f);
    }

    [Fact]
    public void A_whole_paragraph_text_shape_measures_and_tracks_like_its_layout()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();

        //Act
        var plain = new TextShape("WAVE To office", 0, 0, 60, fonts);
        var whole = new TextShape("WAVE To office", 0, 0, 60, fonts, (Color?)null, TextAlign.Left, 0f, null, true, MissingCharacterMode.FontDefault,
            TextShapingMode.WholeParagraph);
        var tracked = new TextShape("WAVE To office", 0, 0, 60, fonts, (Color?)null, TextAlign.Left, 0.1f, null, true, MissingCharacterMode.FontDefault,
            TextShapingMode.WholeParagraph);
        TextLayoutResult layout = Whole(fonts, "WAVE To office", 60);

        //Assert - 12 clusters ("ffi" is one), so 11 tracking gaps of 6 units
        whole.Width.Should().BeApproximately(plain.Width, 0.001f);
        whole.Width.Should().Be(layout.Lines[0].Width);
        tracked.Width.Should().BeApproximately(whole.Width + (11 * 6f), 0.001f);
        RectangleF a = whole.GetBounds().Value;
        RectangleF b = plain.GetBounds().Value;
        a.Left.Should().BeApproximately(b.Left, 0.001f);
        a.Top.Should().BeApproximately(b.Top, 0.001f);
        a.Right.Should().BeApproximately(b.Right, 0.001f);
        a.Bottom.Should().BeApproximately(b.Bottom, 0.001f);
    }

    [Fact]
    public void A_wrapped_right_to_left_line_keeps_its_trailing_space_at_the_end_and_aligns_like_any_line()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();
        float firstWord = Whole(fonts, Hebrew, family: "Open Sans").Lines[0].Width;

        //Act
        TextLayoutResult layout = Whole(fonts, HebrewTwoWords, family: "Open Sans",
            options: new TextLayoutOptions { MaxWidth = firstWord + 20f, Align = TextAlign.Right });
        TextCluster space = layout.Clusters[4];

        //Assert
        layout.LineCount.Should().Be(2);
        space.IsWhiteSpace.Should().BeTrue();
        space.LineIndex.Should().Be(0);
        space.Origin.X.Should().BeApproximately(layout.Lines[0].Left + layout.Lines[0].Width, 0.001f);
        layout.Clusters[3].Origin.X.Should().BeApproximately(layout.Lines[0].Left, 0.001f);
        (layout.Lines[1].Left + layout.Lines[1].Width).Should().BeApproximately(firstWord + 20f, 0.001f);
    }

    [Fact]
    public void An_ellipsis_and_missing_characters_are_drawn_in_whole_paragraph_shaping()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();

        //Act
        TextLayoutResult trimmed = Whole(fonts, "A long line that is cut short here", options: new TextLayoutOptions
        {
            MaxWidth = 200,
            MaxLines = 1,
            Trimming = TextTrimming.CharacterEllipsis,
        });
        TextLayoutResult tofu = Whole(fonts, "A" + Hebrew + "B", options: new TextLayoutOptions { MissingCharacters = MissingCharacterMode.ShowTofu });
        TextLayoutResult blank = Whole(fonts, "A" + Hebrew + "B", options: new TextLayoutOptions { MissingCharacters = MissingCharacterMode.Blank });

        //Assert
        trimmed.HasEllipsis.Should().BeTrue();
        trimmed.Clusters[trimmed.ClusterCount - 1].HasInk.Should().BeTrue();
        tofu.MissingCharacters.Count.Should().Be(4);
        blank.MissingCharacters.Count.Should().Be(4);
        tofu.Clusters.Where(c => c.HasInk).Count().Should().Be(6);
        blank.Clusters.Where(c => c.HasInk).Count().Should().Be(2);
    }

    [Fact]
    public void Latin_text_keeps_every_position_advance_and_outline_within_a_thousandth()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();
        const string Text = "office affluent AVATAR Type";

        //Act
        TextLayoutResult perCluster = TextLayoutEngine.Layout(fonts, Text, 40);
        TextLayoutResult whole = Whole(fonts, Text);

        //Assert
        whole.ClusterCount.Should().Be(perCluster.ClusterCount);
        whole.Lines[0].Width.Should().BeApproximately(perCluster.Lines[0].Width, 0.001f);
        for (int i = 0; i < whole.ClusterCount; i++)
        {
            whole.Clusters[i].Text.Should().Be(perCluster.Clusters[i].Text);
            whole.Clusters[i].Origin.X.Should().BeApproximately(perCluster.Clusters[i].Origin.X, 0.001f);
            whole.Clusters[i].Origin.Y.Should().Be(perCluster.Clusters[i].Origin.Y);
            whole.Clusters[i].Advance.Should().BeApproximately(perCluster.Clusters[i].Advance, 0.001f);
            RectangleF a = whole.Clusters[i].GetOutline().GetBounds();
            RectangleF b = perCluster.Clusters[i].GetOutline().GetBounds();
            a.Left.Should().BeApproximately(b.Left, 0.001f);
            a.Top.Should().BeApproximately(b.Top, 0.001f);
            a.Right.Should().BeApproximately(b.Right, 0.001f);
            a.Bottom.Should().BeApproximately(b.Bottom, 0.001f);
        }
    }

    [Fact]
    public void Ligatures_marks_and_format_characters_make_the_clusters_the_reference_counts()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();

        //Act
        TextLayoutResult office = Whole(fonts, "office", family: "Roboto");
        TextLayoutResult accented = Whole(fonts, "e\u0301x");
        TextLayoutResult zwsp = Whole(fonts, "a\u200Bb");

        //Assert - Roboto joins "ffi" into one glyph: one cluster of three characters
        office.Clusters.Select(c => c.Text).Should().Equal("o", "ffi", "c", "e");
        office.Clusters[1].TextIndex.Should().Be(1);
        office.GetUnitCount(TextUnit.Character).Should().Be(4);
        //A base with a combining mark is one cluster
        accented.Clusters[0].Text.Should().Be("e\u0301");
        accented.ClusterCount.Should().Be(2);
        //A zero width space takes no room and is not white space (it is a break opportunity)
        zwsp.ClusterCount.Should().Be(3);
        zwsp.Clusters[1].Advance.Should().Be(0f);
        zwsp.Clusters[1].IsWhiteSpace.Should().BeFalse();
        zwsp.HasMissingCharacters.Should().BeFalse();
    }

    [Fact]
    public void Pieces_reveals_and_text_along_a_path_keep_the_whole_paragraph_glyphs()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();
        TextLayoutResult layout = Whole(fonts, "x\u0301 " + Hebrew, family: "Open Sans");

        //Act
        var pieces = layout.GetPieces(TextUnit.Character);
        var alongPath = layout.GetClusterOutlinesAlongPath(PathGeometry.Parse("M 0 100 L 1000 100"), 0f, 0f);

        //Assert - a piece's outline is its cluster's; along a straight path each moves by the same offset
        pieces.Count.Should().Be(layout.ClusterCount);
        for (int i = 0; i < pieces.Count; i++)
        {
            pieces[i].GetOutline().ToSvgPathData().Should().Be(layout.Clusters[i].GetOutline().ToSvgPathData());
            if (!layout.Clusters[i].HasInk) { continue; }
            RectangleF own = layout.Clusters[i].GetOutline().GetBounds();
            RectangleF moved = alongPath[i].GetBounds();
            (moved.Left - own.Left).Should().BeApproximately(0f, 0.01f);
            (moved.Top - own.Top).Should().BeApproximately(100f - layout.Lines[0].Baseline, 0.01f);
        }
        pieces[0].GetOutline().Contours.Count.Should().Be(2);
    }

    [Fact]
    public void Shaping_is_whole_paragraph_by_default_and_per_cluster_stays_selectable()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();
        const string Text = "office affluent AVATAR Type, x\u0301 and " + Hebrew;

        //Act
        TextLayoutResult byDefault = TextLayoutEngine.Layout(fonts, Text, 40, "Open Sans", new TextLayoutOptions { MaxWidth = 300 });
        TextLayoutResult explicitWhole = TextLayoutEngine.Layout(fonts, Text, 40, "Open Sans",
            new TextLayoutOptions { MaxWidth = 300, Shaping = TextShapingMode.WholeParagraph });
        TextLayoutResult explicitPerCluster = TextLayoutEngine.Layout(fonts, Text, 40, "Open Sans",
            new TextLayoutOptions { MaxWidth = 300, Shaping = TextShapingMode.PerCluster });

        //Assert - the mark and the Hebrew make the two modes differ
        new TextLayoutOptions().Shaping.Should().Be(TextShapingMode.WholeParagraph);
        default(TextShapingMode).Should().Be(TextShapingMode.WholeParagraph);
        Describe(explicitWhole).Should().Be(Describe(byDefault));
        byDefault.Options.Shaping.Should().Be(TextShapingMode.WholeParagraph);
        explicitPerCluster.Options.Shaping.Should().Be(TextShapingMode.PerCluster);
        Describe(explicitPerCluster).Should().NotBe(Describe(byDefault));
    }

    [Fact]
    public void The_missing_character_box_is_the_same_in_both_shaping_modes()
    {
        //Arrange - Open Sans's .notdef has no ink, so ShowTofu draws the hollow box
        FontRegistry fonts = CreateFonts();
        var options = new TextLayoutOptions { MissingCharacters = MissingCharacterMode.ShowTofu };

        //Act
        var perShape = new TextShape("A\u65E5B", 0, 100, 100, fonts, (Color?)null, TextAlign.Left, 0f, "Open Sans", true, MissingCharacterMode.ShowTofu,
            TextShapingMode.PerCluster);
        var wholeShape = new TextShape("A\u65E5B", 0, 100, 100, fonts, (Color?)null, TextAlign.Left, 0f, "Open Sans", true, MissingCharacterMode.ShowTofu,
            TextShapingMode.WholeParagraph);
        TextLayoutResult perCluster = PerCluster(fonts, "A\u65E5B \u05D0", 100, "Open Sans", options);
        TextLayoutResult whole = Whole(fonts, "A\u65E5B", 100, "Open Sans", options);
        TextLayoutResult perClusterSame = PerCluster(fonts, "A\u65E5B", 100, "Open Sans", options);

        //Assert
        wholeShape.Width.Should().Be(perShape.Width);
        RectangleF a = wholeShape.GetBounds().Value, b = perShape.GetBounds().Value;
        a.Left.Should().BeApproximately(b.Left, 0.001f);
        a.Right.Should().BeApproximately(b.Right, 0.001f);
        a.Top.Should().BeApproximately(b.Top, 0.001f);
        a.Bottom.Should().BeApproximately(b.Bottom, 0.001f);
        whole.Clusters[1].InkBounds.Value.Right.Should().BeLessThanOrEqualTo(whole.Clusters[1].Origin.X + whole.Clusters[1].Advance + 0.001f);
        Positions(whole).Should().Be(Positions(perClusterSame));
        InkWithin(whole, perClusterSame, 0.001f);
        perCluster.HasMissingCharacters.Should().BeTrue();
    }

    [Fact]
    public void Tracking_and_justification_work_on_a_right_to_left_line()
    {
        //Arrange
        FontRegistry fonts = CreateFonts();
        var options = new TextLayoutOptions { Shaping = TextShapingMode.WholeParagraph };
        TextLayoutResult plain = TextLayoutEngine.Layout(fonts, new[] { new TextRunDescriptor(Hebrew, 40, "Open Sans") }, options);

        //Act
        TextLayoutResult tracked = TextLayoutEngine.Layout(fonts, new[] { new TextRunDescriptor(Hebrew, 40, "Open Sans") { Tracking = 0.1f } }, options);

        //Assert - each cluster but the last drawn is followed by a tenth of an em
        tracked.Lines[0].Width.Should().BeApproximately(plain.Lines[0].Width + (3 * 4f), 0.001f);
        tracked.Clusters[3].Origin.X.Should().BeApproximately(0f, 0.001f);
        tracked.Clusters[2].Origin.X.Should().BeApproximately(plain.Clusters[2].Origin.X + 4f, 0.001f);
    }
}
