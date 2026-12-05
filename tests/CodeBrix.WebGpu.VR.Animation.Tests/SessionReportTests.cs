using System;
using System.Linq;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Tests.TestSupport;
using CodeBrix.WebGpu.VR.Animation.Text;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Animation.Tests;

/// <summary>DrawingSession.TakeReports: what the session reports, each distinct report once in its life.</summary>
public class SessionReportTests
{
    private static DrawingSession CreateSession()
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(200, 100) });
        session.Fonts.RegisterFont(TestAssets.OpenSansPath);
        session.AddLayer("Text", Color.White);
        return session;
    }

    [Fact]
    public void A_new_session_has_no_reports()
    {
        //Arrange
        using DrawingSession session = CreateSession();

        //Assert
        session.TakeReports().Should().BeEmpty();
    }

    [Fact]
    public void AddReport_is_taken_once_and_never_reported_again()
    {
        //Arrange
        using DrawingSession session = CreateSession();

        //Act
        session.AddReport("The sky texture is missing.");
        session.AddReport("The sky texture is missing.");
        var first = session.TakeReports();
        session.AddReport("The sky texture is missing.");
        var second = session.TakeReports();

        //Assert
        first.Count.Should().Be(1);
        first[0].Kind.Should().Be(SessionReportKind.Application);
        first[0].Message.Should().Be("The sky texture is missing.");
        second.Should().BeEmpty();
    }

    [Fact]
    public void AddReport_rejects_an_empty_message()
    {
        //Arrange
        using DrawingSession session = CreateSession();

        //Act
        Action empty = () => session.AddReport("  ");

        //Assert
        empty.Should().Throw<ArgumentException>();
    }

    [Fact]
    public void Reports_compare_by_kind_and_message()
    {
        //Arrange
        var a = new SessionReport(SessionReportKind.Application, "x");
        var b = new SessionReport(SessionReportKind.Application, "x");
        var c = new SessionReport(SessionReportKind.MissingCharacters, "x");

        //Assert
        a.Should().Be(b);
        a.Equals(c).Should().BeFalse();
        a.ToString().Should().Be("Application: x");
        new[] { a, b, c }.Distinct().Count().Should().Be(2);
    }


    [Fact]
    public void Caption_text_with_missing_characters_is_reported_when_its_cue_shows()
    {
        //Arrange
        using DrawingSession session = CreateSession();
        var track = new CodeBrix.WebGpu.VR.Animation.Captions.CaptionTrack(new[]
        {
            new CodeBrix.WebGpu.VR.Animation.Captions.CaptionCue(0.0, 1.0, "Plain words"),
            new CodeBrix.WebGpu.VR.Animation.Captions.CaptionCue(2.0, 3.0, "Konnichiwa \u65E5\u672C"),
        });

        //Act
        session.DrawCaptions(track);
        var beforeTheCue = session.TakeReports();
        session.Time = 2.5;
        var duringTheCue = session.TakeReports();
        session.Time = 0.5;
        session.Time = 2.6;
        var again = session.TakeReports();

        //Assert - one report, made when the cue first showed
        beforeTheCue.Should().BeEmpty();
        duringTheCue.Count.Should().Be(1);
        duringTheCue[0].Kind.Should().Be(SessionReportKind.MissingCharacters);
        duringTheCue[0].Message.Should().Contain("U+65E5");
        again.Should().BeEmpty();
    }

    [Fact]
    public void Laid_out_and_drawn_text_blocks_report_missing_characters()
    {
        //Arrange
        using DrawingSession session = CreateSession();

        //Act
        TextLayoutResult layout = session.LayoutText("Gamarjoba \u10D2\u10D0\u10DB\u10D0\u10E0\u10EF\u10DD\u10D1\u10D0", 20f);
        var afterLayout = session.TakeReports();
        session.DrawTextBlock(layout, 0, 0);
        var afterDraw = session.TakeReports();

        //Assert - the same block is one report, made when it was laid out
        afterLayout.Count.Should().Be(1);
        afterLayout[0].Kind.Should().Be(SessionReportKind.MissingCharacters);
        afterLayout[0].Message.Should().Contain("U+10D2");
        afterDraw.Should().BeEmpty();
    }

    [Fact]
    public void Text_with_missing_characters_is_reported_once_whatever_the_mode()
    {
        //Arrange
        using DrawingSession session = CreateSession();

        //Act
        session.DrawText("Hello \u65E5\u672C", 10, 50, 20);
        session.DrawText("Hello \u65E5\u672C", 10, 50, 20, null, TextAlign.Left, 0f, null, true, MissingCharacterMode.ShowTofu);
        session.DrawText("All here", 10, 80, 20);
        var reports = session.TakeReports();

        //Assert
        reports.Count.Should().Be(1);
        reports[0].Kind.Should().Be(SessionReportKind.MissingCharacters);
        reports[0].Message.Should().Contain("U+65E5");
        reports[0].Message.Should().Contain("U+672C");
        reports[0].Message.Should().Contain("Open Sans");
    }
}
