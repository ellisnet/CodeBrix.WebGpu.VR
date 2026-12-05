using System;
using System.Linq;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Session;

/// <summary>
/// The loading display on headless sessions without a GPU: its published phases, that the activation flow and the menu
/// are withheld while it is up, its events, the split of missed refreshes, and its options.
/// </summary>
public class SessionLoadingTests
{
    private static VrSession OpenLoading(LoadingOptions loading)
        => VrSession.OpenHeadless(new HeadlessOptions { Base = new SessionOptions { Loading = loading } });

    [Fact]
    public void A_session_opened_with_the_loading_display_shows_it_from_its_first_frame()
    {
        //Arrange
        using VrSession vr = OpenLoading(new LoadingOptions { Text = "LOADING THE FOREST" });

        //Act
        FrameInput first = vr.Step(new ScriptedFrame());
        LoadingState state = vr.Loading.State;

        //Assert
        first.Frame.Should().Be(1UL);
        first.LoadingDisplayUp.Should().BeTrue();
        state.Phase.Should().Be(LoadingPhase.Loading);
        state.Cover.Should().Be(1f);
        state.EndRequested.Should().Be(LoadingEnd.None);
        vr.Statistics.LoadingPhase.Should().Be(LoadingPhase.Loading);
    }

    [Fact]
    public void While_loading_a_parked_controllers_tap_aligns_nothing_and_a_hold_opens_no_menu()
    {
        //Arrange
        using VrSession vr = OpenLoading(new LoadingOptions());
        var script = new ScriptedFrame { Right = Headless.Parked(Hand.Right), Left = Headless.ReadyPointingDown(Hand.Left) };
        Headless.Run(vr, script, 0.2);

        //Act
        Headless.TapMenu(vr, script, Hand.Right);
        Headless.HoldMenu(vr, script, Hand.Left);
        FrameInput after = vr.Step(script);

        //Assert
        var kinds = Headless.Kinds(vr.DrainEvents());
        kinds.Should().NotContain(VrEventKind.Aligned);
        kinds.Should().NotContain(VrEventKind.MenuOpened);
        after.MenuOpen.Should().BeFalse();
        after.LoadingDisplayUp.Should().BeTrue();
    }

    [Fact]
    public void An_end_when_ready_raises_Ready_then_Ended_and_gives_the_activation_flow_back()
    {
        //Arrange
        using VrSession vr = OpenLoading(new LoadingOptions { FadeOut = TimeSpan.FromSeconds(0.2) });
        var script = new ScriptedFrame { Right = Headless.Parked(Hand.Right) };
        Headless.Run(vr, script, 0.2);
        var raised = new System.Collections.Generic.List<string>();
        vr.Loading.Ready += (_, _) => raised.Add("ready");
        vr.Loading.Ended += (_, _) => raised.Add("ended");

        //Act
        vr.Loading.EndWhenReady();
        Headless.Run(vr, script, 0.5);
        var events = vr.DispatchEvents();
        LoadingState state = vr.Loading.State;
        Headless.TapMenu(vr, script, Hand.Right);

        //Assert
        events.Where(e => e.Kind is VrEventKind.LoadingReady or VrEventKind.LoadingEnded).Select(e => e.Kind).Should().Equal(VrEventKind.LoadingReady, VrEventKind.LoadingEnded);
        raised.Should().Equal("ready", "ended");
        state.Phase.Should().Be(LoadingPhase.Idle);
        state.Completed.Should().Be(1);
        state.IsActive.Should().BeFalse();
        vr.Loading.IsActive.Should().BeFalse();
        vr.DrainEvents().Should().Contain(e => e.Kind == VrEventKind.Aligned);
    }

    [Fact]
    public void A_begin_while_running_fades_in_and_an_end_now_takes_it_away()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        Headless.Run(vr, new ScriptedFrame(), 0.1);

        //Act
        vr.Loading.Begin(new LoadingOptions { FadeIn = TimeSpan.FromSeconds(0.2), FadeOut = TimeSpan.Zero });
        vr.Step(new ScriptedFrame());
        LoadingState fading = vr.Loading.State;
        Headless.Run(vr, new ScriptedFrame(), 0.3);
        LoadingState covered = vr.Loading.State;
        vr.Loading.End();
        Headless.Run(vr, new ScriptedFrame(), 0.1);
        LoadingState gone = vr.Loading.State;

        //Assert
        fading.Phase.Should().Be(LoadingPhase.FadingIn);
        fading.Cover.Should().BeInRange(0.01f, 0.2f);
        covered.Phase.Should().Be(LoadingPhase.Loading);
        gone.Phase.Should().Be(LoadingPhase.Idle);
        gone.Completed.Should().Be(1);
        vr.Statistics.MissedFramesLoading.Should().Be(0UL, "headless sessions miss no refresh");
    }

    [Fact]
    public void Loading_options_out_of_range_are_refused()
    {
        //Arrange
        using VrSession vr = Headless.Open();

        //Act
        Action negative = () => vr.Loading.Begin(new LoadingOptions { FadeIn = TimeSpan.FromSeconds(-1) });
        Action tooLong = () => vr.Loading.Begin(new LoadingOptions { Text = new string('x', 201) });

        //Assert
        negative.Should().Throw<ArgumentOutOfRangeException>();
        tooLong.Should().Throw<VrException>().Which.Status.Should().Be(VrStatus.InvalidArgument);
    }
}
