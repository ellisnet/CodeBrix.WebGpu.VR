using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using CodeBrix.Audio.Engine.Abstracts;
using CodeBrix.Audio.Engine.Abstracts.Devices;
using CodeBrix.Audio.Engine.Backends.MiniAudio;
using CodeBrix.Audio.Engine.Enums;
using CodeBrix.Audio.Engine.Structs;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Game;

namespace ForestGame.Sound.Output;

/// <summary>
/// Which output device the game plays to: ONE setting, a string.
/// <list type="bullet">
/// <item><c>headset</c> (the game's default): the Samsung HMD Odyssey's own headphones, found
/// by their USB id 04e8:7083 (the same as <c>usb:04e8:7083</c>);</item>
/// <item><c>usb:VVVV:PPPP</c>: the sound card of the USB device with that vendor and product
/// id;</item>
/// <item><c>name:TEXT</c>: the first device whose name or operating-system id contains TEXT (any
/// case);</item>
/// <item><c>id:ID</c>: the device whose operating-system id is exactly ID (on PipeWire or
/// PulseAudio the sink name, for example <c>alsa_output.usb-Generic_USB_Audio_201405280001-00.analog-stereo</c>);</item>
/// <item><c>default</c>: the system's default output.</item>
/// </list>
/// </summary>
/// <param name="Text">The setting as written.</param>
public readonly record struct OutputDeviceSetting(string Text)
{
    /// <summary>The headset's USB vendor and product id (its audio device).</summary>
    public const string HeadsetUsbId = "04e8:7083";

    /// <summary>The game's default: the headset's headphones.</summary>
    public static OutputDeviceSetting Headset => new OutputDeviceSetting("headset");

    /// <summary>The system's default output.</summary>
    public static OutputDeviceSetting Default => new OutputDeviceSetting("default");

    /// <summary>Whether this asks for the system's default output.</summary>
    public bool IsDefault => string.IsNullOrWhiteSpace(Text) || Text.Trim().Equals("default", StringComparison.OrdinalIgnoreCase);
}

/// <summary>A playback device as CodeBrix.Audio's engine enumerates it.</summary>
/// <param name="Name">Its name (on PulseAudio/PipeWire, the sink's description).</param>
/// <param name="OsDeviceId">The operating system's id (on PulseAudio/PipeWire, the sink name).</param>
/// <param name="Backend">Which API the id belongs to (for example "pulseaudio", "alsa").</param>
/// <param name="IsDefault">Whether it is the system's default.</param>
public sealed record OutputDeviceInfo(string Name, string OsDeviceId, string Backend, bool IsDefault);

/// <summary>
/// Plays the game's stereo stream on an output device through CodeBrix.Audio's engine
/// (MiniAudioEngine: device enumeration, a playback device opened for one chosen device, and a
/// sound component that pulls the stream). The system's default output and every volume are left
/// alone. Nothing here is used offline.
/// </summary>
/// <remarks>
/// CodeBrix.Audio's high-level output (SharedAudioOutput, WaveOutEvent, AudioFilePlayer) always
/// opens the default device; the engine below it can open a chosen one, which is what this class
/// uses. The engine's device list carries a name and the operating system's id, not a USB id, so
/// <c>usb:</c> and <c>headset</c> are resolved here from Linux's sysfs: the USB device with that
/// id gives the sound card's number (the ALSA id hw:N,0) and its manufacturer, product and serial
/// strings (from which udev, and so PulseAudio and PipeWire, build the sink name
/// alsa_output.usb-MANUFACTURER_PRODUCT_SERIAL-...).
/// </remarks>
public sealed class AudioOutput : IDisposable
{
    private readonly MiniAudioEngine _audio;
    private readonly AudioPlaybackDevice _device;
    private readonly StreamComponent _component;

    private sealed class StreamComponent : SoundComponent
    {
        private readonly ForestSoundEngine _engine;

        public StreamComponent(AudioEngine audio, AudioFormat format, ForestSoundEngine engine) : base(audio, format)
        {
            _engine = engine;
            Name = "Forest game";
        }

        protected override void GenerateAudio(Span<float> buffer, int channels)
        {
            if (channels == 2)
            {
                _engine.Render(buffer);
            }
            else
            {
                buffer.Clear();
            }
        }
    }

