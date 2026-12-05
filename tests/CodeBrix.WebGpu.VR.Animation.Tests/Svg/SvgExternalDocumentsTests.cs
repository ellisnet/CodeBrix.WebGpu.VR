using System;
using System.Buffers.Binary;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Text;
using CodeBrix.WebGpu.VR.Animation.Svg;
using CodeBrix.WebGpu.VR.Animation.Tests.Cbds;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Svg;

/// <summary>
/// Covers how an SVG document's separate documents (<c>&lt;image href="parts/badge.svg"&gt;</c>) are read when it is
/// loaded - by the mirrored library's rules: relative to the loaded file and any <c>xml:base</c>, each document's own
/// hrefs relative to itself, each file read once, a reference back to a document already read kept as a link to it -
/// and how they cross (the SVG document set's bytes). The documents are the repository's own test documents
/// (tests/assets/svg-renderer/external-documents) and small ones written here. No native library is needed.
/// </summary>
public class SvgExternalDocumentsTests
{
    private static string Page => Path.Combine(CbdsRendererDrawings.AssetsFolder, "svg-renderer", "external-documents", "page.svg");

    private static string Badge => File.ReadAllText(Path.Combine(CbdsRendererDrawings.AssetsFolder, "svg-renderer", "external-documents", "parts", "badge.svg"));

    // A folder of its own for documents written by a test, removed afterwards
    private sealed class Folder : IDisposable
    {
        public string Path { get; } = System.IO.Path.Combine(System.IO.Path.GetTempPath(), "codebrix-vr-svg-external-" + Guid.NewGuid().ToString("N"));

        public Folder() => Directory.CreateDirectory(Path);

        public string Write(string name, string text)
        {
            string file = System.IO.Path.Combine(Path, name);
            Directory.CreateDirectory(System.IO.Path.GetDirectoryName(file));
            File.WriteAllText(file, text);
            return file;
        }

        public void Dispose() => Directory.Delete(Path, true);
    }

