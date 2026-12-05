using System;
using System.Buffers.Binary;
using System.Linq;
using System.Numerics;
using System.Text;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Loading;
using Cbmd = CodeBrix.WebGpu.VR.Graphics.Cbmd;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Models;

// Real models of the forest game loaded through the managed model path (glTF -> model -> CBMD blob). The expected
// numbers were taken from a comparison outside the repository in which the WebPlatform reference converter turned
// every one of the game's 97 model files into a CBMD blob BYTE FOR BYTE identical to the one this loader writes.
public class ModelLoadingTests
{
    private static void Near(Vector3 actual, Vector3 expected) => (actual - expected).Length().Should().BeLessThan(1e-4f, actual + " vs " + expected);

    [Fact]
    public void A_tree_loads_with_its_skin_and_its_two_wind_clips()
    {
        //Act
        (Model tree, ModelImportResult result) = GameAssets.Load("trees/douglas_fir/douglas_fir_05.gltf");

        //Assert
        tree.Name.Should().Be("douglas_fir_05");
        tree.Meshes.Count.Should().Be(1);
        tree.Meshes[0].Primitives.Count.Should().Be(2);
        tree.Materials.Count.Should().Be(3);
        tree.Nodes.Count.Should().Be(14);
        tree.RootNodes.Count.Should().Be(2);
        tree.Skins.Count.Should().Be(1);
        tree.Textures.Count.Should().Be(2);
        tree.VertexCount.Should().Be(11401);
        tree.IndexCount.Should().Be(32166);
        tree.TriangleCount.Should().Be(10722);
        tree.SkinVertices.Length.Should().Be(11401);
        tree.AnimationNames.Should().Equal("Breeze", "GentleGust");
        tree.Animations[0].Duration.Should().Be(16f);
        tree.Animations[1].Duration.Should().Be(24f);
        tree.Animations[0].Channels.Count.Should().Be(12);
        tree.AnimatedNodes.Count.Should().Be(12);
        Near(tree.BoundsMin, new Vector3(-5.4007244f, 0f, -5.1341257f));
        Near(tree.BoundsMax, new Vector3(5.618117f, 29.993292f, 4.736688f));
        Near(tree.CullingBoundsMin, new Vector3(-6.2037907f, -0.6773311f, -5.9367137f));
        Near(tree.CullingBoundsMax, new Vector3(6.5922103f, 30.871758f, 5.632447f));
        tree.Warnings.Count.Should().Be(0);
        result.Blob.Length.Should().Be(24166320);
        tree.Textures.All(t => t.IsModelTexture && t.Handle == 0UL).Should().BeTrue();
        tree.Textures[0].Width.Should().Be(2048);
        tree.Textures[0].ColorSpace.Should().Be(TextureColorSpace.Srgb);
        tree.Textures[0].MipLevelCount.Should().Be(12);
    }

    [Fact]
    public void The_distant_twin_of_a_tree_has_the_same_clips_on_fewer_parts()
    {
        //Act
        (Model distant, _) = GameAssets.Load("trees/douglas_fir/douglas_fir_05_distant.gltf");

        //Assert
        distant.Nodes.Count.Should().Be(6);
        distant.TriangleCount.Should().Be(2950);
        distant.AnimationNames.Should().Equal("Breeze", "GentleGust");
        distant.Animations[0].Channels.Count.Should().Be(4);
        Near(distant.BoundsMax, new Vector3(6.04582f, 29.112118f, 5.5559525f));
    }

    [Fact]
    public void A_tree_and_its_distant_twin_loaded_together_share_their_textures_in_one_blob()
    {
        //Act
        ModelImportResult both = ModelImport.Load(
            new[] { ModelImportSource.FromFile(GameAssets.Path("trees/douglas_fir/douglas_fir_05.gltf")), ModelImportSource.FromFile(GameAssets.Path("trees/douglas_fir/douglas_fir_05_distant.gltf")) },
            new ModelLoadOptions());

        //Assert
        both.Models.Count.Should().Be(2);
        both.Textures.Count.Should().Be(2, "the bark and the foliage atlas are stored once for both");
        ReferenceEquals(both.Models[0].Textures[0], both.Models[1].Textures[0]).Should().BeTrue();
        SectionCount(both.Blob, "MODL").Should().Be(2);
        SectionCount(both.Blob, "TXTR").Should().Be(2);
        both.Blob.Length.Should().BeLessThan(24166320 + 23416784 - 20_000_000);
    }

