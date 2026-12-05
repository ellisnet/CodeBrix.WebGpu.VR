using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Core.Tests;

/// <summary>
/// Helpers for headless sessions: no device, no GPU, made-up optics; one step is one frame of 1/90 s.
/// </summary>
internal static class Headless
{
    /// <summary>The simulated frame rate.</summary>
    public const double FrameRate = 90.0;

    /// <summary>A headless session without a GPU on the built-in synthetic headset.</summary>
    public static VrSession Open() => VrSession.OpenHeadless(new HeadlessOptions());

    /// <summary>Steps <paramref name="frame"/> for <paramref name="seconds"/>; returns the last frame.</summary>
    public static FrameInput Run(VrSession session, ScriptedFrame frame, double seconds)
    {
        int steps = Math.Max(1, (int)Math.Round(seconds * FrameRate));
        FrameInput last = null;
        for (int i = 0; i < steps; i++)
        {
            last = session.Step(frame);
        }

        return last;
    }

    /// <summary>A controller pointing at the floor (no pointing ray reaches a menu entry), ready.</summary>
    public static ScriptedHand ReadyPointingDown(Hand hand)
        => ScriptedHand.ReadyAt(new Pose(
            Quaternion.CreateFromAxisAngle(Vector3.UnitX, -1.2f),
            new Vector3(hand == Hand.Left ? -0.2f : 0.2f, -0.4f, -0.3f)));

    /// <summary>The parked picture of <paramref name="hand"/> for a head looking ahead.</summary>
    public static ScriptedHand Parked(Hand hand)
        => ScriptedHand.ParkedAt(new Pose(
            Quaternion.CreateFromAxisAngle(Vector3.UnitX, 10f * MathF.PI / 180f),
            new Vector3(hand == Hand.Left ? -0.22f : 0.22f, -0.22f, -0.5f)));

    /// <summary>Holds the menu button of <paramref name="hand"/> past the hold (2.3 s), then releases it.</summary>
    public static void HoldMenu(VrSession session, ScriptedFrame frame, Hand hand)
    {
        frame[hand].Buttons |= ControllerButtons.Menu;
        Run(session, frame, 2.3);
        frame[hand].Buttons &= ~ControllerButtons.Menu;
        Run(session, frame, 0.3);
    }

    /// <summary>Taps the menu button of <paramref name="hand"/> (0.2 s down, then 0.3 s up to settle).</summary>
    public static void TapMenu(VrSession session, ScriptedFrame frame, Hand hand)
    {
        frame[hand].Buttons |= ControllerButtons.Menu;
        Run(session, frame, 0.2);
        frame[hand].Buttons &= ~ControllerButtons.Menu;
        Run(session, frame, 0.3);
    }

    /// <summary>The kinds of <paramref name="events"/>.</summary>
    public static List<VrEventKind> Kinds(IEnumerable<VrEvent> events) => events.Select(e => e.Kind).ToList();
}
