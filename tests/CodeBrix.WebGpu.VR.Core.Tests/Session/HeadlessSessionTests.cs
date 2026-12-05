using System;
using System.IO;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR.Profiles;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Session;

public class HeadlessSessionTests
{
    [Fact]
    public void OpenHeadless_opens_the_synthetic_headset_without_a_gpu()
    {
        //Act
        using VrSession vr = Headless.Open();
        VrSessionInfo info = vr.Info;

        //Assert
        vr.IsHeadless.Should().BeTrue();
        vr.State.Should().Be(VrSessionState.Running);
        info.Headless.Should().BeTrue();
        info.AbiVersion.Should().Be(VrNative.ExpectedAbiVersion);
        info.GpuName.Should().BeEmpty();
        vr.LatestFrame.Should().BeNull();
    }

    [Fact]
    public void OpenHeadless_takes_the_odyssey_profile_with_synthetic_optics()
    {
        //Arrange
        HeadsetProfile profile = HeadsetProfile.FromFile(Path.Combine(AppContext.BaseDirectory, "profiles", "samsung-hmd-odyssey.profile.json"));

        //Act
        using VrSession vr = VrSession.OpenHeadless(new HeadlessOptions { Optics = HeadlessOptics.Synthetic }, profile);
        FrameInput frame = vr.Step(new ScriptedFrame());

        //Assert
        vr.Info.HeadsetName.Should().Be("Samsung HMD Odyssey");
        vr.Info.ProfileName.Should().Be("samsung-hmd-odyssey");
        vr.Info.DisplaySize.Width.Should().Be(2880);
        frame.Frame.Should().Be(1UL);
    }

    [Fact]
    public void OpenHeadless_refuses_a_broken_profile()
    {
        //Arrange
        HeadsetProfile profile = HeadsetProfile.FromJson("{\"name\":\"A\",\"schemaVersion\":1,\"protocolFamily\":\"wmr\"}");
        Action act = () => VrSession.OpenHeadless(new HeadlessOptions(), profile);

        //Assert
        act.Should().Throw<VrException>().Where(e => e.Status == VrStatus.Profile);
    }

    [Fact]
    public void Step_advances_frame_and_simulated_time()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame();

        //Act
        FrameInput[] frames = Enumerable.Range(0, 90).Select(_ => vr.Step(script)).ToArray();

        //Assert
        for (int n = 1; n <= 90; n++)
        {
            frames[n - 1].Frame.Should().Be((ulong)n);
            Math.Abs(frames[n - 1].Time - (n - 1) / 90.0).Should().BeLessThan(1e-9);
        }

