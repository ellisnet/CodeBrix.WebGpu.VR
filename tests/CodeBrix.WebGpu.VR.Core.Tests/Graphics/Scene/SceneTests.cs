using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;

public class SceneTests
{
    [Fact]
    public void A_mesh_instance_with_a_lit_material_is_drawn_in_front_of_the_head()
    {
        //Arrange
        using VrSession vr = GpuSession.Open();
        FrameInput first = vr.Step(GpuSession.Ahead());
        Vector3 head = first.Head.Position;
        using (vr.Batch())
        {
            Mesh cube = vr.Graphics.CreateMesh(MeshShapes.Box(new Vector3(1f)));
            LitMaterial red = vr.Graphics.CreateMaterial(new Color4(0.9f, 0.1f, 0.1f));
            vr.Scene.CreateMeshInstance(cube, red, Matrix4x4.CreateTranslation(head + new Vector3(0f, 0f, -2f)));
            vr.Scene.Lighting = new SceneLighting { LightDirection = new Vector3(0f, -1f, -0.3f), AmbientColor = new Color4(0.3f, 0.3f, 0.3f) };
            vr.Scene.Fog = new Fog { Color = new Color4(0.2f, 0.3f, 0.4f), Start = 20f, End = 80f };
            vr.Scene.Sky = new SkySettings { Zenith = new Vector3(0.1f, 0.2f, 0.5f) };
        }

        //Act
        vr.Step(GpuSession.Ahead());
        vr.Step(GpuSession.Ahead());
        RgbaImage left = vr.CaptureEyes(EyeSelection.Left);

        //Assert
        byte[] centre = GpuSession.LeftPixel(left, 0.5f, 0.5f);
        centre[0].Should().BeGreaterThan((byte)100);
        ((int)centre[0]).Should().BeGreaterThan(2 * centre[1], "the cube is red (sRGB-encoded)");
        vr.Statistics.ModelsDrawn.Should().Be(0u);
    }

    [Fact]
    public void A_full_fade_covers_the_view_with_its_colour_and_a_ground_switches_at_once()
    {
        //Arrange
        using VrSession vr = GpuSession.Open();
        byte[] rgba = new byte[4 * 4 * 4];
        for (int i = 0; i < rgba.Length; i += 4)
        {
            rgba[i] = 30;
            rgba[i + 1] = 160;
            rgba[i + 2] = 40;
            rgba[i + 3] = 255;
        }

        GpuTexture grass = vr.Graphics.CreateTextureFromRgba(rgba, 4, 4);
        Ground ground = vr.Graphics.CreateGround(new GroundSettings { Primary = new GroundMaterial { BaseColor = grass, TileSize = 2f } });
        vr.Scene.Ground = ground;
        vr.Scene.Fade = new FadeSettings { Color = new Color4(1f, 0f, 0f), Amount = 1f };

        //Act
        vr.Step(GpuSession.Ahead());
        RgbaImage left = vr.CaptureEyes(EyeSelection.Left);

        //Assert
        grass.IsReady.Should().BeTrue();
        ground.IsReady.Should().BeTrue();
        GpuSession.LeftPixel(left, 0.5f, 0.9f).Should().Equal(new byte[] { 255, 0, 0, 255 });

        //Act: the fade off, the ground seen below the horizon (green over grey)
        vr.Scene.Fade = null;
        vr.Step(GpuSession.Ahead());
        left = vr.CaptureEyes(EyeSelection.Left);
        byte[] below = GpuSession.LeftPixel(left, 0.5f, 0.95f);

        //Assert
        below[1].Should().BeGreaterThan(below[0]);
    }

    [Fact]
    public void Scene_values_read_back_what_was_set_and_every_look_is_accepted()
    {
        //Arrange
        using VrSession vr = GpuSession.Open();
        RenderQuality quality = new RenderQuality { DrawDistance = 90f, HiddenAreaMask = false };
        SkySettings skybox = new SkySettings { Mode = SkyMode.Environment };

        //Act
        vr.Scene.Quality = quality;
        vr.Scene.Vignette = 2f;
        vr.Scene.ToneMapping = new ToneMapping { Operator = ToneMapOperator.Clamp };
        vr.Scene.Sky = skybox;
        foreach (ToneMapOperator op in System.Enum.GetValues<ToneMapOperator>())
        {
            vr.Scene.ToneMapping = new ToneMapping { Operator = op, Hdr = op == ToneMapOperator.AcesFitted };
        }

        vr.Step(GpuSession.Ahead());

        //Assert
        vr.Scene.Quality.Should().BeSameAs(quality);
        vr.Scene.Vignette.Should().Be(1f);
        vr.Scene.Sky.Should().BeSameAs(skybox);
        vr.Scene.ToneMapping.Operator.Should().Be(ToneMapOperator.Clamp);
    }
}
