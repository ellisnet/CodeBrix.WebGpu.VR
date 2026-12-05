using System;
using System.IO;
using System.Numerics;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Models;

/// <summary>
/// Published level-of-detail states with dithered fades, morph weights and material textures that change pixels, and
/// ray casts against instances and panels (headless GPU sessions, a test quad written as glTF).
/// </summary>
public class ModelEffectsTests
{
    private static void Steps(VrSession vr, int count)
    {
        for (int i = 0; i < count; i++)
        {
            vr.Step(GpuSession.Ahead());
        }
    }

    private static Model Quad(VrSession vr)
    {
        string path = QuadModel.Write();
        try
        {
            Model model = vr.Graphics.LoadModel(path);
            GpuSession.StepUntil(vr, () => model.IsReady).Should().BeTrue();
            return model;
        }
        finally
        {
            File.Delete(path);
        }
    }

    private static void Plain(VrSession vr)
    {
        vr.Scene.Sky = new SkySettings { Mode = SkyMode.None };
        vr.Scene.Fog = new Fog { Color = new Color4(0.02f, 0.02f, 0.03f), Start = 500f, End = 1000f };
        vr.Scene.Ground = null;
        vr.Scene.Lighting = new SceneLighting { LightDirection = new Vector3(0f, 0f, -1f), AmbientColor = new Color4(0.4f, 0.4f, 0.4f) };
    }

    [Fact]
    public void A_level_of_detail_publishes_whole_levels_dithered_fades_in_64ths_and_its_cut_off()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(256);
        Vector3 head = vr.Step(GpuSession.Ahead()).Head.Position;
        Plain(vr);
        Model quad = Quad(vr);
        LodInstance lod = new LodInstance(Matrix4x4.CreateTranslation(head + new Vector3(0f, 0f, -2f)), new[] { new LodLevel(quad.CreateInstance(), 5f), new LodLevel(quad.CreateInstance(), 20f) }) { FadeBand = 0.2f, Hysteresis = 0f };
        vr.Scene.Add(lod);
        LodState At(float distance)
        {
            lod.World = Matrix4x4.CreateScale(distance * 0.8f) * Matrix4x4.CreateTranslation(head + new Vector3(0f, 0f, -distance));
            Steps(vr, 2);
            return lod.State;
        }

        //Act
        LodState near = At(2f);
        LodState fading = At(4.6f);
        LodState far = At(10f);
        LodState cutOff = At(18.5f);
        Captures.Save(vr, "models-1-lod-dithered-fade-to-the-cut-off.png");
        LodState beyond = At(30f);