    private AudioOutput(MiniAudioEngine audio, AudioPlaybackDevice device, StreamComponent component, OutputDeviceInfo info)
    {
        _audio = audio;
        _device = device;
        _component = component;
        Device = info;
    }

    /// <summary>The device playing.</summary>
    public OutputDeviceInfo Device { get; }

    /// <summary>The playback devices CodeBrix.Audio's engine sees (enumeration only: nothing is opened or played).</summary>
    /// <returns>The devices.</returns>
    public static IReadOnlyList<OutputDeviceInfo> ListDevices()
    {
        using var audio = new MiniAudioEngine();
        audio.UpdateAudioDevicesInfo();
        return audio.PlaybackDevices.Select(Describe).ToList();
    }

    private static OutputDeviceInfo Describe(DeviceInfo d) => new OutputDeviceInfo(d.Name, d.OsDeviceId, d.OsDeviceIdBackend, d.IsDefault);

    /// <summary>Opens the device the setting names and starts playing the engine's stream on it.</summary>
    /// <param name="setting">Which device.</param>
    /// <param name="engine">The game's sound engine (its <see cref="ForestSoundEngine.Render"/> is called from the audio thread).</param>
    /// <returns>The running output.</returns>
    /// <exception cref="InvalidOperationException">No device matches the setting.</exception>
    public static AudioOutput Open(OutputDeviceSetting setting, ForestSoundEngine engine)
    {
        var audio = new MiniAudioEngine();
        try
        {
            audio.UpdateAudioDevicesInfo();
            DeviceInfo? chosen = null;
            if (!setting.IsDefault)
            {
                int index = Choose(setting, audio.PlaybackDevices.Select(Describe).ToList(), UsbKeys);
                if (index < 0)
                {
                    throw new InvalidOperationException($"no output device matches \"{setting.Text}\"; devices: "
                        + string.Join(", ", audio.PlaybackDevices.Select(d => $"{d.Name} [{d.OsDeviceId}]")));
                }
                chosen = audio.PlaybackDevices[index];
            }
            var format = new AudioFormat
            {
                Format = SampleFormat.F32,
                Channels = 2,
                Layout = AudioFormat.GetLayoutFromChannels(2),
                SampleRate = DspMath.SampleRate,
            };
            AudioPlaybackDevice device = audio.InitializePlaybackDevice(chosen, format);
            var component = new StreamComponent(audio, format, engine);
            device.MasterMixer.AddComponent(component);
            device.Start();
            OutputDeviceInfo info = chosen is DeviceInfo c ? Describe(c) : new OutputDeviceInfo("default", null, null, true);
            return new AudioOutput(audio, device, component, info);
        }
        catch
        {
            audio.Dispose();
            throw;
        }
    }

    /// <summary>
    /// Which device of <paramref name="devices"/> a setting chooses (the rule, separate from any
    /// device, so that it can be tested).
    /// </summary>
    /// <param name="setting">The setting.</param>
    /// <param name="devices">The devices.</param>
    /// <param name="usbKeys">Finds a USB device's keys (its sink-name part and its ALSA card) from "VVVV:PPPP"; null when absent.</param>
    /// <returns>The index of the device, or -1 (also for the default setting: the system chooses).</returns>
    public static int Choose(OutputDeviceSetting setting, IReadOnlyList<OutputDeviceInfo> devices, Func<string, UsbAudioKeys> usbKeys)
    {
        string text = (setting.Text ?? "").Trim();
        if (setting.IsDefault)
        {
            return -1;
        }
        if (text.Equals("headset", StringComparison.OrdinalIgnoreCase))
        {
            text = "usb:" + OutputDeviceSetting.HeadsetUsbId;
        }
        if (text.StartsWith("usb:", StringComparison.OrdinalIgnoreCase))
        {
            UsbAudioKeys keys = usbKeys(text.Substring(4).ToLowerInvariant());
            if (keys == null)
            {
                return -1;
            }
            for (int i = 0; i < devices.Count; i++)
            {
                string id = devices[i].OsDeviceId ?? "";
                bool pulse = keys.SinkPart != null && id.Contains("usb-" + keys.SinkPart + "-", StringComparison.Ordinal);
                bool alsa = keys.AlsaCard >= 0 && (id == $"hw:{keys.AlsaCard},0" || id == $"plughw:{keys.AlsaCard},0");
                if (pulse || alsa)
                {
                    return i;
                }
            }
            return -1;
        }
        if (text.StartsWith("id:", StringComparison.OrdinalIgnoreCase))
        {
            string want = text.Substring(3);
            for (int i = 0; i < devices.Count; i++)
            {
                if (devices[i].OsDeviceId == want)
                {
                    return i;
                }
            }
            return -1;
        }
        string part = text.StartsWith("name:", StringComparison.OrdinalIgnoreCase) ? text.Substring(5) : text;
        for (int i = 0; i < devices.Count; i++)
        {
            if ((devices[i].Name ?? "").Contains(part, StringComparison.OrdinalIgnoreCase)
                || (devices[i].OsDeviceId ?? "").Contains(part, StringComparison.OrdinalIgnoreCase))
            {
                return i;
            }
        }
        return -1;
    }

