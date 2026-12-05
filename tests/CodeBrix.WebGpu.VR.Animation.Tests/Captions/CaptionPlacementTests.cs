using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Captions;
using CodeBrix.WebGpu.VR.Animation.Layout;
using CodeBrix.WebGpu.VR.Animation.SafeAreas;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using CodeBrix.WebGpu.VR.Animation.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Captions;

/// <summary>
/// The caption placement option (the reference renderer's rule as an option): by default captions
/// sit in the layout's safe area as always; <see cref="CaptionPlacement.Frame"/> sits them against
/// the frame kept the style's margin (in text sizes) from its edges. Also the shaping mode and the
/// missing-character mode a style passes to its cues. Several cases port the reference crate's
/// caption tests (640 x 360 frame, text 4.5% of the short side).
/// </summary>
public class CaptionPlacementTests
{
    private static readonly Size Frame = new Size(640, 360);
    private const float TextSize = 360f * 0.045f;

    private const string Srt =
        "1\n00:00:01,000 --> 00:00:03,000\nThe first caption, long enough that it has to wrap onto a second line here\n\n" +
        "2\n00:00:02,000 --> 00:00:04,000\nOverlapping\n";

    private static CaptionPresenter CreatePresenter(CaptionStyle style)
    {
        var fonts = new FontRegistry();
        fonts.RegisterFont(TestAssets.RobotoPath);
        fonts.RegisterFont(TestAssets.OpenSansPath);
        return new CaptionPresenter(CaptionTrack.ParseSrt(Srt), fonts, new DrawingLayout(Frame, SafeAreaGuides.BroadcastTitleSafe), style);
    }

    [Fact]
    public void The_new_style_values_are_validated()
    {
        //Act
        Action negative = () => CreatePresenter(new CaptionStyle { Margin = -1f });
        Action notANumber = () => CreatePresenter(new CaptionStyle { Margin = Single.NaN });
        Action placement = () => CreatePresenter(new CaptionStyle { Placement = (CaptionPlacement)5 });
        Action shaping = () => CreatePresenter(new CaptionStyle { Shaping = (TextShapingMode)5 });
        Action missing = () => CreatePresenter(new CaptionStyle { MissingCharacters = (MissingCharacterMode)5 });

        //Assert
        negative.Should().Throw<ArgumentOutOfRangeException>();
        notANumber.Should().Throw<ArgumentOutOfRangeException>();
        placement.Should().Throw<ArgumentOutOfRangeException>();
        shaping.Should().Throw<ArgumentOutOfRangeException>();
        missing.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void A_margin_of_zero_puts_the_box_on_the_frames_bottom_edge()
    {
        //Arrange
        CaptionPresenter presenter = CreatePresenter(new CaptionStyle { Placement = CaptionPlacement.Frame, Margin = 0f });

        //Act
        RectangleF box = presenter.GetShapeAt(1.5).GetBounds().Value;

        //Assert
        box.Bottom.Should().BeApproximately(360f, 0.01f);
    }

    [Fact]
    public void A_position_measured_against_the_frame_ignores_the_placement()
    {
        //Arrange
        var position = new LayoutPosition(LayoutAnchor.TopCenter, LayoutReference.Frame);
        CaptionPresenter frame = CreatePresenter(new CaptionStyle { Placement = CaptionPlacement.Frame, Position = position });
        CaptionPresenter safe = CreatePresenter(new CaptionStyle { Position = position });

        //Act
        RectangleF a = frame.GetShapeAt(1.5).GetBounds().Value;
        RectangleF b = safe.GetShapeAt(1.5).GetBounds().Value;

        //Assert
        a.Should().Be(b);
        a.Top.Should().BeApproximately(0f, 0.01f);
    }

    [Fact]
    public void A_style_passes_its_shaping_and_missing_character_modes_to_the_cues()
    {
        //Arrange
        CaptionPresenter presenter = CreatePresenter(new CaptionStyle
        {
            Shaping = TextShapingMode.WholeParagraph,
            MissingCharacters = MissingCharacterMode.ShowTofu,
        });

        //Act
        TextLayoutOptions options = presenter.GetCueLayout(0).Options;

        //Assert
        options.Shaping.Should().Be(TextShapingMode.WholeParagraph);
        options.MissingCharacters.Should().Be(MissingCharacterMode.ShowTofu);
    }

    [Fact]
    public void Captions_are_placed_in_the_safe_area_by_default()
    {
        //Arrange
        var style = new CaptionStyle();
        CaptionPresenter byDefault = CreatePresenter(null);
        CaptionPresenter explicitSafeArea = CreatePresenter(new CaptionStyle { Placement = CaptionPlacement.SafeArea, Margin = 3f });

        //Act
        RectangleF box = byDefault.GetShapeAt(2.5).GetBounds().Value;
        RectangleF same = explicitSafeArea.GetShapeAt(2.5).GetBounds().Value;

        //Assert
        style.Placement.Should().Be(CaptionPlacement.SafeArea);
        style.Margin.Should().Be(1f);
        style.Shaping.Should().Be(TextShapingMode.WholeParagraph);
        style.MissingCharacters.Should().Be(MissingCharacterMode.FontDefault);
        same.Should().Be(box);
        box.Bottom.Should().BeApproximately(byDefault.Layout.SafeArea.Bottom, 0.01f);
    }

    [Fact]
    public void Overlapping_cues_stack_in_the_frame_placement_too()
    {
        //Arrange
        CaptionPresenter presenter = CreatePresenter(new CaptionStyle { Placement = CaptionPlacement.Frame });

        //Act
        var parts = ((DrawingGroup)presenter.GetShapeAt(2.5)).GetChildren();
        RectangleF first = parts[0].GetTransformedBounds().Value;
        RectangleF second = parts[2].GetTransformedBounds().Value;

        //Assert - the earliest on top, the column's bottom on the margin
        parts.Length.Should().Be(4);
        first.Bottom.Should().BeLessThan(second.Top);
        second.Bottom.Should().BeApproximately(360f - TextSize, 0.01f);
    }

    [Fact]
    public void With_the_frame_placement_captions_sit_against_the_frame_kept_the_margin_from_its_edges()
    {
        //Arrange
        CaptionPresenter presenter = CreatePresenter(new CaptionStyle { Placement = CaptionPlacement.Frame });

        //Act
        RectangleF box = presenter.GetShapeAt(1.5).GetBounds().Value;

        //Assert
        box.Bottom.Should().BeApproximately(360f - TextSize, 0.01f);
        ((box.Left + box.Right) / 2f).Should().BeApproximately(320f, 0.01f);
        presenter.GetCueLayout(0).Width.Should().BeApproximately(((640f - (2f * TextSize)) * 0.86f) - (2f * 0.45f * TextSize), 0.001f);
    }
}
