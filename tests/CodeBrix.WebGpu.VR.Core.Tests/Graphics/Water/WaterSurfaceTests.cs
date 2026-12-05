using System.Numerics;
using System.Runtime.CompilerServices;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Water;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Water;

/// <summary>
/// A water surface's mappings and CPU answers (ported from the WebPlatform graphics crate's water/tests_surface.rs and
/// tests_shape_flow.rs): field points from picking rays, the round trip to the world, the mask's coordinates, the
/// open-water passthroughs and the opacity outside a mask. (The CPU answers never read a field's texture or a mask's
/// native picture: a texture object without a session and a mask object holding only its coverage stand in for them.)
/// </summary>
public class WaterSurfaceTests
{
    private static GpuTexture SmallTexture() => new GpuTexture(null, 0, 1, 1, TextureFormat.Rgba8Unorm, 1, TextureColorSpace.Linear, null);

    private static WaterMask MaskOf(WaterCoverage coverage)
    {
        WaterMask mask = (WaterMask)RuntimeHelpers.GetUninitializedObject(typeof(WaterMask));
        mask.Coverage = coverage;
        return mask;
    }

    [Fact]
    public void FieldPoint_maps_a_ray_into_field_units_with_rotation_and_round_trips()
    {
        //Arrange
        WaterSurface surface = new WaterSurface { Center = new Vector3(2f, 0.5f, -1f), Size = new Vector2(8f, 4f), Rotation = 0.6f };
        Ray down = new Ray(new Vector3(2f, 10f, -1f), -Vector3.UnitY);

        //Act
        Vector2? middle = surface.FieldPoint(down);
        Vector3 corner = surface.ToWorld(Vector2.Zero);

        //Assert - straight down onto the centre: the middle of the field; column 0, row 0 at the corner of least local X and Z
        Vector2.Distance(middle.Value, new Vector2(4f, 2f)).Should().BeLessThan(1e-4f);
        foreach (Vector2 field in new[] { new Vector2(0.5f, 0.5f), new Vector2(7.5f, 1f), new Vector2(3f, 3.9f) })
        {
            Vector3 world = surface.ToWorld(field);
            world.Y.Should().BeApproximately(0.5f, 1e-6f);
            Vector2.Distance(surface.ToField(world), field).Should().BeLessThan(1e-4f);
            Vector3 from = world + new Vector3(0.3f, 5f, -0.2f);
            Vector2.Distance(surface.FieldPoint(new Ray(from, world - from)).Value, field).Should().BeLessThan(1e-3f);
        }

        Vector3.Distance(corner, surface.Center + WaterMath.RotateY(new Vector3(-4f, 0f, -2f), 0.6f)).Should().BeLessThan(1e-5f);
        surface.FieldPoint(new Ray(new Vector3(30f, 5f, 0f), -Vector3.UnitY)).Should().BeNull();
        surface.FieldPoint(new Ray(new Vector3(2f, 5f, -1f), Vector3.UnitX)).Should().BeNull();
        surface.FieldPoint(new Ray(new Vector3(2f, 5f, -1f), Vector3.UnitY)).Should().BeNull();
    }

    [Fact]
    public void FieldPoint_answers_in_the_units_of_the_surfaces_wave_field()
    {
        //Arrange - a field of another extent than the surface
        using GpuTexture texture = SmallTexture();
        WaterSurface surface = new WaterSurface { Center = new Vector3(2f, 0.5f, -1f), Size = new Vector2(8f, 4f) };
        Ray down = new Ray(new Vector3(2f, 10f, -1f), -Vector3.UnitY);
        Vector2 plain = surface.FieldPoint(down).Value;

        //Act
        surface.Field = new WaterField(texture, new Vector2(20f, 10f));
        Vector2 scaled = surface.FieldPoint(down).Value;

        //Assert
        Vector2.Distance(plain, new Vector2(4f, 2f)).Should().BeLessThan(1e-4f);
        Vector2.Distance(scaled, new Vector2(10f, 5f)).Should().BeLessThan(1e-4f);
    }

