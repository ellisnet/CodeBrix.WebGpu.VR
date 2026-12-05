using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using ForestGame.Present;
using ForestGame.Rules.Present;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Tests;

/// <summary>The placeholder world drawn as boxes (the controllers are drawn by the library, not here).</summary>
public class PlaceholderBoxesTests
{
    private static (Vector3 Lo, Vector3 Hi) Extent(IEnumerable<BoxShape> boxes)
    {
        var lo = new Vector3(float.MaxValue);
        var hi = new Vector3(float.MinValue);
        foreach (BoxShape b in boxes)
        {
            foreach (Vector3 corner in new[] { new Vector3(-0.5f), new Vector3(0.5f), new Vector3(-0.5f, -0.5f, 0.5f), new Vector3(0.5f, 0.5f, -0.5f), new Vector3(-0.5f, 0.5f, 0.5f), new Vector3(0.5f, -0.5f, -0.5f), new Vector3(-0.5f, 0.5f, -0.5f), new Vector3(0.5f, -0.5f, 0.5f) })
            {
                Vector3 p = Vector3.Transform(corner, b.World);
                lo = Vector3.Min(lo, p);
                hi = Vector3.Max(hi, p);
            }
        }
        return (lo, hi);
    }

    [Fact]
    public void Animal_boxes_have_the_real_sizes()
    {
        foreach (Species s in SpeciesInfo.All)
        {
            //Act
            var boxes = new List<BoxShape>();
            PlaceholderBoxes.Animal(s, 0, Vector3.Zero, 0f, Animation.Idle, 0f, boxes);
            (Vector3 lo, Vector3 hi) = Extent(boxes);

            //Assert
            float length = hi.Z - lo.Z;
            (length > s.Length() * 0.8f && length < s.Length() * 1.3f).Should().BeTrue($"{s} {length}");
            lo.Y.Should().BeGreaterThanOrEqualTo(-1e-4f, $"{s} stands on the ground");
        }
    }

    [Fact]
    public void Avian_boxes_are_about_human_sized_with_wide_wings()
    {
        //Act
        var boxes = new List<BoxShape>();
        PlaceholderBoxes.Avian(new Vector3(0f, 10f, 0f), 0f, 0.25f, 1f, boxes);

        //Assert
        float tall = boxes.Max(b => b.Center.Y) - boxes.Min(b => b.Center.Y);
        float wide = boxes.Max(b => b.Center.X) - boxes.Min(b => b.Center.X);
        (tall is > 1.3f and < 2.2f).Should().BeTrue($"{tall}");
        wide.Should().BeGreaterThan(2.5f);
    }

    [Fact]
    public void levels_load_with_their_scenery_and_markers_follow_highlights()
    {
        //Arrange
        using VrSession vr = TestGame.OpenLogic();
        using var visuals = new PlaceholderVisuals(vr);
        Forest forest = Forest.Generate(1);

        //Act & Assert
        visuals.LoadLevel(Level.OfForest(forest));
        visuals.LevelBoxes.Should().BeGreaterThan(forest.Trees.Count * 2);
        visuals.LoadLevel(Level.OfTemple(Temple.T06));
        visuals.LevelBoxes.Should().BeGreaterThan(40);
        visuals.Spawn(5, ThingKind.Animal(Species.Raccoon), 0, new Placement(Vector3.Zero, 0f));
        visuals.Tick(0f);
        visuals.ThingBoxes.Should().BeGreaterThan(10, "the raccoon's boxes");
        visuals.SetHighlight(5, Highlight.Ready);
        visuals.Tick(0.1f);
        visuals.Remove(5);
        visuals.Tick(0.2f);
        visuals.ThingBoxes.Should().Be(0);
    }

    [Fact]
    public void Marker_is_a_ring_and_a_diamond_in_the_highlight_colour()
    {
        //Act
        var boxes = new List<BoxShape>();
        PlaceholderBoxes.Marker(Species.Fox, new Vector3(2f, 0f, -3f), PlaceholderBoxes.MarkerColour(Highlight.InReach).Value, 0f, boxes);

        //Assert
        boxes.Should().HaveCount(17);
        boxes.All(b => b.Unlit && b.Colour == new Vector3(1f, 0.92f, 0.1f)).Should().BeTrue();
        PlaceholderBoxes.MarkerColour(Highlight.None).Should().BeNull();
        boxes[16].Center.Y.Should().BeGreaterThan(Species.Fox.Height(), "the diamond floats over the animal");
    }

    [Fact]
    public void Forest_boxes_follow_the_seed()
    {
        //Act
        List<BoxShape> a = PlaceholderBoxes.Forest(Forest.Generate(7));
        List<BoxShape> b = PlaceholderBoxes.Forest(Forest.Generate(7));

        //Assert
        a.Should().Equal(b);
        Math.Abs(a.Count - 2546).Should().BeLessThan(1, "the seed-7 placeholder forest of the earlier proofs");
    }
}