    [Fact]
    public void A_prop_loads_with_its_six_ground_textures()
    {
        //Act
        (Model log, _) = GameAssets.Load("details/Models/fallen_cedar_log_01.gltf");

        //Assert
        log.Meshes[0].Primitives.Count.Should().Be(6);
        log.Materials.Count.Should().Be(6);
        log.Textures.Count.Should().Be(6);
        log.Samplers.Count.Should().Be(1);
        log.TriangleCount.Should().Be(20092);
        log.VertexCount.Should().Be(40956);
        log.Animations.Count.Should().Be(0);
        log.Textures.Count(t => t.ColorSpace == TextureColorSpace.Linear).Should().Be(4, "normal and ARM maps are data");
        Near(log.BoundsMin, new Vector3(-1.6368312f, 0.015f, -0.34102586f));
        Near(log.BoundsMax, new Vector3(1.7596323f, 0.70405865f, 0.49136087f));
        Near(log.CullingBoundsMax, log.BoundsMax);
    }

    [Fact]
    public void An_animal_loads_with_its_eight_clips()
    {
        //Act
        (Model fox, _) = GameAssets.Load("animals/animal-fox.glb");

        //Assert
        fox.Meshes.Count.Should().Be(6);
        fox.Nodes.Count.Should().Be(8);
        fox.Skins.Count.Should().Be(0);
        fox.TriangleCount.Should().Be(568);
        fox.AnimationNames.Should().Equal("static", "idle", "walk", "run", "eat", "dance", "gesture-positive", "gesture-negative");
        fox.Animations[fox.FindAnimation("walk")].Duration.Should().Be(0.5f);
        fox.FindAnimation("fly").Should().Be(-1);
        fox.Textures.Count.Should().Be(1);
        fox.Textures[0].Width.Should().Be(512);
        Near(fox.BoundsMax, new Vector3(0.625f, 1.6863247f, 0.93465006f));
        Near(fox.CullingBoundsMin, new Vector3(-1.0206457f, -0.50151986f, -1.7207953f));
        Near(fox.RestNodeMatrices[7].Translation, new Vector3(-0.25f, 0.3f, 0.25f));
    }

    [Fact]
    public void The_Avian_loads_with_Her_flight_clips()
    {
        //Act
        (Model avian, _) = GameAssets.Load("avian/avian.glb");

        //Assert
        avian.Meshes.Count.Should().Be(11);
        avian.Nodes.Count.Should().Be(13);
        avian.TriangleCount.Should().Be(1798);
        avian.AnimationNames.Should().Equal("static", "idle", "fly", "take-off", "land", "create", "nod-yes", "nod-no");
        avian.Animations[avian.FindAnimation("fly")].Duration.Should().Be(0.6f);
        avian.Animations[avian.FindAnimation("create")].Duration.Should().Be(2f);
        Near(avian.BoundsMax, new Vector3(1.3424947f, 2.51f, 0.5654582f));
        Near(avian.CullingBoundsMax, new Vector3(2.4221363f, 4.2733445f, 0.95570517f));
    }

    [Fact]
    public void A_temple_loads_and_simplifies_at_load()
    {
        //Arrange
        const string temple = "temples/T07_Aurora_Shell_Cathedral/T07_Aurora_Shell_Cathedral.gltf";

        //Act
        (Model full, _) = GameAssets.Load(temple);
        (Model simple, _) = GameAssets.Load(temple, new ModelLoadOptions { SimplifyCell = 0.1f, LoadTextures = false });

        //Assert
        full.Meshes.Count.Should().Be(19);
        full.Meshes.Sum(m => m.Primitives.Count).Should().Be(81);
        full.Materials.Count.Should().Be(33);
        full.Nodes.Count.Should().Be(19);
        full.VertexCount.Should().Be(564765);
        full.TriangleCount.Should().Be(283119);
        full.Textures.Count.Should().Be(6);
        full.AnimationNames.Should().Equal("SacredFlame");
        full.Animations[0].Duration.Should().Be(4f);
        Near(full.BoundsMin, new Vector3(-19.8f, 0f, -19.8f));
        Near(full.BoundsMax, new Vector3(19.8f, 21.087847f, 24.004416f));
        simple.TriangleCount.Should().Be(120575);
        simple.VertexCount.Should().Be(240321);
        simple.Textures.Count.Should().Be(0, "textures were not asked for");
        Near(simple.BoundsMax, full.BoundsMax);
    }