    [Fact]
    public void HeightAt_and_NormalAt_pass_the_open_water_waves_through_and_ignore_rotation()
    {
        //Arrange
        OpenWaterWaves waves = new OpenWaterWaves(new[] { new GerstnerWave { Direction = 0.4f, Wavelength = 6f, Amplitude = 0.3f, Steepness = 0.5f } });
        WaterSurface surface = new WaterSurface { Center = new Vector3(0f, 1.5f, 0f), Rotation = 1f, OpenWaves = waves };
        WaterSurface still = new WaterSurface { Center = new Vector3(0f, -0.2f, 0f) };

        //Act and Assert
        foreach ((float x, float z, double t) in new[] { (0f, 0f, 0.0), (3f, -1f, 2.5), (-4f, 2f, 100.0) })
        {
            surface.HeightAt(x, z, t).Should().BeApproximately(1.5f + waves.HeightAt(x, z, t), 1e-6f);
            Vector3.Distance(surface.NormalAt(x, z, t), waves.NormalAt(x, z, t)).Should().BeLessThan(1e-6f);
        }

        still.HeightAt(1f, 2f, 3.0).Should().Be(-0.2f);
        still.NormalAt(1f, 2f, 3.0).Should().Be(Vector3.UnitY);
    }

    [Fact]
    public void OpacityAt_and_FieldPoint_answer_outside_the_mask()
    {
        //Arrange
        WaterCoverage coverage = WaterCoverage.Ellipse(64, 64, 2f);
        WaterSurface surface = new WaterSurface { Center = new Vector3(2f, 0.5f, -1f), Size = new Vector2(8f, 8f), Rotation = 0.3f };
        Vector3 corner = surface.ToWorld(new Vector2(0.2f, 0.2f));
        Ray Down(Vector3 p) => new Ray(p + (Vector3.UnitY * 5f), -Vector3.UnitY);
        float At(Vector3 world, float threshold) => WaterCoverage.CoverageOpacity(coverage, threshold, surface.ToMask(world));
        Vector3 rim = surface.ToWorld(new Vector2(0.5f, 0.03f) * surface.Size);

        //Act
        float cornerWithout = surface.OpacityAt(corner.X, corner.Z);
        bool cornerPointWithout = surface.FieldPoint(Down(corner)).HasValue;
        surface.Mask = MaskOf(coverage);
        float cornerWith = surface.OpacityAt(corner.X, corner.Z);
        bool cornerPointWith = surface.FieldPoint(Down(corner)).HasValue;
        float centreWith = surface.OpacityAt(surface.Center.X, surface.Center.Z);

        //Assert - without a mask: water over the whole rectangle, none off it
        cornerWithout.Should().Be(1f);
        surface.OpacityAt(50f, 50f).Should().Be(0f);
        cornerPointWithout.Should().BeTrue();
        Vector2.Distance(surface.ToMask(surface.ToWorld(Vector2.Zero)), Vector2.Zero).Should().BeLessThan(1e-5f);
        Vector2.Distance(surface.ToMask(surface.ToWorld(surface.Size)), Vector2.One).Should().BeLessThan(1e-5f);
        Vector2.Distance(surface.ToMask(surface.Center), new Vector2(0.5f)).Should().BeLessThan(1e-6f);
        At(corner, 0f).Should().Be(0f);
        At(surface.Center, 0f).Should().Be(1f);
        At(rim, 0f).Should().BeGreaterThan(0f);
        At(rim, 0f).Should().BeLessThan(1f);
        At(rim, 0.99f).Should().Be(0f);
        WaterCoverage.CoverageOpacity(null, 0.5f, Vector2.Zero).Should().Be(1f);
        WaterCoverage.ShaderThreshold(float.NaN).Should().Be(0f);
        WaterCoverage.ShaderThreshold(-1f).Should().Be(0f);
        WaterCoverage.ShaderThreshold(2f).Should().Be(0.99f);
        cornerWith.Should().Be(0f);
        cornerPointWith.Should().BeFalse();
        centreWith.Should().Be(1f);
    }
}
