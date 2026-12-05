using System;
using System.IO;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics.Text;
using ForestGame.Present;
using ForestGame.Rules.Settings;
using ForestGame.Rules.Sim;
using SilverAssertions;
using Xunit;

namespace ForestGame.Tests;

/// <summary>The heads-up display (the Rust game's hud.rs tests, on the library's panels with the Doto font).</summary>
public class HudTests
{
    private static Hud Make(VrSession vr, HudSettings settings) => new Hud(vr, settings, new HudText(Font.FromFile(Path.Combine(TestGame.Assets, GameAssets.FontFile))));

    private static Game NewGame() => new Game(new GameOptions(1, 0, null, GameRules.Create(false)));

    /// <summary>The direction (degrees right, degrees up) of a head-locked panel's centre from the eyes, and its angular width and height (degrees); null when it is not shown.</summary>
    private static (float Right, float Up, float Width, float Height)? Angles(HudPanel panel)
    {
        if (panel == null || !panel.Shown)
        {
            return null;
        }
        Vector3 p = panel.Placement.Pose.Position;
        float d = p.Length();
        float deg = 180f / MathF.PI;
        return (MathF.Atan2(p.X, -p.Z) * deg, MathF.Asin(p.Y / d) * deg, MathF.Atan(panel.Placement.Size.X / d) * deg, MathF.Atan(panel.Placement.Size.Y / d) * deg);
    }

    private static int ShownElements(Hud hud) => new[] { hud.ScorePanel, hud.MessagePanel, hud.ControlsPanel, hud.VolumePanel }.Count(p => p != null && p.Shown);

    [Fact]
    public void WrapWords_wraps_temple_names_without_change()
    {
        //Assert
        Hud.WrapWords("Violet Lotus of the Rain", 13).Should().Be("Violet Lotus\nof the Rain");
        Hud.WrapWords("Crown of Living Flame", 13).Should().Be("Crown of\nLiving Flame");
        Hud.WrapWords("Aurora Shell Cathedral", 13).Replace('\n', ' ').Should().Be("Aurora Shell Cathedral");
    }

    [Fact]
    public void PlatePixels_makes_a_rounded_plate()
    {
        //Act
        byte[] plate = Hud.PlatePixels(40, 30, 10, (10, 14, 30, 160));

        //Assert
        plate[3].Should().Be((byte)0, "the corner is rounded off");
        plate[(15 * 40 + 20) * 4 + 3].Should().Be((byte)160, "the middle is plate");
    }

    [Fact]
    public void the_score_is_small_in_the_top_right_and_messages_come_below_it()
    {
        //Arrange
        using VrSession vr = TestGame.OpenLogic();
        Game game = NewGame();
        using Hud hud = Make(vr, HudSettings.Default);

        //Act & Assert
        hud.Update(game, 0f, 1f, false);
        ShownElements(hud).Should().Be(2, "the score and the controls; the message waits");
        (float right, float up, float w, float h) = Angles(hud.ScorePanel).Value;
        (right is > 27f and < 29.5f && up is > 21f and < 23f).Should().BeTrue($"{right} {up}");
        (w < 11f && h < 3f).Should().BeTrue($"small: {w} x {h} degrees");
        Angles(hud.ControlsPanel).Value.Width.Should().BeLessThan(25f, "the controls are not oversized");
        // The controls go at the first step; the message shows below the score.
        hud.Update(game, 0.3f, 2f, false);
        Angles(hud.ControlsPanel).Should().BeNull();
        hud.MessageText.Should().Be("FIND ANIMALS\nBY THEIR SOUND");
        (float mr, float mu, float mw, float mh) = Angles(hud.MessagePanel).Value;
        (MathF.Abs(mr - right) < 1.5f && mu < up - 2f && mu > 5f).Should().BeTrue($"{mr} {mu}");
        (mw < 16f && mh < 5.5f).Should().BeTrue($"{mw} x {mh}");
        // Nothing near the centre of the view.
        foreach ((string name, HudPanel panel) in hud.Panels)
        {
            if (Angles(panel) is (float r, float u, float pw, float ph))
            {
                (MathF.Abs(r) - pw / 2f > 8f || MathF.Abs(u) - ph / 2f > 4f).Should().BeTrue($"{name} near the centre: {r} {u} {pw} {ph}");
            }
        }
        // The volume indicator takes the message's place for two seconds.
        hud.ShowVolume(7, 2f);
        hud.Update(game, 0.3f, 2.5f, false);
        Angles(hud.MessagePanel).Should().BeNull();
        ShownElements(hud).Should().Be(2, "the score and the volume");
        hud.Update(game, 0.3f, 4.5f, false);
        Angles(hud.MessagePanel).Should().NotBeNull();
    }