    [Fact]
    public void Without_KeepCpuData_the_geometry_is_not_kept_but_the_numbers_are()
    {
        //Act
        (Model fox, _) = GameAssets.Load("animals/animal-fox.glb", new ModelLoadOptions { KeepCpuData = false, LoadTextures = false });

        //Assert
        fox.Vertices.Length.Should().Be(0);
        fox.Indices.Length.Should().Be(0);
        fox.VertexCount.Should().Be(993);
        fox.TriangleCount.Should().Be(568);
        Near(fox.CullingBoundsMin, new Vector3(-1.0206457f, -0.50151986f, -1.7207953f));
    }

    [Fact]
    public void The_blob_has_the_CBMD_header_and_every_section_in_order()
    {
        //Act
        (_, ModelImportResult result) = GameAssets.Load("avian/avian.glb");
        byte[] blob = result.Blob;

        //Assert
        Encoding.ASCII.GetString(blob, 0, 4).Should().Be("CBMD");
        BinaryPrimitives.ReadUInt16LittleEndian(blob.AsSpan(4)).Should().Be((ushort)1);
        BinaryPrimitives.ReadUInt16LittleEndian(blob.AsSpan(6)).Should().Be((ushort)0);
        BinaryPrimitives.ReadUInt32LittleEndian(blob.AsSpan(8)).Should().Be(18u);
        BinaryPrimitives.ReadUInt32LittleEndian(blob.AsSpan(16)).Should().Be((uint)blob.Length);
        string[] tags = Enumerable.Range(0, 18).Select(s => Encoding.ASCII.GetString(blob, 32 + (s * 24), 4)).ToArray();
        tags.Should().Equal("STRG", "U32S", "F32S", "MODL", "MESH", "PRIM", "MTGT", "MTRL", "TXTR", "SMPL", "NODE", "SKIN", "ANIM", "CHAN", "VTX0", "IDX0", "SKV0", "PIX0");
        SectionCount(blob, "MESH").Should().Be(11);
        SectionCount(blob, "NODE").Should().Be(13);
        SectionCount(blob, "ANIM").Should().Be(8);
        SectionCount(blob, "MTRL").Should().Be(2, "the material and the glTF default material");
        (blob.Length % 16).Should().Be(0);
    }

    [Fact]
    public void The_blob_of_a_load_passes_the_writers_own_checks_again()
    {
        //Arrange
        ModelImportResult result = ModelImport.Load(new[] { ModelImportSource.FromFile(GameAssets.Path("animals/animal-deer.glb")) }, new ModelLoadOptions());
        SharedTextures textures = new SharedTextures();
        foreach (var t in result.Models[0].Textures) textures.Add(null, t.ColorSpace, new Cbmd.ModelTextureData { Name = t.Label, Width = t.Width, Height = t.Height, Pixels = new byte[t.Width * t.Height * 4], ColorSpace = Cbmd.CbmdColorSpace.Srgb });

        //Act
        Cbmd.ModelDataSet set = CbmdConversion.ToSet(result.Models, textures);
        Action check = () => Cbmd.ModelDataValidator.Validate(set);

        //Assert
        check.Should().NotThrow();
        Cbmd.ModelDataWriter.Write(set).Length.Should().Be(result.Blob.Length);
    }

