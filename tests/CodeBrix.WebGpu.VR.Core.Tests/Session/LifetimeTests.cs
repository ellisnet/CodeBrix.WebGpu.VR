using System;
using System.Numerics;
using System.Runtime.CompilerServices;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Session;

public class LifetimeTests
{
    [Fact]
    public void Dispose_is_idempotent_and_the_state_is_closed()
    {
        //Arrange
        VrSession vr = Headless.Open();

        //Act
        vr.Dispose();
        vr.Dispose();
        vr.Close();

        //Assert
        vr.State.Should().Be(VrSessionState.Closed);
    }

    [Fact]
    public void Close_keeps_the_events_still_queued_in_ClosingEvents()
    {
        //Arrange
        VrSession vr = Headless.Open();
        vr.Step(new ScriptedFrame());
        vr.Step(new ScriptedFrame { Volume = 1 });
        vr.Step(new ScriptedFrame());
        int before = vr.ClosingEvents.Count;

        //Act
        vr.Close();
        vr.Close();

        //Assert
        before.Should().Be(0);
        vr.State.Should().Be(VrSessionState.Closed);
        vr.ClosingEvents.Should().Contain(e => e.Kind == VrEventKind.VolumeUp, "events queued before the close are read after the session ended and before it was freed");
    }

    [Fact]
    public void Use_after_close_throws_ObjectDisposedException()
    {
        //Arrange
        VrSession vr = Headless.Open();
        vr.Dispose();
        Action step = () => vr.Step(new ScriptedFrame());
        Action info = () => _ = vr.Info;
        Action panel = () => vr.Panels.Create(PanelPlacement.Head(1f, 0f, Vector2.One));

        //Assert
        step.Should().Throw<ObjectDisposedException>();
        info.Should().Throw<ObjectDisposedException>();
        panel.Should().Throw<ObjectDisposedException>();
    }

    [Fact]
    public void A_panel_disposed_after_its_session_does_nothing()
    {
        //Arrange
        VrSession vr = Headless.Open();
        Panel panel = vr.Panels.Create(PanelPlacement.Head(1f, 0f, Vector2.One));

        //Act
        vr.Dispose();
        Action act = () => panel.Dispose();

        //Assert
        act.Should().NotThrow();
    }

    [Fact]
    public void A_session_disposed_after_its_panel_closes_cleanly()
    {
        //Arrange
        VrSession vr = Headless.Open();
        Panel panel = vr.Panels.Create(PanelPlacement.Head(1f, 0f, Vector2.One));

        //Act
        panel.Dispose();
        panel.Dispose();
        vr.Step(new ScriptedFrame());
        Action act = () => vr.Dispose();

        //Assert
        act.Should().NotThrow();
        vr.State.Should().Be(VrSessionState.Closed);
    }

    [Fact]
    public void A_panel_used_after_its_destroy_is_an_invalid_handle()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        Panel panel = vr.Panels.Create(PanelPlacement.Head(1f, 0f, Vector2.One));
        panel.Dispose();
        Action act = () => panel.Visible = false;

        //Assert
        act.Should().Throw<VrException>().Where(e => e.Status == VrStatus.InvalidHandle && e.Message.Contains("not a live Panel"));
    }

    [Fact]
    public void Forced_garbage_collections_do_not_disturb_a_running_session()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        using Panel panel = vr.Panels.Create(PanelPlacement.Head(1.5f, 0f, Vector2.One));
        panel.SetPixels(new byte[4 * 4 * 4], 4, 4);
        var script = new ScriptedFrame { Left = ScriptedHand.ReadyAt(Pose.Identity) };
        FrameInput last = null;

        //Act
        for (int i = 0; i < 60; i++)
        {
            last = vr.Step(script);
            if (i % 10 == 0)
            {
                GC.Collect();
                GC.WaitForPendingFinalizers();
                GC.Collect();
            }
        }

        //Assert
        last.Frame.Should().Be(60UL);
        panel.IsReady.Should().BeTrue();
        vr.State.Should().Be(VrSessionState.Running);
    }

    [Fact]
    public void An_abandoned_session_is_released_by_its_finalizer()
    {
        //Arrange
        WeakReference abandoned = OpenAndAbandon();

        //Act
        for (int i = 0; i < 3 && abandoned.IsAlive; i++)
        {
            GC.Collect();
            GC.WaitForPendingFinalizers();
        }

        using VrSession next = Headless.Open();
        FrameInput frame = next.Step(new ScriptedFrame());

        //Assert
        abandoned.IsAlive.Should().BeFalse();
        frame.Frame.Should().Be(1UL);
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    private static WeakReference OpenAndAbandon()
    {
        VrSession vr = Headless.Open();
        vr.Step(new ScriptedFrame());
        vr.Panels.Create(PanelPlacement.Head(1f, 0f, Vector2.One));
        return new WeakReference(vr);
    }
}
