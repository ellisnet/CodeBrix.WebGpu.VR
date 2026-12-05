using System;
using System.Collections.Generic;
using System.IO;
using ForestGame.Rules.Settings;
using SilverAssertions;
using Xunit;

namespace ForestGame.Rules.Tests;

public class GameSettingsTests
{
    private const string P = "/x/forest-game.json";

    private static string ParseError(string text)
    {
        try
        {
            GameSettings.Parse(text, P, out _);
            return null;
        }
        catch (FormatException e)
        {
            return e.Message;
        }
    }

    [Fact]
    public void settings_parse_with_defaults_ranges_and_warnings()
    {
        //Act
        GameSettings s = GameSettings.Parse("{}", P, out List<string> w);
        GameSettings seated = GameSettings.Parse("""{"seated": true, "movement_speed": 2.5, "vignette": true, "colour": 1}""", P, out List<string> w2);
        GameSettings hud = GameSettings.Parse("""{"hud": false, "hud_size": 1.5, "hud_right_degrees": -25, "hud_up_degrees": 18, "hud_distance": 2.5}""", P, out List<string> w3);

        //Assert
        s.Should().Be(new GameSettings());
        w.Should().BeEmpty();
        (s.EyeHeight, s.Lean).Should().Be((1.65f, 0.3f));
        (seated.Seated && seated.Vignette && seated.MovementSpeed == 2.5f).Should().BeTrue();
        (seated.EyeHeight, seated.Lean).Should().Be((1.2f, 0.15f));
        w2.Should().HaveCount(1);
        ParseError("""{"snap_angle": 200}""").Should().Contain("snap_angle");
        ParseError("""{"seated": "yes"}""").Should().NotBeNull();
        GameSettings.Parse("""{"render_scale": 1.1}""", P, out _).RenderScale.Should().Be(RenderScale.FixedAt(1.1f));
        GameSettings.Parse("""{"render_scale_min": 0.8, "gpu_target_ms": 5.0}""", P, out _).RenderScale
            .Should().Be(RenderScale.DynamicWithin(DynamicScale.Default with { Min = 0.8f, TargetMs = 5f }));
        ParseError("""{"render_scale": "big"}""").Should().NotBeNull();
        ParseError("""{"render_scale_min": 1.3, "render_scale_max": 1.0}""").Should().NotBeNull();
        w3.Should().BeEmpty();
        hud.Hud.Should().Be(new HudSettings(false, 1.5f, -25f, 18f, 2.5f));
        ParseError("""{"hud_size": 10}""").Should().Contain("hud_size");
        ParseError("""{"hud": 1}""").Should().NotBeNull();
    }

    [Fact]
    public void the_flying_settings_have_defaults_ranges_and_reach_the_rules()
    {
        //Act
        GameSettings defaults = GameSettings.Parse("{}", P, out _);
        GameSettings s = GameSettings.Parse("""{"rise_speed": 3, "descend_speed": 1.5, "drop_speed": 20, "ceiling": 60, "ground_tolerance": 0.1, "seated": true}""", P, out List<string> w);
        Sim.GameRules rules = s.Rules();

        //Assert
        (defaults.RiseSpeed, defaults.DescendSpeed, defaults.DropSpeed, defaults.Ceiling, defaults.GroundTolerance).Should().Be((2f, 2f, 15f, 40f, 0.2f));
        w.Should().BeEmpty();
        (rules.RiseSpeed, rules.DescendSpeed, rules.DropSpeed, rules.Ceiling, rules.GroundTolerance).Should().Be((3f, 1.5f, 20f, 60f, 0.1f));
        (rules.Lean, rules.HandoverReach).Should().Be((0.15f, 2.2f), "the seated lean and the hand-over reach as before");
        defaults.Rules().Should().Be(Sim.GameRules.Create(false));
        ParseError("""{"ceiling": 500}""").Should().Contain("ceiling");
        ParseError("""{"drop_speed": 1}""").Should().Contain("drop_speed");
        ParseError("""{"ground_tolerance": -0.1}""").Should().Contain("ground_tolerance");
        defaults.DescribeFlight().Should().Contain("left grip button rises at 2.0 m/s up to 40 m");
    }

    [Fact]
    public void the_volume_is_saved_keeping_the_other_keys()
    {
        //Arrange
        string dir = Path.Combine(Path.GetTempPath(), $"forest-game-volume-{Environment.ProcessId}-{Guid.NewGuid():N}");
        string path = Path.Combine(dir, "hmd", GameSettings.FileName);

        try
        {
            //Act & Assert
            GameSettings.SaveVolume(path, 7);
            GameSettings.Load(path, out _).Volume.Should().Be((byte)7);
            File.WriteAllText(path, """{"seated": true, "volume": 2}""");
            GameSettings.SaveVolume(path, 3);
            GameSettings s = GameSettings.Load(path, out List<string> w);
            (s.Seated && s.Volume == 3 && w.Count == 0).Should().BeTrue();
            Directory.GetFileSystemEntries(Path.GetDirectoryName(path)).Should().HaveCount(1, "no temporary file left");
            (GameSettings.VolumeGain(0), GameSettings.VolumeGain(5), GameSettings.VolumeGain(10)).Should().Be((0f, 1f, 2f));
        }
        finally
        {
            Directory.Delete(dir, true);
        }
    }

    [Fact]
    public void a_missing_file_means_the_defaults()
    {
        //Arrange
        string dir = Path.Combine(Path.GetTempPath(), $"forest-game-settings-{Environment.ProcessId}-{Guid.NewGuid():N}");

        try
        {
            //Act & Assert
            GameSettings.Load(Path.Combine(dir, GameSettings.FileName), out _).Should().Be(new GameSettings());
            Directory.CreateDirectory(dir);
            File.WriteAllText(Path.Combine(dir, GameSettings.FileName), """{"lean_threshold": 0.2}""");
            GameSettings.Load(Path.Combine(dir, GameSettings.FileName), out _).Lean.Should().Be(0.2f);
        }
        finally
        {
            if (Directory.Exists(dir))
            {
                Directory.Delete(dir, true);
            }
        }
    }
}
