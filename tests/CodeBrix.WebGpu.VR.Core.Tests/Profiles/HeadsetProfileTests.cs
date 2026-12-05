using System;
using System.IO;
using System.Text;
using CodeBrix.WebGpu.VR.Profiles;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Profiles;

public class HeadsetProfileTests
{
    // Deliberately irregular layout (tabs, CRLF, extra spaces, an unknown section) to prove the text is kept
    // exactly as written.
    private const string ValidJson =
        "{\r\n\t\"schemaVersion\" : 3,\n  \"name\":\"Test Headset\",   \"protocolFamily\": \"wmr\",\n"
        + "  \"display\": { \"nativeMode\": { \"width\": 2880, \"height\": 1600, \"refreshRateHz\": 90 } }\n}\n";

    [Fact]
    public void FromJson_keeps_text_unchanged()
        => HeadsetProfile.FromJson(ValidJson).Json.Should().Be(ValidJson);

    [Fact]
    public void FromJson_reads_identity_fields()
    {
        //Act
        var profile = HeadsetProfile.FromJson(ValidJson);

        //Assert
        profile.Name.Should().Be("Test Headset");
        profile.SchemaVersion.Should().Be(3);
        profile.ProtocolFamily.Should().Be("wmr");
    }

    [Fact]
    public void FromJson_accepts_schema_version_zero()
        => HeadsetProfile.FromJson("{\"name\":\"A\",\"schemaVersion\":0,\"protocolFamily\":\"wmr\"}")
            .SchemaVersion.Should().Be(0);

    [Fact]
    public void FromJson_ignores_fields_it_does_not_know()
        => HeadsetProfile.FromJson("{\"name\":\"A\",\"schemaVersion\":1,\"protocolFamily\":\"wmr\",\"future\":[1,2]}")
            .Name.Should().Be("A");

    [Fact]
    public void FromJson_throws_on_null()
    {
        //Arrange
        Action act = () => HeadsetProfile.FromJson(null);

        //Assert
        act.Should().Throw<ArgumentNullException>();
    }

    [Theory]
    [InlineData("")]
    [InlineData("not json at all")]
    [InlineData("{\"name\":\"A\",")]
    [InlineData("{\"name\":\"A\",\"schemaVersion\":1,\"protocolFamily\":\"wmr\",}")]
    [InlineData("{\"name\":\"A\" /* comment */,\"schemaVersion\":1,\"protocolFamily\":\"wmr\"}")]
    public void FromJson_throws_when_text_is_not_json(string text)
    {
        //Arrange
        Action act = () => HeadsetProfile.FromJson(text);

        //Assert
        act.Should().Throw<InvalidDataException>().WithMessage("*not well-formed JSON*");
    }

    [Theory]
    [InlineData("[1, 2, 3]", "an array")]
    [InlineData("\"wmr\"", "a string")]
    [InlineData("42", "a number")]
    [InlineData("null", "null")]
    public void FromJson_throws_when_top_level_is_not_an_object(string text, string described)
    {
        //Arrange
        Action act = () => HeadsetProfile.FromJson(text);

        //Assert
        act.Should().Throw<InvalidDataException>().WithMessage("*must be a JSON object*" + described + "*");
    }

    [Theory]
    [InlineData("{\"schemaVersion\":1,\"protocolFamily\":\"wmr\"}", "name")]
    [InlineData("{\"name\":\"A\",\"protocolFamily\":\"wmr\"}", "schemaVersion")]
    [InlineData("{\"name\":\"A\",\"schemaVersion\":1}", "protocolFamily")]
    public void FromJson_throws_when_identity_field_is_missing(string text, string field)
    {
        //Arrange
        Action act = () => HeadsetProfile.FromJson(text);

        //Assert
        act.Should().Throw<InvalidDataException>().WithMessage("*no \"" + field + "\" field*");
    }

