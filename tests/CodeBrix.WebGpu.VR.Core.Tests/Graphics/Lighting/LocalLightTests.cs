using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Visibility;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Lighting;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Lighting;

/// <summary>
/// Point lights and spotlights: the falloff, the cone, the light at a point, the importance and the choice of the
/// sixteen that matter most to a view (host tests ported from the WebPlatform graphics crate's local_lights.rs and
/// scene_lighting.rs).
/// </summary>
public class LocalLightTests
{
    private static float Radians(float degrees) => degrees * MathF.PI / 180f;

    private static LocalLight Point(Vector3 position, float intensity, float range) => new PointLight(position, Color4.White, intensity, range);

    private static int[] Select(IReadOnlyList<LocalLight> lights, TestCamera camera, CullVolume view, int limit = SceneLighting.MaxLocalLights)
    {
        int[] chosen = new int[limit];
        float[] importance = new float[limit];
        int count = LocalLightShading.Select(lights, camera.Position, view, chosen, importance);
        return chosen.AsSpan(0, count).ToArray();
    }

    [Fact]
    public void Falloff_is_the_inverse_square_eased_to_exactly_zero_at_the_range()
    {
        //Arrange
        float previous = float.MaxValue;
        bool falling = true;

        //Act
        for (int step = 1; step <= 100; step++)
        {
            float value = LocalLight.Falloff(step * 0.1f, 10f);
            falling &= value < previous && value >= 0f;
            previous = value;
        }

        //Assert - far inside a long range: the inverse square; exactly 0 at and beyond the range; falling all the way
        LocalLight.Falloff(1f, 1000f).Should().BeApproximately(1f, 1e-6f);
        LocalLight.Falloff(2f, 1000f).Should().BeApproximately(0.25f, 1e-6f);
        LocalLight.Falloff(4f, 1000f).Should().BeApproximately(1f / 16f, 1e-5f);
        LocalLight.Falloff(10f, 10f).Should().Be(0f);
        LocalLight.Falloff(25f, 10f).Should().Be(0f);
        falling.Should().BeTrue();

        // The window: at half the range (1 - 1/16)^2 of the inverse square.
        LocalLight.Falloff(5f, 10f).Should().BeApproximately(MathF.Pow(1f - (1f / 16f), 2f) / 25f, 1e-7f);

        // No end with an infinite range; capped at 1 cm at the light itself.
        LocalLight.Falloff(100f, float.PositiveInfinity).Should().BeApproximately(1e-4f, 1e-9f);
        LocalLight.Falloff(0f, 10f).Should().Be(LocalLight.Falloff(0.01f, 10f));
        LocalLightShading.FalloffFactor(3f, 0.1f).Should().Be(LocalLight.Falloff(3f, 10f));
    }

    [Fact]
    public void Cone_is_full_inside_the_inner_angle_and_eases_to_zero_at_the_outer()
    {
        //Arrange
        SpotLight spot = new SpotLight(Vector3.Zero, -Vector3.UnitY, Color4.White, 1f, 10f, Radians(20), Radians(40));
        float previous = 1f;
        bool falling = true;

        //Act
        for (int degrees = 21; degrees < 40; degrees++)
        {
            float value = spot.Cone(Radians(degrees));
            falling &= value < previous && value > 0f;
            previous = value;
        }

        //Assert
        spot.Cone(0f).Should().Be(1f);
        spot.Cone(Radians(20)).Should().Be(1f);
        spot.Cone(Radians(40)).Should().Be(0f);
        spot.Cone(Radians(60)).Should().Be(0f);
        falling.Should().BeTrue();

        // Smooth at both ends: the steps next to the edges are small.
        (1f - spot.Cone(Radians(20.5f))).Should().BeLessThan(0.01f);
        spot.Cone(Radians(39.5f)).Should().BeLessThan(0.01f);

        // Inner beyond outer: a hard edge at the outer angle; the outer angle at most a quarter turn.
        SpotLight hard = new SpotLight(Vector3.Zero, -Vector3.UnitY, Color4.White, 1f, 10f, 1f, 0.5f);
        hard.Cone(0.49f).Should().Be(1f);
        hard.Cone(0.51f).Should().Be(0f);
        SpotLight wide = new SpotLight(Vector3.Zero, -Vector3.UnitY, Color4.White, 1f, 10f, Radians(20), 3f);
        wide.Cone((MathF.PI / 2f) + 0.01f).Should().Be(0f);
        LocalLightShading.ConeFactor(1f, 0.9f, 0.8f).Should().Be(1f);
    }

