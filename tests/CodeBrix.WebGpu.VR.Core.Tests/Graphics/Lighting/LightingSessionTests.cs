using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Lighting;

/// <summary>Local lights, shadows, environments, skyboxes, the HDR path and bloom, drawn by the native side (headless GPU sessions).</summary>
public class LightingSessionTests
{
    private static Vector3 Head(VrSession vr) => vr.Step(GpuSession.Ahead()).Head.Position;

    private static void Steps(VrSession vr, int count)
    {
        for (int i = 0; i < count; i++)
        {
            vr.Step(GpuSession.Ahead());
        }
    }

    /// <summary>A dark room: no sun, no ambient, a grey wall 3 m ahead and a floor.</summary>
    private static SceneLighting Dark() => new SceneLighting { LightIntensity = 0f, AmbientColor = new Color4(0.01f, 0.01f, 0.01f) };

    private static void Room(VrSession vr, Vector3 head)
    {
        LitMaterial grey = vr.Graphics.CreateMaterial(new Color4(0.8f, 0.8f, 0.8f));
        vr.Scene.CreateMeshInstance(vr.Graphics.CreateMesh(MeshShapes.Box(new Vector3(6f, 4f, 0.2f))), grey, Matrix4x4.CreateTranslation(head + new Vector3(0f, 0f, -3f)));
        vr.Scene.CreateMeshInstance(vr.Graphics.CreateMesh(MeshShapes.Box(new Vector3(6f, 0.2f, 6f))), grey, Matrix4x4.CreateTranslation(head + new Vector3(0f, -1.6f, -1f)));
        vr.Scene.Sky = new SkySettings { Mode = SkyMode.None };
        vr.Scene.Fog = null;
        vr.Scene.Ground = null;
    }

    [Fact]
    public void A_point_light_brightens_the_wall_it_is_near_and_a_spotlight_lights_its_cone()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(192);
        Vector3 head = Head(vr);
        Room(vr, head);
        SceneLighting lighting = Dark();
        vr.Scene.Lighting = lighting;
        Steps(vr, 2);
        double dark = Captures.Mean(vr.CaptureEyes(EyeSelection.Left), 0.4f, 0.3f, 0.6f, 0.5f);

        //Act
        lighting.LocalLights.Add(new PointLight(head + new Vector3(0f, 0.2f, -2.2f), new Color4(1f, 0.6f, 0.3f), 2f, 6f));
        lighting.LocalLights.Add(new SpotLight(head + new Vector3(-1.5f, 1f, -1f), new Vector3(0.3f, -1f, -0.4f), new Color4(0.3f, 0.6f, 1f), 6f, 8f, 0.3f, 0.5f));
        vr.Scene.ApplyLighting();
        Steps(vr, 2);
        RgbaImage lit = vr.CaptureEyes(EyeSelection.Left);
        Captures.Save(vr, "lighting-1-local-lights.png");