    [Theory]
    [InlineData("{\"name\":7,\"schemaVersion\":1,\"protocolFamily\":\"wmr\"}", "name")]
    [InlineData("{\"name\":\"A\",\"schemaVersion\":1,\"protocolFamily\":null}", "protocolFamily")]
    public void FromJson_throws_when_text_field_is_not_a_string(string text, string field)
    {
        //Arrange
        Action act = () => HeadsetProfile.FromJson(text);

        //Assert
        act.Should().Throw<InvalidDataException>().WithMessage("*\"" + field + "\" field*must be a string*");
    }

    [Theory]
    [InlineData("{\"name\":\"\",\"schemaVersion\":1,\"protocolFamily\":\"wmr\"}", "name")]
    [InlineData("{\"name\":\"A\",\"schemaVersion\":1,\"protocolFamily\":\"  \"}", "protocolFamily")]
    public void FromJson_throws_when_text_field_is_empty(string text, string field)
    {
        //Arrange
        Action act = () => HeadsetProfile.FromJson(text);

        //Assert
        act.Should().Throw<InvalidDataException>().WithMessage("*empty \"" + field + "\" field*");
    }

    [Theory]
    [InlineData("1.5")]
    [InlineData("-1")]
    [InlineData("\"1\"")]
    [InlineData("99999999999")]
    public void FromJson_throws_when_schema_version_is_not_a_whole_number(string value)
    {
        //Arrange
        Action act = () => HeadsetProfile.FromJson(
            "{\"name\":\"A\",\"schemaVersion\":" + value + ",\"protocolFamily\":\"wmr\"}");

        //Assert
        act.Should().Throw<InvalidDataException>().WithMessage("*\"schemaVersion\" field*whole number*");
    }

    [Fact]
    public void FromFile_reads_file_text_unchanged()
    {
        //Arrange
        using var folder = new TempFolder();
        string path = folder.Combine("test.profile.json");
        File.WriteAllText(path, ValidJson, new UTF8Encoding(false));

        //Act
        var profile = HeadsetProfile.FromFile(path);

        //Assert
        profile.Json.Should().Be(ValidJson);
        profile.Name.Should().Be("Test Headset");
    }

    [Fact]
    public void FromFile_leaves_byte_order_mark_out_of_text()
    {
        //Arrange
        using var folder = new TempFolder();
        string path = folder.Combine("bom.profile.json");
        File.WriteAllText(path, ValidJson, new UTF8Encoding(true));

        //Act
        var profile = HeadsetProfile.FromFile(path);

        //Assert
        profile.Json.Should().Be(ValidJson);
    }

    [Fact]
    public void FromFile_names_the_file_in_errors()
    {
        //Arrange
        using var folder = new TempFolder();
        string path = folder.Combine("broken.profile.json");
        File.WriteAllText(path, "{\"name\":\"A\"}");
        Action act = () => HeadsetProfile.FromFile(path);

        //Assert
        act.Should().Throw<InvalidDataException>().WithMessage("*broken.profile.json*no \"schemaVersion\" field*");
    }

    [Fact]
    public void FromFile_throws_when_file_is_missing()
    {
        //Arrange
        using var folder = new TempFolder();
        Action act = () => HeadsetProfile.FromFile(folder.Combine("missing.profile.json"));

        //Assert
        act.Should().Throw<FileNotFoundException>();
    }

    [Fact]
    public void FromFile_throws_when_text_is_not_utf8()
    {
        //Arrange
        using var folder = new TempFolder();
        string path = folder.Combine("latin1.profile.json");
        File.WriteAllBytes(path, new byte[] { 0x7B, 0x22, 0xE9, 0x22, 0x3A, 0x31, 0x7D });
        Action act = () => HeadsetProfile.FromFile(path);

        //Assert
        act.Should().Throw<InvalidDataException>().WithMessage("*not UTF-8 text*");
    }

    [Fact]
    public void FromFile_throws_on_null_path()
    {
        //Arrange
        Action act = () => HeadsetProfile.FromFile(null);

        //Assert
        act.Should().Throw<ArgumentNullException>();
    }

