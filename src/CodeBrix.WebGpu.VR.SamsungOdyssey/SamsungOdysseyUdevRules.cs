using System;
using System.IO;
using System.Text;
using CodeBrix.WebGpu.VR.SamsungOdyssey.Internal;

namespace CodeBrix.WebGpu.VR.SamsungOdyssey;

/// <summary>
/// The udev rules Linux needs before an application can use the Samsung HMD Odyssey and its motion controllers,
/// and the small shell script that installs them.
/// </summary>
/// <remarks>
/// <para>
/// ON LINUX NOTHING WORKS UNTIL THESE RULES ARE INSTALLED. Without them an ordinary user cannot open the
/// headset's sensors, its cameras or the controllers - opening the HID, USB and video devices fails with
/// "permission denied" - and the desktop takes the controllers' trackpads and buttons for a mouse and keyboard
/// (the pointer moves when a controller is touched) and the headset's volume buttons for desktop volume keys.
/// </para>
/// <para>
/// Installing them means copying <see cref="RulesFileName"/> to <see cref="SystemRulesDirectory"/> and reloading
/// udev, which needs the user's own administrator rights: the user runs
/// <c>sh install-udev-rules.sh</c> (it asks for sudo), then unplugs and replugs the headset and switches the
/// controllers off and on again. An application can show <see cref="RulesText"/> and these steps, or write both
/// files out with <see cref="WriteTo"/> for the user to run; it never needs root itself.
/// </para>
/// <para>
/// Both files also ship as plain files in the package, in its <c>udev/</c> folder.
/// </para>
/// </remarks>
public static class SamsungOdysseyUdevRules
{
    /// <summary>
    /// The file name of the udev rules: <c>70-odyssey-hmd.rules</c>.
    /// </summary>
    public const string RulesFileName = "70-odyssey-hmd.rules";

    /// <summary>
    /// The file name of the shell script that installs the rules: <c>install-udev-rules.sh</c>. It expects the
    /// rules file beside it.
    /// </summary>
    public const string InstallScriptFileName = "install-udev-rules.sh";

    /// <summary>
    /// The folder the rules are installed into: <c>/etc/udev/rules.d</c>.
    /// </summary>
    public const string SystemRulesDirectory = "/etc/udev/rules.d";

    private static readonly Lazy<string> EmbeddedRules =
        new Lazy<string>(() => EmbeddedText.Read(EmbeddedText.UdevRulesResourceName));

    private static readonly Lazy<string> EmbeddedInstallScript =
        new Lazy<string>(() => EmbeddedText.Read(EmbeddedText.UdevInstallScriptResourceName));

    /// <summary>
    /// The text of the udev rules file, exactly as it ships in this package.
    /// </summary>
    public static string RulesText => EmbeddedRules.Value;

    /// <summary>
    /// The text of the install script, exactly as it ships in this package. Its comments explain each rule and
    /// how to pair the controllers.
    /// </summary>
    public static string InstallScriptText => EmbeddedInstallScript.Value;

    /// <summary>
    /// Writes the rules file and the install script into a folder, creating the folder if needed and replacing
    /// files of the same names. On Linux and macOS the script is made executable.
    /// </summary>
    /// <param name="directory">The folder to write the two files into.</param>
    /// <returns>The full path of the written rules file.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="directory"/> is <see langword="null"/>.</exception>
    /// <exception cref="ArgumentException"><paramref name="directory"/> is empty or only white space.</exception>
    /// <exception cref="IOException">A file could not be written.</exception>
    /// <exception cref="UnauthorizedAccessException">The folder cannot be written to.</exception>
    public static string WriteTo(string directory)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(directory);
        Directory.CreateDirectory(directory);

        var utf8 = new UTF8Encoding(false);
        string rulesPath = Path.GetFullPath(Path.Combine(directory, RulesFileName));
        string scriptPath = Path.GetFullPath(Path.Combine(directory, InstallScriptFileName));

        File.WriteAllText(rulesPath, RulesText, utf8);
        File.WriteAllText(scriptPath, InstallScriptText, utf8);

        if (!OperatingSystem.IsWindows())
        {
            File.SetUnixFileMode(rulesPath,
                UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.GroupRead | UnixFileMode.OtherRead);
            File.SetUnixFileMode(scriptPath,
                UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.UserExecute
                | UnixFileMode.GroupRead | UnixFileMode.GroupExecute
                | UnixFileMode.OtherRead | UnixFileMode.OtherExecute);
        }

        return rulesPath;
    }
}
