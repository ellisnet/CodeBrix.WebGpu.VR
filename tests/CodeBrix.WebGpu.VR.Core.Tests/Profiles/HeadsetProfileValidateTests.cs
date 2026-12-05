using System;
using System.IO;
using CodeBrix.WebGpu.VR.Profiles;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Profiles;

public class HeadsetProfileValidateTests
{
    private static string OdysseyPath => Path.Combine(AppContext.BaseDirectory, "profiles", "samsung-hmd-odyssey.profile.json");

    [Fact]
    public void Validate_accepts_the_odyssey_profile()
    {
        //Arrange
        HeadsetProfile profile = HeadsetProfile.FromFile(OdysseyPath);

        //Act
        ProfileValidation result = profile.Validate();

        //Assert
        result.Summary.Should().StartWith("Samsung HMD Odyssey (samsung-hmd-odyssey): protocol family wmr");
        result.Warnings.Should().BeEmpty();
    }

    [Fact]
    public void Validate_refuses_a_profile_of_a_newer_schema()
    {
        //Arrange
        string text = File.ReadAllText(OdysseyPath).Replace("\"schemaVersion\": 1", "\"schemaVersion\": 99");
        HeadsetProfile profile = HeadsetProfile.FromJson(text);
        Action act = () => profile.Validate();

        //Assert
        act.Should().Throw<VrException>().Where(e => e.Status == VrStatus.Profile && e.Message.Contains("schema"));
    }

    [Fact]
    public void Validate_refuses_a_profile_without_its_sections()
    {
        //Arrange
        HeadsetProfile profile = HeadsetProfile.FromJson("{\"name\":\"A\",\"schemaVersion\":1,\"protocolFamily\":\"wmr\"}");
        Action act = () => profile.Validate();

        //Assert
        act.Should().Throw<VrException>().Where(e => e.Status == VrStatus.Profile);
    }
}