    [Fact]
    public void the_temple_name_goes_under_the_score_and_you_won_under_it()
    {
        //Arrange
        using VrSession vr = TestGame.OpenLogic();
        Game game = new Game(new GameOptions(8, 95, Temple.T05, GameRules.Create(false)));
        using Hud hud = Make(vr, HudSettings.Default);
        hud.Update(game, 0.3f, 1f, false);
        float scoreHeight = Angles(hud.ScorePanel).Value.Height;
        float scoreUp = Angles(hud.ScorePanel).Value.Up;
        PlayToTemple(game);

        //Act
        hud.Update(game, 0.3f, 5f, false);

        //Assert
        hud.MessageText.Should().Be("YOU WON!");
        (float _, float tu, float tw, float th) = Angles(hud.ScorePanel).Value;
        (th > scoreHeight * 1.8f && tw < 11f && tu < scoreUp).Should().BeTrue($"{tw} x {th} at {tu}");
        hud.Panels.Single(p => p.Name == "temple-name").Panel.Text.Should().Be("Violet Lotus\nof the Rain");
        Angles(hud.MessagePanel).Value.Up.Should().BeLessThan(tu - th / 2f, "the message below the name");
        Hud.Prompt(game, false).Should().Be("YOU WON!\nViolet Lotus\nof the Rain", "without the display, the message carries the name");
    }

    private static FrameIn Standing(Vector3 at, float heading, float headHeight, float triggers)
    {
        var hand = new HandState { Present = true, Position = null, Tracked = false, Trigger = triggers };
        return new FrameIn
        {
            Dt = 1f / 90f,
            Player = new Player { Head = new ForestGame.Rules.Maths.Pose(ForestGame.Rules.Maths.Glam.FromRotationY(heading), new Vector3(at.X, headHeight, at.Z)), HeadTracked = true, EyeHeight = 1.6f, Hands = HandPair.Both(hand) },
        };
    }

    /// <summary>Hands the starter bunny of a game started at 95 points to the Avian and steps through the transport to the temple.</summary>
    private static void PlayToTemple(Game game)
    {
        Vector3 bunny = game.Animals[0].Position + new Vector3(0f, 0f, 0.7f);
        FrameIn lean = Standing(bunny, 0f, 1.2f, 0f);
        lean.Dt = 0f;
        game.Step(lean);
        game.Step(Standing(bunny, 0f, 1.2f, 1f) with { Dt = 0f });
        game.Held.Should().NotBeNull();
        FrameIn hold = Standing(bunny, 0f, 1.6f, 1f);
        for (int i = 0; i < 900 && !game.Avian.Ready; i++)
        {
            game.Step(hold);
        }
        Vector3 to = game.Avian.Position - hold.Player.Head.Position;
        FrameIn release = Standing(bunny, MathF.Atan2(-to.X, -to.Z), 1.6f, 0f);
        for (int i = 0; i < (int)((Game.WinPause + Game.TransportTime + 1f) * 90f) && game.Phase.Kind != PhaseKind.Temple; i++)
        {
            game.Step(release);
        }
        game.Phase.Kind.Should().Be(PhaseKind.Temple);
    }

