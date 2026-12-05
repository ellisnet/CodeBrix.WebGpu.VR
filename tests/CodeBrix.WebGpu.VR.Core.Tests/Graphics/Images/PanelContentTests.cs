using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Text;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Text;
using SilverAssertions;
using Xunit;
using RectangleF = System.Drawing.RectangleF;
using Size = System.Drawing.Size;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Images;

/// <summary>Panels showing sprite lists, textures and animated textures (headless GPU sessions).</summary>
public class PanelContentTests
{
    private static void Steps(VrSession vr, int count)
    {
        for (int i = 0; i < count; i++)
        {
            vr.Step(GpuSession.Ahead());
        }
    }

    [Fact]
    public void A_sprite_list_on_a_panel_draws_shapes_textures_and_text()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(256);
        vr.Step(GpuSession.Ahead());
        using Panel panel = vr.Panels.Create(PanelPlacement.Head(1.2f, 0f, new Vector2(0.8f, 0.5f)));
        byte[] checker = new byte[8 * 8 * 4];
        for (int i = 0; i < 64; i++)
        {
            bool on = ((i % 8) + (i / 8)) % 2 == 0;
            checker[i * 4] = on ? (byte)255 : (byte)20;
            checker[(i * 4) + 1] = on ? (byte)255 : (byte)20;
            checker[(i * 4) + 2] = 40;
            checker[(i * 4) + 3] = 255;
        }

        GpuTexture texture = vr.Graphics.CreateTextureFromRgba(checker, 8, 8, mipmaps: false);
        SpriteBatch batch = vr.Graphics.CreateSpriteBatch();
        batch.CanvasSize = new Size(640, 400);

        //Act
        batch.Begin(panel);
        batch.FillRectangle(new RectangleF(0, 0, 640, 400), new Color4(0.05f, 0.05f, 0.2f));
        batch.FillRectangle(new RectangleF(220, 120, 200, 160), Color4.Red);
        batch.DrawRectangle(new RectangleF(10, 10, 620, 380), Color4.White, 6f);
        batch.DrawLine(new Vector2(20, 380), new Vector2(620, 300), Color4.Yellow, 5f);
        batch.FillCircle(new Vector2(100, 100), 50f, Color4.Green);
        batch.DrawCircle(new Vector2(540, 100), 50f, Color4.Cyan, 6f);
        batch.FillTriangle(new Vector2(520, 300), new Vector2(600, 380), new Vector2(460, 380), Color4.Magenta);
        batch.PushTransform(Matrix3x2.CreateTranslation(40, 220));
        batch.Draw(texture, new RectangleF(0, 0, 120, 120), Color4.White);
        batch.PopTransform();
        batch.Draw(texture, new Vector2(320, 340), new RectangleF(0, 0, 8, 8), Color4.White, 0.5f, new Vector2(4, 4), new Vector2(6, 6));
        batch.DrawText(TextAssets.Doto, "SPRITES", 48f, new Vector2(230, 70), Color4.White);
        batch.End();
        Steps(vr, 2);
        RgbaImage picture = vr.CaptureEyes(EyeSelection.Left);
        Captures.Save(vr, "panels-1-sprite-canvas.png");

        //Assert
        byte[] centre = GpuSession.LeftPixel(picture, 0.5f, 0.5f);
        ((int)centre[0]).Should().BeGreaterThan(150, "the red rectangle is in the middle of the canvas");
        ((int)centre[1]).Should().BeLessThan(80);
        batch.IsDrawing.Should().BeFalse();
        Action dot = () =>
        {
            batch.Begin(panel);
            batch.DrawText(Font.BuiltInDot, "X", 20f, Vector2.Zero, Color4.White);
        };
        dot.Should().Throw<ArgumentException>();
        batch.End();
    }

    [Fact]
    public void An_animated_texture_on_a_panel_changes_colour_with_the_session_s_clock()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(128);
        vr.Step(GpuSession.Ahead());
        using Panel panel = vr.Panels.Create(PanelPlacement.Head(1.2f, 0f, new Vector2(1.2f, 1.2f)));
        using Image<Rgba32> red = new Image<Rgba32>(4, 4, new Rgba32(255, 0, 0, 255));
        using Image<Rgba32> blue = new Image<Rgba32>(4, 4, new Rgba32(0, 0, 255, 255));
        AnimatedTexture animation = vr.Graphics.CreateAnimatedTexture(new List<Image> { red, blue }, new AnimatedTextureOptions { FrameDurations = new[] { TimeSpan.FromMilliseconds(500) } });

        //Act
        panel.SetTexture(animation);
        Steps(vr, 3);
        byte[] first = GpuSession.LeftPixel(vr.CaptureEyes(EyeSelection.Left), 0.5f, 0.5f);
        Captures.Save(vr, "panels-2-animated-texture-frame-1.png");
        Steps(vr, 45);
        byte[] second = GpuSession.LeftPixel(vr.CaptureEyes(EyeSelection.Left), 0.5f, 0.5f);
        Captures.Save(vr, "panels-3-animated-texture-frame-2.png");
        animation.LoopMode = AnimationLoopMode.Once;
        animation.Restart();
        Steps(vr, 2);

        //Assert
        animation.IsReady.Should().BeTrue();
        animation.FrameCount.Should().Be(2);
        animation.TotalDuration.Should().Be(TimeSpan.FromSeconds(1));
        ((int)first[0]).Should().BeGreaterThan(first[2], "the first frame is red");
        ((int)second[2]).Should().BeGreaterThan(second[0], "half a second later the blue frame shows");
        GpuSession.LeftPixel(vr.CaptureEyes(EyeSelection.Left), 0.5f, 0.5f)[0].Should().BeGreaterThan((byte)150, "a restart shows the first frame again");
    }

    [Fact]
    public void A_panel_shows_an_ordinary_texture_and_refuses_a_model_s_own()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(64);
        vr.Step(GpuSession.Ahead());
        using Panel panel = vr.Panels.Create(PanelPlacement.Head(1.2f, 0f, new Vector2(1.2f, 1.2f)));
        byte[] green = { 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255 };
        GpuTexture texture = vr.Graphics.CreateTextureFromRgba(green, 2, 2);

        //Act
        panel.SetTexture(texture);
        Steps(vr, 2);

        //Assert
        GpuSession.LeftPixel(vr.CaptureEyes(EyeSelection.Left), 0.5f, 0.5f)[1].Should().BeGreaterThan((byte)150);
        Action modelTexture = () => panel.SetTexture(new GpuTexture(null, 0, 1, 1, TextureFormat.Rgba8Unorm, 1, TextureColorSpace.Srgb, null));
        modelTexture.Should().Throw<ArgumentException>();
    }
}
