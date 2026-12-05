using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Models;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Animation;

/// <summary>
/// The native animation player against source A's bookkeeping (<see cref="ReferencePlayer"/>), driven with the same
/// deltas (one frame of 1/90 s a step), on the fox of the forest game (eight clips).
/// </summary>
public class AnimationTests
{
    private const float Dt = 1f / 90f;

    private static (VrSession Vr, Model Fox, ModelInstance Instance) ReadyFox()
    {
        VrSession vr = GpuSession.Open(64);
        Model fox = vr.Graphics.LoadModel(GameAssets.Path("animals/animal-fox.glb"));
        ModelInstance instance = fox.CreateInstance(Matrix4x4.CreateTranslation(0f, 0f, -3f));
        GpuSession.StepUntil(vr, () => fox.IsReady).Should().BeTrue();
        vr.Step(GpuSession.Ahead());
        return (vr, fox, instance);
    }

    private static void Same(AnimationState native, ReferenceState reference, string what)
    {
        native.Time.Should().BeApproximately(reference.Time, 1e-4f, what + " time");
        native.Weight.Should().BeApproximately(reference.Weight, 1e-4f, what + " weight");
        native.LoopCount.Should().Be(reference.LoopCount, what + " loops");
        native.IsFinished.Should().Be(reference.IsFinished, what + " finished");
    }

    private static void Steps(VrSession vr, ReferencePlayer reference, int n)
    {
        for (int i = 0; i < n; i++)
        {
            vr.Step(GpuSession.Ahead());
            reference.Update(Dt);
        }
    }

    [Fact]
    public void Play_CrossFade_Blend_and_Stop_publish_what_source_As_player_computes()
    {
        //Arrange
        (VrSession vr, Model fox, ModelInstance instance) = ReadyFox();
        using VrSession session = vr;
        ReferencePlayer reference = new ReferencePlayer(fox.Animations);
        int walk = fox.FindAnimation("walk");
        int run = fox.FindAnimation("run");
        int idle = fox.FindAnimation("idle");
        walk.Should().BeGreaterThan(-1);
        run.Should().BeGreaterThan(-1);
        idle.Should().BeGreaterThan(-1);

        //Act + Assert: play with a phase, more than a loop
        AnimationState w = instance.Animation.Play(walk, AnimationLoopMode.Loop, 1.5f, 0.1f);
        ReferenceState rw = reference.Play(walk, AnimationLoopMode.Loop, 1.5f, 0.1f);
        Steps(vr, reference, 60);
        Same(w, rw, "walk");
        w.LoopCount.Should().BeGreaterThan(0);

        //Cross-fade to run over 0.4 s: half way and after
        AnimationState r = instance.Animation.CrossFade(run, 0.4f);
        ReferenceState rr = reference.CrossFade(run, 0.4f);
        Steps(vr, reference, 18);
        Same(w, rw, "walk fading out");
        Same(r, rr, "run fading in");
        w.IsFading.Should().BeTrue();
        Steps(vr, reference, 30);
        Same(r, rr, "run");
        w.IsActive.Should().BeFalse("faded out with stop");
        reference.States.Should().HaveCount(1);
        instance.Animation.StateCount.Should().Be(1);

        //Blend idle on layer 1 at 0.4, speed 0.5
        AnimationState i = instance.Animation.Blend(idle, 0.4f, AnimationLoopMode.PingPong, 0.5f, 0f, 1);
        ReferenceState ri = reference.Blend(idle, 0.4f, AnimationLoopMode.PingPong, 0.5f, 0f, 1);
        Steps(vr, reference, 45);
        Same(i, ri, "idle");
        Same(r, rr, "run beside idle");

        //Player speed and pause
        instance.Animation.Speed = 2f;
        reference.Speed = 2f;
        Steps(vr, reference, 20);
        Same(r, rr, "run at double speed");
        instance.Animation.Paused = true;
        reference.Paused = true;
        Steps(vr, reference, 10);
        Same(i, ri, "idle paused");
        instance.Animation.Paused = false;
        reference.Paused = false;

        //Stop layer 1, then a state's fade, then seek
        instance.Animation.Stop(1);
        reference.Stop(1);
        Steps(vr, reference, 2);
        i.IsActive.Should().BeFalse();
        r.FadeTo(0.25f, 0.2f);
        rr.FadeTo(0.25f, 0.2f);
        Steps(vr, reference, 30);
        Same(r, rr, "run faded to a quarter");
        instance.Animation.Stop();
        reference.Stop();
        Steps(vr, reference, 1);
        instance.Animation.IsPlaying.Should().BeFalse();
    }

    [Fact]
    public void A_once_clip_finishes_and_ClipFinished_arrives_through_the_event_pump()
    {
        //Arrange
        (VrSession vr, Model fox, ModelInstance instance) = ReadyFox();
        using VrSession session = vr;
        ReferencePlayer reference = new ReferencePlayer(fox.Animations);
        int clip = Enumerable.Range(0, fox.Animations.Count).OrderBy(c => fox.Animations[c].Duration).First();
        List<AnimationState> finished = new List<AnimationState>();
        instance.Animation.ClipFinished = s => finished.Add(s);
        session.DispatchEvents();

        //Act
        AnimationState once = instance.Animation.Play(clip, AnimationLoopMode.Once);
        ReferenceState ro = reference.Play(clip, AnimationLoopMode.Once);
        int frames = (int)Math.Ceiling(fox.Animations[clip].Duration / Dt) + 3;
        int finishedAt = -1;
        for (int n = 0; n < frames; n++)
        {
            vr.Step(GpuSession.Ahead());
            reference.Update(Dt);
            session.DispatchEvents();
            if (finished.Count > 0 && finishedAt < 0)
            {
                finishedAt = n;
            }
        }

        //Assert
        finished.Should().HaveCount(1);
        finished[0].Should().BeSameAs(once);
        reference.Finished.Should().HaveCount(1);
        Same(once, ro, "once");
        once.IsFinished.Should().BeTrue();
        once.Time.Should().BeApproximately(fox.Animations[clip].Duration, 1e-4f);
        finishedAt.Should().BeGreaterThan(-1);
    }
}
