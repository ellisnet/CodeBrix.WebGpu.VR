using System.Drawing;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;

/// <summary>Multiview (both eyes in one pass) against one pass per eye: the same pictures, a setting that changes while running.</summary>
public class MultiviewTests
{
    private static VrSession Open(MultiviewMode mode)
    {
        try
        {
            return VrSession.OpenHeadless(new HeadlessOptions { Gpu = true, EyeSize = new Size(256, 256), RenderScale = 1f, Base = new SessionOptions { Multiview = mode } });
        }
        catch (VrException ex)
        {
            Assert.Skip("No GPU on this machine: " + ex.Message);
            return null;
        }
    }

    /// <summary>A heavy-ish scene: 400 lit boxes in rows, a local light, glows and the default sky, ground and fog.</summary>
    private static RgbaImage Draw(VrSession vr, string capture)
    {
        Vector3 head = vr.Step(GpuSession.Ahead()).Head.Position;
        Mesh box = vr.Graphics.CreateMesh(MeshShapes.Cube(0.4f));
        LitMaterial[] materials = { vr.Graphics.CreateMaterial(new Color4(0.8f, 0.3f, 0.2f)), vr.Graphics.CreateMaterial(new Color4(0.2f, 0.7f, 0.3f)), vr.Graphics.CreateMaterial(new Color4(0.3f, 0.4f, 0.9f)) };
        for (int z = 0; z < 20; z++)
        {
            for (int x = 0; x < 20; x++)
            {
                vr.Scene.CreateMeshInstance(box, materials[(x + z) % 3], Matrix4x4.CreateRotationY(x * 0.3f) * Matrix4x4.CreateTranslation(head + new Vector3((x - 10) * 0.9f, -1.2f + ((x * z) % 4 * 0.3f), -2f - (z * 0.9f))));
            }
        }

        SceneLighting lighting = new SceneLighting();
        lighting.LocalLights.Add(new PointLight(head + new Vector3(0f, 0f, -4f), new Color4(1f, 0.8f, 0.5f), 3f, 8f));
        vr.Scene.Lighting = lighting;
        GlowLayer glows = vr.Graphics.CreateGlowLayer();
        glows.Begin();
        glows.Add(new Glow(head + new Vector3(1f, 0.5f, -5f), 0.5f, new Vector3(0.4f, 0.8f, 1f), 2f));
        glows.End();
        for (int i = 0; i < 3; i++)
        {
            vr.Step(GpuSession.Ahead());
        }

        Captures.Save(vr, capture);
        return vr.CaptureEyes(EyeSelection.SideBySide);
    }

    [Fact]
    public void Multiview_on_and_off_draw_the_same_pictures()
    {
        //Arrange
        RgbaImage single;
        RgbaImage twoPass;
        bool singleUsed;
        bool twoPassUsed;

        //Act
        using (VrSession vr = Open(MultiviewMode.On))
        {
            single = Draw(vr, "multiview-1-on.png");
            singleUsed = vr.Info.Multiview;
            vr.Settings.Multiview.Should().Be(MultiviewMode.On);
        }

        using (VrSession vr = Open(MultiviewMode.Off))
        {
            twoPass = Draw(vr, "multiview-2-off-two-passes.png");
            twoPassUsed = vr.Info.Multiview;
        }

        //Assert
        singleUsed.Should().BeTrue();
        twoPassUsed.Should().BeFalse();
        (single.Width, single.Height).Should().Be((twoPass.Width, twoPass.Height));
        Captures.MaxDifference(single, twoPass).Should().BeLessThanOrEqualTo(1, "both ways give the same pictures within 1/255");
    }

    [Fact]
    public void Multiview_can_change_while_the_session_runs()
    {
        //Arrange
        using VrSession vr = Open(MultiviewMode.Off);
        vr.Step(GpuSession.Ahead());
        RuntimeSettings settings = vr.Settings;

        //Act
        settings.Multiview = MultiviewMode.On;
        vr.ApplySettings(settings);
        vr.Step(GpuSession.Ahead());
        vr.Step(GpuSession.Ahead());

        //Assert
        vr.Settings.Multiview.Should().Be(MultiviewMode.On);
        vr.Info.Multiview.Should().BeTrue();
        new RuntimeSettings().Multiview.Should().Be(RuntimeSettings.DefaultMultiview);
        new SessionOptions { Multiview = MultiviewMode.Off }.Settings.Multiview.Should().Be(MultiviewMode.Off);
    }
}
