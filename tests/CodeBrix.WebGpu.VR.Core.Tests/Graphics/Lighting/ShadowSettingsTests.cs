using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Lighting;

/// <summary>The shadow settings' defaults and set-up helpers.</summary>
public class ShadowSettingsTests
{
    [Fact]
    public void the_defaults()
    {
        //Arrange
        SunShadowSettings sun = new SunShadowSettings();
        SunShadowSettings covering = SunShadowSettings.Covering(Vector3.Zero, Vector3.One);

        //Act
        int coveringCascades = covering.Cascades;
        SunShadowSettings cascaded = covering.WithCascades(3, 250f);

        //Assert
        sun.Enabled.Should().BeFalse();
        sun.MapSize.Should().Be(ShadowMapSize.Size2048);
        (sun.Softness, sun.Strength).Should().Be((9, 1f));
        new SpotShadowSettings().MapSize.Should().Be(ShadowMapSize.Size1024);
        (new SpotShadowSettings().Softness, new SpotShadowSettings().Strength).Should().Be((9, 1f));
        ((int)ShadowMapSize.Size1024).Should().Be(1024);
        ((int)ShadowMapSize.Size4096).Should().Be(4096);
        (covering.Enabled && covering.RegionMax == Vector3.One).Should().BeTrue();
        (sun.Cascades, sun.CascadeReach, sun.CascadeSplitWeight, sun.CascadeBlend).Should().Be((1, float.PositiveInfinity, 0.7f, 0.1f));
        coveringCascades.Should().Be(1);
        (cascaded.Cascades, cascaded.CascadeReach, cascaded.RegionMax, cascaded.Enabled).Should().Be((3, 250f, Vector3.One, true));
        new[] { 0, 1, 2, 4, 5, 99 }.Select(count => new SunShadowSettings { Cascades = count }.CascadeCount).Should().Equal(1, 1, 2, 4, 4, 4);
        SceneLighting.MaxShadowedSpotlights.Should().Be(4);
    }
}