        //Assert
        near.Should().Be(LodState.Whole(0));
        fading.Kind.Should().Be(LodStateKind.Fading);
        (fading.Level, fading.NextLevel).Should().Be((0, 1));
        fading.Progress.Should().BeInRange(0.01f, 0.99f);
        (fading.Progress * 64f).Should().BeApproximately(MathF.Round(fading.Progress * 64f), 1e-3f, "the fade moves in 1/64 steps");
        far.Should().Be(LodState.Whole(1));
        (cutOff.Kind, cutOff.Level, cutOff.NextLevel).Should().Be((LodStateKind.Fading, 1, -1));
        cutOff.GetShownLevels().Length.Should().Be(1);
        beyond.Should().Be(LodState.BeyondCutOff);
        lod.StateFrame.Should().BeGreaterThan(0ul);
    }

    [Fact]
    public void Morph_weights_and_a_material_texture_change_what_is_drawn_until_cleared()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(128);
        Vector3 head = vr.Step(GpuSession.Ahead()).Head.Position;
        Plain(vr);
        Model quad = Quad(vr);
        ModelInstance instance = quad.CreateInstance(Matrix4x4.CreateScale(1.5f) * Matrix4x4.CreateTranslation(head + new Vector3(0f, 0f, -1.5f)));
        Steps(vr, 2);
        byte[] plain = GpuSession.LeftPixel(vr.CaptureEyes(EyeSelection.Left), 0.5f, 0.5f);
        byte[] red = new byte[16];
        for (int i = 0; i < 16; i += 4)
        {
            red[i] = 255;
            red[i + 3] = 255;
        }

        GpuTexture redTexture = vr.Graphics.CreateTextureFromRgba(red, 2, 2);

        //Act
        quad.SetMaterialTexture(quad.Materials.Count, ModelTextureKind.BaseColor, redTexture);
        Steps(vr, 2);
        byte[] textured = GpuSession.LeftPixel(vr.CaptureEyes(EyeSelection.Left), 0.5f, 0.5f);
        Captures.Save(vr, "models-2-material-texture.png");
        instance.SetMorphWeight(0, 0, 1f);
        Steps(vr, 2);
        RgbaImage movedImage = vr.CaptureEyes(EyeSelection.Left);
        byte[] moved = GpuSession.LeftPixel(movedImage, 0.5f, 0.5f);
        byte[] background = GpuSession.LeftPixel(movedImage, 0.05f, 0.05f);
        Captures.Save(vr, "models-3-morph-weight-moves-the-quad-away.png");
        instance.ResetPose();
        quad.SetMaterialTexture(quad.Materials.Count, ModelTextureKind.BaseColor, null);
        Steps(vr, 2);
        byte[] back = GpuSession.LeftPixel(vr.CaptureEyes(EyeSelection.Left), 0.5f, 0.5f);

        //Assert
        ((int)plain[0]).Should().BeGreaterThan(40, "the grey quad is lit");
        ((int)textured[0]).Should().BeGreaterThan(textured[1] + 40, "the red texture tints the quad");
        ((int)moved[0]).Should().BeInRange(background[0] - 2, background[0] + 2, "a weight of 1 moves the quad 10 m to the side: the fog colour shows");
        ((int)back[0]).Should().BeInRange(plain[0] - 3, plain[0] + 3);
        instance.GetMorphWeights(0).ToArray().Should().Equal(0f);
        Action ownTexture = () => quad.SetMaterialTexture(0, ModelTextureKind.BaseColor, new GpuTexture(null, 0, 1, 1, TextureFormat.Rgba8Unorm, 1, TextureColorSpace.Srgb, null));
        ownTexture.Should().Throw<ArgumentException>();
    }

    [Fact]
    public void A_ray_cast_hits_a_mesh_instance_s_bounds_and_a_panel_s_pixel_from_the_frame_after_the_first_call()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(64);
        Vector3 head = vr.Step(GpuSession.Ahead()).Head.Position;
        MeshInstance box = vr.Scene.CreateMeshInstance(vr.Graphics.CreateMesh(MeshShapes.Cube(1f)), vr.Graphics.CreateMaterial(Color4.White), Matrix4x4.CreateTranslation(head + new Vector3(2f, 0f, -3f)));
        using Panel panel = vr.Panels.Create(PanelPlacement.WorldFacing(head + new Vector3(-2f, 0f, -4f), new Vector3(0f, 0f, 1f), new Vector2(2f, 1f)));
        panel.SetPixels(new byte[200 * 100 * 4], 200, 100);
        Ray toBox = new Ray(head, new Vector3(2f, 0f, -3f));
        Ray toPanel = new Ray(head, new Vector3(-2f, 0f, -4f));

        //Act
        RayHit first = vr.Scene.RayCast(toBox);
        Steps(vr, 2);
        RayHit boxHit = vr.Scene.RayCast(toBox);
        RayHit panelHit = vr.Scene.RayCast(toPanel, RayTargets.Panels);
        RayHit nothing = vr.Scene.RayCast(new Ray(head, Vector3.UnitY));
        RayHit onlyPanels = vr.Scene.RayCast(toBox, RayTargets.Panels);

        //Assert
        first.Should().BeNull("the first call switches publication on");
        InstanceHit instanceHit = boxHit.Should().BeOfType<InstanceHit>().Subject;
        instanceHit.MeshInstance.Should().BeSameAs(box);
        instanceHit.Distance.Should().BeApproximately(new Vector3(2f, 0f, -3f).Length() - (0.5f * new Vector3(2f, 0f, -3f).Length() / 3f), 0.05f);
        PanelHit hitPanel = panelHit.Should().BeOfType<PanelHit>().Subject;
        hitPanel.Panel.Should().BeSameAs(panel);
        hitPanel.Pixel.X.Should().BeApproximately(100f, 2f);
        hitPanel.Pixel.Y.Should().BeApproximately(50f, 2f);
        hitPanel.Distance.Should().BeApproximately(new Vector3(-2f, 0f, -4f).Length(), 0.01f);
        nothing.Should().BeNull();
        onlyPanels.Should().BeNull();
    }
}
