using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Interop;

public class NativeLibraryTests
{
    [Fact]
    public void AbiVersion_is_one_point_eight()
        => VrNative.AbiVersion.Should().Be(0x0001_0008u);

    [Fact]
    public void ExpectedAbiVersion_is_one_point_eight()
        => VrNative.ExpectedAbiVersion.Should().Be(0x0001_0008u);

    [Fact]
    public void BuildInfo_names_wgpu_29_0_3_and_the_target()
    {
        //Act
        string info = VrNative.BuildInfo;

        //Assert
        info.Should().StartWith("codebrix-hmd ");
        info.Should().Contain("; wgpu 29.0.3;");
        info.Should().Contain("; target x86_64-unknown-linux-gnu;");
    }

    [Fact]
    public void SetLogLevel_refuses_a_level_above_four()
    {
        //Arrange
        System.Action act = () => VrNative.SetLogLevel(9);

        //Assert
        act.Should().Throw<VrException>().Where(e => e.Status == VrStatus.InvalidArgument);
    }
}
