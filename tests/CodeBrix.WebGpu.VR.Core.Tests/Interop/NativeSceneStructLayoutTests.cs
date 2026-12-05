using System;
using System.Runtime.InteropServices;
using CodeBrix.WebGpu.VR.Interop;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Interop;

public class NativeSceneStructLayoutTests
{
    // The numbers of the scene structs (ABI 1.1): include/codebrix_hmd.h's _Static_asserts and the Rust layout test in
    // crates/codebrix-hmd/src/types_scene.rs.
    [Theory]
    [InlineData(typeof(NMat4), 64)]
    [InlineData(typeof(NMat3x2), 24)]
    [InlineData(typeof(NNodeTransform), 40)]
    [InlineData(typeof(NSampler), 24)]
    [InlineData(typeof(NImageDesc), 28)]
    [InlineData(typeof(NModelOptions), 24)]
    [InlineData(typeof(NInstanceLook), 32)]
    [InlineData(typeof(NAnimCommand), 52)]
    [InlineData(typeof(NAnimState), 36)]
    [InlineData(typeof(NLitMaterial), 104)]
    [InlineData(typeof(NDirectionalLight), 28)]
    [InlineData(typeof(NLighting), 336)]
    [InlineData(typeof(NSky), 56)]
    [InlineData(typeof(NFog), 28)]
    [InlineData(typeof(NGroundMaterial), 40)]
    [InlineData(typeof(NGround), 112)]
    [InlineData(typeof(NQuality), 24)]
    public void Scene_structs_have_the_header_sizes(Type type, int size)
        => Marshal.SizeOf(type).Should().Be(size);

    [Theory]
    [InlineData(typeof(NNodeTransform), nameof(NNodeTransform.Scale), 28)]
    [InlineData(typeof(NImageDesc), nameof(NImageDesc.Mipmaps), 24)]
    [InlineData(typeof(NModelOptions), nameof(NModelOptions.UploadBytesPerStep), 8)]
    [InlineData(typeof(NInstanceLook), nameof(NInstanceLook.Highlight), 20)]
    [InlineData(typeof(NAnimCommand), nameof(NAnimCommand.Paused), 48)]
    [InlineData(typeof(NLitMaterial), nameof(NLitMaterial.BaseColorTexture), 8)]
    [InlineData(typeof(NLitMaterial), nameof(NLitMaterial.BaseColor), 16)]
    [InlineData(typeof(NLitMaterial), nameof(NLitMaterial.Sampler), 32)]
    [InlineData(typeof(NLitMaterial), nameof(NLitMaterial.Shininess), 56)]
    [InlineData(typeof(NLitMaterial), nameof(NLitMaterial.AlphaMode), 68)]
    [InlineData(typeof(NLitMaterial), nameof(NLitMaterial.TextureTransform), 72)]
    [InlineData(typeof(NLitMaterial), nameof(NLitMaterial.Unlit), 96)]
    [InlineData(typeof(NLighting), nameof(NLighting.LightColor), 16)]
    [InlineData(typeof(NLighting), nameof(NLighting.AmbientColor), 36)]
    [InlineData(typeof(NLighting), nameof(NLighting.Exposure), 60)]
    [InlineData(typeof(NLighting), nameof(NLighting.HasGroundColor), 64)]
    [InlineData(typeof(NLighting), nameof(NLighting.Additional), 72)]
    [InlineData(typeof(NLighting), nameof(NLighting.AmbientUp), 320)]
    [InlineData(typeof(NSky), nameof(NSky.Environment), 32)]
    [InlineData(typeof(NSky), nameof(NSky.Horizon), 40)]
    [InlineData(typeof(NSky), nameof(NSky.HasHorizon), 52)]
    [InlineData(typeof(NGround), nameof(NGround.Primary), 24)]
    [InlineData(typeof(NGround), nameof(NGround.Secondary), 64)]
    [InlineData(typeof(NGround), nameof(NGround.HasSecondary), 104)]
    public void Scene_struct_fields_have_the_header_offsets(Type type, string field, int offset)
        => Marshal.OffsetOf(type, field).ToInt32().Should().Be(offset);
}
