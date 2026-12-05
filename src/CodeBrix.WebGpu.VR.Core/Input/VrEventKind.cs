namespace CodeBrix.WebGpu.VR;

/// <summary>
/// What a <see cref="VrEvent"/> reports (the native interface's event kinds, same numbers).
/// </summary>
public enum VrEventKind
{
    /// <summary>The head was recentred (both Windows buttons, RECENTRE, put on, the start, or a request): the
    /// world stays where it was, the floor is re-calibrated.</summary>
    Recentred = 1,

    /// <summary>A controller's heading was aligned by a menu tap (<see cref="VrEvent.Hand"/>).</summary>
    Aligned = 2,

    /// <summary>A menu tap could not align a controller (<see cref="VrEvent.Text"/>: why).</summary>
    AlignFailed = 3,

    /// <summary>A menu tap was refused because the cameras did not see the controller held where it is shown
    /// (<see cref="VrEvent.Text"/>: the short hint, for example "bring it closer").</summary>
    TapRefused = 4,

    /// <summary>HOLD TO STRAIGHTEN set an active controller's heading from the cameras
    /// (<see cref="VrEvent.Float0"/>: radians turned).</summary>
    Straightened = 5,

    /// <summary>STRAIGHTEN ON RETURN set a controller's heading (<see cref="VrEvent.Float0"/>: radians).</summary>
    StraightenedOnReturn = 6,

    /// <summary>The wear sensor: the headset was put on.</summary>
    PutOn = 7,

    /// <summary>The wear sensor: the headset was taken off.</summary>
    TakenOff = 8,

    /// <summary>A headset volume-up press (the application decides; system audio is never touched).</summary>
    VolumeUp = 9,

    /// <summary>A headset volume-down press.</summary>
    VolumeDown = 10,

    /// <summary>A line about the controllers worth showing (<see cref="VrEvent.Text"/>).</summary>
    ControllerNotice = 11,

    /// <summary>A controller appeared.</summary>
    ControllerConnected = 12,

    /// <summary>A controller went away.</summary>
    ControllerLost = 13,

    /// <summary>The cameras lost the head's position (rotation only meanwhile).</summary>
    HeadPositionLost = 14,

    /// <summary>The cameras track the head's position again.</summary>
    HeadPositionRegained = 15,

    /// <summary>The menu opened.</summary>
    MenuOpened = 16,

    /// <summary>The menu's highlight moved (<see cref="VrEvent.Int0"/>: the entry's id).</summary>
    MenuMoved = 17,

    /// <summary>The menu closed.</summary>
    MenuClosed = 18,

    /// <summary>A menu entry was chosen (<see cref="VrEvent.Int0"/>: its id; built-ins are negative); the menu
    /// closes with it.</summary>
    MenuChosen = 19,

    /// <summary>REALIGN began: every connected controller is parked.</summary>
    RealignStarted = 20,

    /// <summary>REALIGN is done: no connected controller is parked any more.</summary>
    RealignFinished = 21,

    /// <summary>A clip played once finished on a model instance (<see cref="VrEvent.Handle"/>: the instance, <see cref="VrEvent.Int0"/>: the animation state, <see cref="VrEvent.Int1"/>: the clip).</summary>
    ClipFinished = 22,

    /// <summary>A resource has its content (<see cref="VrEvent.Handle"/>).</summary>
    ResourceReady = 23,

    /// <summary>A resource failed (<see cref="VrEvent.Handle"/>, <see cref="VrEvent.Text"/>: why).</summary>
    ResourceFailed = 24,

    /// <summary>A 2D drawing's time entered or left a cue of its timeline, or its playback that does not loop ended (<see cref="VrEvent.Handle"/>: the drawing, <see cref="VrEvent.Int0"/>: 0 entered, 1 left, 2 ended; <see cref="VrEvent.Text"/>: the cue).</summary>
    DrawingCue = 25,

    /// <summary>The GPU reported an error (<see cref="VrEvent.Text"/>).</summary>
    GraphicsError = 26,

    /// <summary>A log line (<see cref="VrEvent.Int0"/>: level 0 error .. 4 trace; <see cref="VrEvent.Text"/>).</summary>
    Log = 27,

    /// <summary>The native side is ending the session (<see cref="VrEvent.Text"/>: why).</summary>
    Stopping = 28,

    /// <summary>The loading display's work is done: everything asked for is ready and warmed, and the field begins to
    /// fade out (<see cref="VrEvent.Int0"/>: the models made or failed; <see cref="VrEvent.Float0"/>: seconds since the
    /// display was asked for). See <see cref="SessionLoading"/>.</summary>
    LoadingReady = 29,

    /// <summary>The loading display has gone: the world is shown again.</summary>
    LoadingEnded = 30,
}
