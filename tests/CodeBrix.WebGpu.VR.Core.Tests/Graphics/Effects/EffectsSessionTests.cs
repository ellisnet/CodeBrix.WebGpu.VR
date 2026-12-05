using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Core.Tests.Graphics.Scene;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Effects;

/// <summary>Glow layers and particle systems drawn and simulated by the native side (headless GPU sessions).</summary>
public class EffectsSessionTests
{
    private static Vector3 Head(VrSession vr) => vr.Step(GpuSession.Ahead()).Head.Position;

    private static void Steps(VrSession vr, int count)
    {
        for (int i = 0; i < count; i++)
        {
            vr.Step(GpuSession.Ahead());
        }
    }

    private static void DarkSky(VrSession vr)
    {
        vr.Scene.Sky = new SkySettings { Mode = SkyMode.None };
        vr.Scene.Fog = new Fog { Color = new Color4(0.02f, 0.02f, 0.03f), Start = 500f, End = 1000f };
        vr.Scene.Ground = null;
    }

    [Fact]
    public void A_glow_layer_draws_its_list_until_the_next_End_replaces_it()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(192);
        Vector3 head = Head(vr);
        DarkSky(vr);
        GlowLayer layer = vr.Graphics.CreateGlowLayer();
        Steps(vr, 1);
        double before = Captures.Mean(vr.CaptureEyes(EyeSelection.Left), 0.45f, 0.45f, 0.55f, 0.55f);

        //Act
        layer.Begin();
        layer.Add(new Glow(head + new Vector3(0f, 0f, -3f), 0.8f, new Vector3(1f, 0.7f, 0.2f), 2f));
        layer.Add(new Glow(head + new Vector3(-1f, 0.6f, -3f), 0.4f, new Vector3(0.2f, 0.6f, 1f), 2f).WithPulse(new GlowPulse(2f, 0.8f, 0f)));
        layer.AddOriented(new Glow(head + new Vector3(1f, -0.6f, -3f), 0.6f, new Vector3(0.3f, 1f, 0.3f), 2f), GlowFacing.Flat(Vector3.UnitZ, 2f));
        layer.End();
        Steps(vr, 2);
        RgbaImage lit = vr.CaptureEyes(EyeSelection.Left);
        Captures.Save(vr, "effects-1-glows.png");
        layer.Visible = false;
        Steps(vr, 1);
        double hidden = Captures.Mean(vr.CaptureEyes(EyeSelection.Left), 0.45f, 0.45f, 0.55f, 0.55f);
        layer.Visible = true;
        layer.Begin();
        layer.End();
        Steps(vr, 1);
        double emptied = Captures.Mean(vr.CaptureEyes(EyeSelection.Left), 0.45f, 0.45f, 0.55f, 0.55f);

        //Assert
        Captures.Mean(lit, 0.45f, 0.45f, 0.55f, 0.55f).Should().BeGreaterThan(before + 40);
        Captures.MeanChannel(lit, 0.45f, 0.45f, 0.55f, 0.55f, 0).Should().BeGreaterThan(Captures.MeanChannel(lit, 0.45f, 0.45f, 0.55f, 0.55f, 2));
        hidden.Should().BeApproximately(before, 1.0);
        emptied.Should().BeApproximately(before, 1.0);
        layer.Pending.Should().BeEmpty();
    }

    [Fact]
    public void A_glow_layer_reports_misuse_and_its_options_are_commands()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(64);
        GlowLayer layer = vr.Graphics.CreateGlowLayer();
        Action endFirst = () => layer.End();
        Action twice = () =>
        {
            layer.Begin();
            layer.Begin();
        };

        //Act
        layer.NearFade = new GlowNearFade();
        layer.Blend = GlowBlend.Transparent;
        layer.Capacity = 4;

        //Assert
        endFirst.Should().Throw<InvalidOperationException>();
        twice.Should().Throw<InvalidOperationException>();
        layer.End();
        layer.Add(new Glow(Vector3.Zero, 1f, Vector3.One, 1f));
        layer.Begin();
        Action reported = () => layer.End();
        reported.Should().Throw<InvalidOperationException>().WithMessage("1 glow(s)*");
        layer.Capacity.Should().Be(16);
        vr.Scene.Add(layer);
        layer.Visible.Should().BeTrue();
        layer.Dispose();
        Action disposed = () => layer.Blend = GlowBlend.Additive;
        disposed.Should().Throw<ObjectDisposedException>();
    }

    [Fact]
    public void A_particle_system_spawns_at_its_rate_bursts_resets_and_publishes_its_state()
    {
        //Arrange
        using VrSession vr = GpuSession.Open(192);
        Vector3 head = Head(vr);
        DarkSky(vr);
        ParticleSystem sparks = vr.Graphics.CreateParticleSystem(new ParticleSystemOptions { Capacity = 4096, Seed = 7 });
        sparks.Emitter.Position = head + new Vector3(0f, -0.5f, -3f);
        sparks.Emitter.Rate = 600f;
        sparks.Emitter.Shape = EmitterShape.Sphere(0.2f);
        sparks.Settings = new ParticleSettings { Acceleration = new Vector3(0f, -1f, 0f), SizeAtBirth = 0.12f, Intensity = 2f };
        int second = sparks.AddEmitter(new ParticleEmitter { Position = head + new Vector3(1f, 0f, -3f), Rate = 0f, Direction = -Vector3.UnitX });
        sparks.Stretch = new ParticleStretch();

        //Act
        Steps(vr, 20);
        uint spawned = sparks.SpawnedCount;
        double time = sparks.SimulatedTime;
        int alive = sparks.AliveAtMost;
        Captures.Save(vr, "effects-2-particles.png");
        sparks.BurstFrom(second, 200);
        Steps(vr, 2);
        uint afterBurst = sparks.SpawnedCount;
        sparks.Lit = true;
        sparks.Emitter.Position += new Vector3(0f, 0.5f, 0f);
        sparks.Commit();
        sparks.Reset();
        Steps(vr, 1);

        //Assert
        sparks.StateFrame.Should().BeGreaterThan(0ul);
        time.Should().BeGreaterThan(0.1);
        spawned.Should().BeGreaterThan(50u, "600 a second for about 0.2 s");
        alive.Should().BeGreaterThan(0);
        afterBurst.Should().BeGreaterThanOrEqualTo(spawned + 200u);
        sparks.SimulatedTime.Should().BeLessThan(time, "the reset started the clock again");
        sparks.EmitterCount.Should().Be(2);
        vr.Scene.Add(sparks);
        sparks.Visible.Should().BeTrue();
    }
}
