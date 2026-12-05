using System;
using System.Runtime.InteropServices;
using CodeBrix.WebGpu.VR.Interop;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Interop;

public class NativeEffectsStructLayoutTests
{
    // The numbers of the ABI 1.2 structs: include/codebrix_hmd.h's _Static_asserts.
    [Theory]
    [InlineData(typeof(NLodState), 16)]
    [InlineData(typeof(NLocalLight), 60)]
    [InlineData(typeof(NSunShadows), 60)]
    [InlineData(typeof(NSpotShadows), 16)]
    [InlineData(typeof(NEnvironmentOptions), 32)]
    [InlineData(typeof(NProceduralSky), 96)]
    [InlineData(typeof(NEnvironmentInfo), 24)]
    [InlineData(typeof(NGlow), 72)]
    [InlineData(typeof(NParticleOptions), 20)]
    [InlineData(typeof(NParticleSettings), 88)]
    [InlineData(typeof(NParticleEmitter), 72)]
    [InlineData(typeof(NEffectState), 32)]
    [InlineData(typeof(NWaveFieldOptions), 44)]
    [InlineData(typeof(NWaveDisturb), 88)]
    [InlineData(typeof(NGerstner), 24)]
    [InlineData(typeof(NWaterSurface), 192)]
    [InlineData(typeof(NSprite), 152)]
    [InlineData(typeof(NRayHit), 40)]
    public void Effects_structs_have_the_header_sizes(Type type, int size)
        => Marshal.SizeOf(type).Should().Be(size);

    [Theory]
    [InlineData(typeof(NLighting), nameof(NLighting.AmbientMode), 296)]
    [InlineData(typeof(NLighting), nameof(NLighting.Environment), 304)]
    [InlineData(typeof(NLighting), nameof(NLighting.EnvironmentRotation), 312)]
    [InlineData(typeof(NRuntimeSettings), nameof(NRuntimeSettings.Multiview), 48)]
    [InlineData(typeof(NLocalLight), nameof(NLocalLight.Intensity), 40)]
    [InlineData(typeof(NLocalLight), nameof(NLocalLight.CastsShadows), 56)]
    [InlineData(typeof(NSunShadows), nameof(NSunShadows.RegionMin), 16)]
    [InlineData(typeof(NSunShadows), nameof(NSunShadows.Softness), 40)]
    [InlineData(typeof(NProceduralSky), nameof(NProceduralSky.Zenith), 40)]
    [InlineData(typeof(NProceduralSky), nameof(NProceduralSky.Up), 84)]
    [InlineData(typeof(NEnvironmentInfo), nameof(NEnvironmentInfo.Procedural), 20)]
    [InlineData(typeof(NGlow), nameof(NGlow.HasPulse), 32)]
    [InlineData(typeof(NGlow), nameof(NGlow.Right), 48)]
    [InlineData(typeof(NParticleSettings), nameof(NParticleSettings.HasStretch), 76)]
    [InlineData(typeof(NParticleSettings), nameof(NParticleSettings.Texture), 80)]
    [InlineData(typeof(NParticleEmitter), nameof(NParticleEmitter.Position), 24)]
    [InlineData(typeof(NParticleEmitter), nameof(NParticleEmitter.Spread), 48)]
    [InlineData(typeof(NEffectState), nameof(NEffectState.Spawned), 16)]
    [InlineData(typeof(NWaveFieldOptions), nameof(NWaveFieldOptions.Extent), 12)]
    [InlineData(typeof(NWaveDisturb), nameof(NWaveDisturb.Position), 16)]
    [InlineData(typeof(NWaveDisturb), nameof(NWaveDisturb.RainRate), 48)]
    [InlineData(typeof(NWaveDisturb), nameof(NWaveDisturb.AreaMin), 68)]
    [InlineData(typeof(NWaveDisturb), nameof(NWaveDisturb.Seed), 84)]
    [InlineData(typeof(NWaterSurface), nameof(NWaterSurface.Field), 32)]
    [InlineData(typeof(NWaterSurface), nameof(NWaterSurface.Displace), 52)]
    [InlineData(typeof(NWaterSurface), nameof(NWaterSurface.Absorption), 76)]
    [InlineData(typeof(NWaterSurface), nameof(NWaterSurface.HasCaustics), 120)]
    [InlineData(typeof(NWaterSurface), nameof(NWaterSurface.SoftShore), 144)]
    [InlineData(typeof(NWaterSurface), nameof(NWaterSurface.Mask), 168)]
    [InlineData(typeof(NWaterSurface), nameof(NWaterSurface.Flow), 180)]
    [InlineData(typeof(NSprite), nameof(NSprite.Texture), 8)]
    [InlineData(typeof(NSprite), nameof(NSprite.Points), 48)]
    [InlineData(typeof(NSprite), nameof(NSprite.Color), 80)]
    [InlineData(typeof(NSprite), nameof(NSprite.Thickness), 96)]
    [InlineData(typeof(NSprite), nameof(NSprite.Transform), 104)]
    [InlineData(typeof(NSprite), nameof(NSprite.Font), 128)]
    [InlineData(typeof(NSprite), nameof(NSprite.TextOffset), 140)]
    [InlineData(typeof(NRayHit), nameof(NRayHit.Handle), 8)]
    [InlineData(typeof(NRayHit), nameof(NRayHit.Point), 24)]
    [InlineData(typeof(NRayHit), nameof(NRayHit.Distance), 36)]
    public void Effects_struct_fields_have_the_header_offsets(Type type, string field, int offset)
        => Marshal.OffsetOf(type, field).ToInt32().Should().Be(offset);
}
