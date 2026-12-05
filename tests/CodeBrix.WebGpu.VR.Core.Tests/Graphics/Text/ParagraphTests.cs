using System;
using System.Linq;
using CodeBrix.WebGpu.VR.Graphics.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Text;

/// <summary>
/// Paragraph layout through the native engine, on Doto Regular. Doto advances every character 12 pixels at an em size
/// of 20 (source A's CodeBrix.Imaging shaper gives 10, see <see cref="FontTests"/>), so these boxes are source A's
/// reference boxes times 6/5: the lines, text indices, line ends, truncation and fits are exactly source A's, and the
/// widths and alignment offsets are source A's times 6/5.
/// </summary>
public class ParagraphTests
{
    private const string Fox = "the quick brown fox jumps over the lazy dog";

    private static Font Doto => TextAssets.Doto;

    private static string[] LineTexts(Paragraph p, string text) => p.Lines.Select(l => text[l.TextStart..l.TextEnd]).ToArray();

    [Fact]
    public void A_paragraph_wraps_after_spaces_at_the_last_word_that_fits_as_source_A_does()
    {
        // Source A at a 190-pixel box: these three lines, widths 190, 190, 30.
        Paragraph p = Doto.LayoutParagraph(Fox, 20f, new ParagraphOptions { Width = 228f });
        LineTexts(p, Fox).Should().Equal(new[] { "the quick brown fox", "jumps over the lazy", "dog" });
        p.Lines.Select(l => (l.TextStart, l.TextEnd, l.NextStart, l.End)).Should().Equal(new[]
        {
            (0, 19, 20, LineEnd.Wrapped),
            (20, 39, 40, LineEnd.Wrapped),
            (40, 43, 43, LineEnd.TextEnd),
        });
        p.Lines.Select(l => l.Width).Should().Equal(new[] { 228f, 228f, 36f });
        p.Lines.Select(l => l.Baseline).Should().Equal(new[] { 0f, 24f, 48f });
        p.Lines.Select(l => (l.FirstGlyph, l.GlyphCount)).Should().Equal(new[] { (0, 19), (19, 19), (38, 3) });
        (p.Size, p.BoxWidth, p.ContentWidth, p.Height, p.Ascent, p.Descent, p.LineHeight).Should().Be((20f, 228f, 228f, 72f, 19f, 5f, 24f));
        (p.Glyphs.Count, p.Truncated, p.TextEnd, p.Fits(), p.HasMissingCharacters).Should().Be((41, false, 43, true, false));
        p.LineGlyphs(2).ToArray().Select(g => g.X).Should().Equal(new[] { 0f, 12f, 24f });
    }

    [Fact]
    public void Lines_are_aligned_in_the_box_as_source_A_aligns_them()
    {
        Paragraph centred = Doto.LayoutParagraph(Fox, 20f, new ParagraphOptions { Width = 228f, Align = TextAlign.Center });
        centred.Lines.Select(l => l.X).Should().Equal(new[] { 0f, 0f, 96f });
        centred.Align.Should().Be(TextAlign.Center);

        // Source A at a 100-pixel box, right-aligned: five lines, x 10, 10, 0, 20, 70.
        Paragraph right = Doto.LayoutParagraph(Fox, 20f, new ParagraphOptions { Width = 120f, Align = TextAlign.Right });
        LineTexts(right, Fox).Should().Equal(new[] { "the quick", "brown fox", "jumps over", "the lazy", "dog" });
        right.Lines.Select(l => l.X).Should().Equal(new[] { 12f, 12f, 0f, 24f, 84f });
        right.Lines.Select(l => l.Width).Should().Equal(new[] { 108f, 108f, 120f, 96f, 36f });
        right.Height.Should().Be(120f);
    }

    [Fact]
    public void Line_and_height_limits_cut_the_text_as_source_A_does()
    {
        Paragraph two = Doto.LayoutParagraph(Fox, 20f, new ParagraphOptions { Width = 228f, MaxLines = 2 });
        (two.Lines.Count, two.Truncated, two.TextEnd, two.Fits()).Should().Be((2, true, 39, false));
        Paragraph high = Doto.LayoutParagraph(Fox, 20f, new ParagraphOptions { Width = 228f, MaxHeight = 48f });
        (high.Lines.Count, high.Truncated, high.TextEnd).Should().Be((2, true, 39));
    }

    [Fact]
    public void A_word_wider_than_the_box_is_broken_inside_itself_as_source_A_breaks_it()
    {
        Paragraph p = Doto.LayoutParagraph("abcdefghij", 20f, new ParagraphOptions { Width = 60f });
        p.Lines.Select(l => (l.TextStart, l.TextEnd, l.End)).Should().Equal(new[] { (0, 5, LineEnd.WordBroken), (5, 10, LineEnd.TextEnd) });
        p.Fits().Should().BeFalse();
        Paragraph anywhere = Doto.LayoutParagraph("abcdefghij", 20f, new ParagraphOptions { Width = 60f, BreakAnywhere = true });
        anywhere.Lines.Select(l => l.End).Should().Equal(new[] { LineEnd.Wrapped, LineEnd.TextEnd });
    }

    [Fact]
    public void Line_breaks_end_lines_and_a_return_before_them_is_dropped()
    {
        Paragraph p = Doto.LayoutParagraph("SCORE 0\r\nABCD\n", 20f);
        p.Lines.Select(l => (l.TextStart, l.TextEnd, l.NextStart, l.End)).Should().Equal(new[]
        {
            (0, 7, 9, LineEnd.LineBreak),
            (9, 13, 14, LineEnd.LineBreak),
            (14, 14, 14, LineEnd.TextEnd),
        });
        p.ContentWidth.Should().Be(84f);
        p.BoxWidth.Should().Be(float.PositiveInfinity);
    }

    [Fact]
    public void A_box_of_no_width_puts_one_cluster_on_each_line()
    {
        Paragraph p = Doto.LayoutParagraph("abc", 20f, new ParagraphOptions { Width = 0f });
        p.Lines.Count.Should().Be(3);
        p.BoxWidth.Should().Be(0f);
    }

    [Fact]
    public void Fitting_finds_the_largest_size_on_the_64th_pixel_grid()
    {
        // The two lines "the quick brown fox" / "jumps over the lazy dog": 23 characters of 0.6 em in 300 pixels.
        ParagraphFit fit = Doto.FitParagraph(Fox, 4f, 60f, new ParagraphOptions { Width = 300f, MaxLines = 2 });
        fit.Fits.Should().BeTrue();
        fit.Size.Should().Be(MathF.Floor(64f * 300f / (23f * 0.6f)) / 64f);
        fit.Size.Should().Be(21.734375f);
        fit.Paragraph.Lines.Count.Should().Be(2);
        fit.Paragraph.Size.Should().Be(fit.Size);

        ParagraphFit none = Doto.FitParagraph(Fox, 30f, 60f, new ParagraphOptions { Width = 100f, MaxLines = 1 });
        (none.Fits, none.Size).Should().Be((false, 30f));
    }
}