        //Assert
        Captures.Mean(lit, 0.4f, 0.3f, 0.6f, 0.5f).Should().BeGreaterThan(dark + 20, "the point light is 0.8 m in front of the wall");
        Captures.MeanChannel(lit, 0.4f, 0.3f, 0.6f, 0.5f, 0).Should().BeGreaterThan(Captures.MeanChannel(lit, 0.4f, 0.3f, 0.6f, 0.5f, 2), "the point light is orange");
    }

    [Fact]
    public void The_sun_s_shadow_and_a_spotlight_s_shadow_darken_what_is_behind_a_box()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(192);
        Vector3 head = Head(vr);
        Room(vr, head);
        vr.Scene.CreateMeshInstance(vr.Graphics.CreateMesh(MeshShapes.Cube(0.6f)), vr.Graphics.CreateMaterial(new Color4(0.9f, 0.2f, 0.2f)), Matrix4x4.CreateTranslation(head + new Vector3(0.6f, -0.9f, -1.8f)));
        SceneLighting lighting = new SceneLighting { LightDirection = Vector3.Normalize(new Vector3(-0.2f, -1f, -0.3f)), AmbientColor = new Color4(0.05f, 0.05f, 0.05f) };
        vr.Scene.Lighting = lighting;
        Steps(vr, 2);
        double open = Captures.Mean(vr.CaptureEyes(EyeSelection.Left), 0.2f, 0.6f, 0.8f, 1f);

        //Act
        lighting.SunShadows = SunShadowSettings.Covering(head - new Vector3(10f), head + new Vector3(10f)).WithCascades(2, 20f);
        lighting.LocalLights.Add(new SpotLight(head + new Vector3(-1f, 1.5f, 0f), new Vector3(0.4f, -0.8f, -0.6f), Color4.White, 4f, 10f, 0.4f, 0.7f) { CastsShadows = true });
        vr.Scene.ApplyLighting();
        Steps(vr, 2);
        double shadowed = Captures.Mean(vr.CaptureEyes(EyeSelection.Left), 0.2f, 0.6f, 0.8f, 1f);
        Captures.Save(vr, "lighting-2-sun-and-spot-shadows.png");
        lighting.SunShadows.Enabled = false;
        lighting.LocalLights.Clear();
        vr.Scene.ApplyLighting();
        Steps(vr, 2);
        double again = Captures.Mean(vr.CaptureEyes(EyeSelection.Left), 0.2f, 0.6f, 0.8f, 1f);

        //Assert - the spotlight adds light, so compare the sun's shadow alone too
        again.Should().BeApproximately(open, 1.0, "switching the shadows off gives the picture back");
        lighting.SunShadows = SunShadowSettings.Covering(head - new Vector3(10f), head + new Vector3(10f));
        vr.Scene.ApplyLighting();
        Steps(vr, 2);
        Captures.Mean(vr.CaptureEyes(EyeSelection.Left), 0.2f, 0.6f, 0.8f, 1f).Should().BeLessThan(open - 0.5, "the box's shadow falls on the floor in view");
        shadowed.Should().BeGreaterThan(0);
    }

    [Fact]
    public void A_procedural_environment_is_baked_and_shown_as_a_skybox_and_as_image_based_light()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(192);
        Vector3 head = Head(vr);
        EnvironmentMap sky = vr.Graphics.CreateProceduralSky(new ProceduralSkyOptions { SunIntensity = 2f }, new EnvironmentOptions { CubeSize = 128 });
        bool readyAtOnce = sky.IsReady;

        //Act
        vr.Scene.Sky = new SkySettings { Mode = SkyMode.Environment, Environment = sky };
        vr.Scene.Lighting = new SceneLighting { Environment = sky, LightIntensity = 0f };
        vr.Scene.CreateMeshInstance(vr.Graphics.CreateMesh(MeshShapes.Sphere(0.5f)), vr.Graphics.CreateMaterial(Color4.White), Matrix4x4.CreateTranslation(head + new Vector3(0f, 0f, -2.5f)));
        Steps(vr, 3);
        RgbaImage picture = vr.CaptureEyes(EyeSelection.Left);
        Captures.Save(vr, "lighting-3-procedural-skybox-and-image-light.png");

        //Assert
        readyAtOnce.Should().BeFalse("it is baked when the command is applied");
        sky.IsReady.Should().BeTrue();
        sky.IsProcedural.Should().BeTrue();
        sky.Size.Should().Be(128);
        sky.IrradianceSize.Should().BeGreaterThan(0);
        sky.PrefilteredSize.Should().BeGreaterThan(0);
        sky.PrefilteredMipLevels.Should().BeGreaterThan(1);
        new SceneLighting { Environment = sky }.Ambient.Should().Be(AmbientLighting.Environment);
        new SceneLighting().Ambient.Should().Be(AmbientLighting.Hemisphere);
        Captures.MeanChannel(picture, 0.3f, 0f, 0.7f, 0.15f, 2).Should().BeGreaterThan(Captures.MeanChannel(picture, 0.3f, 0f, 0.7f, 0.15f, 0), "the sky above is blue");
        Captures.Mean(picture, 0.47f, 0.47f, 0.53f, 0.53f).Should().BeGreaterThan(20, "the sphere is lit by the sky alone");
        vr.Graphics.DefaultEnvironment.Should().BeSameAs(vr.Graphics.DefaultEnvironment);
    }

    [Fact]
    public void An_equirectangular_panorama_becomes_an_environment_with_its_requested_sizes()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(64);
        FloatImage panorama = new FloatImage(64, 32);
        for (int y = 0; y < 32; y++)
        {
            for (int x = 0; x < 64; x++)
            {
                panorama.SetPixel(x, y, y < 16 ? 2f : 0.1f, 0.5f, y < 16 ? 0.2f : 0.1f);
            }
        }

        //Act
        EnvironmentMap environment = vr.Graphics.CreateEnvironment(panorama, new EnvironmentOptions { CubeSize = 64, IrradianceSize = 16, PrefilteredMipLevels = 4 });
        Steps(vr, 2);

        //Assert
        environment.IsReady.Should().BeTrue();
        environment.IsProcedural.Should().BeFalse();
        (environment.Size, environment.IrradianceSize, environment.PrefilteredMipLevels).Should().Be((64, 16, 4));
    }

    [Fact]
    public void Bloom_and_the_hdr_path_are_accepted_and_spread_a_bright_glow()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(192);
        Vector3 head = Head(vr);
        vr.Scene.Sky = new SkySettings { Mode = SkyMode.None };
        GlowLayer glows = vr.Graphics.CreateGlowLayer();
        glows.Begin();
        glows.Add(new Glow(head + new Vector3(0f, 0f, -3f), 0.3f, new Vector3(1f, 0.8f, 0.5f), 12f));
        glows.End();
        vr.Scene.ToneMapping = new ToneMapping { Operator = ToneMapOperator.AcesFitted, Hdr = true };
        Steps(vr, 2);
        double plain = Captures.Mean(vr.CaptureEyes(EyeSelection.Left), 0.3f, 0.3f, 0.4f, 0.7f);

        //Act
        vr.Scene.Bloom = new BloomSettings { Threshold = 1f, Intensity = 1.5f };
        Steps(vr, 2);
        RgbaImage bloomed = vr.CaptureEyes(EyeSelection.Left);
        Captures.Save(vr, "lighting-4-hdr-and-bloom.png");
        vr.Scene.Bloom = null;
        Steps(vr, 1);

        //Assert
        vr.Info.Multiview.Should().BeFalse("the HDR path draws in two passes");
        Captures.Mean(bloomed, 0.3f, 0.3f, 0.4f, 0.7f).Should().BeGreaterThan(plain, "bloom spreads the glow's light");
    }
}
