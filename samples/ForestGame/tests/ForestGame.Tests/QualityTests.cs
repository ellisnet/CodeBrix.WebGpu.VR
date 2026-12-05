using System;
using ForestGame.Present;
using SilverAssertions;
using Xunit;

namespace ForestGame.Tests;

/// <summary>The visual quality and its <c>--quality</c> keys (the Rust game's quality.rs test).</summary>
public class QualityTests
{
    [Fact]
    public void With_changes_single_values()
    {
        //Act
        Quality q = new Quality().With("anisotropy=2, tree_distance=40,ground_patches=0");

        //Assert
        (q.Anisotropy, q.TreeDistance, q.GroundPatches).Should().Be((2, 40f, false));
        FluentThrows(() => new Quality().With("colour=1"));
        FluentThrows(() => new Quality().With("mask=maybe"));
        new Quality().Describe().Should().Contain("anisotropy");
    }

    [Fact]
    public void the_defaults_are_the_shipped_settings()
    {
        //Act
        var q = new Quality();

        //Assert
        (q.TreeDistance, q.FogStart, q.LodSwitch, q.AnimationDistance, q.DetailDistance, q.FernDistance, q.FernShare).Should().Be((35f, 10f, 15f, 40f, 30f, 15f, 0.4f));
        (q.DetailLod, q.DetailCell, q.TreeTexture, q.SmallTexture, q.TempleTexture, q.Anisotropy).Should().Be((8f, 0.12f, 2048, 1024, 1024, 2));
        (q.NormalMaps, q.Specular, q.TempleNormalMaps, q.TempleSpecular, q.Mask, q.TempleSimplify).Should().Be((false, false, false, false, true, 0f));
    }

    private static void FluentThrows(Action act)
    {
        bool threw = false;
        try
        {
            act();
        }
        catch (FormatException)
        {
            threw = true;
        }
        threw.Should().BeTrue();
    }
}
