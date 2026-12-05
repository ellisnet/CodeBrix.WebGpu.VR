using System;
using System.IO;
using CodeBrix.WebGpu.VR;
using ForestGame.App;
using ForestGame.Rules.Settings;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Tests;

/// <summary>The game's command line and the shared viewer settings.</summary>
public class CommandLineTests
{
    [Fact]
    public void Parse_reads_the_rust_games_options()
    {
        //Act
        CommandLine o = CommandLine.Parse(new[] { "--ipd", "63.5", "--seed", "7", "--start-score", "90", "--temple", "T07", "--seconds", "30", "--record", "forest-walk", "--quality", "fern_share=0.5", "--seated" }, new GameSettings(), null);

        //Assert
        o.Seed.Should().Be(7ul);
        o.StartScore.Should().Be(90u);
        o.Temple.Should().Be(Temple.T07);
        o.Session.ControllerUse.Should().Be(ControllerUse.Tracked, "the game aligns its controllers, with the ghosts shown");
        o.Session.Settings.EyeSeparation.Millimetres.Should().Be(63.5f);
        o.Session.Record.Should().Be("forest-walk");
        o.Seconds.Should().Be(30);
        o.Quality.FernShare.Should().Be(0.5f);
        o.Settings.Seated.Should().BeTrue();
        o.Session.CalibratedEyeHeight.Should().Be(o.Settings.SeatedEyeHeight);
    }

    [Fact]
    public void Parse_reads_the_diagnostics()
    {
        //Act
        CommandLine o = CommandLine.Parse(new[] { "--diagnostic-win-at", "12.5", "--diagnostic-no-loading-display" }, new GameSettings(), null);
        CommandLine plain = CommandLine.Parse(Array.Empty<string>(), new GameSettings(), null);

        //Assert
        o.DiagnosticWinAt.Should().Be(12.5);
        o.NoLoadingDisplay.Should().BeTrue();
        plain.DiagnosticWinAt.Should().BeNull();
        plain.NoLoadingDisplay.Should().BeFalse();
    }

    [Fact]
    public void Parse_takes_the_settings_files_defaults()
    {
        //Arrange
        var settings = new GameSettings { HoldToStraighten = false, StraightenOnReturn = true };

        //Act
        CommandLine o = CommandLine.Parse(Array.Empty<string>(), settings, null);

        //Assert
        o.Session.ControllerUse.Should().Be(ControllerUse.Tracked);
        o.Session.Settings.HoldToStraighten.Should().BeFalse();
        o.Session.Settings.StraightenOnReturn.Should().BeTrue();
        o.Session.Settings.RenderScale.IsDynamic.Should().BeTrue("render_scale auto");
        o.Session.MaxAnisotropy.Should().Be(2);
        o.Audio.Should().BeTrue();
        o.AudioDevice.Should().Be("headset");
    }

    [Fact]
    public void Parse_refuses_what_is_out_of_range()
    {
        foreach (string[] args in new[] { new[] { "--start-score", "100" }, new[] { "--ipd", "45" }, new[] { "--temple", "T09" }, new[] { "--record", ".x" }, new[] { "--wat" }, new[] { "--seed" } })
        {
            bool refused = false;
            try
            {
                CommandLine.Parse(args, new GameSettings(), null);
            }
            catch (ArgumentException)
            {
                refused = true;
            }
            refused.Should().BeTrue(string.Join(" ", args));
        }
    }

    [Fact]
    public void ViewerSettings_Load_reads_the_shared_settings_file()
    {
        //Arrange
        string folder = Path.Combine(Path.GetTempPath(), "forest-game-tests-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(folder);
        string path = Path.Combine(folder, "settings.json");
        File.WriteAllText(path, "{\"eye_separation\": 64, \"render_scale\": 1.2, \"reproject\": false, \"colour\": 3}");

        try
        {
            //Act
            ViewerSettings s = ViewerSettings.Load(path, out var warnings);
            var options = new SessionOptions();
            s.ApplyTo(options);

            //Assert
            options.Settings.EyeSeparation.Millimetres.Should().Be(64f);
            options.Settings.RenderScale.IsDynamic.Should().BeFalse();
            options.Settings.Reproject.Should().BeFalse();
            warnings.Should().HaveCount(1);
        }
        finally
        {
            Directory.Delete(folder, true);
        }
    }
}
