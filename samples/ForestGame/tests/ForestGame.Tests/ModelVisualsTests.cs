using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics;
using ForestGame.Present;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Tests;

/// <summary>The model visuals' assets (the Rust game's models.rs test, and the asset tables).</summary>
public class ModelVisualsTests
{
    /// <summary>
    /// The trunk radius of a tree model (model units) at 0.75 m above its base, what a walking body
    /// bumps into: where the opaque (bark) triangles cross that height, the 90th percentile of their
    /// horizontal distance from the model's vertical axis.
    /// </summary>
    private static float TrunkRadius(Model model)
    {
        const float at = 0.75f;
        ModelVertex[] vertices = model.Vertices.ToArray();
        uint[] indices = model.Indices.ToArray();
        var distances = new List<float>();
        foreach (ModelNode node in model.Nodes)
        {
            if (!node.InScene || node.MeshIndex < 0)
            {
                continue;
            }
            // Skinned meshes are in their bind space (the trees' skins rest at it).
            Matrix4x4 toModel = node.SkinIndex >= 0 ? Matrix4x4.Identity : model.RestNodeMatrices[node.Index];
            foreach (ModelPrimitive p in model.Meshes[node.MeshIndex].Primitives)
            {
                if (p.Material != null && p.Material.AlphaMode != MaterialAlphaMode.Opaque)
                {
                    continue;
                }
                int baseVertex = p.BaseVertex;
                for (uint t = 0; t + 2 < p.IndexCount; t += 3)
                {
                    Vector3 V(int k) => Vector3.Transform(vertices[baseVertex + (int)indices[(int)(p.FirstIndex + t) + k]].Position, toModel);
                    Vector3[] c = { V(0), V(1), V(2) };
                    for (int e = 0; e < 3; e++)
                    {
                        Vector3 a = c[e];
                        Vector3 b = c[(e + 1) % 3];
                        if ((a.Y - at) * (b.Y - at) < 0f)
                        {
                            Vector3 q = Vector3.Lerp(a, b, (at - a.Y) / (b.Y - a.Y));
                            distances.Add(MathF.Sqrt(q.X * q.X + q.Z * q.Z));
                        }
                    }
                }
            }
        }
        distances.Sort();
        return distances[(int)(distances.Count * 0.9f)];
    }

    /// <summary>The simulation's trunk radii and heights (which block walking) are the models' own.</summary>
    [Fact]
    public void the_sims_trunks_are_the_models_trunks()
    {
        //Arrange
        using VrSession vr = TestGame.OpenLogic();
        var options = new ModelLoadOptions { LoadTextures = false };

        for (int k = 0; k < ModelVisuals.TreeModels.Length; k++)
        {
            (TreeKind kind, (string Species, string Variant)[] variants) = ModelVisuals.TreeModels[k];
            (TreeKind simKind, (float Trunk, float Height)[] sim) = WorldConstants.TreeModels[k];
            kind.Should().Be(simKind);
            variants.Length.Should().Be(sim.Length);
            for (int i = 0; i < variants.Length; i++)
            {
                //Act
                (string species, string v) = variants[i];
                Model model = vr.Graphics.LoadModel(Path.Combine(TestGame.Assets, $"trees/{species}/{species}_{v}.gltf"), options);
                float measured = TrunkRadius(model);

                //Assert
                MathF.Abs(measured - sim[i].Trunk).Should().BeLessThan(0.01f, $"{species}_{v}: trunk {measured} m, the sim has {sim[i].Trunk}");
                MathF.Abs(model.BoundsMax.Y - model.BoundsMin.Y - sim[i].Height).Should().BeLessThan(0.1f, $"{species}_{v}: height");
                model.Dispose();
            }
        }
    }

    /// <summary>The simulation's floor details (their tops are what the player stands on) are the models' own.</summary>
    [Fact]
    public void the_sims_detail_extents_and_tops_are_the_models()
    {
        //Arrange
        using VrSession vr = TestGame.OpenLogic();
        var options = new ModelLoadOptions { LoadTextures = false };

        foreach ((DetailKind kind, (float Extent, float Top)[] sim) in WorldConstants.DetailModels)
        {
            string[] names = ModelVisuals.DetailModels.First(d => d.Kind == kind).Names;
            names.Length.Should().Be(sim.Length, $"{kind}: one entry per model the visuals load");
            for (int i = 0; i < names.Length; i++)
            {
                //Act
                Model model = vr.Graphics.LoadModel(Path.Combine(TestGame.Assets, $"details/Models/{names[i]}.gltf"), options);
                Vector3 e = model.BoundsMax - model.BoundsMin;
                float extent = MathF.Max(MathF.Max(e.X, e.Y), e.Z);

                //Assert
                MathF.Abs(extent - sim[i].Extent).Should().BeLessThan(0.001f, $"{names[i]}: extent {extent}");
                MathF.Abs(model.BoundsMax.Y - sim[i].Top).Should().BeLessThan(0.001f, $"{names[i]}: top {model.BoundsMax.Y}");
                model.Dispose();
            }
        }
    }

    [Fact]
    public void every_asset_the_visuals_name_is_there()
    {
        //Arrange
        string a = TestGame.Assets;
        var files = new List<string>();
        foreach ((_, (string species, string v)[] variants) in ModelVisuals.TreeModels)
        {
            foreach ((string species, string v) in variants)
            {
                files.Add($"trees/{species}/{species}_{v}.gltf");
                files.Add($"trees/{species}/{species}_{v}_distant.gltf");
            }
        }
        foreach ((_, string[] names) in ModelVisuals.DetailModels)
        {
            foreach (string n in names)
            {
                files.Add($"details/Models/{n}.gltf");
            }
        }
        foreach (Species s in SpeciesInfo.All)
        {
            files.Add(GameAssets.AnimalFile(s));
        }
        foreach (Temple t in TempleInfo.All)
        {
            files.Add(GameAssets.TempleFile(t));
        }
        files.Add("avian/avian.glb");
        files.Add(GameAssets.FontFile);

        //Assert
        foreach (string f in files)
        {
            File.Exists(Path.Combine(a, f)).Should().BeTrue(f);
        }
    }
}
