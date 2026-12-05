using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Drawing3D;

/// <summary>Rays against boxes for picking (host tests ported from the WebPlatform graphics crate's ray.rs).</summary>
public class RayTests
{
    private static void ShouldHit(float? hit, float expected)
    {
        hit.HasValue.Should().BeTrue("a hit at " + expected + " was expected");
        hit.Value.Should().BeApproximately(expected, 1e-4f);
    }

    [Fact]
    public void constructor_normalises_the_direction_and_At_walks_along_it()
    {
        //Arrange
        Ray ray = new Ray(new Vector3(1, 2, 3), new Vector3(0, 0, -10));

        //Act
        Vector3 point = ray.At(4f);

        //Assert
        ray.Direction.Should().Be(new Vector3(0, 0, -1));
        point.Should().Be(new Vector3(1, 2, -1));
        new Ray(Vector3.Zero, Vector3.Zero).Direction.Should().Be(Vector3.Zero);
    }

    [Fact]
    public void IntersectBox_hits_a_box_ahead_where_the_ray_enters_it()
    {
        //Arrange
        Ray ray = new Ray(new Vector3(0, 0, 10), -Vector3.UnitZ);
        Ray slanted = new Ray(new Vector3(5, 0, 5), new Vector3(-1, 0, -1));

        //Act
        float? straight = ray.IntersectBox(new Vector3(-1), new Vector3(1));
        float? corner = slanted.IntersectBox(new Vector3(-1), new Vector3(1));

        //Assert - at an angle: through the corner region, still the entry face
        ShouldHit(straight, 9f);
        ShouldHit(corner, 4f * MathF.Sqrt(2f));
    }

    [Fact]
    public void IntersectBox_misses_a_box_beside_or_behind_the_ray()
    {
        //Arrange
        Ray ray = new Ray(new Vector3(0, 0, 10), -Vector3.UnitZ);
        Ray away = new Ray(new Vector3(0, 0, 10), Vector3.UnitZ);
        Ray parallel = new Ray(new Vector3(0, 5, 10), -Vector3.UnitZ);

        //Act
        float? beside = ray.IntersectBox(new Vector3(2, -1, -1), new Vector3(4, 1, 1));
        float? behind = away.IntersectBox(new Vector3(-1), new Vector3(1));
        float? outsideSlab = parallel.IntersectBox(new Vector3(-1), new Vector3(1));

        //Assert
        beside.HasValue.Should().BeFalse();
        behind.HasValue.Should().BeFalse("the box is behind the origin");
        outsideSlab.HasValue.Should().BeFalse("parallel to a face and outside its slab");
    }

    [Fact]
    public void IntersectBox_from_inside_hits_where_the_ray_leaves()
        => ShouldHit(new Ray(new Vector3(0, 0, 0.5f), -Vector3.UnitZ).IntersectBox(new Vector3(-1), new Vector3(1)), 1.5f);

    [Fact]
    public void IntersectBox_handles_edges_flat_boxes_and_bad_boxes()
    {
        //Arrange
        Ray ray = new Ray(new Vector3(1, 0, 10), -Vector3.UnitZ);
        Ray down = new Ray(new Vector3(0.5f, 5, 0.5f), -Vector3.UnitY);

        //Act
        float? grazing = ray.IntersectBox(new Vector3(-1), new Vector3(1));
        float? flat = down.IntersectBox(new Vector3(-1, 0, -1), new Vector3(1, 0, 1));
        float? emptyBox = ray.IntersectBox(new Vector3(1), new Vector3(-1));
        float? nanBox = ray.IntersectBox(new Vector3(-1), new Vector3(1, float.NaN, 1));
        float? noDirection = new Ray(Vector3.Zero, Vector3.Zero).IntersectBox(new Vector3(-1), new Vector3(1));

        //Assert
        ShouldHit(grazing, 9f);
        ShouldHit(flat, 5f);
        emptyBox.HasValue.Should().BeFalse("min above max: empty");
        nanBox.HasValue.Should().BeFalse();
        noDirection.HasValue.Should().BeFalse();
    }

