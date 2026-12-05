using System;
using System.IO;
using CodeBrix.WebGpu.VR.SamsungOdyssey;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.SamsungOdyssey.Tests;

public class SamsungOdysseyUdevRulesTests
{
    [Fact]
    public void RulesFileName_is_udev_rules_file_name()
        => SamsungOdysseyUdevRules.RulesFileName.Should().Be("70-odyssey-hmd.rules");

    [Fact]
    public void SystemRulesDirectory_is_etc_udev_rules_d()
        => SamsungOdysseyUdevRules.SystemRulesDirectory.Should().Be("/etc/udev/rules.d");

    [Fact]
    public void RulesText_grants_access_to_headset_control_device()
    {
        //Act
        string rules = SamsungOdysseyUdevRules.RulesText;

        //Assert
        rules.Should().Contain("ATTRS{idVendor}==\"04e8\", ATTRS{idProduct}==\"7310\", TAG+=\"uaccess\"");
    }

    [Fact]
    public void RulesText_grants_access_to_sensors_and_cameras()
    {
        //Act
        string rules = SamsungOdysseyUdevRules.RulesText;

        //Assert
        rules.Should().Contain("KERNEL==\"hidraw*\", SUBSYSTEM==\"hidraw\", ATTRS{idVendor}==\"045e\", ATTRS{idProduct}==\"0659\"");
        rules.Should().Contain("SUBSYSTEM==\"usb\", ENV{DEVTYPE}==\"usb_device\", ATTR{idVendor}==\"045e\", ATTR{idProduct}==\"0659\"");
    }

    [Fact]
    public void RulesText_grants_access_to_controllers()
        => SamsungOdysseyUdevRules.RulesText.Should().Contain("KERNELS==\"0005:045E:065D.*\", TAG+=\"uaccess\"");

    [Fact]
    public void RulesText_keeps_controllers_away_from_desktop()
        => SamsungOdysseyUdevRules.RulesText.Should().Contain(
            "ATTRS{id/bustype}==\"0005\", ATTRS{id/vendor}==\"045e\", ATTRS{id/product}==\"065d\", ENV{LIBINPUT_IGNORE_DEVICE}=\"1\"");

    [Fact]
    public void RulesText_keeps_headset_buttons_away_from_desktop()
    {
        //Act
        string rules = SamsungOdysseyUdevRules.RulesText;

        //Assert
        rules.Should().Contain("ATTRS{id/vendor}==\"04e8\", ATTRS{id/product}==\"7310\", ENV{LIBINPUT_IGNORE_DEVICE}=\"1\"");
        rules.Should().Contain("ATTRS{id/vendor}==\"04e8\", ATTRS{id/product}==\"7083\", ENV{LIBINPUT_IGNORE_DEVICE}=\"1\"");
    }

    [Fact]
    public void RulesText_is_exactly_the_shipped_rules_file()
        => SamsungOdysseyUdevRules.RulesText.Should().Be(
            File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "files", "70-odyssey-hmd.rules")));

    [Fact]
    public void RulesText_is_the_native_tools_rules_file_too()
        => SamsungOdysseyUdevRules.RulesText.Should().Be(
            File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "files", "setup-70-odyssey-hmd.rules")));

    [Fact]
    public void RulesText_says_it_is_generated_from_the_profile()
        => SamsungOdysseyUdevRules.RulesText.Should().Contain("Generated from the headset profile \"samsung-hmd-odyssey\"");

    [Fact]
    public void RulesText_uses_lf_line_endings()
        => SamsungOdysseyUdevRules.RulesText.Should().NotContain("\r");

    [Fact]
    public void InstallScriptText_installs_rules_and_reloads_udev()
    {
        //Act
        string script = SamsungOdysseyUdevRules.InstallScriptText;

        //Assert
        script.Should().StartWith("#!/bin/sh\n");
        script.Should().Contain(SamsungOdysseyUdevRules.SystemRulesDirectory + "/" + SamsungOdysseyUdevRules.RulesFileName);
        script.Should().Contain("udevadm control --reload-rules");
        script.Should().NotContain("\r");
    }

    [Fact]
    public void WriteTo_writes_rules_and_script_unchanged()
    {
        //Arrange
        using var folder = new TempFolder();

        //Act
        string rulesPath = SamsungOdysseyUdevRules.WriteTo(folder.Path);

        //Assert
        rulesPath.Should().Be(Path.GetFullPath(folder.Combine(SamsungOdysseyUdevRules.RulesFileName)));
        File.ReadAllText(rulesPath).Should().Be(SamsungOdysseyUdevRules.RulesText);
        File.ReadAllText(folder.Combine(SamsungOdysseyUdevRules.InstallScriptFileName))
            .Should().Be(SamsungOdysseyUdevRules.InstallScriptText);
    }

    [Fact]
    public void WriteTo_writes_without_byte_order_mark()
    {
        //Arrange
        using var folder = new TempFolder();

        //Act
        string rulesPath = SamsungOdysseyUdevRules.WriteTo(folder.Path);

        //Assert
        File.ReadAllBytes(rulesPath)[0].Should().Be((byte)'#');
    }

    [Fact]
    public void WriteTo_makes_script_executable()
    {
        //Arrange
        using var folder = new TempFolder();

        //Act
        SamsungOdysseyUdevRules.WriteTo(folder.Path);

        //Assert
        if (!OperatingSystem.IsWindows())
        {
            File.GetUnixFileMode(folder.Combine(SamsungOdysseyUdevRules.InstallScriptFileName))
                .HasFlag(UnixFileMode.UserExecute).Should().BeTrue();
        }
    }

    [Fact]
    public void WriteTo_creates_missing_folder()
    {
        //Arrange
        using var folder = new TempFolder();
        string target = folder.Combine(Path.Combine("a", "b"));

        //Act
        SamsungOdysseyUdevRules.WriteTo(target);

        //Assert
        File.Exists(Path.Combine(target, SamsungOdysseyUdevRules.RulesFileName)).Should().BeTrue();
    }

    [Fact]
    public void WriteTo_replaces_existing_files()
    {
        //Arrange
        using var folder = new TempFolder();
        File.WriteAllText(folder.Combine(SamsungOdysseyUdevRules.RulesFileName), "stale rules, much longer than nothing");

        //Act
        string rulesPath = SamsungOdysseyUdevRules.WriteTo(folder.Path);

        //Assert
        File.ReadAllText(rulesPath).Should().Be(SamsungOdysseyUdevRules.RulesText);
    }

    [Fact]
    public void WriteTo_throws_on_null()
    {
        //Arrange
        Action act = () => SamsungOdysseyUdevRules.WriteTo(null);

        //Assert
        act.Should().Throw<ArgumentNullException>();
    }

    [Fact]
    public void WriteTo_throws_on_blank()
    {
        //Arrange
        Action act = () => SamsungOdysseyUdevRules.WriteTo(" ");

        //Assert
        act.Should().Throw<ArgumentException>();
    }
}
