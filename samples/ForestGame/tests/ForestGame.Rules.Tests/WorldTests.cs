using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Rules.Tests;

/// <summary>The Rust game's world tests: the forest, its colliders, temple walls and names.</summary>
public class WorldTests
{
    [Fact]
    public void the_same_seed_gives_the_same_forest()
    {
        //Arrange
        Forest a = Forest.Generate(42);

        //Act
        Forest again = Forest.Generate(42);
        Forest other = Forest.Generate(43);

        //Assert
        a.Equals(again).Should().BeTrue();
        a.Trees.SequenceEqual(other.Trees).Should().BeFalse();
    }

    [Fact]
    public void the_forest_is_full_but_its_clearings_and_paths_are_free()
    {
        foreach (ulong seed in new ulong[] { 1, 2, 3, 99 })
        {
            //Arrange
            Forest f = Forest.Generate(seed);

            //Assert
            f.Trees.Count.Should().BeInRange(150, 299);
            f.Clearings.Count.Should().BeGreaterThanOrEqualTo(5);
            foreach (DetailKind kind in new[] { DetailKind.Boulder, DetailKind.Log, DetailKind.Stump, DetailKind.Fern })
            {
                f.Details.Count(d => d.Kind == kind).Should().BeGreaterThanOrEqualTo(20, kind.ToString());
            }
            // No tree in the start clearing, nor on a path.
            foreach (Tree t in f.Trees)
            {
                var p = new Vector2(t.Position.X, t.Position.Z);
                Glam.Length(p).Should().BeGreaterThan(WorldConstants.StartClearing);
                f.Paths.All(s => Forest.SegmentDistance(p, s.A, s.B) > WorldConstants.PathHalfWidth).Should().BeTrue();
            }
            // The start is free to stand on, and walking along a path is never blocked.
            f.Blocked(Vector2.Zero, WorldConstants.PlayerRadius).Should().BeFalse();
            (Vector2 a, Vector2 b) = f.Paths[1];
            for (int k = 0; k <= 20; k++)
            {
                Vector2 p = Glam.Lerp(a, b, k / 20f);
                f.Colliders.Any(c => Glam.Length(c.Center - p) < c.Radius + WorldConstants.PlayerRadius).Should().BeFalse();
            }
        }
    }

    [Fact]
    public void walking_into_a_tree_slides_around_it_and_the_edge_holds()
    {
        //Arrange
        Forest f = Forest.Generate(5);
        Tree t = f.Trees[0];
        Vector3 target = t.Position + new Vector3(0.05f, 1.6f, 0f);

        //Act
        Vector3 got = f.Constrain(t.Position + new Vector3(2f, 1.6f, 0f), target);
        Vector3 outside = f.Constrain(Vector3.Zero, new Vector3(500f, 1f, 0f));

        //Assert
        float d = Glam.Length(new Vector2(got.X - t.Position.X, got.Z - t.Position.Z));
        d.Should().BeGreaterThanOrEqualTo(t.TrunkRadius + WorldConstants.PlayerRadius - 0.02f);
        got.Y.Should().Be(1.6f);
        outside.X.Should().BeLessThanOrEqualTo(WorldConstants.ForestHalf - WorldConstants.EdgeMargin + 1e-4f);
        Forest.ConstrainInTemple(Vector3.Zero, new Vector3(0f, 1f, 100f), null).Z.Should().BeLessThanOrEqualTo(WorldConstants.TempleBounds + 1e-4f);
    }

    [Fact]
    public void temple_walls_block_slide_and_never_trap()
    {
        //Arrange
        // A wall along x = 1 from z = -5 to 5.
        var w = new Walls(new Vector2(-10f, -10f), 0.25f, 80, 80);
        for (int k = 0; k <= 40; k++)
        {
            w.Block(new Vector2(1.1f, -5f + k * 0.25f));
        }
        const float r = WorldConstants.PlayerRadius;

        //Assert
        (w.Blocks(new Vector2(1f, 0f), r) && !w.Blocks(new Vector2(0f, 0f), r)).Should().BeTrue();
        // Walking into it stops short; walking diagonally slides along it.
        w.Constrain(new Vector2(0.6f, 0f), new Vector2(0.9f, 0f), r).Should().Be(new Vector2(0.6f, 0f));
        w.Constrain(new Vector2(0.6f, 0f), new Vector2(0.9f, 0.3f), r).Should().Be(new Vector2(0.6f, 0.3f));
        // Inside the wall (after a recentre): free to leave.
        w.Constrain(new Vector2(1.1f, 0f), new Vector2(1.6f, 0f), r).Should().Be(new Vector2(1.6f, 0f));
        // Round the end of the wall is a way through.
        w.Reachable(new Vector2(-2f, 0f), new Vector2(4f, 0f), r).Should().BeTrue();
        Forest.ConstrainInTemple(new Vector3(0.6f, 1.6f, 0f), new Vector3(0.9f, 1.6f, 0f), w).Should().Be(new Vector3(0.6f, 1.6f, 0f));
    }

    [Fact]
    public void temples_keep_their_names()
    {
        //Assert
        TempleInfo.FromCode("t07").Should().Be(Temple.T07);
        Temple.T05.Name().Should().Be("Violet Lotus of the Rain");
        Temple.T06.Name().Should().Be("Lotus of the First Ember");
        Temple.T08.Name().Should().Be("Crown of Living Flame");
        TempleInfo.FromCode("T09").Should().BeNull();
    }
}