    [Fact]
    public void IntersectTransformedBox_tests_the_box_in_its_own_space()
    {
        //Arrange
        Vector3 min = new Vector3(-1);
        Vector3 max = new Vector3(1);
        Matrix4x4 world = Matrix4x4.CreateScale(2f) * Matrix4x4.CreateTranslation(10, 0, 0);
        Matrix4x4 rotated = Matrix4x4.CreateRotationY(MathF.PI / 4f) * Matrix4x4.CreateTranslation(10, 0, 0);
        Matrix4x4 mirrored = Matrix4x4.CreateScale(-3, 1, 1) * Matrix4x4.CreateTranslation(10, 0, 0);
        Ray ray = new Ray(Vector3.Zero, Vector3.UnitX);
        Ray pastCorner = new Ray(new Vector3(0, 0, 1.3f), Vector3.UnitX);

        //Act
        float? scaled = ray.IntersectTransformedBox(min, max, world);
        float? diamond = ray.IntersectTransformedBox(min, max, rotated);
        float? aligned = pastCorner.IntersectTransformedBox(new Vector3(8.6f, -1f, -1.42f), new Vector3(11.42f, 1f, 1.42f), Matrix4x4.Identity);
        float? slantedFace = pastCorner.IntersectTransformedBox(min, max, rotated);
        float? unevenMirror = ray.IntersectTransformedBox(min, max, mirrored);
        float? flattened = ray.IntersectTransformedBox(min, max, Matrix4x4.CreateScale(0, 1, 1));

        //Assert - moved to x = 10 and scaled by 2 (faces at 8 and 12); turned 45 degrees: a diamond whose corner points at the ray
        ShouldHit(scaled, 8f);
        ShouldHit(diamond, 10f - MathF.Sqrt(2f));
        aligned.HasValue.Should().BeTrue("the world-aligned box round the diamond is hit");
        slantedFace.HasValue.Should().BeTrue();
        slantedFace.Value.Should().BeGreaterThan(8.6f + 0.5f, "the diamond's slanted face, not the aligned box's");
        ShouldHit(unevenMirror, 7f);
        flattened.HasValue.Should().BeFalse("a scale of 0 cannot be inverted");
    }

    [Fact]
    public void NearestBoxHit_picks_the_closest_box_and_the_first_of_a_tie()
    {
        //Arrange
        Ray ray = new Ray(new Vector3(0, 0, 20), -Vector3.UnitZ);
        Vector3 min = new Vector3(-0.5f);
        Vector3 max = new Vector3(0.5f);
        (Vector3, Vector3, Matrix4x4)[] boxes =
        {
            (min, max, Matrix4x4.CreateTranslation(0, 0, -5)),
            (min, max, Matrix4x4.CreateTranslation(5, 0, 5)),
            (min, max, Matrix4x4.CreateTranslation(0, 0, 3)),
            (min, max, Matrix4x4.CreateTranslation(0, 0, 0)),
            (min, max, Matrix4x4.CreateTranslation(0, 0, 3)),
        };

        //Act
        (int Index, float Distance)? nearest = ray.NearestBoxHit(boxes);
        (int Index, float Distance)? asSequence = ray.NearestBoxHit((System.Collections.Generic.IEnumerable<(Vector3, Vector3, Matrix4x4)>)boxes);
        (int Index, float Distance)? behind = ray.NearestBoxHit(new[] { (min, max, Matrix4x4.CreateTranslation(0, 0, 30)) });
        (int Index, float Distance)? none = ray.NearestBoxHit(ReadOnlySpan<(Vector3, Vector3, Matrix4x4)>.Empty);

        //Assert
        nearest.HasValue.Should().BeTrue();
        nearest.Value.Index.Should().Be(2);
        nearest.Value.Distance.Should().BeApproximately(16.5f, 1e-4f);
        asSequence.Should().Be(nearest);
        behind.HasValue.Should().BeFalse("behind the origin");
        none.HasValue.Should().BeFalse();
    }
}
