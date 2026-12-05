using System;
using System.Linq;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Menus;

public class MenuTests
{
    private static ScriptedFrame ReadyHands()
        => new ScriptedFrame { Left = Headless.ReadyPointingDown(Hand.Left), Right = Headless.ReadyPointingDown(Hand.Right) };

    [Fact]
    public void Hold_stick_and_trigger_choose_the_application_entry()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        vr.Menu.SetEntries(MenuEntry.Resume, new MenuEntry(7, "RESTART"), MenuEntry.Recentre, new MenuEntry(8, "QUIT"));
        vr.Menu.Title = "GAME MENU";
        ScriptedFrame script = ReadyHands();

        //Act
        Headless.HoldMenu(vr, script, Hand.Right);
        FrameInput opened = vr.LatestFrame;
        script.Left.Thumbstick = new System.Numerics.Vector2(0f, -1f);
        FrameInput moved = Headless.Run(vr, script, 0.1);
        script.Left.Thumbstick = System.Numerics.Vector2.Zero;
        script.Right.Trigger = 1f;
        FrameInput chosen = Headless.Run(vr, script, 0.1);
        script.Right.Trigger = 0f;

        //Assert
        opened.MenuOpen.Should().BeTrue();
        opened.MenuHighlighted.Should().Be(MenuEntry.ResumeId);
        moved.MenuHighlighted.Should().Be(7);
        chosen.MenuOpen.Should().BeFalse();
        chosen.MenuHighlighted.Should().BeNull();
        var menu = vr.DrainEvents().Where(e => e.Kind >= VrEventKind.MenuOpened && e.Kind <= VrEventKind.MenuChosen).ToArray();
        menu.Select(e => e.Kind).Should().Equal(VrEventKind.MenuOpened, VrEventKind.MenuMoved, VrEventKind.MenuChosen, VrEventKind.MenuClosed);
        menu[1].Int0.Should().Be(7);
        menu[2].Int0.Should().Be(7);
    }

    [Fact]
    public void A_tap_closes_the_open_menu_without_aligning()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        ScriptedFrame script = ReadyHands();
        Headless.HoldMenu(vr, script, Hand.Left);

        //Act
        Headless.TapMenu(vr, script, Hand.Left);

        //Assert
        vr.LatestFrame.MenuOpen.Should().BeFalse();
        var kinds = Headless.Kinds(vr.DrainEvents());
        kinds.Should().Contain(VrEventKind.MenuClosed);
        kinds.Should().NotContain(VrEventKind.Aligned);
        kinds.Should().NotContain(VrEventKind.MenuChosen);
    }

    [Fact]
    public void Close_closes_it_and_Enabled_false_keeps_it_shut()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        ScriptedFrame script = ReadyHands();
        Headless.HoldMenu(vr, script, Hand.Left);

        //Act
        vr.Menu.Close();
        // (Applied in the next frame's update; the menu closes in the frame after it.)
        FrameInput closed = Headless.Run(vr, script, 0.05);
        vr.Menu.Enabled = false;
        Headless.HoldMenu(vr, script, Hand.Left);

        //Assert
        closed.MenuOpen.Should().BeFalse();
        vr.LatestFrame.MenuOpen.Should().BeFalse();
        vr.Menu.Enabled.Should().BeFalse();
    }

    [Fact]
    public void Menu_defaults_are_the_three_built_ins()
    {
        //Arrange
        using VrSession vr = Headless.Open();

        //Assert
        vr.Menu.Entries.Select(e => e.Id).Should().Equal(-1, -2, -3);
        vr.Menu.Title.Should().Be("MENU");
        vr.Menu.Hint.Should().Be(SessionMenu.DefaultHint);
    }

    [Fact]
    public void MenuEntry_refuses_a_negative_application_id()
    {
        //Arrange
        Action act = () => _ = new MenuEntry(-4, "X");

        //Assert
        act.Should().Throw<ArgumentOutOfRangeException>();
    }

    [Fact]
    public void Recentre_in_the_menu_recentres()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        ScriptedFrame script = ReadyHands();
        Headless.HoldMenu(vr, script, Hand.Right);

        //Act
        for (int i = 0; i < 2; i++)
        {
            script.Left.Thumbstick = new System.Numerics.Vector2(0f, -1f);
            Headless.Run(vr, script, 0.1);
            script.Left.Thumbstick = System.Numerics.Vector2.Zero;
            Headless.Run(vr, script, 0.1);
        }

        script.Right.Trigger = 1f;
        Headless.Run(vr, script, 0.2);

        //Assert
        var events = vr.DrainEvents();
        events.Should().Contain(e => e.Kind == VrEventKind.MenuChosen && e.Int0 == MenuEntry.RecentreId);
        events.Should().Contain(e => e.Kind == VrEventKind.Recentred);
    }
}
