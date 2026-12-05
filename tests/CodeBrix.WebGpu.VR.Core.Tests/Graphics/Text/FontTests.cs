using System;
using System.IO;
using System.Linq;
using System.Text;
using CodeBrix.WebGpu.VR.Graphics.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Text;

/// <summary>
/// Fonts, glyphs, shaping and measuring through the native text engine, on Doto Regular (tests/assets).
/// </summary>
/// <remarks>
/// EXPECTED NUMBERS. Every number is what the native engine (harfrust over read-fonts) gives, and agrees with the font's
/// own tables: Doto is monospaced, its hmtx table holds two long metrics (glyph 0 .notdef 500 units, glyph 1 600 units)
/// and every later glyph takes the last one, 600 units: 12 pixels at an em size of 20. Source A (CodeBrix.WebGpu's C#
/// Font on CodeBrix.Imaging, run on the same file in a scratch harness) AGREES on the family name, units per em, glyph
/// count, every vertical metric, the character map's glyph ids, cluster indices, missing characters and outline bounds
/// - asserted here as the source-A agreement. It DISAGREES on advances: CodeBrix.Imaging gives the glyphs past the
/// long metrics 500 units (10 pixels at 20) - the .notdef entry instead of the last one - so its widths are 5/6 of
/// these and its lines wrap elsewhere; the paragraph tests show the two engines wrap identically once the box is scaled
/// by the same 6/5.
/// </remarks>
public class FontTests
{
    private static Font Doto => TextAssets.Doto;

    private static float Chars(int n) => n * 12f;

    [Fact]
    public void Doto_has_the_facts_of_its_tables()
    {
        Doto.FamilyName.Should().Be("Doto");
        Doto.UnitsPerEm.Should().Be(1000f);
        Doto.GlyphCount.Should().Be(320);
        Doto.IsBuiltInDot.Should().BeFalse();
        Doto.Handle.Should().BeGreaterThan(1UL);
    }

    [Fact]
    public void The_vertical_metrics_scale_with_the_size_and_agree_with_source_A()
    {
        FontMetrics m = Doto.GetMetrics(20f);
        m.Should().Be(new FontMetrics(20f, 19f, 5f, 0f, 24f, 14f, 10f));
        Doto.GetMetrics(1000f).Should().Be(new FontMetrics(1000f, 950f, 250f, 0f, 1200f, 700f, 500f));
        Doto.GetMetrics(-1f).Should().Be(new FontMetrics(0f, 0f, 0f, 0f, 0f, 0f, 0f));
    }

    [Fact]
    public void The_character_map_gives_the_glyphs_source_A_gives()
    {
        int?[] ids = "Helo, wrld!é".Select(c => Doto.GlyphForChar(c)).ToArray();
        ids.Should().Equal(new int?[] { 36, 151, 195, 210, 140, 256, 303, 242, 195, 142, 166, 152 });
        Doto.GlyphForChar('日').Should().BeNull();
        Doto.GlyphForChar('\uD800').Should().BeNull();
        Doto.HasChar(new Rune('A')).Should().BeTrue();
        Doto.HasChar('日').Should().BeFalse();
    }

    [Fact]
    public void Missing_characters_are_reported_by_their_UTF16_index_without_controls_or_ignorables()
    {
        var missing = Doto.MissingCharacters("A日B 😀\nok‌");
        missing.Select(m => (m.TextIndex, m.Character.Value)).Should().Equal(new[] { (1, 0x65E5), (4, 0x1F600) });
        Doto.MissingCharacters("Hello, world\n").Should().BeEmpty();
    }

    [Fact]
    public void Glyph_advances_follow_the_font_hmtx()
    {
        Doto.GlyphAdvance(36, 20f).Should().Be(12f);
        Doto.GlyphAdvance(1, 20f).Should().Be(12f);
        Doto.GlyphAdvance(999, 20f).Should().Be(0f);
    }

    [Fact]
    public void Shaping_advances_every_character_by_its_own_advance()
    {
        Doto.ShapeText("SCORE 0", 20f).Width.Should().Be(Chars(7));
        ShapedText hello = Doto.ShapeText("Hello", 20f);
        hello.Glyphs.Select(g => g.GlyphId).Should().Equal(new[] { 36, 151, 195, 195, 210 });
        hello.Glyphs.Select(g => g.X).Should().Equal(new[] { 0f, 12f, 24f, 36f, 48f });
        hello.Glyphs.Select(g => g.TextIndex).Should().Equal(new[] { 0, 1, 2, 3, 4 });
        hello.RightToLeft.Should().BeFalse();
        Doto.ShapeText("AV", 20f, new ShapingOptions { Kerning = false }).Width.Should().Be(Chars(2));
        ShapedText spaced = Doto.ShapeText("Hello", 20f, new ShapingOptions { LetterSpacing = 2f });
        spaced.Width.Should().Be(Chars(5) + 10f);
    }

    [Fact]
    public void A_missing_character_is_notdef_with_its_advance_and_is_reported()
    {
        ShapedText shaped = Doto.ShapeText("A日B", 20f);
        shaped.Glyphs.Select(g => (g.GlyphId, g.TextIndex, g.IsMissing)).Should().Equal(new[] { (1, 0, false), (0, 1, true), (12, 2, false) });
        shaped.Width.Should().Be(34f);
        shaped.Missing.Select(m => (m.TextIndex, m.Character.Value)).Should().Equal(new[] { (1, 0x65E5) });
    }