    [Fact]
    public void FromFile_throws_on_blank_path()
    {
        //Arrange
        Action act = () => HeadsetProfile.FromFile("   ");

        //Assert
        act.Should().Throw<ArgumentException>();
    }

    [Fact]
    public void FromStream_reads_stream_text_unchanged()
    {
        //Arrange
        using var stream = new MemoryStream(Encoding.UTF8.GetBytes(ValidJson));

        //Act
        var profile = HeadsetProfile.FromStream(stream);

        //Assert
        profile.Json.Should().Be(ValidJson);
        profile.ProtocolFamily.Should().Be("wmr");
    }

    [Fact]
    public void FromStream_leaves_stream_open()
    {
        //Arrange
        using var stream = new MemoryStream(Encoding.UTF8.GetBytes(ValidJson));

        //Act
        HeadsetProfile.FromStream(stream);

        //Assert
        stream.CanRead.Should().BeTrue();
        stream.Position.Should().Be(stream.Length);
    }

    [Fact]
    public void FromStream_reads_from_current_position()
    {
        //Arrange
        byte[] prefix = Encoding.UTF8.GetBytes("IGNORED");
        byte[] body = Encoding.UTF8.GetBytes(ValidJson);
        using var stream = new MemoryStream();
        stream.Write(prefix, 0, prefix.Length);
        stream.Write(body, 0, body.Length);
        stream.Position = prefix.Length;

        //Act
        var profile = HeadsetProfile.FromStream(stream);

        //Assert
        profile.Json.Should().Be(ValidJson);
    }

    [Fact]
    public void FromStream_throws_on_null()
    {
        //Arrange
        Action act = () => HeadsetProfile.FromStream(null);

        //Assert
        act.Should().Throw<ArgumentNullException>();
    }

    [Fact]
    public void FromStream_throws_when_stream_cannot_be_read()
    {
        //Arrange
        var stream = new MemoryStream(Encoding.UTF8.GetBytes(ValidJson));
        stream.Dispose();
        Action act = () => HeadsetProfile.FromStream(stream);

        //Assert
        act.Should().Throw<ArgumentException>().WithMessage("*cannot be read*");
    }

    [Fact]
    public void FromStream_throws_when_text_is_not_json()
    {
        //Arrange
        using var stream = new MemoryStream(Encoding.UTF8.GetBytes("<profile/>"));
        Action act = () => HeadsetProfile.FromStream(stream);

        //Assert
        act.Should().Throw<InvalidDataException>().WithMessage("The headset profile stream is not well-formed JSON*");
    }

    [Fact]
    public void ToString_describes_identity()
        => HeadsetProfile.FromJson(ValidJson).ToString()
            .Should().Be("Test Headset (protocol family wmr, schema version 3)");

    [Fact]
    public void FromFile_reads_the_samsung_odyssey_profile_unchanged()
    {
        //Arrange
        string path = Path.Combine(AppContext.BaseDirectory, "profiles", "samsung-hmd-odyssey.profile.json");

        //Act
        var profile = HeadsetProfile.FromFile(path);

        //Assert
        profile.Name.Should().Be("Samsung HMD Odyssey");
        profile.SchemaVersion.Should().Be(1);
        profile.ProtocolFamily.Should().Be("wmr");
        profile.Json.Should().Be(File.ReadAllText(path));
    }

    [Fact]
    public void FromFile_reads_the_untested_paper_profile()
    {
        //Arrange
        string path = Path.Combine(AppContext.BaseDirectory, "profiles", "samsung-hmd-odyssey-plus.UNTESTED-paper.profile.json");

        //Act
        var profile = HeadsetProfile.FromFile(path);

        //Assert
        profile.Name.Should().Contain("UNTESTED");
        profile.SchemaVersion.Should().Be(1);
        profile.ProtocolFamily.Should().Be("wmr");
    }
}
