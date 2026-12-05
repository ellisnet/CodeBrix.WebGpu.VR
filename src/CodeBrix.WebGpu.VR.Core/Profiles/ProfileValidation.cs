using System;
using System.Collections.Generic;
using System.Linq;

namespace CodeBrix.WebGpu.VR.Profiles;

/// <summary>
/// What the native library said about a valid headset profile (<see cref="HeadsetProfile.Validate"/>).
/// </summary>
public sealed class ProfileValidation
{
    private const string WarningPrefix = "warning: ";

    internal ProfileValidation(string summary)
    {
        string[] lines = summary.Split('\n');
        Summary = lines[0];
        Warnings = lines.Skip(1)
            .Select(l => l.StartsWith(WarningPrefix, StringComparison.Ordinal) ? l.Substring(WarningPrefix.Length) : l)
            .Where(l => l.Length > 0)
            .ToArray();
    }

    /// <summary>One line: the profile's name and id, protocol family, schema version and status.</summary>
    public string Summary { get; }

    /// <summary>What the library noticed but accepted (unknown fields, notes naming no field), each naming its
    /// JSON path.</summary>
    public IReadOnlyList<string> Warnings { get; }
}