    [Fact]
    public void Text_indices_are_UTF16_indices_of_the_managed_string()
    {
        // é is two UTF-8 bytes, 日 three, 😀 four (and two UTF-16 chars): the indices are those of the string.
        ShapedText shaped = Doto.ShapeText("é日 x😀y", 20f);
        shaped.Glyphs.Select(g => (g.GlyphId, g.TextIndex)).Should().Equal(new[] { (152, 0), (0, 1), (256, 2), (308, 3), (0, 4), (309, 6) });
        shaped.Missing.Select(m => m.TextIndex).Should().Equal(new[] { 1, 4 });
        Paragraph paragraph = Doto.LayoutParagraph("é日 x😀y", 20f);
        paragraph.Glyphs.Select(g => g.TextIndex).Should().Equal(new[] { 0, 1, 2, 3, 4, 6 });
        paragraph.Lines[0].TextEnd.Should().Be(7);
        paragraph.TextEnd.Should().Be(7);
        paragraph.Missing.Select(m => (m.TextIndex, m.Character.Value)).Should().Equal(new[] { (1, 0x65E5), (4, 0x1F600) });

        // A lone surrogate crosses as U+FFFD and keeps its own index.
        ShapedText lone = Doto.ShapeText("a\uD800b", 20f);
        lone.Glyphs.Select(g => g.TextIndex).Should().Equal(new[] { 0, 1, 2 });
    }

    [Fact]
    public void Nothing_is_shaped_for_empty_text_or_a_size_that_cannot_be_drawn()
    {
        Doto.ShapeText(string.Empty, 20f).Glyphs.Should().BeEmpty();
        ShapedText bad = Doto.ShapeText("abc", float.NaN);
        bad.Glyphs.Should().BeEmpty();
        bad.Size.Should().Be(0f);
        Doto.LayoutParagraph("abc", -3f).Lines.Should().BeEmpty();
    }

    [Fact]
    public void Measuring_gives_each_line_and_the_vertical_metrics()
    {
        TextMetrics one = Doto.MeasureText("SCORE 0", 20f);
        (one.Width, one.LineCount, one.Height).Should().Be((Chars(7), 1, 24f));
        TextMetrics two = Doto.MeasureText("SCORE 0\r\nABCD", 20f);
        two.LineWidths.Should().Equal(new[] { Chars(7), Chars(4) });
        (two.Width, two.Height, two.Ascent, two.Descent, two.LineGap, two.LineHeight).Should().Be((Chars(7), 48f, 19f, 5f, 0f, 24f));
        TextMetrics empty = Doto.MeasureText(string.Empty, 20f);
        (empty.Width, empty.LineCount, empty.Height).Should().Be((0f, 1, 24f));
    }

    [Fact]
    public void Outlines_are_font_units_with_y_up_and_their_bounds_agree_with_source_A()
    {
        GlyphOutline i = Doto.GetGlyphOutline(Doto.GlyphForChar('I').Value);
        i.Bounds.Should().Be(new OutlineBounds(124f, 24f, 376f, 676f));
        i.Commands.Count.Should().Be(154);
        i.Commands[0].Kind.Should().Be(OutlineCommandKind.MoveTo);
        i.Commands.Count(c => c.Kind == OutlineCommandKind.MoveTo).Should().Be(i.Commands.Count(c => c.Kind == OutlineCommandKind.Close));
        Doto.GetGlyphOutline(Doto.GlyphForChar(' ').Value).Commands.Should().BeEmpty();
        Doto.GetGlyphOutline(Doto.GlyphCount + 10).Should().Be(GlyphOutline.Empty);
    }

    [Fact]
    public void The_variable_font_reads_at_its_default_instance()
    {
        Font variable = Font.FromFile(TextAssets.DotoVariablePath);
        variable.FamilyName.Should().Be("Doto Black");
        variable.GlyphCount.Should().Be(320);
        variable.ShapeText("Hello", 20f).Width.Should().Be(Chars(5));
        variable.GetGlyphOutline(variable.GlyphForChar('I').Value).Bounds.Should().Be(new OutlineBounds(105f, 5f, 395f, 695f));
    }

    [Fact]
    public void Bytes_that_are_not_a_font_are_refused_with_what_to_pass()
    {
        Action empty = () => Font.FromBytes(Array.Empty<byte>());
        empty.Should().Throw<ArgumentException>();
        Action junk = () => Font.FromBytes(new byte[] { 1, 2, 3, 4, 5 });
        junk.Should().Throw<InvalidDataException>().Where(e => e.Message.Contains("could not be read as a font"));
        Action none = () => Font.FromFile(Path.Combine(TextAssets.Root, "no-such-font.ttf"));
        none.Should().Throw<FileNotFoundException>();
    }

    [Fact]
    public void Fonts_from_streams_are_fonts_of_their_own()
    {
        using FileStream stream = File.OpenRead(TextAssets.DotoPath);
        Font again = Font.FromStream(stream);
        again.FamilyName.Should().Be("Doto");
        again.Handle.Should().NotBe(Doto.Handle);
        again.Id.Should().NotBe(Doto.Id);
    }

    [Fact]
    public void The_built_in_dot_font_is_handle_one_and_draws_panels_only()
    {
        Font dot = Font.BuiltInDot;
        dot.IsBuiltInDot.Should().BeTrue();
        dot.Handle.Should().Be(1UL);
        dot.FamilyName.Should().Be("Built-in dot font");
        Font.BuiltInDot.Should().Be(dot);
        Action measure = () => dot.MeasureText("HI", 14f);
        measure.Should().Throw<NotSupportedException>();
        Action layout = () => dot.LayoutParagraph("HI", 14f);
        layout.Should().Throw<NotSupportedException>();
    }
}
