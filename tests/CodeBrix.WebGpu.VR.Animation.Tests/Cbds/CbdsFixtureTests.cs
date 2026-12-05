using System;
using System.Buffers.Binary;
using System.Collections.Generic;
using System.IO;
using System.Runtime.CompilerServices;
using System.Text;
using CodeBrix.WebGpu.VR.Animation.Cbds;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using CodeBrix.WebGpu.VR.Animation.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Cbds;

// The committed CBDS fixtures (tests/assets/cbds): the blobs this writer makes for the representative drawings of
// CbdsDrawings (resources embedded), with a text dump of each beside it. The native reader's tests read the very
// same files. A test fails when the writer's output drifts from a committed fixture; to accept a deliberate change,
// run the tests once with CODEBRIX_CBDS_WRITE_FIXTURES=1 (the files are rewritten in the source tree) and review the
// dumps' differences before committing.
public class CbdsFixtureTests
{
    public static TheoryData<string> Names()
    {
        var data = new TheoryData<string>();
        foreach (string name in CbdsDrawings.Names) { data.Add(name); }
        foreach (string name in CbdsVrDrawings.Names) { data.Add(name); }
        foreach (string name in CbdsRendererDrawings.Names) { data.Add(name); }
        return data;
    }

    [Theory]
    [MemberData(nameof(Names))]
    public void Writer_output_matches_the_committed_fixture(string name)
    {
        //Arrange
        byte[] blob = WriteFixture(name);
        string dump = CbdsDump.Describe(blob);
        string directory = FixtureDirectory();
        string blobPath = Path.Combine(directory, name + ".cbds");
        string dumpPath = Path.Combine(directory, name + ".txt");

        //Act
        if (Environment.GetEnvironmentVariable("CODEBRIX_CBDS_WRITE_FIXTURES") == "1")
        {
            Directory.CreateDirectory(directory);
            File.WriteAllBytes(blobPath, blob);
            File.WriteAllText(dumpPath, dump);
        }

        //Assert
        File.Exists(blobPath).Should().BeTrue();
        File.ReadAllText(dumpPath).Should().Be(dump);
        File.ReadAllBytes(blobPath).Should().Equal(blob);
    }

    [Theory]
    [MemberData(nameof(Names))]
    public void Writer_output_is_the_same_for_the_same_drawing(string name) => WriteFixture(name).Should().Equal(WriteFixture(name));

    // The fixture blob of a drawing: a new session (so its element ids start at 1), resources embedded
    internal static byte[] WriteFixture(string name)
    {
        FontRegistry fonts = Fonts();
        using DrawingSession session = Array.IndexOf(CbdsVrDrawings.Names, name) >= 0 ? CbdsVrDrawings.Build(name, fonts)
            : Array.IndexOf(CbdsRendererDrawings.Names, name) >= 0 ? CbdsRendererDrawings.Build(name, fonts)
            : CbdsDrawings.Build(name, fonts);
        return CbdsWriter.Write(session, true, out IReadOnlyList<object> _);
    }

    // Roboto (first: the default family) and Open Sans, from the repository's test assets
    internal static FontRegistry Fonts()
    {
        var fonts = new FontRegistry();
        fonts.RegisterFont(TestAssets.RobotoPath);
        fonts.RegisterFont(TestAssets.OpenSansPath);
        return fonts;
    }

    private static string FixtureDirectory([CallerFilePath] string thisFile = null)
        => Path.GetFullPath(Path.Combine(Path.GetDirectoryName(thisFile), "..", "..", "assets", "cbds"));
}

// A plain-text dump of a CBDS blob: header, sections (tag, record size, count) and the session's layers and
// elements, for reviewing what a fixture holds and how it changed
internal static class CbdsDump
{
    public static string Describe(byte[] blob)
    {
        var text = new StringBuilder();
        ReadOnlySpan<byte> b = blob;
        text.Append("CBDS ").Append(BinaryPrimitives.ReadUInt16LittleEndian(b.Slice(4))).Append('.').Append(BinaryPrimitives.ReadUInt16LittleEndian(b.Slice(6)))
            .Append(", ").Append(blob.Length).Append(" bytes\n");
        int sections = (int)BinaryPrimitives.ReadUInt32LittleEndian(b.Slice(8));
        var offsets = new Dictionary<string, (int Offset, int Size, int Count)>();
        for (int i = 0; i < sections; i++)
        {
            ReadOnlySpan<byte> e = b.Slice(CbdsFormat.HeaderSize + (i * CbdsFormat.TableEntrySize));
            string tag = Encoding.ASCII.GetString(e.Slice(0, 4));
            int size = (int)BinaryPrimitives.ReadUInt32LittleEndian(e.Slice(4));
            int count = (int)BinaryPrimitives.ReadUInt32LittleEndian(e.Slice(8));
            offsets[tag] = ((int)BinaryPrimitives.ReadUInt32LittleEndian(e.Slice(16)), size, count);
            if (count > 0) { text.Append("  ").Append(tag).Append(" x ").Append(count).Append(" (").Append(size).Append(" bytes each)\n"); }
        }
        (int so, _, _) = offsets["STRG"];
        string Str(ReadOnlySpan<byte> r, int at)
        {
            uint off = BinaryPrimitives.ReadUInt32LittleEndian(r.Slice(at));
            int len = (int)BinaryPrimitives.ReadUInt32LittleEndian(r.Slice(at + 4));
            return off == CbdsFormat.None ? "(none)" : Encoding.UTF8.GetString(blob, so + (int)off, len);
        }
        (int lo, int ls, int lc) = offsets["LAYR"];
        (int eo, int es, _) = offsets["ELEM"];
        for (int l = 0; l < lc; l++)
        {
            ReadOnlySpan<byte> r = b.Slice(lo + (l * ls), ls);
            int first = (int)BinaryPrimitives.ReadUInt32LittleEndian(r.Slice(84));
            int count = (int)BinaryPrimitives.ReadUInt32LittleEndian(r.Slice(88));
            text.Append("layer '").Append(Str(r, 0)).Append("': ").Append(count).Append(" elements\n");
            for (int i = first; i < first + count; i++) { Element(text, b, eo, es, i, 1); }
        }
        return text.ToString();
    }

    private static void Element(StringBuilder text, ReadOnlySpan<byte> b, int eo, int es, int index, int depth)
    {
        ReadOnlySpan<byte> r = b.Slice(eo + (index * es), es);
        uint id = BinaryPrimitives.ReadUInt32LittleEndian(r);
        var kind = (CbdsElementKind)BinaryPrimitives.ReadUInt32LittleEndian(r.Slice(4));
        int first = (int)BinaryPrimitives.ReadUInt32LittleEndian(r.Slice(80));
        int count = (int)BinaryPrimitives.ReadUInt32LittleEndian(r.Slice(84));
        text.Append(' ', depth * 2).Append("element ").Append(id).Append(": ").Append(kind).Append('\n');
        for (int i = first; i < first + count; i++) { Element(text, b, eo, es, i, depth + 1); }
    }
}
