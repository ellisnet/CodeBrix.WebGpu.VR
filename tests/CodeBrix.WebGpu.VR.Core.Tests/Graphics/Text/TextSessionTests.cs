using System;
using System.IO;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.Imaging.Formats.Png;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Text;

/// <summary>
/// Text in a session: text textures (#43) and text panels (#100), headless without a GPU (logic) and with one
/// (captures of a Doto panel and a dot-font plate, compared by eye; they skip when the machine has no GPU).
/// </summary>
public class TextSessionTests
{
    private static readonly Color4 Yellow = new Color4(1f, 222f / 255f, 40f / 255f);
    private static readonly Color4 Plate = new Color4(10f / 255f, 14f / 255f, 30f / 255f, 215f / 255f);

    [Fact]
    public void A_text_texture_is_the_paragraph_drawn_with_its_padding()
    {
        using VrSession vr = VrSession.OpenHeadless(new HeadlessOptions());
        using TextTexture texture = vr.Graphics.CreateTextTexture(TextAssets.Doto, "SCORE 0", 20f, new TextTextureOptions { Padding = 1, Color = Yellow, Srgb = true, Label = "score" });

        // 7 characters of 12 pixels and a 24-pixel line, plus a pixel on every side; the origin on the first baseline.
        (texture.Width, texture.Height).Should().Be((86, 26));
        texture.Origin.Should().Be(new Vector2(1f, 20f));
        texture.Paragraph.ContentWidth.Should().Be(84f);
        texture.Texture.Format.Should().Be(TextureFormat.Rgba8UnormSrgb);
        texture.Texture.ColorSpace.Should().Be(TextureColorSpace.Srgb);
        texture.Texture.Handle.Should().NotBe(0UL);
        texture.DestinationAt(new Vector2(100f, 50f)).Should().Be(new System.Drawing.RectangleF(99f, 30f, 86f, 26f));
    }

    [Fact]
    public void A_wrapped_text_texture_is_as_wide_as_its_box()
    {
        using VrSession vr = VrSession.OpenHeadless(new HeadlessOptions());
        TextTextureOptions options = new TextTextureOptions { Padding = 2, Paragraph = new ParagraphOptions { Width = 228f, Align = TextAlign.Center } };
        using TextTexture texture = vr.Graphics.CreateTextTexture(TextAssets.Doto, "the quick brown fox jumps over the lazy dog", 20f, options);
        (texture.Width, texture.Height).Should().Be((232, 76));
        texture.Paragraph.Lines.Count.Should().Be(3);
    }

    [Fact]
    public void Text_textures_refuse_what_the_library_cannot_draw()
    {
        using VrSession vr = VrSession.OpenHeadless(new HeadlessOptions());
        Action premultiplied = () => vr.Graphics.CreateTextTexture(TextAssets.Doto, "x", 20f, new TextTextureOptions { Premultiplied = true });
        premultiplied.Should().Throw<NotSupportedException>();
        Action dot = () => vr.Graphics.CreateTextTexture(Font.BuiltInDot, "x", 20f);
        dot.Should().Throw<NotSupportedException>();
        Action size = () => vr.Graphics.CreateTextTexture(TextAssets.Doto, "x", 0f);
        size.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void A_text_panel_has_content_after_the_next_frame()
    {
        using VrSession vr = VrSession.OpenHeadless(new HeadlessOptions());
        using Panel panel = vr.Panels.Create(PanelPlacement.Head(1.2f, 0f, new Vector2(0.6f, 0.2f)));
        panel.SetText(new TextPanel("SCORE 12") { Font = TextAssets.Doto, LetterHeight = 40f, Color = Yellow, PlateColor = Plate, CornerRadius = 12f });
        panel.IsReady.Should().BeFalse();
        vr.Step(new ScriptedFrame());
        panel.IsReady.Should().BeTrue();

        panel.SetText(new TextPanel("HOLD EACH CONTROLLER") { LetterHeight = 28f, FlashRate = 2f });
        vr.Step(new ScriptedFrame());
        panel.IsReady.Should().BeTrue();
    }

    [Fact]
    public void A_text_panel_refuses_sizes_it_cannot_draw()
    {
        using VrSession vr = VrSession.OpenHeadless(new HeadlessOptions());
        using Panel panel = vr.Panels.Create(PanelPlacement.Head(1.2f, 0f, new Vector2(0.6f, 0.2f)));
        Action tiny = () => panel.SetText(new TextPanel("x") { LetterHeight = 0.5f });
        tiny.Should().Throw<VrException>().Where(e => e.Status == VrStatus.InvalidArgument);
        Action huge = () => panel.SetText(new TextPanel("x") { FixedWidth = 9000 });
        huge.Should().Throw<VrException>().Where(e => e.Status == VrStatus.InvalidArgument);
        Action nothing = () => panel.SetText(null);
        nothing.Should().Throw<ArgumentNullException>();
    }

    [Fact]
    public void Captures_of_a_Doto_panel_and_a_dot_font_plate()
    {
        VrSession vr;
        try
        {
            vr = VrSession.OpenHeadless(new HeadlessOptions { Gpu = true });
        }
        catch (VrException ex) when (ex.Status == VrStatus.Gpu)
        {
            Assert.Skip("No GPU on this machine: " + ex.Message);
            return;
        }

        using (vr)
        {
            using Panel doto = vr.Panels.Create(PanelPlacement.Head(1.2f, 0f, new Vector2(0.76f, 0.26f)));
            doto.SetText(new TextPanel("SCORE 12\nTEMPLE OF THE MOON\nthe quick brown fox") { Font = TextAssets.Doto, LetterHeight = 40f, Color = Yellow, PlateColor = Plate, CornerRadius = 24f, Padding = 20f, FixedWidth = 760, FixedHeight = 260 });
            Step(vr, 3);
            string first = Save(vr.CaptureEyes(EyeSelection.SideBySide), "text-1-doto-panel.png");

            doto.Visible = false;
            using Panel dot = vr.Panels.Create(PanelPlacement.Head(1.2f, 0f, new Vector2(0.84f, 0.27f)));
            dot.SetText(new TextPanel("HOLD EACH CONTROLLER\nWHERE IT IS SHOWN,\nTHEN TAP MENU") { LetterHeight = 28f, Color = Yellow, PlateColor = Plate, CornerRadius = 10f, Padding = 10f, FixedWidth = 560, FixedHeight = 180 });
            Step(vr, 3);
            string second = Save(vr.CaptureEyes(EyeSelection.SideBySide), "text-2-dot-font-plate.png");

            File.Exists(first).Should().BeTrue();
            File.Exists(second).Should().BeTrue();
        }
    }

    private static void Step(VrSession vr, int frames)
    {
        for (int i = 0; i < frames; i++)
        {
            vr.Step(new ScriptedFrame());
        }
    }

    /// <summary>Writes the capture as PNG to the proofs folder (<see cref="TextAssets.CaptureFolder"/>, outside the
    /// repository) and returns its path.</summary>
    private static string Save(RgbaImage image, string name)
    {
        image.Width.Should().BeGreaterThan(0);
        string path = Path.Combine(TextAssets.CaptureFolder, name);
        using (Image<Rgba32> png = Image.LoadPixelData<Rgba32>(image.Pixels, image.Width, image.Height, PngFormat.Instance))
        {
            png.SaveAsPng(path);
        }

        return path;
    }
}
