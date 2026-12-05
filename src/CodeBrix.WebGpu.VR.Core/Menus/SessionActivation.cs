using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// What the library shows of the controllers' activation flow (<see cref="VrSession.Activation"/>), and REALIGN.
/// </summary>
/// <remarks>
/// The library draws the controllers (boxes in their plate colours with L and R), a PARKED controller in front of
/// the wearer with a pulsing menu button and a bouncing arrow (green and still when a tap would count, flashing red
/// after a refused tap), the cameras' see-through ghosts, the large central plate with the activation instruction,
/// the connection-lost messages and the refusal hints, and the menu's pointing rays. Everything is shown by default.
/// Every setter is a command.
/// <para>
/// WHAT CANNOT BE HIDDEN: while a controller is PARKED (waiting for its alignment tap), its parked picture, its arrow,
/// its camera ghost and the plate's activation instruction (or refusal hint) are always shown, whatever these settings
/// say - "alignment required but no ghost controllers shown" is not allowed (see <see cref="ControllerUse"/>). An
/// application that needs no alignment opens its session with <see cref="ControllerUse.InputsOnly"/> instead.
/// </para>
/// </remarks>
public sealed class SessionActivation
{
    private readonly VrSession session;
    private readonly object gate = new object();
    private bool showControllers = true;
    private bool showPrompts = true;
    private bool showPointerRays = true;

    internal SessionActivation(VrSession session)
    {
        this.session = session;
    }

    /// <summary>Draw the controllers in the hand (a parked controller is always drawn: see the remarks).</summary>
    public bool ShowControllers
    {
        get => showControllers;
        set => Set(value, showPrompts, showPointerRays);
    }

    /// <summary>Show the central plate's connection-lost messages (the activation instruction and a refused tap's hint
    /// are always shown while a controller is parked: see the remarks).</summary>
    public bool ShowPrompts
    {
        get => showPrompts;
        set => Set(showControllers, value, showPointerRays);
    }

    /// <summary>Draw the controllers' pointing rays while the menu is open.</summary>
    public bool ShowPointerRays
    {
        get => showPointerRays;
        set => Set(showControllers, showPrompts, value);
    }

    /// <summary>
    /// Parks every controller for a new activation (REALIGN, a command): each waits for its own menu tap, judged as
    /// at the start; <see cref="FrameInput.Realigning"/> stays true until none that is connected is parked
    /// (<see cref="VrEventKind.RealignStarted"/>, <see cref="VrEventKind.RealignFinished"/>). Ignored in a session whose
    /// controllers give their inputs only (<see cref="ControllerUse.InputsOnly"/>: nothing is ever parked).
    /// </summary>
    public void Realign() => NativeCall.Check(NativeMethods.cbhmd_controllers_realign(session.Native), "Realigning the controllers");

    private unsafe void Set(bool controllers, bool prompts, bool rays)
    {
        lock (gate)
        {
            var n = new NActivation
            {
                Size = (uint)sizeof(NActivation),
                ShowControllers = Interop.Native.Flag(controllers),
                // (Not read: a parked controller's ghost is always drawn.)
                ShowGhosts = 1,
                ShowPrompts = Interop.Native.Flag(prompts),
                ShowPointerRays = Interop.Native.Flag(rays),
            };
            NativeCall.Check(NativeMethods.cbhmd_activation_set(session.Native, &n), "Setting what the activation flow shows");
            showControllers = controllers;
            showPrompts = prompts;
            showPointerRays = rays;
        }
    }
}
