using System;
using System.IO;
using System.Text;
using System.Text.Json;

namespace CodeBrix.WebGpu.VR.Profiles;

/// <summary>
/// A headset profile document: the JSON text that describes everything specific to one headset model and its
/// controllers, together with the three identity fields read from it for messages.
/// </summary>
/// <remarks>
/// <para>
/// The application reads the profile and hands <see cref="Json"/> to the native library UNCHANGED; the native
/// library validates and interprets the whole document. This type does not reformat, reorder or normalise the
/// text in any way.
/// </para>
/// <para>
/// The only checks made here are that the text is well-formed JSON whose top level is an object, and that the
/// identity fields are present: <c>name</c> (a non-empty string), <c>schemaVersion</c> (a whole number, zero or
/// more) and <c>protocolFamily</c> (a non-empty string). Every other field is left to the native library, so
/// fields this type does not know about are not an error. A profile that passes these checks can still be
/// refused by the native library.
/// </para>
/// </remarks>
public sealed class HeadsetProfile
{
    internal const string NameField = "name";
    internal const string SchemaVersionField = "schemaVersion";
    internal const string ProtocolFamilyField = "protocolFamily";

    // Strict UTF-8: a byte sequence that is not UTF-8 is an error rather than a silently substituted character,
    // because the text must reach the native library exactly as it was written.
    private static readonly UTF8Encoding StrictUtf8 = new UTF8Encoding(false, true);

    private HeadsetProfile(string json, string name, int schemaVersion, string protocolFamily)
    {
        Json = json;
        Name = name;
        SchemaVersion = schemaVersion;
        ProtocolFamily = protocolFamily;
    }

    /// <summary>
    /// The profile document exactly as it was read, to be passed to the native library unchanged. When the
    /// profile was read from a file or stream, a UTF-8 byte-order mark at its start is not part of this text.
    /// </summary>
    public string Json { get; }

    /// <summary>
    /// The profile's <c>name</c> field: the headset model the profile describes, as shown in messages
    /// (for example <c>Samsung HMD Odyssey</c>).
    /// </summary>
    public string Name { get; }

    /// <summary>
    /// The profile's <c>schemaVersion</c> field: the version of the profile format the document is written in.
    /// The native library decides which versions it accepts.
    /// </summary>
    public int SchemaVersion { get; }

    /// <summary>
    /// The profile's <c>protocolFamily</c> field: the family of device protocols the headset speaks
    /// (for example <c>wmr</c>), which selects the native support that drives it.
    /// </summary>
    public string ProtocolFamily { get; }

    /// <summary>
    /// Creates a profile from JSON text that is already in memory.
    /// </summary>
    /// <param name="json">The profile document.</param>
    /// <returns>The profile, holding <paramref name="json"/> unchanged.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="json"/> is <see langword="null"/>.</exception>
    /// <exception cref="InvalidDataException">
    /// The text is not well-formed JSON, its top level is not an object, or an identity field is missing or of
    /// the wrong kind.
    /// </exception>
    public static HeadsetProfile FromJson(string json)
    {
        ArgumentNullException.ThrowIfNull(json);
        return Parse(json, "The headset profile text");
    }

