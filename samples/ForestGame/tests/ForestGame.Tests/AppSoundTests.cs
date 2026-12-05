using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using ForestGame.App;
using ForestGame.Headless;
using ForestGame.Rules.Sim;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Game;
using ForestGame.Sound.Manifest;
using SilverAssertions;
using Xunit;

namespace ForestGame.Tests;

/// <summary>
/// The application's own sound path, rendered offline (no device): the scripted quick game on a
/// headless VR session with the game's sounds, a frame's worth of sound rendered after each
/// update, the listener following the head the library reports.
/// </summary>
public class AppSoundTests
{
    [Fact]
    public void the_scripted_quick_game_sounds_as_the_offline_session_did()
    {
        //Arrange
        var engine = new ForestSoundEngine(SoundBank.Load(Path.Combine(TestGame.Assets, "sounds")));
        var sounds = new GameSounds(engine);
        using VrSession vr = TestGame.OpenLogic();
        using GameSession game = TestGame.Create(vr, seed: 8, startScore: 95, temple: Temple.T07, sounds: sounds);
        var audio = new List<float>();
        double due = 0.0;
        var listenerOff = new List<float>();
        void Render(FrameInput input)
        {
            due += input.Dt * DspMath.SR;
            int frames = (int)due;
            due -= frames;
            audio.AddRange(engine.RenderFrames(frames));
            // The listener is where the head is (the library's snapshot, world).
            listenerOff.Add(Vector3.Distance(engine.Mixer.ListenerPose.Position, input.Head.Position));
        }

        //Act
        HeadlessReport report = HeadlessRun.Play(game, new ScriptedPlayer(Script.Playthrough, TestGame.Assets), afterUpdate: Render);
        float[] samples = audio.ToArray();

        //Assert
        report.Quit.Should().BeTrue(report.Failure);
        engine.PlayLog.Select(p => p.Id).Take(4).Should().Equal("pick-up", "hand-over", "win", "points-05");
        engine.StepsPlayed.Should().BeGreaterThanOrEqualTo(5, "footsteps from the library's walking");
        engine.Temple.BellLog.Should().NotBeEmpty("a bell 6 s into the temple");
        listenerOff.Max().Should().BeLessThan(1e-4f);
        samples.All(float.IsFinite).Should().BeTrue();
        samples.Max(MathF.Abs).Should().BeLessThanOrEqualTo(0.99f);
        for (int second = 0; second + 1 < samples.Length / 2 / DspMath.SampleRate; second++)
        {
            float rms = MathF.Sqrt(samples.Skip(second * 2 * DspMath.SampleRate).Take(2 * DspMath.SampleRate).Sum(v => v * v) / (2 * DspMath.SampleRate));
            rms.Should().BeGreaterThan(1e-4f, $"second {second}");
        }
    }
}
