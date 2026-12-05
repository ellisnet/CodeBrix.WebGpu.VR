using System;
using System.IO;
using System.Reflection;
using System.Text;

namespace CodeBrix.WebGpu.VR.SamsungOdyssey.Internal;

/// <summary>
/// Reads the UTF-8 text files embedded in this assembly (the headset profile and the udev files).
/// </summary>
internal static class EmbeddedText
{
    internal const string ProfileResourceName =
        "CodeBrix.WebGpu.VR.SamsungOdyssey.Profiles.samsung-hmd-odyssey.profile.json";

    internal const string UdevRulesResourceName =
        "CodeBrix.WebGpu.VR.SamsungOdyssey.udev.70-odyssey-hmd.rules";

    internal const string UdevInstallScriptResourceName =
        "CodeBrix.WebGpu.VR.SamsungOdyssey.udev.install-udev-rules.sh";

    private static readonly UTF8Encoding StrictUtf8 = new UTF8Encoding(false, true);

    /// <summary>
    /// Returns the text of an embedded file exactly as it was written (a UTF-8 byte-order mark, if any, removed).
    /// </summary>
    internal static string Read(string resourceName)
    {
        Assembly assembly = typeof(EmbeddedText).Assembly;
        using Stream stream = assembly.GetManifestResourceStream(resourceName);
        if (stream == null)
        {
            throw new InvalidOperationException(
                "The embedded file '" + resourceName + "' is missing from " + assembly.GetName().Name + ".");
        }

        using var reader = new StreamReader(stream, StrictUtf8, true);
        return reader.ReadToEnd();
    }
}