    [Fact]
    public void LightAt_combines_the_falloff_and_the_cone()
    {
        //Arrange
        LocalLight spot = new SpotLight(new Vector3(0, 4, 0), new Vector3(0, -2, 0), Color4.White, 3f, 8f, 0.3f, 0.6f);
        LocalLight noDirection = new SpotLight(Vector3.Zero, Vector3.Zero, Color4.White, 1f, 5f, 0.3f, 0.6f);

        //Act
        float below = spot.LightAt(Vector3.Zero);

        //Assert - to the side (45 degrees off the axis): outside the outer cone; behind the lamp; switched off
        below.Should().BeApproximately(LocalLight.Falloff(4f, 8f), 1e-7f);
        spot.LightAt(new Vector3(4, 0, 0)).Should().Be(0f);
        spot.LightAt(new Vector3(0, 6, 0)).Should().Be(0f);
        Point(Vector3.Zero, 0f, 5f).LightAt(Vector3.UnitX).Should().Be(0f);
        Point(Vector3.Zero, 1f, 0f).LightAt(Vector3.UnitX).Should().Be(0f);
        noDirection.IsLit.Should().BeFalse();
        Point(Vector3.Zero, 1f, float.PositiveInfinity).IsLit.Should().BeTrue();
        new PointLight(Vector3.Zero, Color4.Black, 5f, 5f).IsLit.Should().BeFalse("a black colour gives no light");
    }

    [Fact]
    public void Select_chooses_the_sixteen_that_matter_most_to_the_view()
    {
        //Arrange - the default camera at z = 5 looking at the origin; 20 equal lights in a row in front of it
        TestCamera camera = new TestCamera();
        CullVolume view = CullVolume.FromViewProjection(camera.GetViewProjectionMatrix(1f));
        List<LocalLight> lights = new List<LocalLight>();
        for (int index = 0; index < 20; index++) lights.Add(Point(new Vector3(0, 0, -index * 2f), 1f, 5f));

        // A very bright one far away still counts; one behind the camera whose reach does not get into the view does not; one switched off does not.
        lights.Add(Point(new Vector3(0, 0, -60), 10000f, 5f));
        lights.Add(Point(new Vector3(0, 0, 30), 100f, 5f));
        lights.Add(Point(new Vector3(0, 0, -1), 0f, 5f));

        //Act
        int[] chosen = Select(lights, camera, view);

        //Assert - the brightest first; the nearest fifteen of the row follow, nearest first; the five furthest are skipped
        chosen.Length.Should().Be(16);
        chosen[0].Should().Be(20, "the brightest first");
        chosen.Should().NotContain(21);
        chosen.Should().NotContain(22);
        chosen.AsSpan(1).ToArray().Should().Equal(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14);

        // Behind the camera but reaching into the view: kept.
        List<LocalLight> reaching = new List<LocalLight>(lights) { [21] = Point(new Vector3(0, 0, 6), 100f, 5f) };
        Select(reaching, camera, view).Should().Contain(21);

        // Fewer than the limit: all that light the view, in order of importance.
        Select(lights.GetRange(0, 3), camera, view).Should().Equal(0, 1, 2);

        // A light whose reach is entirely off to the side: skipped; a volume with no planes holds everything.
        LocalLight[] side = { Point(new Vector3(500, 0, 0), 1f, 10f), Point(new Vector3(500, 0, 0), 1f, float.PositiveInfinity) };
        Select(side, camera, view).Should().Equal(1);
        Select(side, camera, CullVolume.FromPlanes()).Should().Equal(0, 1);
    }

    [Fact]
    public void Select_keeps_the_list_order_among_equal_importance_and_skips_null_entries()
    {
        //Arrange - twenty equally important lights at the same place, with a null among them
        TestCamera camera = new TestCamera();
        List<LocalLight> lights = new List<LocalLight>();
        for (int index = 0; index < 20; index++) lights.Add(index == 3 ? null : Point(Vector3.Zero, 1f, 5f));

        //Act
        int[] chosen = Select(lights, camera, CullVolume.FromViewProjection(camera.GetViewProjectionMatrix(1f)));

        //Assert
        chosen.Should().Equal(0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16);
    }

    [Fact]
    public void Importance_is_the_brightest_channel_over_the_squared_distance_at_least_one_metre()
    {
        //Arrange
        LocalLight red = new PointLight(new Vector3(0, 0, 4), new Color4(2f, 0.5f, 0f), 3f, 10f);

        //Act
        float far = red.Importance(Vector3.Zero);
        float near = red.Importance(new Vector3(0, 0, 4.5f));

        //Assert
        far.Should().BeApproximately(6f / 16f, 1e-6f);
        near.Should().BeApproximately(6f, 1e-6f, "at least 1 m");
        Point(Vector3.Zero, 0f, 5f).Importance(Vector3.One).Should().Be(0f);
    }

    [Fact]
    public void a_spotlight_casts_no_shadows_by_default_and_sixteen_local_lights_are_shaded_at_most()
    {
        //Arrange
        SpotLight spot = new SpotLight(Vector3.Zero, -Vector3.UnitY, Color4.White, 1f, 5f, 0.2f, 0.4f);

        //Act
        bool casts = spot.CastsShadows;

        //Assert
        casts.Should().BeFalse();
        SceneLighting.MaxLocalLights.Should().Be(16);
        SceneLighting.MaxShadowedSpotlights.Should().Be(4);
    }
}
