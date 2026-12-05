using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.CompilerServices;
using System.Text.RegularExpressions;
using CodeBrix.WebGpu.VR.Animation.Lottie;
using CodeBrix.WebGpu.VR.Animation.Svg;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.NativeLinked;

/// <summary>
/// The SVG and Lottie warning kinds cross the C interface by NAME, so the native enumerations and the managed ones
/// must correspond one to one: these tests read the native lists (<c>DrawingSvgWarningKind::ALL</c> and
/// <c>DrawingLottieWarningKind::ALL</c> in the 2D crate's sources) and compare them with the managed members, in
/// order - and check that warnings the native engine raises arrive under their own kinds.
/// </summary>
public class WarningKindCorrespondenceTests
{
    [Fact]
    public void Every_native_SVG_warning_kind_has_its_own_managed_kind()
    {
        //Arrange
        List<string> native = NativeKinds(Path.Combine("svg", "drawing_svg_warning.rs"), "DrawingSvgWarningKind");

        //Act
        string[] managed = Enum.GetNames<DrawingSvgWarningKind>();

        //Assert
        native.Should().HaveCount(17);
        managed.Should().Equal(native);
    }

    [Fact]
    public void Every_native_Lottie_warning_kind_has_its_own_managed_kind_with_the_same_number()
    {
        //Arrange
        List<string> native = NativeKinds(Path.Combine("lottie", "drawing_lottie_warning.rs"), "DrawingLottieWarningKind");

        //Act
        string[] managed = Enum.GetNames<DrawingLottieWarningKind>();
        int[] values = Enum.GetValues<DrawingLottieWarningKind>().Select(v => (int)v).ToArray();

        //Assert
        native.Should().HaveCount(25);
        managed.Should().Equal(native);
        values.Should().Equal(Enumerable.Range(0, 25));
    }

    [Fact]
    public void A_native_only_SVG_warning_arrives_under_its_own_kind()
    {
        //Arrange - an external picture (a native-only kind: the application supplies its pixels), and a pattern fill and
        //  a luminance mask, which the native renderer draws (their kinds are no longer raised)
        using var svg = new DrawingSvg();
        svg.FromSvg(
@"<svg xmlns=""http://www.w3.org/2000/svg"" width=""100"" height=""100"">
  <defs>
    <pattern id=""p"" width=""10"" height=""10"" patternUnits=""userSpaceOnUse""><rect width=""5"" height=""5"" fill=""red""/></pattern>
    <mask id=""m""><rect width=""100"" height=""100"" fill=""white""/></mask>
  </defs>
  <rect width=""50"" height=""50"" fill=""url(#p)""/>
  <rect x=""50"" width=""50"" height=""50"" fill=""blue"" mask=""url(#m)""/>
  <image x=""0"" y=""50"" width=""50"" height=""50"" href=""picture.png""/>
</svg>").Should().BeTrue();

        //Act
        DrawingSvgWarningKind[] kinds = svg.Warnings.Select(w => w.Kind).ToArray();

        //Assert
        kinds.Should().Contain(DrawingSvgWarningKind.ImageNeedsPixels);
        kinds.Should().NotContain(DrawingSvgWarningKind.PatternNotDrawn);
        kinds.Should().NotContain(DrawingSvgWarningKind.LuminanceMaskApproximated);
        kinds.Should().NotContain(DrawingSvgWarningKind.FilterAttributeIgnored);
    }

    [Fact]
    public void Two_fonts_of_the_same_face_report_the_replacement()
    {
        //Arrange - the same face twice: the second registration replaces the first (the source library's rule)
        using var svg = new DrawingSvg();
        svg.Fonts.RegisterFont(TestSupport.TestAssets.RobotoPath);
        svg.Fonts.RegisterFont(File.ReadAllBytes(TestSupport.TestAssets.RobotoPath));

        //Act
        svg.FromSvg(@"<svg xmlns=""http://www.w3.org/2000/svg"" width=""100"" height=""40""><text x=""4"" y=""30"" font-size=""20"">Hi</text></svg>").Should().BeTrue();

        //Assert
        svg.Warnings.Select(w => w.Kind).Should().Contain(DrawingSvgWarningKind.FontReplaced);
    }

    // The members of a native kind list (`pub const ALL: [Kind; n] = [ Kind::A, Kind::B, ... ];`), in order
    private static List<string> NativeKinds(string relativeFile, string type, [CallerFilePath] string thisFile = null)
    {
        string path = Path.GetFullPath(Path.Combine(Path.GetDirectoryName(thisFile), "..", "..", "..", "hmd-native-tools", "crates",
            "codebrix-hmd-animation", "src", relativeFile));
        string text = File.ReadAllText(path);
        Match list = Regex.Match(text, @"pub const ALL: \[" + type + @"; \d+\] = \[(?<body>[^\]]*)\];");
        list.Success.Should().BeTrue();
        return Regex.Matches(list.Groups["body"].Value, type + @"::(?<name>[A-Za-z]+)").Select(m => m.Groups["name"].Value).ToList();
    }
}
