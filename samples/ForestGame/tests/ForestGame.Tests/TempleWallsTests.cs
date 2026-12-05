using System;
using System.IO;
using System.Numerics;
using System.Text.Json;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics;
using ForestGame.Present;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Tests;

/// <summary>The temples' walls from their geometry (the Rust game's temple_walls.rs test).</summary>
public class TempleWallsTests
{
    /// <summary>Each temple has walls; the arrival point and the way from it towards the temple's front are open; the temple's own interior viewpoint is reachable from outside.</summary>
    [Fact]
    public void Of_finds_temple_walls_with_ways_in()
    {
        //Arrange
        using VrSession vr = TestGame.OpenLogic();
        var arrival = new Vector2(WorldConstants.TempleArrival.X, WorldConstants.TempleArrival.Z);

        foreach (Temple t in TempleInfo.All)
        {
            //Act
            Model model = vr.Graphics.LoadModel(Path.Combine(TestGame.Assets, GameAssets.TempleFile(t)), new ModelLoadOptions { LoadTextures = false });
            Walls walls = TempleWalls.Of(model);

            //Assert
            walls.BlockedCells.Should().BeGreaterThan(50, $"{t.Code()}: walls found");
            walls.Blocks(arrival, 0.25f).Should().BeFalse($"{t.Code()}: the arrival point is open");
            using JsonDocument info = JsonDocument.Parse(File.ReadAllText(Path.Combine(TestGame.Assets, "temples", GameAssets.TempleFolder(t), "model-info.json")));
            JsonElement camera = info.RootElement.GetProperty("interior_camera_m");
            var inside = new Vector2(camera[0].GetSingle(), camera[2].GetSingle());
            walls.Reachable(arrival, inside, 0.25f).Should().BeTrue($"{t.Code()}: the interior can be walked into");
            // Every blocked cell knows the height of its walls (a player above it is not blocked; one coming down
            // there stands on it): at least the band that found it, at most the temple's own top.
            float tallest = 0f;
            for (int z = 0; z < walls.Depth; z++)
            {
                for (int x = 0; x < walls.Width; x++)
                {
                    if (walls.IsBlocked(x, z))
                    {
                        walls.TopOf(x, z).Should().BeInRange(TempleWalls.BandLow, model.BoundsMax.Y + 1e-3f);
                        tallest = MathF.Max(tallest, walls.TopOf(x, z));
                    }
                }
            }
            TestContext.Current.TestOutputHelper?.WriteLine($"{t.Code()}: walls up to {tallest:0.0} m, the model's top {model.BoundsMax.Y:0.0} m");
            model.Dispose();
        }
    }
}
