using System.Drawing;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Facts about a session (<see cref="VrSession.Info"/>).
/// </summary>
public sealed class VrSessionInfo
{
    internal VrSessionInfo(string headsetName, string profileName, string gpuName, Size display, float displayHz, Size eyeTexture, bool multiview, bool headless, uint abiVersion)
    {
        HeadsetName = headsetName;
        ProfileName = profileName;
        GpuName = gpuName;
        DisplaySize = display;
        DisplayHz = displayHz;
        EyeTextureSize = eyeTexture;
        Multiview = multiview;
        Headless = headless;
        AbiVersion = abiVersion;
    }

    /// <summary>The headset's name (the profile's <c>name</c>).</summary>
    public string HeadsetName { get; }

    /// <summary>The profile's id.</summary>
    public string ProfileName { get; }

    /// <summary>The GPU's name (empty when unknown, or without a GPU).</summary>
    public string GpuName { get; }

    /// <summary>The panel mode's size, pixels (both eyes).</summary>
    public Size DisplaySize { get; }

    /// <summary>The panel mode's refresh rate, Hz (0 unknown).</summary>
    public float DisplayHz { get; }

    /// <summary>Each eye texture's size, pixels (empty before the first rendered frame, or without a GPU).</summary>
    public Size EyeTextureSize { get; }

    /// <summary>Whether the last frame drew both eyes in one pass (multiview; <see cref="RuntimeSettings.Multiview"/>).</summary>
    public bool Multiview { get; }

    /// <summary>Whether the session is headless.</summary>
    public bool Headless { get; }

    /// <summary>The native library's ABI version, <c>(major &lt;&lt; 16) | minor</c>.</summary>
    public uint AbiVersion { get; }
}