    /// <summary>
    /// Reads a profile from a UTF-8 JSON file.
    /// </summary>
    /// <param name="path">The path of the profile file.</param>
    /// <returns>The profile, holding the file's text unchanged.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="path"/> is <see langword="null"/>.</exception>
    /// <exception cref="ArgumentException"><paramref name="path"/> is empty or only white space.</exception>
    /// <exception cref="IOException">
    /// The file cannot be opened - for example a <see cref="FileNotFoundException"/> when it does not exist, or a
    /// <see cref="DirectoryNotFoundException"/> when its folder does not.
    /// </exception>
    /// <exception cref="InvalidDataException">
    /// The file is not UTF-8 text, is not well-formed JSON, its top level is not an object, or an identity field
    /// is missing or of the wrong kind.
    /// </exception>
    public static HeadsetProfile FromFile(string path)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(path);
        string source = "The headset profile file '" + path + "'";
        using FileStream stream = File.OpenRead(path);
        return Parse(ReadAllText(stream, source), source);
    }

    /// <summary>
    /// Reads a profile from a stream of UTF-8 JSON text, from the stream's current position to its end. The
    /// stream is left open.
    /// </summary>
    /// <param name="stream">A readable stream positioned at the start of the profile document.</param>
    /// <returns>The profile, holding the stream's text unchanged.</returns>
    /// <exception cref="ArgumentNullException"><paramref name="stream"/> is <see langword="null"/>.</exception>
    /// <exception cref="ArgumentException"><paramref name="stream"/> cannot be read.</exception>
    /// <exception cref="InvalidDataException">
    /// The stream is not UTF-8 text, is not well-formed JSON, its top level is not an object, or an identity
    /// field is missing or of the wrong kind.
    /// </exception>
    public static HeadsetProfile FromStream(Stream stream)
    {
        ArgumentNullException.ThrowIfNull(stream);
        if (!stream.CanRead)
        {
            throw new ArgumentException("The stream cannot be read.", nameof(stream));
        }

        const string source = "The headset profile stream";
        return Parse(ReadAllText(stream, source), source);
    }

    /// <summary>
    /// Has the native library parse and validate the whole profile, without opening anything (the same checks a
    /// session's open makes).
    /// </summary>
    /// <returns>The native library's summary of the profile and the warnings it noticed but accepted.</returns>
    /// <exception cref="VrException">The profile is not valid (<see cref="VrStatus.Profile"/>; the message names the
    /// JSON path and the reason).</exception>
    /// <exception cref="DllNotFoundException">The native library was not found.</exception>
    public unsafe ProfileValidation Validate()
    {
        Interop.NativeLibraryLoader.EnsureLoaded();
        byte[] json = StrictUtf8.GetBytes(Json);
        string summary;
        fixed (byte* j = json)
        {
            byte* jp = j;
            int length = json.Length;
            summary = Interop.NativeCall.ReadString(
                (buf, cap, len) => Interop.NativeMethods.cbhmd_profile_validate(jp, (uint)length, buf, cap, len),
                "Validating the headset profile '" + Name + "'");
        }

        return new ProfileValidation(summary);
    }

    /// <summary>
    /// Describes the profile by its identity fields, for messages and logs.
    /// </summary>
    /// <returns>The name, protocol family and schema version.</returns>
    public override string ToString()
        => Name + " (protocol family " + ProtocolFamily + ", schema version " + SchemaVersion + ")";

    private static string ReadAllText(Stream stream, string source)
    {
        try
        {
            using var reader = new StreamReader(stream, StrictUtf8, true, 4096, true);
            return reader.ReadToEnd();
        }
        catch (DecoderFallbackException ex)
        {
            throw new InvalidDataException(source + " is not UTF-8 text.", ex);
        }
    }

    private static HeadsetProfile Parse(string json, string source)
    {
        JsonDocument document;
        try
        {
            document = JsonDocument.Parse(json);
        }
        catch (JsonException ex)
        {
            throw new InvalidDataException(source + " is not well-formed JSON: " + ex.Message, ex);
        }

        using (document)
        {
            JsonElement root = document.RootElement;
            if (root.ValueKind != JsonValueKind.Object)
            {
                throw new InvalidDataException(
                    source + " must be a JSON object at its top level, but it is " + Describe(root.ValueKind) + ".");
            }

            string name = ReadRequiredString(root, NameField, source);
            int schemaVersion = ReadSchemaVersion(root, source);
            string protocolFamily = ReadRequiredString(root, ProtocolFamilyField, source);
            return new HeadsetProfile(json, name, schemaVersion, protocolFamily);
        }
    }

    private static string ReadRequiredString(JsonElement root, string field, string source)
    {
        if (!root.TryGetProperty(field, out JsonElement value))
        {
            throw new InvalidDataException(source + " has no \"" + field + "\" field.");
        }

        if (value.ValueKind != JsonValueKind.String)
        {
            throw new InvalidDataException(
                source + " has a \"" + field + "\" field that is " + Describe(value.ValueKind) + "; it must be a string.");
        }

        string text = value.GetString();
        if (string.IsNullOrWhiteSpace(text))
        {
            throw new InvalidDataException(source + " has an empty \"" + field + "\" field.");
        }

        return text;
    }

    private static int ReadSchemaVersion(JsonElement root, string source)
    {
        if (!root.TryGetProperty(SchemaVersionField, out JsonElement value))
        {
            throw new InvalidDataException(source + " has no \"" + SchemaVersionField + "\" field.");
        }

        if (value.ValueKind != JsonValueKind.Number || !value.TryGetInt32(out int version) || version < 0)
        {
            throw new InvalidDataException(
                source + " has a \"" + SchemaVersionField + "\" field of " + value.GetRawText()
                + "; it must be a whole number, zero or more.");
        }

        return version;
    }

    private static string Describe(JsonValueKind kind)
        => kind switch
        {
            JsonValueKind.Array => "an array",
            JsonValueKind.String => "a string",
            JsonValueKind.Number => "a number",
            JsonValueKind.True => "true",
            JsonValueKind.False => "false",
            JsonValueKind.Null => "null",
            JsonValueKind.Object => "an object",
            _ => "not a JSON value",
        };
}
