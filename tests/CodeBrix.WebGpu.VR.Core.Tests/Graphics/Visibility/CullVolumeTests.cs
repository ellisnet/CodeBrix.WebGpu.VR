using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Visibility;

/// <summary>The convex view volume and its conservative box test (host tests ported from the WebPlatform graphics crate's cull_volume.rs).</summary>
public class CullVolumeTests
{
    /// <summary>At z = 10 looking down -z at the origin, 60 degrees vertical field of view, near 1, far 100.</summary>
    private static TestCamera ViewCamera() => new TestCamera { Position = new Vector3(0, 0, 10), Target = Vector3.Zero, FieldOfView = 60f * MathF.PI / 180f, NearPlane = 1f, FarPlane = 100f };

    private static bool UnitBoxAt(CullVolume volume, Vector3 at) => volume.IntersectsTransformedBox(new Vector3(-0.5f), new Vector3(0.5f), Matrix4x4.CreateTranslation(at));

    [Fact]
    public void FromViewProjection_keeps_what_the_camera_sees_and_drops_what_is_outside()
    {
        //Arrange
        CullVolume volume = CullVolume.FromViewProjection(ViewCamera().GetViewProjectionMatrix(1f));

        //Act
        bool[] outside = { UnitBoxAt(volume, new Vector3(0, 0, 12)), UnitBoxAt(volume, new Vector3(0, 0, -95)), UnitBoxAt(volume, new Vector3(20, 0, 0)), UnitBoxAt(volume, new Vector3(0, 20, 0)) };

        //Assert - behind the camera, beyond the far plane, far to the side, above
        volume.Planes.Length.Should().Be(6);
        UnitBoxAt(volume, Vector3.Zero).Should().BeTrue();
        outside.Should().Equal(false, false, false, false);

        // At 10 m the half-height of the view is tan(30 deg) * 10 = 5.77: a box at x = 6 still reaches into it (its near
        // side is at 5.5); one at x = 7 does not (its near side, 6.5, is outside even at its far face, where the
        // half-width is 6.06).
        UnitBoxAt(volume, new Vector3(6, 0, 0)).Should().BeTrue();
        UnitBoxAt(volume, new Vector3(7, 0, 0)).Should().BeFalse();

        // Straddling the near plane.
        UnitBoxAt(volume, new Vector3(0, 0, 9.2f)).Should().BeTrue();
        volume.ContainsPoint(Vector3.Zero).Should().BeTrue();
        volume.ContainsPoint(new Vector3(0, 0, 11)).Should().BeFalse();
    }

    [Fact]
    public void FromViewProjection_widens_the_view_with_the_aspect_ratio()
    {
        //Arrange
        CullVolume narrow = CullVolume.FromViewProjection(ViewCamera().GetViewProjectionMatrix(1f));
        CullVolume wide = CullVolume.FromViewProjection(ViewCamera().GetViewProjectionMatrix(2f));
        Vector3 at = new Vector3(9, 0, 0);

        //Act
        bool inNarrow = UnitBoxAt(narrow, at);
        bool inWide = UnitBoxAt(wide, at);

        //Assert
        inNarrow.Should().BeFalse();
        inWide.Should().BeTrue();
    }

    [Fact]
    public void IntersectsTransformedBox_tests_the_box_where_it_is_placed()
    {
        //Arrange - a long thin box along x
        CullVolume volume = CullVolume.FromViewProjection(ViewCamera().GetViewProjectionMatrix(1f));
        Vector3 min = new Vector3(-1f, -0.1f, -0.1f);
        Vector3 max = new Vector3(1f, 0.1f, 0.1f);
        Matrix4x4 upright = Matrix4x4.CreateRotationZ(MathF.PI / 2f) * Matrix4x4.CreateTranslation(10, 0, 0);
        Matrix4x4 longer = Matrix4x4.CreateScale(10, 1, 1) * Matrix4x4.CreateTranslation(10, 0, 0);
        Matrix4x4 mirroredAway = Matrix4x4.CreateTranslation(-20, 0, 0) * Matrix4x4.CreateScale(-1, 1, 1);

        //Act
        bool standing = volume.IntersectsTransformedBox(min, max, upright);
        bool stretched = volume.IntersectsTransformedBox(min, max, longer);
        bool mirrored = volume.IntersectsTransformedBox(min, max, mirroredAway);
        bool mirroredHere = volume.IntersectsTransformedBox(min, max, Matrix4x4.CreateScale(-1, 1, 1));

        //Assert - upright at x = 10: still outside; scaled 10x along its length it reaches back into the view; a mirroring transform is no different
        standing.Should().BeFalse();
        stretched.Should().BeTrue();
        mirrored.Should().BeFalse();
        mirroredHere.Should().BeTrue();
    }

    [Fact]
    public void empty_boxes_are_outside_and_non_finite_places_are_never_culled()
    {
        //Arrange
        CullVolume volume = CullVolume.FromViewProjection(ViewCamera().GetViewProjectionMatrix(1f));

        //Act
        bool empty = volume.IntersectsBox(Vector3.One, Vector3.Zero);
        bool nonFinite = volume.IntersectsTransformedBox(Vector3.Zero, Vector3.One, Matrix4x4.CreateTranslation(new Vector3(float.NaN)));
        bool point = volume.IntersectsBox(Vector3.Zero, Vector3.Zero);

        //Assert - a degenerate box (a point) inside is inside
        empty.Should().BeFalse();
        nonFinite.Should().BeTrue();
        point.Should().BeTrue();
    }

    [Fact]
    public void an_orthographic_matrix_gives_a_box_such_as_a_light_s_volume()
    {
        //Arrange - half-width and half-height 2; near 1 to far 100 in front of z = 10
        TestCamera light = ViewCamera();
        light.Orthographic = true;
        light.OrthographicHeight = 4f;
        CullVolume volume = CullVolume.FromViewProjection(light.GetViewProjectionMatrix(1f));

        //Act - the same as planes given by hand: x in -2..2 only (the zero plane is left out)
        CullVolume slab = CullVolume.FromPlanes(new Vector4(1, 0, 0, 2), new Vector4(-2, 0, 0, 4), Vector4.Zero);

        //Assert
        UnitBoxAt(volume, new Vector3(2.3f, 0, 0)).Should().BeTrue();
        UnitBoxAt(volume, new Vector3(2.6f, 0, 0)).Should().BeFalse();
        UnitBoxAt(volume, new Vector3(0, 0, -91)).Should().BeFalse();
        slab.Planes.Length.Should().Be(2);
        UnitBoxAt(slab, new Vector3(2.3f, 50, 0)).Should().BeTrue();
        UnitBoxAt(slab, new Vector3(-2.6f, 0, 0)).Should().BeFalse();
        CullVolume.FromPlanes().IntersectsBox(new Vector3(1e9f), new Vector3(1e9f + 1f)).Should().BeTrue();
    }

    [Fact]
    public void FromViewProjection_normalises_its_planes()
    {
        //Arrange
        TestCamera camera = ViewCamera();

        //Act
        CullVolume fromMatrix = CullVolume.FromViewProjection(camera.GetViewProjectionMatrix(1.5f));

        //Assert
        fromMatrix.Planes.Length.Should().Be(6);
        foreach (Vector4 plane in fromMatrix.Planes.ToArray()) new Vector3(plane.X, plane.Y, plane.Z).Length().Should().BeApproximately(1f, 1e-5f);
    }
}
