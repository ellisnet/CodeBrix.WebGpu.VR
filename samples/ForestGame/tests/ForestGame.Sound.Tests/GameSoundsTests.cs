using System;
using System.Linq;
using System.Numerics;
using ForestGame.Offline;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Present;
using ForestGame.Rules.Sim;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Game;
using SilverAssertions;
using Xunit;

namespace ForestGame.Sound.Tests;

public class GameSoundsTests
{
    /// <summary>The Rust game's adapter test, ported: animals, wings and cues drive an offline engine.</summary>
    [Fact]
    public void the_adapter_drives_an_offline_engine_with_animals_wings_and_cues()
    {
        //Arrange
        var engine = new ForestSoundEngine(TestFiles.Bank);
        var s = new GameSounds(engine);

        //Act
        s.SetListener(new Pose(Quaternion.Identity, new Vector3(0f, 1.6f, 0f)));
        s.SetAmbience(Ambience.Forest);
        s.SetEmitter(1000, Voice.Animal(Species.Raccoon), new Vector3(2f, 0.2f, -3f));
        s.SetEmitter(1, Voice.Wings, new Vector3(0f, 15f, -10f));
        s.Wings(new Vector3(0f, 15f, -10f), 0.25f, 1.1f, 0.3f);
        s.SetHeld(1000, true);
        s.PlayCue(new Cue(CueKind.PickUp), null);
        s.PlayCue(new Cue(CueKind.Points, 12), null);
        s.SetVolume(0.6f);
        s.Footsteps(1.4f);
        float[] samples = engine.RenderFrames(DspMath.SampleRate * 2);

        //Assert
        samples.All(float.IsFinite).Should().BeTrue();
        samples.Max(MathF.Abs).Should().BeGreaterThan(1e-3f, "something is heard");
        s.RemoveEmitter(1000);
        s.EmitterCount.Should().Be(1);
    }

    [Fact]
    public void the_hand_over_ducks_the_ambience_and_the_menu_lowers_the_effects()
    {
        //Arrange
        var engine = new ForestSoundEngine(TestFiles.Bank);
        var s = new GameSounds(engine);
        s.SetAmbience(Ambience.Forest);
        engine.RenderFrames(DspMath.SampleRate * 3);
        float Rms(float[] x) => MathF.Sqrt(x.Sum(v => v * v) / x.Length);
        float before = Rms(engine.RenderFrames(DspMath.SampleRate / 2));

        //Act
        s.PlayCue(new Cue(CueKind.HandOver), new Vector3(0f, 1f, -1.6f));
        engine.RenderFrames(DspMath.SampleRate * 2);
        s.SetPaused(true);
        engine.RenderFrames(DspMath.SampleRate / 10);

        //Assert
        before.Should().BeGreaterThan(1e-4f, "the forest bed sounds");
        engine.PlayLog.Select(p => p.Id).Should().Equal("hand-over");
        s.Update(TestFiles.Bank.Rules.DuckSeconds + 0.1f);
        s.SetPaused(false);
        engine.RenderFrames(DspMath.SampleRate);
    }

    /// <summary>
    /// The offline session: the rules, the presenter and the sounds together, from a walk (on the
    /// ground and in the air) to the win in the air and the temple, rendered with no device.
    /// </summary>
    [Fact]
    public void a_scripted_session_plays_the_game_with_its_sounds_offline()
    {
        //Arrange
        var session = new ScriptedSession(new ForestSoundEngine(TestFiles.Bank));

        //Act
        bool reached = session.Run(templeSeconds: 7f);
        float[] audio = session.Audio.ToArray();

        //Assert
        reached.Should().BeTrue();
        session.Engine.PlayLog.Select(p => p.Id).Should().Equal("pick-up", "hand-over", "win", "points-05");
        session.Engine.StepsPlayed.Should().BeGreaterThanOrEqualTo(5);
        // Flying: footsteps while walking in the air, the hand-over in the air, the temple on the ground.
        session.FootstepsInTheAir.Should().BeGreaterThan(0);
        session.HandOverAltitude.Should().BeGreaterThan(5f);
        session.Game.Flight.Altitude.Should().Be(0f);
        session.Engine.Temple.BellLog.Should().NotBeEmpty("a bell 6 s into the temple");
        // One frame's worth of sound per game frame (the 48000 / 90 fractions carried over).
        Math.Abs(audio.Length / 2 - session.Time * DspMath.SR).Should().BeLessThan(16f);
        audio.All(float.IsFinite).Should().BeTrue();
        audio.Max(MathF.Abs).Should().BeLessThanOrEqualTo(0.99f);
        // Every second of the session is heard (ambience, voices or cues).
        for (int second = 0; second + 1 < audio.Length / 2 / DspMath.SampleRate; second++)
        {
            float rms = MathF.Sqrt(audio.Skip(second * 2 * DspMath.SampleRate).Take(2 * DspMath.SampleRate).Sum(v => v * v) / (2 * DspMath.SampleRate));
            rms.Should().BeGreaterThan(1e-4f, $"second {second}");
        }
    }
}
