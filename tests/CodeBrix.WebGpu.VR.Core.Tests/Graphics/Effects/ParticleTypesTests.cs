using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Effects;

/// <summary>The particle system's options, emitter placement and the stretch's terms (ported from the crate's particle_system.rs).</summary>
public class ParticleTypesTests
{
    [Fact]
    public void the_options_have_defaults_and_the_capacity_is_checked()
    {
        //Arrange
        ParticleSystemOptions options = new ParticleSystemOptions();
        Action none = () => ParticleSystem.CheckCapacity(0);
        Action tooMany = () => ParticleSystem.CheckCapacity((1 << 20) + 1);

        //Act / Assert
        (options.Capacity, options.Seed, options.MaxStep, options.Blend).Should().Be((1024, 1u, 0.1f, GlowBlend.Additive));
        ParticleSystem.CheckCapacity(1);
        ParticleSystem.CheckCapacity(1 << 20);
        none.Should().Throw<ArgumentOutOfRangeException>().WithMessage("*1 to 1048576*");
        tooMany.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void Place_makes_an_emitter_follow_a_transform()
    {
        //Arrange
        ParticleEmitter emitter = new ParticleEmitter();

        //Act
        emitter.Place(Matrix4x4.CreateRotationZ(-MathF.PI / 2f) * Matrix4x4.CreateTranslation(1f, 2f, 3f));

        //Assert
        emitter.Position.Should().Be(new Vector3(1f, 2f, 3f));
        (emitter.Direction - Vector3.UnitX).Length().Should().BeLessThan(1e-5f);
        emitter.Direction = Vector3.Zero;
        emitter.Axis.Should().Be(Vector3.UnitY);
    }

    [Fact]
    public void the_stretch_is_off_by_default_and_its_terms_are_kept_in_range()
    {
        //Act / Assert
        new ParticleStretch().Should().Be(new ParticleStretch(0.05f, 4f));
        new ParticleStretch().ShaderTerms.Should().Be(new Vector2(0.05f, 4f));
        new ParticleStretch(-1f, 0.5f).ShaderTerms.Should().Be(new Vector2(0f, 1f));
        new ParticleStretch(float.NaN, float.PositiveInfinity).ShaderTerms.Should().Be(new Vector2(0f, 1f));
    }
}
