using System;
using System.Collections.Generic;
using System.Drawing;
using System.Linq;
using System.Numerics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Session;

/// <summary>
/// <see cref="ControllerUse"/>: no alignment at all, or alignment of the controllers with their ghost controllers
/// shown - never alignment without ghosts. Inputs only: a controller's stick and buttons from the
/// first frame, no pose, no tap, no prompt, nothing drawn, no REALIGN. Tracked: a parked controller's ghost is drawn
/// whatever the activation settings say.
/// </summary>
public class ControllerUseTests
{
    private static readonly Pose ParkedPlace = new Pose(Quaternion.Identity, new Vector3(0.2f, -0.2f, -0.5f));

    private static VrSession Open(ControllerUse use, bool gpu)
    {
        try
        {
            return VrSession.OpenHeadless(new HeadlessOptions { Gpu = gpu, EyeSize = new Size(640, 640), RenderScale = 1f, Base = new SessionOptions { ControllerUse = use } });
        }
        catch (VrException ex) when (ex.Status == VrStatus.Gpu)
        {
            Assert.Skip("No GPU on this machine: " + ex.Message);
            return null;
        }
    }

    [Fact]
    public void Inputs_only_controllers_give_their_inputs_at_once_with_no_alignment()
    {
        //Arrange
        using VrSession vr = Open(ControllerUse.InputsOnly, gpu: false);
        // (A controller that has just connected is parked by the controller tracking; inputs only turns that into ready.)
        var hand = new ScriptedHand { Status = HandStatus.Parked, PoseRoom = ParkedPlace, Ghost = ParkedPlace, Thumbstick = new Vector2(0f, 0.9f) };
        var frame = new ScriptedFrame { Right = hand };
        var events = new List<VrEvent>();

        //Act
        FrameInput first = vr.Step(frame);
        hand.Buttons = ControllerButtons.Menu;
        vr.Step(frame);
        hand.Buttons = ControllerButtons.None;
        for (int i = 0; i < 30; i++) { vr.Step(frame); }
        vr.Activation.Realign();
        FrameInput afterRealign = vr.Step(frame);
        vr.Step(frame);
        events.AddRange(vr.DispatchEvents());

        //Assert
        HandInput right = first.Hands[(int)Hand.Right];
        right.Status.Should().Be(HandStatus.Ready, "usable from the first frame, nothing to align");
        right.HasPose.Should().BeFalse("inputs only: no pose");
        right.Thumbstick.Y.Should().Be(0.9f);
        events.Should().NotContain(e => e.Kind == VrEventKind.Aligned || e.Kind == VrEventKind.TapRefused || e.Kind == VrEventKind.RealignStarted);
        afterRealign.Realigning.Should().BeFalse("REALIGN is ignored: nothing is ever parked");
        new SessionOptions().ControllerUse.Should().Be(ControllerUse.Tracked, "alignment with the ghosts is the default");
    }

    [Fact]
    public void A_parked_controllers_ghost_is_drawn_whatever_the_activation_settings_say()
    {
        //Arrange
        using VrSession vr = Open(ControllerUse.Tracked, gpu: true);
        if (vr == null) { return; }
        vr.Activation.ShowControllers = false;
        vr.Activation.ShowPrompts = false;
        var withGhost = new ScriptedFrame { Right = new ScriptedHand { Status = HandStatus.Parked, PoseRoom = ParkedPlace, Ghost = new Pose(Quaternion.Identity, new Vector3(0.05f, -0.25f, -0.45f)) } };
        var withoutGhost = new ScriptedFrame { Right = new ScriptedHand { Status = HandStatus.Parked, PoseRoom = ParkedPlace } };
        var nothing = new ScriptedFrame();

        //Act
        for (int i = 0; i < 5; i++) { vr.Step(nothing); }
        RgbaImage empty = vr.CaptureEyes(EyeSelection.Left);
        vr.Step(withoutGhost);
        RgbaImage parked = vr.CaptureEyes(EyeSelection.Left);
        vr.Step(withGhost);
        RgbaImage ghost = vr.CaptureEyes(EyeSelection.Left);

        //Assert
        Differing(parked, empty).Should().BeGreaterThan(500, "the parked picture is drawn though ShowControllers is false");
        Differing(ghost, parked).Should().BeGreaterThan(200, "and its ghost beside it");
    }

    private static int Differing(RgbaImage a, RgbaImage b)
    {
        int n = 0;
        for (int i = 0; i < a.Pixels.Length; i += 4)
        {
            if (Math.Abs(a.Pixels[i] - b.Pixels[i]) > 16 || Math.Abs(a.Pixels[i + 1] - b.Pixels[i + 1]) > 16 || Math.Abs(a.Pixels[i + 2] - b.Pixels[i + 2]) > 16) { n++; }
        }

        return n;
    }
}