    /// <summary>Finds a USB audio device's keys in Linux's sysfs (null when absent or not Linux).</summary>
    /// <param name="vidPid">"vvvv:pppp", lower-case hexadecimal.</param>
    /// <returns>The keys, or null.</returns>
    public static UsbAudioKeys UsbKeys(string vidPid) => UsbAudioKeys.FromSysfs(vidPid, "/sys/bus/usb/devices");

    /// <summary>Stops playing and releases the device.</summary>
    public void Dispose()
    {
        _device.Stop();
        _device.MasterMixer.RemoveComponent(_component);
        _device.Dispose();
        _audio.Dispose();
    }
}

/// <summary>What identifies a USB audio device's output on Linux.</summary>
/// <param name="SinkPart">The part of the PulseAudio/PipeWire sink name udev builds from the device's strings ("Generic_USB_Audio_201405280001").</param>
/// <param name="AlsaCard">The ALSA card number (-1: none found).</param>
public sealed record UsbAudioKeys(string SinkPart, int AlsaCard)
{
    /// <summary>Reads the keys of the USB device "vvvv:pppp" from a sysfs USB devices folder.</summary>
    /// <param name="vidPid">"vvvv:pppp".</param>
    /// <param name="devicesFolder">Normally /sys/bus/usb/devices.</param>
    /// <returns>The keys, or null.</returns>
    public static UsbAudioKeys FromSysfs(string vidPid, string devicesFolder)
    {
        string[] parts = vidPid.Split(':');
        if (parts.Length != 2 || !Directory.Exists(devicesFolder))
        {
            return null;
        }
        foreach (string d in Directory.GetDirectories(devicesFolder))
        {
            string Read(string name)
            {
                string p = Path.Combine(d, name);
                return File.Exists(p) ? File.ReadAllText(p).Trim() : null;
            }
            if (!string.Equals(Read("idVendor"), parts[0], StringComparison.OrdinalIgnoreCase)
                || !string.Equals(Read("idProduct"), parts[1], StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }
            string serial = string.Join("_", new[] { Read("manufacturer"), Read("product"), Read("serial") }.Where(s => !string.IsNullOrEmpty(s)).Select(UdevSafe));
            int card = -1;
            foreach (string iface in Directory.GetDirectories(d))
            {
                string sound = Path.Combine(iface, "sound");
                if (!Directory.Exists(sound))
                {
                    continue;
                }
                foreach (string c in Directory.GetDirectories(sound, "card*"))
                {
                    if (int.TryParse(Path.GetFileName(c).Substring(4), NumberStyles.None, CultureInfo.InvariantCulture, out int n))
                    {
                        card = n;
                    }
                }
            }
            return new UsbAudioKeys(serial.Length > 0 ? serial : null, card);
        }
        return null;
    }

    /// <summary>A string as udev makes it safe for device names: whitespace to '_', other unsafe characters dropped.</summary>
    /// <param name="s">The string.</param>
    /// <returns>The safe string.</returns>
    public static string UdevSafe(string s)
    {
        var b = new StringBuilder();
        foreach (char c in s.Trim())
        {
            if (char.IsWhiteSpace(c))
            {
                b.Append('_');
            }
            else if (char.IsAsciiLetterOrDigit(c) || "#+-.:=@_".IndexOf(c) >= 0)
            {
                b.Append(c);
            }
        }
        return b.ToString();
    }
}
