using System.Collections.Generic;
using System.IO;
using ForestGame.Sound.Output;
using SilverAssertions;
using Xunit;

namespace ForestGame.Sound.Tests;

/// <summary>The output-device setting's rule, without any device (nothing is opened or played).</summary>
public class AudioOutputTests
{
    private static readonly List<OutputDeviceInfo> Pulse = new List<OutputDeviceInfo>
    {
        new OutputDeviceInfo("Built-in Audio Analog Stereo", "alsa_output.pci-0000_00_1f.3.analog-stereo", "pulseaudio", true),
        new OutputDeviceInfo("USB Audio Analog Stereo", "alsa_output.usb-Generic_USB_Audio_201405280001-00.analog-stereo", "pulseaudio", false),
    };

    private static UsbAudioKeys Headset(string vidPid) => vidPid == "04e8:7083" ? new UsbAudioKeys("Generic_USB_Audio_201405280001", 0) : null;

    [Fact]
    public void Choose_finds_the_headset_by_its_usb_id_on_pulseaudio()
    {
        //Assert
        AudioOutput.Choose(OutputDeviceSetting.Headset, Pulse, Headset).Should().Be(1);
        AudioOutput.Choose(new OutputDeviceSetting("usb:04E8:7083"), Pulse, Headset).Should().Be(1);
        AudioOutput.Choose(new OutputDeviceSetting("usb:1234:5678"), Pulse, Headset).Should().Be(-1);
    }

    [Fact]
    public void Choose_finds_the_headset_card_on_alsa()
    {
        //Arrange
        var alsa = new List<OutputDeviceInfo>
        {
            new OutputDeviceInfo("HDA Intel PCH", "hw:1,0", "alsa", false),
            new OutputDeviceInfo("USB Audio", "hw:0,0", "alsa", false),
        };

        //Assert
        AudioOutput.Choose(OutputDeviceSetting.Headset, alsa, Headset).Should().Be(1);
    }

    [Fact]
    public void Choose_takes_names_ids_and_the_default()
    {
        //Assert
        AudioOutput.Choose(new OutputDeviceSetting("name:built-in"), Pulse, Headset).Should().Be(0);
        AudioOutput.Choose(new OutputDeviceSetting("USB Audio"), Pulse, Headset).Should().Be(1);
        AudioOutput.Choose(new OutputDeviceSetting("id:alsa_output.pci-0000_00_1f.3.analog-stereo"), Pulse, Headset).Should().Be(0);
        AudioOutput.Choose(new OutputDeviceSetting("id:nothing"), Pulse, Headset).Should().Be(-1);
        AudioOutput.Choose(OutputDeviceSetting.Default, Pulse, Headset).Should().Be(-1);
        OutputDeviceSetting.Default.IsDefault.Should().BeTrue();
    }

    [Fact]
    public void FromSysfs_reads_the_usb_devices_strings_and_sound_card()
    {
        //Arrange
        string root = Path.Combine(Path.GetTempPath(), "forest-game-sysfs-" + System.Guid.NewGuid().ToString("N"));
        string dev = Path.Combine(root, "1-8.2");
        Directory.CreateDirectory(Path.Combine(dev, "1-8.2:1.0", "sound", "card3"));
        File.WriteAllText(Path.Combine(dev, "idVendor"), "04e8\n");
        File.WriteAllText(Path.Combine(dev, "idProduct"), "7083\n");
        File.WriteAllText(Path.Combine(dev, "manufacturer"), "Generic\n");
        File.WriteAllText(Path.Combine(dev, "product"), "USB Audio\n");
        File.WriteAllText(Path.Combine(dev, "serial"), "201405280001\n");

        try
        {
            //Act
            UsbAudioKeys keys = UsbAudioKeys.FromSysfs("04e8:7083", root);

            //Assert
            keys.Should().Be(new UsbAudioKeys("Generic_USB_Audio_201405280001", 3));
            UsbAudioKeys.FromSysfs("04e8:7310", root).Should().BeNull();
        }
        finally
        {
            Directory.Delete(root, true);
        }
    }
}