    [Fact]
    public void A_simplified_copy_equals_simplifying_at_load()
    {
        //Arrange
        (Model log, ModelImportResult loaded) = GameAssets.Load("details/Models/fallen_cedar_log_01.gltf");

        //Act
        ModelImportResult copy = ModelImport.Simplify(log.Content, 0.12f);
        (_, ModelImportResult atLoad) = GameAssets.Load("details/Models/fallen_cedar_log_01.gltf", new ModelLoadOptions { SimplifyCell = 0.12f });
        Model simple = new Model(null, 0, copy.Models[0]);

        //Assert
        copy.Blob.AsSpan().SequenceEqual(atLoad.Blob).Should().BeTrue();
        simple.TriangleCount.Should().Be(2230);
        simple.VertexCount.Should().Be(1538);
        simple.Textures.Count.Should().Be(6);
        loaded.Blob.Length.Should().BeGreaterThan(copy.Blob.Length);
    }

    [Fact]
    public void Simplified_vertices_stay_within_one_cell_of_the_original_bounds()
    {
        //Arrange
        const float cell = 0.12f;

        //Act
        (Model full, _) = GameAssets.Load("details/Models/mossy_boulder_01.gltf", new ModelLoadOptions { LoadTextures = false });
        (Model simple, _) = GameAssets.Load("details/Models/mossy_boulder_01.gltf", new ModelLoadOptions { LoadTextures = false, SimplifyCell = cell });

        //Assert
        full.TriangleCount.Should().Be(9600);
        simple.TriangleCount.Should().Be(4282);
        simple.TriangleCount.Should().BeGreaterThan(50);
        for (int m = 0; m < simple.Meshes.Count; m++)
        {
            for (int p = 0; p < simple.Meshes[m].Primitives.Count; p++)
            {
                ModelPrimitive primitive = simple.Meshes[m].Primitives[p];
                ReadOnlySpan<ModelVertex> vertices = simple.Vertices.Span.Slice(primitive.BaseVertex, primitive.VertexCount);
                foreach (ModelVertex v in vertices)
                {
                    (v.Position.X >= primitive.BoundsMin.X - cell && v.Position.Y >= primitive.BoundsMin.Y - cell && v.Position.Z >= primitive.BoundsMin.Z - cell).Should().BeTrue();
                    (v.Position.X <= primitive.BoundsMax.X + cell && v.Position.Y <= primitive.BoundsMax.Y + cell && v.Position.Z <= primitive.BoundsMax.Z + cell).Should().BeTrue();
                }

                ReadOnlySpan<uint> indices = simple.Indices.Span.Slice((int)primitive.FirstIndex, (int)primitive.IndexCount);
                foreach (uint index in indices) index.Should().BeLessThan((uint)primitive.VertexCount);
            }
        }
    }

    [Fact]
    public void Sampling_a_clip_at_its_keys_gives_the_key_values()
    {
        //Arrange
        (Model fox, _) = GameAssets.Load("animals/animal-fox.glb", new ModelLoadOptions { LoadTextures = false });
        ModelAnimationChannel channel = fox.Animations[fox.FindAnimation("walk")].Channels.First(c => c.Path == AnimationPath.Rotation && c.KeyCount > 1);
        Span<float> value = stackalloc float[4];

        //Act
        channel.Sample(channel.Times.Span[1], value);

        //Assert
        for (int i = 0; i < 4; i++) Math.Abs(value[i] - channel.Values.Span[4 + i]).Should().BeLessThan(1e-6f);
    }

    [Fact]
    public void A_loaded_models_materials_are_read_only()
    {
        //Arrange
        (Model fox, _) = GameAssets.Load("animals/animal-fox.glb", new ModelLoadOptions { LoadTextures = false });

        //Act
        Action change = () => fox.Materials[0].Unlit = true;

        //Assert
        change.Should().Throw<InvalidOperationException>();
    }

    [Fact]
    public void A_missing_file_is_reported()
    {
        //Act
        Action load = () => ModelImport.Load(new[] { ModelImportSource.FromFile(GameAssets.Path("animals/no-such-animal.glb")) }, null);

        //Assert
        load.Should().Throw<System.IO.FileNotFoundException>();
    }

    private static int SectionCount(byte[] blob, string tag)
    {
        for (int s = 0; s < 18; s++)
        {
            int entry = 32 + (s * 24);
            if (Encoding.ASCII.GetString(blob, entry, 4) == tag) return (int)BinaryPrimitives.ReadUInt32LittleEndian(blob.AsSpan(entry + 8));
        }

        return -1;
    }
}
