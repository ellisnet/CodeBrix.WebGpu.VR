using System.Collections.Generic;
using System.Numerics;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Models;

/// <summary>Models loaded in C# and drawn natively: readiness, instances, levels of detail, poses, disposal.</summary>
public class ModelSessionTests
{
    [Fact]
    public void A_tree_and_its_distant_twin_load_together_and_draw_as_one_level_of_detail_with_its_wind_clip()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(64);
        IReadOnlyList<Model> pair = vr.Graphics.LoadModels(new[] { GameAssets.Path("trees/douglas_fir/douglas_fir_05.gltf"), GameAssets.Path("trees/douglas_fir/douglas_fir_05_distant.gltf") });

        //Act: made, placed and played in one batch, before the models are ready
        ModelInstance near;
        LodInstance lod;
        AnimationState breeze;
        using (vr.Batch())
        {
            near = pair[0].CreateInstance();
            ModelInstance far = pair[1].CreateInstance();
            lod = new LodInstance(Matrix4x4.CreateTranslation(0f, 0f, -8f), new[] { new LodLevel(near, 25f), new LodLevel(far, 150f) }) { Hysteresis = 0.12f };
            vr.Scene.Add(lod);
            breeze = near.Animation.Play("Breeze", AnimationLoopMode.Loop, 1f, 3.5f);
        }

        //Assert
        GpuSession.StepUntil(vr, () => pair[0].IsReady && pair[1].IsReady).Should().BeTrue();
        GpuSession.StepUntil(vr, () => breeze.Time > 3.5f).Should().BeTrue("the clip runs once the models are ready");
        vr.Statistics.ModelInstances.Should().Be(1u, "one scene instance draws the pair");
        breeze.IsActive.Should().BeTrue();
        lod.IsInScene.Should().BeTrue();
        lod.Dispose();
        vr.Step(GpuSession.Ahead());
        vr.Statistics.ModelInstances.Should().Be(0u);
    }

    [Fact]
    public void An_instance_publishes_its_pose_and_bounds_and_goes_with_its_model()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(64);
        Model fox = vr.Graphics.LoadModel(GameAssets.Path("animals/animal-fox.glb"));
        Matrix4x4 world = Matrix4x4.CreateTranslation(1f, 0f, -3f);
        ModelInstance instance = fox.CreateInstance(world);
        GpuSession.StepUntil(vr, () => fox.IsReady).Should().BeTrue();

        //Act
        instance.Animation.Play("walk");
        _ = instance.NodeMatrices;
        vr.Step(GpuSession.Ahead());
        vr.Step(GpuSession.Ahead());
        int version = instance.PoseVersion;
        vr.Step(GpuSession.Ahead());

        //Assert
        instance.PublishPose.Should().BeTrue("the first read turns publication on");
        instance.PoseVersion.Should().BeGreaterThan(version);
        instance.NodeMatrices.Length.Should().Be(fox.Nodes.Count);
        Vector3 root = instance.GetNodeWorldMatrix(fox.RootNodes[0]).Translation;
        root.X.Should().BeApproximately(1f, 0.5f);
        (Vector3 Min, Vector3 Max)? bounds = instance.WorldBounds;
        bounds.HasValue.Should().BeTrue();
        bounds.Value.Min.Z.Should().BeLessThan(-2f);
        instance.Highlight = new Vector3(0.5f, 0.45f, 0f);
        instance.SetNodeVisible(fox.RootNodes[0], false);
        instance.HasHiddenNodes.Should().BeTrue();

        //Act: the model goes, its instance with it
        fox.Dispose();
        vr.Step(GpuSession.Ahead());

        //Assert
        instance.IsDisposed.Should().BeTrue();
        vr.Statistics.ModelInstances.Should().Be(0u);
    }

    [Fact]
    public void A_simplified_copy_is_a_model_of_its_own_with_fewer_triangles()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(64);
        Model log = vr.Graphics.LoadModel(GameAssets.Path("details/Models/fallen_cedar_log_01.gltf"));

        //Act
        Model simple = log.CreateSimplified(0.12f);
        simple.CreateInstance(Matrix4x4.CreateTranslation(0f, 0f, -4f));

        //Assert
        simple.TriangleCount.Should().BeLessThan(log.TriangleCount);
        GpuSession.StepUntil(vr, () => simple.IsReady && log.IsReady).Should().BeTrue();
        vr.Statistics.ModelInstances.Should().Be(1u);
    }
}
