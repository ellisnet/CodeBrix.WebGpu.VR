using System.Linq;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Activation;

// The activation flow with a scripted controller source. Live, the cameras judge a parked controller's menu tap
// (accepted, or refused with a hint), straighten headings (HOLD TO STRAIGHTEN, STRAIGHTEN ON RETURN) and see the
// ghosts; headless, the script says what the cameras would. Straightened / StraightenedOnReturn come from the
// cameras only, so they cannot be produced headless: what is proven here is that a HOLD of the menu button never
// aligns (it opens the menu), the tap/hold detector the straightening shares.
public class ActivationTests
{
    [Fact]
    public void A_parked_controller_is_aligned_by_an_accepted_menu_tap()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame { Right = Headless.Parked(Hand.Right) };
        Headless.Run(vr, script, 0.2);

        //Act
        Headless.TapMenu(vr, script, Hand.Right);

        //Assert
        var aligned = vr.DrainEvents().Where(e => e.Kind == VrEventKind.Aligned).ToArray();
        aligned.Length.Should().Be(1);
        aligned[0].Hand.Should().Be(Hand.Right);
    }

    [Theory]
    [InlineData("bring it closer")]
    [InlineData("point it as shown")]
    public void A_refused_tap_reports_its_hint_and_aligns_nothing(string hint)
    {
        //Arrange
        using VrSession vr = Headless.Open();
        ScriptedHand left = Headless.Parked(Hand.Left);
        left.RefuseTap = hint;
        var script = new ScriptedFrame { Left = left };
        Headless.Run(vr, script, 0.2);

        //Act
        Headless.TapMenu(vr, script, Hand.Left);

        //Assert
        var events = vr.DrainEvents();
        var refused = events.Where(e => e.Kind == VrEventKind.TapRefused).ToArray();
        refused.Length.Should().Be(1);
        refused[0].Hand.Should().Be(Hand.Left);
        refused[0].Text.Should().Be(hint);
        events.Should().NotContain(e => e.Kind == VrEventKind.Aligned);
        events.Should().Contain(e => e.Kind == VrEventKind.Log && e.Text.Contains("menu tap refused"));
    }

    [Fact]
    public void A_menu_hold_on_a_ready_controller_never_aligns_and_opens_the_menu()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame { Right = Headless.ReadyPointingDown(Hand.Right) };

        //Act
        script.Right.Buttons = ControllerButtons.Menu;
        FrameInput holding = Headless.Run(vr, script, 1.4);
        Headless.Run(vr, script, 0.9);
        script.Right.Buttons = ControllerButtons.None;
        FrameInput released = Headless.Run(vr, script, 0.3);

        //Assert
        holding.Hand(Hand.Right).MenuHoldProgress.Should().BeGreaterThan(0f, "the ring fills");
        released.MenuOpen.Should().BeTrue();
        vr.DrainEvents().Should().NotContain(e => e.Kind == VrEventKind.Aligned);
    }

    [Fact]
    public void A_lost_controller_reconnects_and_is_parked_again()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame { Left = Headless.ReadyPointingDown(Hand.Left) };
        Headless.Run(vr, script, 0.2);

        //Act
        script.Left = new ScriptedHand();
        FrameInput lost = Headless.Run(vr, script, 1.0);
        script.Left = Headless.Parked(Hand.Left);
        FrameInput back = Headless.Run(vr, script, 0.5);

        //Assert
        lost.Hand(Hand.Left).Status.Should().Be(HandStatus.Absent);
        back.Hand(Hand.Left).Status.Should().Be(HandStatus.Parked);
        var connections = vr.DrainEvents()
            .Where(e => e.Kind == VrEventKind.ControllerConnected || e.Kind == VrEventKind.ControllerLost)
            .Select(e => e.Kind)
            .ToArray();
        connections.Should().Equal(VrEventKind.ControllerConnected, VrEventKind.ControllerLost, VrEventKind.ControllerConnected);
    }

    [Fact]
    public void Realign_waits_until_both_controllers_are_aligned_again()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame { Left = Headless.ReadyPointingDown(Hand.Left), Right = Headless.ReadyPointingDown(Hand.Right) };
        Headless.Run(vr, script, 0.2);

        //Act
        vr.Activation.Realign();
        Headless.Run(vr, script, 0.05);
        // Live, the runtime parks the controllers; headless, the script does.
        script.Left = Headless.Parked(Hand.Left);
        script.Right = Headless.Parked(Hand.Right);
        FrameInput parked = Headless.Run(vr, script, 0.5);
        script.Left = Headless.ReadyPointingDown(Hand.Left);
        FrameInput half = Headless.Run(vr, script, 0.5);
        script.Right = Headless.ReadyPointingDown(Hand.Right);
        FrameInput done = Headless.Run(vr, script, 0.2);

        //Assert
        parked.Realigning.Should().BeTrue();
        half.Realigning.Should().BeTrue("the right one is still parked");
        done.Realigning.Should().BeFalse();
        var kinds = Headless.Kinds(vr.DrainEvents());
        kinds.Count(k => k == VrEventKind.RealignStarted).Should().Be(1);
        kinds.Count(k => k == VrEventKind.RealignFinished).Should().Be(1);
    }

    [Fact]
    public void Realign_chosen_in_the_menu_starts_the_same_wait()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame { Left = Headless.ReadyPointingDown(Hand.Left), Right = Headless.ReadyPointingDown(Hand.Right) };
        Headless.HoldMenu(vr, script, Hand.Right);

        //Act
        script.Left.Thumbstick = new System.Numerics.Vector2(0f, -1f);
        Headless.Run(vr, script, 0.1);
        script.Left.Thumbstick = System.Numerics.Vector2.Zero;
        script.Right.Trigger = 1f;
        Headless.Run(vr, script, 0.05);
        script.Left = Headless.Parked(Hand.Left);
        script.Right = Headless.Parked(Hand.Right);
        FrameInput parked = Headless.Run(vr, script, 0.3);
        script.Left = Headless.ReadyPointingDown(Hand.Left);
        script.Right = Headless.ReadyPointingDown(Hand.Right);
        FrameInput done = Headless.Run(vr, script, 0.2);

        //Assert
        parked.Realigning.Should().BeTrue();
        done.Realigning.Should().BeFalse();
        var events = vr.DrainEvents();
        events.Should().Contain(e => e.Kind == VrEventKind.MenuChosen && e.Int0 == MenuEntry.RealignId);
        events.Should().Contain(e => e.Kind == VrEventKind.RealignStarted);
        events.Should().Contain(e => e.Kind == VrEventKind.RealignFinished);
    }

    [Fact]
    public void Activation_settings_are_kept_and_sent()
    {
        //Arrange
        using VrSession vr = Headless.Open();

        //Act
        vr.Activation.ShowPrompts = false;
        vr.Step(new ScriptedFrame());

        //Assert
        vr.Activation.ShowPrompts.Should().BeFalse();
        vr.Activation.ShowControllers.Should().BeTrue();
        vr.Activation.ShowPointerRays.Should().BeTrue();
    }
}
