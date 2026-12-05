using System;
using System.IO;
using System.Linq;
using System.Text.Json;
using CodeBrix.WebGpu.VR.SamsungOdyssey;
using CodeBrix.WebGpu.VR.SamsungOdyssey.Internal;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.SamsungOdyssey.Tests;

public class SamsungOdysseyProfileTests
{
    private static string ProfileFile => Path.Combine(AppContext.BaseDirectory, "files", "samsung-hmd-odyssey.profile.json");

    [Fact]
    public void Json_is_a_json_object()
        => SamsungOdysseyProfile.Json.TrimStart().Should().StartWith("{");

    [Fact]
    public void Json_is_exactly_the_profile_file()
        => SamsungOdysseyProfile.Json.Should().Be(File.ReadAllText(ProfileFile));

    [Fact]
    public void Load_returns_samsung_odyssey_identity()
    {
        //Act
        var profile = SamsungOdysseyProfile.Load();

        //Assert
        profile.Name.Should().Be("Samsung HMD Odyssey");
        profile.ProtocolFamily.Should().Be("wmr");
        profile.SchemaVersion.Should().Be(1);
    }

    [Fact]
    public void Load_keeps_embedded_text_unchanged()
        => SamsungOdysseyProfile.Load().Json.Should().Be(SamsungOdysseyProfile.Json);

    [Fact]
    public void Json_is_a_supported_profile_of_the_2017_model()
    {
        //Arrange
        using var document = JsonDocument.Parse(SamsungOdysseyProfile.Json);
        JsonElement root = document.RootElement;

        //Assert
        root.GetProperty("id").GetString().Should().Be("samsung-hmd-odyssey");
        root.GetProperty("status").GetString().Should().Be("supported");
        root.GetProperty("model").GetString().Should().Contain("2017");
        root.GetProperty("model").GetString().Should().Contain("not the Odyssey+");
    }

    [Fact]
    public void Json_carries_headset_identifiers()
    {
        //Arrange
        using var document = JsonDocument.Parse(SamsungOdysseyProfile.Json);

        //Act
        JsonElement headset = document.RootElement.GetProperty("headset");
        JsonElement control = headset.GetProperty("controlDevice");
        JsonElement sensors = headset.GetProperty("sensorDevice");

        //Assert
        control.GetProperty("bus").GetString().Should().Be("usb");
        control.GetProperty("vendorId").GetString().Should().Be("04e8");
        control.GetProperty("productId").GetString().Should().Be("7310");
        sensors.GetProperty("vendorId").GetString().Should().Be("045e");
        sensors.GetProperty("productId").GetString().Should().Be("0659");
    }

    [Fact]
    public void Json_carries_controller_identifiers()
    {
        //Arrange
        using var document = JsonDocument.Parse(SamsungOdysseyProfile.Json);

        //Act
        JsonElement controllers = document.RootElement.GetProperty("controllers");
        JsonElement first = controllers.GetProperty("models")[0];

        //Assert
        controllers.GetProperty("connection").GetString().Should().Be("bluetooth");
        first.GetProperty("bus").GetString().Should().Be("bluetooth");
        first.GetProperty("vendorId").GetString().Should().Be("045e");
        first.GetProperty("productId").GetString().Should().Be("065d");
    }

    [Fact]
    public void Json_carries_display_native_mode()
    {
        //Arrange
        using var document = JsonDocument.Parse(SamsungOdysseyProfile.Json);

        //Act
        JsonElement mode = document.RootElement.GetProperty("display").GetProperty("nativeMode");

        //Assert
        mode.GetProperty("width").GetInt32().Should().Be(2880);
        mode.GetProperty("height").GetInt32().Should().Be(1600);
        mode.GetProperty("refreshRateHz").GetInt32().Should().Be(90);
    }

    [Fact]
    public void Json_names_the_device_calibration_procedure_and_copies_no_calibration()
    {
        //Arrange
        using var document = JsonDocument.Parse(SamsungOdysseyProfile.Json);

        //Act
        JsonElement calibration = document.RootElement.GetProperty("calibration");

        //Assert
        calibration.GetProperty("source").GetString().Should().Be("device");
        calibration.GetProperty("procedure").GetString().Should().Be("wmr-stored-calibration");
        calibration.TryGetProperty("headset", out _).Should().BeFalse();
    }

    [Fact]
    public void Json_documents_every_section_in_its_notes()
    {
        //Arrange
        using var document = JsonDocument.Parse(SamsungOdysseyProfile.Json);
        JsonElement root = document.RootElement;

        //Act
        string[] notes = root.GetProperty("notes").EnumerateObject().Select(n => n.Name).ToArray();

        //Assert
        foreach (string section in new[] { "headset", "display", "calibration", "cameras", "controllers", "tracking" })
        {
            notes.Should().Contain(n => n == section || n.StartsWith(section + ".", StringComparison.Ordinal));
        }
    }

    [Theory]
    [InlineData("SERIAL")]
    [InlineData("/home/")]
    [InlineData("C:\\")]
    public void Json_holds_no_serial_numbers_or_paths(string text)
        => SamsungOdysseyProfile.Json.Should().NotContain(text);

    [Fact]
    public void Json_uses_lf_line_endings()
        => SamsungOdysseyProfile.Json.Should().NotContain("\r");

    [Fact]
    public void FileName_is_profile_file_name()
        => SamsungOdysseyProfile.FileName.Should().Be("samsung-hmd-odyssey.profile.json");

    [Fact]
    public void EmbeddedText_Read_throws_for_unknown_resource()
    {
        //Arrange
        Action act = () => EmbeddedText.Read("CodeBrix.WebGpu.VR.SamsungOdyssey.no-such-file.json");

        //Assert
        act.Should().Throw<InvalidOperationException>().WithMessage("*no-such-file.json*missing*");
    }
}