    private static string Image(string href) => @"<svg xmlns=""http://www.w3.org/2000/svg"" width=""40"" height=""40""><image width=""40"" height=""40"" href=""" + href + @"""/></svg>";

    [Fact]
    public void A_document_loaded_from_its_file_reads_the_documents_it_names_relative_to_it_and_theirs_relative_to_them()
    {
        //Arrange
        using var svg = new DrawingSvg();

        //Act
        bool loaded = svg.Load(Page);

        //Assert - the badge (named twice: one document), the frame, the star (xml:base="parts/"); the missing file is not
        //  supplied; the frame's "badge.svg" is the same file as the page's "parts/badge.svg", its "../page.svg" the page
        loaded.Should().BeTrue();
        SvgExternalDocuments set = svg.ExternalDocuments;
        set.Texts.Count.Should().Be(3);
        set.Texts[0].Should().Contain("A separate document of the external-documents proof").And.Contain("a badge");
        set.Texts[1].Should().Contain("it names the badge");
        set.Texts[2].Should().Contain("polygon");
        set.Links.Should().Equal(
            (0, "parts/badge.svg", 1),
            (0, "parts/frame.svg", 2),
            (0, "star.svg", 3),
            (2, "badge.svg", 1),
            (2, "../page.svg", 0));
    }

    [Fact]
    public void A_document_loaded_from_markup_or_a_stream_has_no_location_so_only_absolute_hrefs_are_read()
    {
        //Arrange
        string text = File.ReadAllText(Page);
        string badge = Path.Combine(Path.GetDirectoryName(Page), "parts", "badge.svg");
        using var fromMarkup = new DrawingSvg();
        using var fromStream = new DrawingSvg();
        using var absolute = new DrawingSvg();

        //Act
        fromMarkup.FromSvg(text).Should().BeTrue();
        fromStream.Load(new MemoryStream(Encoding.UTF8.GetBytes(text))).Should().BeTrue();
        absolute.FromSvg(Image(new Uri(badge).AbsoluteUri)).Should().BeTrue();

        //Assert
        fromMarkup.ExternalDocuments.IsEmpty.Should().BeTrue();
        fromStream.ExternalDocuments.IsEmpty.Should().BeTrue();
        absolute.ExternalDocuments.Texts.Should().Equal(Badge);
        absolute.ExternalDocuments.Links.Should().Equal((0, new Uri(badge).AbsoluteUri, 1));
    }

    [Fact]
    public void Web_addresses_unreadable_pictures_missing_files_element_references_and_data_urls_are_not_read()
    {
        //Arrange - photo.png is not an image; "#shape" names an element of the page (an feImage's)
        using var folder = new Folder();
        folder.Write("photo.png", "not an image");
        string page = folder.Write("page.svg", @"<svg xmlns=""http://www.w3.org/2000/svg"" width=""40"" height=""40"">
  <image width=""9"" height=""9"" href=""https://example.org/remote.svg""/>
  <image width=""9"" height=""9"" href=""photo.png""/>
  <image width=""9"" height=""9"" href=""nowhere.svg""/>
  <image width=""9"" height=""9"" href=""data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg'/%3E""/>
  <filter id=""f""><feImage href=""#shape""/></filter><rect id=""shape"" width=""9"" height=""9"" filter=""url(#f)""/>
</svg>");
        using var svg = new DrawingSvg();

        //Act
        svg.Load(page).Should().BeTrue();

        //Assert
        svg.ExternalDocuments.IsEmpty.Should().BeTrue();
        svg.ExternalDocuments.Pictures.Should().BeEmpty();
    }

    [Fact]
    public void Raster_files_named_by_image_and_feImage_are_decoded_once_and_keyed_by_the_document_that_names_them()
    {
        //Arrange
        using var svg = new DrawingSvg();

        //Act
        svg.Load(Page).Should().BeTrue();

        //Assert - the page's parts/tile.png (an image and an feImage: one href) and the frame's tile.png (the same file,
        //  written relative to the frame, document 2): one decoded picture under two keys
        var pictures = svg.ExternalDocuments.Pictures;
        pictures.Select(p => p.Key).Should().Equal("parts/tile.png", "\u00012\u0001tile.png");
        SvgExternalDocuments.PictureKey(2, "tile.png").Should().Be("\u00012\u0001tile.png");
        SvgExternalDocuments.PictureKey(0, "tile.png").Should().Be("tile.png");
        pictures[0].Picture.Should().BeSameAs(pictures[1].Picture);
        pictures[0].Picture.Width.Should().Be(8);
        pictures[0].Picture.Height.Should().Be(8);
    }

    [Fact]
    public void A_document_that_names_itself_or_a_document_naming_it_back_makes_links_back_and_is_read_once()
    {
        //Arrange
        using var folder = new Folder();
        string page = folder.Write("page.svg", Image("./page.svg"));
        folder.Write("a.svg", Image("b.svg"));
        folder.Write("b.svg", Image("a.svg"));
        string loop = folder.Write("loop.svg", Image("a.svg"));
        using var self = new DrawingSvg();
        using var pair = new DrawingSvg();

        //Act
        self.Load(page).Should().BeTrue();
        pair.Load(loop).Should().BeTrue();

        //Assert - "./page.svg" is the page's own file: a link back to it, nothing read
        self.ExternalDocuments.Texts.Should().BeEmpty();
        self.ExternalDocuments.Links.Should().Equal((0, "./page.svg", 0));
        pair.ExternalDocuments.Texts.Count.Should().Be(2);
        pair.ExternalDocuments.Links.Should().Equal((0, "a.svg", 1), (1, "b.svg", 2), (2, "a.svg", 1));
    }

    [Fact]
    public void A_gzip_compressed_document_is_read_as_its_text()
    {
        //Arrange
        using var folder = new Folder();
        string page = folder.Write("page.svg", Image("art.svgz"));
        using (var file = File.Create(Path.Combine(folder.Path, "art.svgz")))
        using (var gzip = new GZipStream(file, CompressionLevel.Optimal))
        {
            byte[] text = Encoding.UTF8.GetBytes(Badge);
            gzip.Write(text, 0, text.Length);
        }
        using var svg = new DrawingSvg();

        //Act
        svg.Load(page).Should().BeTrue();

        //Assert
        svg.ExternalDocuments.Texts.Should().Equal(Badge);
    }

    [Fact]
    public void The_data_pictures_of_the_separate_documents_are_decoded_with_the_documents_own()
    {
        //Arrange
        using var svg = new DrawingSvg();

        //Act
        svg.Load(Page).Should().BeTrue();

        //Assert - the badge's 4 x 4 checkerboard, the one data: picture of the four documents, then the tile file's keys
        svg.EmbeddedImages.Count.Should().Be(3);
        svg.EmbeddedImages[0].Href.Should().StartWith("data:image/png;base64,");
        svg.EmbeddedImages[0].Picture.Width.Should().Be(4);
        svg.EmbeddedImages.Skip(1).Select(i => i.Href).Should().Equal(svg.ExternalDocuments.Pictures.Select(p => p.Key));
    }

    [Fact]
    public void A_set_crosses_as_the_markup_then_the_documents_then_the_links()
    {
        //Arrange
        using var folder = new Folder();
        folder.Write("b.svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"/>");
        string page = folder.Write("page.svg", Image("b.svg"));
        using var svg = new DrawingSvg();
        svg.Load(page).Should().BeTrue();

        //Act
        byte[] set = svg.ExternalDocuments.EncodeSet("<m/>");

        //Assert - u32 length + markup; u32 document count, each u32 length + text; u32 link count, each from, href, to
        int at = 0;
        uint U32() { uint v = BinaryPrimitives.ReadUInt32LittleEndian(set.AsSpan(at)); at += 4; return v; }
        string Text() { int n = (int)U32(); string s = Encoding.UTF8.GetString(set, at, n); at += n; return s; }
        Text().Should().Be("<m/>");
        U32().Should().Be(1u);
        Text().Should().Be("<svg xmlns=\"http://www.w3.org/2000/svg\"/>");
        U32().Should().Be(1u);
        U32().Should().Be(0u);
        Text().Should().Be("b.svg");
        U32().Should().Be(1u);
        at.Should().Be(set.Length);
        set.Skip(8).Should().Equal(svg.ExternalDocuments.EncodeDocuments());
    }
}