        frames[0].Dt.Should().Be(0f);
        Math.Abs(frames[1].Dt - 1f / 90f).Should().BeLessThan(1e-6f);
        frames[89].Headless.Should().BeTrue();
        vr.LatestFrame.Frame.Should().Be(90UL);
        vr.Statistics.Frames.Should().Be(90UL);
    }

    [Fact]
    public void Step_reports_a_volume_press_as_VolumeUp()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame();
        Headless.Run(vr, script, 0.1);

        //Act
        script.Volume = 1;
        FrameInput pressed = vr.Step(script);
        script.Volume = 0;
        vr.Step(script);

        //Assert
        VrEvent[] volume = vr.DrainEvents().Where(e => e.Kind == VrEventKind.VolumeUp).ToArray();
        volume.Length.Should().Be(1);
        volume[0].Frame.Should().Be(pressed.Frame);
    }

    [Fact]
    public void TryWaitFrame_returns_the_newest_frame_once()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        vr.Step(new ScriptedFrame());

        //Act
        bool again = vr.TryWaitFrame(TimeSpan.FromMilliseconds(10), out FrameInput frame);

        //Assert
        again.Should().BeFalse("the step already returned frame 1");
        frame.Should().BeNull();
        Action act = () => vr.WaitFrame(TimeSpan.FromMilliseconds(1));
        act.Should().Throw<TimeoutException>();
    }

    [Fact]
    public void Batch_applies_its_commands_together_in_one_frame()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame();
        vr.Step(script);

        //Act
        FrameInput during;
        using (vr.Batch())
        {
            vr.PlaySpace.Set(new PlaySpace(0.5f, new Vector3(3f, 1.2f, -4f)));
            vr.PlaySpace.CalibratedEyeHeight = 1.2f;
            during = vr.Step(script);
        }

        FrameInput after = vr.Step(script);

        //Assert
        during.PlaySpace.Yaw.Should().Be(0f, "an open batch is not applied");
        after.PlaySpace.Yaw.Should().Be(0.5f);
        after.PlaySpace.Offset.Should().Be(new Vector3(3f, 1.2f, -4f));
        Math.Abs(after.Head.Position.X - 3f).Should().BeLessThan(1e-5f);
        vr.Statistics.CommandsApplied.Should().Be(2u);
    }

    [Fact]
    public void Batch_nests_and_publishes_at_the_outermost_end()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame();

        //Act
        FrameInput inner;
        using (vr.Batch())
        {
            using (vr.Batch())
            {
                vr.PlaySpace.Set(new PlaySpace(0.25f, new Vector3(0f, 1.6f, 0f)));
            }

            inner = vr.Step(script);
        }

        FrameInput outer = vr.Step(script);

        //Assert
        inner.PlaySpace.Yaw.Should().Be(0f);
        outer.PlaySpace.Yaw.Should().Be(0.25f);
    }

    [Fact]
    public void Step_reflects_the_scripted_controllers()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var pose = new Pose(Quaternion.Identity, new Vector3(0.2f, -0.3f, -0.4f));
        var script = new ScriptedFrame
        {
            Left = new ScriptedHand
            {
                Status = HandStatus.Ready,
                PoseRoom = pose,
                PositionTracked = true,
                Trigger = 0.4f,
                Grip = 0.3f,
                Thumbstick = new Vector2(0.5f, -0.5f),
                Trackpad = new Vector2(0.5f, -0.25f),
                Buttons = ControllerButtons.ThumbstickClick | ControllerButtons.TrackpadTouch,
                BatteryPercent = 77,
            },
            Right = new ScriptedHand { Status = HandStatus.Ready, PoseRoom = pose, Silent = true, Thumbstick = Vector2.One },
        };

        //Act
        FrameInput frame = vr.Step(script);
        HandInput left = frame.Hand(Hand.Left);
        HandInput right = frame.Hand(Hand.Right);

        //Assert
        left.Status.Should().Be(HandStatus.Ready);
        left.HasPose.Should().BeTrue();
        left.PoseRoom.Position.Should().Be(pose.Position);
        left.Pose.Position.Should().Be(pose.Position + new Vector3(0f, 1.6f, 0f), "world = room + the eye height");
        left.PositionTracked.Should().BeTrue();
        left.Trigger.Should().Be(0.4f);
        left.Grip.Should().Be(0.3f);
        left.Thumbstick.Should().Be(new Vector2(0.5f, -0.5f));
        left.TrackpadTouched.Should().BeTrue();
        left.Trackpad.Should().Be(new Vector2(0.5f, -0.25f));
        left.Held(ControllerButtons.ThumbstickClick).Should().BeTrue();
        left.Held(ControllerButtons.Menu).Should().BeFalse();
        left.BatteryPercent.Should().Be(77);
        left.MenuHoldProgress.Should().Be(-1f);
        right.Silent.Should().BeTrue();
        right.Thumbstick.Should().Be(Vector2.Zero, "a silent controller's stick is held at rest");
        right.BatteryPercent.Should().Be(-1);
        frame.Hands.Count.Should().Be(2);
    }

    [Fact]
    public void Step_reports_put_on_and_taken_off_and_put_on_recentres()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        var script = new ScriptedFrame { Worn = false };
        Headless.Run(vr, script, 0.1);

        //Act
        script.Worn = true;
        FrameInput worn = Headless.Run(vr, script, 0.1);
        script.Worn = false;
        Headless.Run(vr, script, 0.1);

        //Assert
        worn.Worn.Should().BeTrue();
        var kinds = Headless.Kinds(vr.DrainEvents());
        kinds.Should().Contain(VrEventKind.PutOn);
        kinds.Should().Contain(VrEventKind.Recentred);
        kinds.Count(k => k == VrEventKind.TakenOff).Should().Be(1, "a first reading of not worn is no taking off");
        kinds.Count(k => k == VrEventKind.PutOn).Should().Be(1);
    }

    [Fact]
    public void Settings_change_the_eye_separation_and_refuse_what_is_fixed_at_open()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        RuntimeSettings settings = vr.Settings;

        //Act
        settings.EyeSeparation = EyeSeparation.Fixed(58f);
        vr.ApplySettings(settings);
        settings.Reproject = !settings.Reproject;
        Action act = () => vr.ApplySettings(settings);

        //Assert
        vr.Settings.EyeSeparation.Millimetres.Should().Be(58f);
        act.Should().Throw<VrException>().Where(e => e.Status == VrStatus.Unsupported);
    }

    [Fact]
    public void CaptureEyes_without_a_gpu_is_a_wrong_state()
    {
        //Arrange
        using VrSession vr = Headless.Open();
        vr.Step(new ScriptedFrame());
        Action act = () => vr.CaptureEyes(EyeSelection.SideBySide);

        //Assert
        act.Should().Throw<VrException>().Where(e => e.Status == VrStatus.WrongState);
    }
}
