using System;
using CodeBrix.WebGpu.VR.Profiles;
using CodeBrix.WebGpu.VR.SamsungOdyssey.Internal;

namespace CodeBrix.WebGpu.VR.SamsungOdyssey;

/// <summary>
/// The headset profile of the Samsung HMD Odyssey (the 2017 model, not the Odyssey+) and its two motion
/// controllers, embedded in this package.
/// </summary>
/// <remarks>
/// <para>
/// The profile (headset profile schema version 1) holds everything specific to this headset model: the
/// identifiers of the headset's devices and of its controllers, the layout of its control device's reports, its
/// activation and screen commands, its display (output, native mode, scan-out), its tracking cameras, its
/// controllers' report layout, button map, battery scale and LED behaviour, and the tracking defaults measured
/// for this model, each fact with its provenance in the document's <c>notes</c>. The headset's own calibration
/// is not in it: the native library reads it from the device. Nothing in the native library names this model;
/// without a profile it opens no headset.
/// </para>
/// <para>
/// The application hands the profile's text to the native library unchanged; the native library validates and
/// interprets it. The same document also ships as a plain file in the package, at
/// <c>profiles/samsung-hmd-odyssey.profile.json</c>, for the maintainer tools (<c>--profile FILE</c>) and for a
/// user's <c>~/.config/hmd/headset.profile.json</c>.
/// </para>
/// </remarks>
public static class SamsungOdysseyProfile
{
    /// <summary>
    /// The file name of the profile document: <c>samsung-hmd-odyssey.profile.json</c>.
    /// </summary>
    public const string FileName = "samsung-hmd-odyssey.profile.json";

    private static readonly Lazy<string> EmbeddedJson =
        new Lazy<string>(() => EmbeddedText.Read(EmbeddedText.ProfileResourceName));

    /// <summary>
    /// The profile document exactly as it ships in this package.
    /// </summary>
    public static string Json => EmbeddedJson.Value;

    /// <summary>
    /// Loads the profile as a <see cref="HeadsetProfile"/>, ready to be handed to the native library.
    /// </summary>
    /// <returns>A profile holding <see cref="Json"/> unchanged.</returns>
    public static HeadsetProfile Load() => HeadsetProfile.FromJson(Json);
}