    [Fact]
    public void the_hud_follows_its_settings()
    {
        //Arrange
        using VrSession vr = TestGame.OpenLogic();
        Game game = NewGame();
        using Hud moved = Make(vr, new HudSettings(true, 2f, -25f, 10f, 3f));
        using Hud standard = Make(vr, HudSettings.Default);
        using Hud off = Make(vr, HudSettings.Default with { Shown = false });

        //Act
        moved.Update(game, 1f, 20f, false);
        standard.Update(game, 1f, 20f, false);
        off.Update(game, 1f, 20f, false);

        //Assert
        (float right, float up, float w, _) = Angles(moved.ScorePanel).Value;
        (right is > -26.5f and < -24f && up is > 9f and < 11f).Should().BeTrue($"{right} {up}");
        float w1 = Angles(standard.ScorePanel).Value.Width;
        MathF.Abs(w / w1 - 2f).Should().BeLessThan(0.1f, $"twice the size: {w} {w1}");
        Angles(off.ScorePanel).Should().BeNull("off: no score");
        (float r, float u, _, _) = Angles(off.MessagePanel).Value;
        (r is > 27f and < 29.5f && u is > 21f and < 23f).Should().BeTrue($"the message in the score's place: {r} {u}");
    }

    /// <summary>The controls summary does not cover the library's activation plate: it waits, and then gets its full time.</summary>
    [Fact]
    public void the_controls_wait_for_the_activation_prompt()
    {
        //Arrange
        using VrSession vr = TestGame.OpenLogic();
        Game game = NewGame();
        using Hud hud = Make(vr, HudSettings.Default);
        bool ControlsShown(float t, bool prompt)
        {
            hud.Update(game, 0f, t, prompt);
            return Angles(hud.ControlsPanel) != null;
        }

        //Assert
        ControlsShown(1f, true).Should().BeFalse();
        ControlsShown(14f, true).Should().BeFalse();
        ControlsShown(14.1f, false).Should().BeTrue();
        ControlsShown(23f, false).Should().BeTrue();
        ControlsShown(24.5f, false).Should().BeFalse();
    }

    [Fact]
    public void Update_draws_pictures_only_when_their_content_changes()
    {
        //Arrange
        using VrSession vr = TestGame.OpenLogic();
        Game game = NewGame();
        using Hud hud = Make(vr, HudSettings.Default);
        hud.Update(game, 0f, 0f, false);
        int drawn = hud.Pictures;

        //Act
        hud.Update(game, 0f, 0.01f, false);

        //Assert
        drawn.Should().BeGreaterThanOrEqualTo(3, "score, message, controls");
        hud.Pictures.Should().Be(drawn, "nothing changed: nothing drawn again");
    }

    [Fact]
    public void Prompt_says_what_to_do_now()
    {
        //Arrange
        Game game = NewGame();

        //Assert
        Hud.Prompt(game, true).Should().Be("FIND ANIMALS\nBY THEIR SOUND");
        FrameIn still = Standing(new Vector3(0f, 0f, 0f), 0f, 1.6f, 0f);
        for (int i = 0; i < 30 * 90; i++)
        {
            game.Step(still);
        }
        Hud.Prompt(game, true).Should().BeEmpty("after the first seconds, nothing to say");
    }

    [Fact]
    public void Prompt_says_to_land_over_an_animal_in_the_air()
    {
        //Arrange
        Game game = NewGame();
        Vector3 bunny = game.Animals[0].Position + new Vector3(0f, 0f, 0.7f);
        FrameIn hovering = Standing(bunny, 0f, 0.6f + 1.2f, 1f);
        hovering.Player.Altitude = 0.6f;
        hovering.Dt = 0f;

        //Act
        game.Step(hovering);

        //Assert
        Hud.Prompt(game, true).Should().Be("LAND TO\nPICK UP");
        game.Held.Should().BeNull();
    }
}
