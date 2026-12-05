namespace CodeBrix.WebGpu.VR;

/// <summary>
/// What an application uses the motion controllers for (<see cref="SessionOptions.ControllerUse"/>; one choice, made
/// when the session opens).
/// </summary>
/// <remarks>
/// There are exactly two ways, by design: an application chooses between no alignment at all, and alignment of the
/// controllers WITH their ghost controllers shown; alignment needed while nothing shows what to line up with is not
/// allowed. No setting can produce the third:
/// whenever the cameras judge a menu tap, the parked controller's camera ghost is drawn beside its parked picture.
/// </remarks>
public enum ControllerUse
{
    /// <summary>
    /// ALIGNMENT REQUIRED (the default): the menu button alignment rule. A controller is parked (shown hovering in front
    /// of the wearer) until its menu tap; with position tracking on, the cameras track its LEDs, judge the tap and the
    /// parked controller's GHOST - where the cameras see it - is always drawn so that the wearer can line it up; the
    /// central plate says what to do, and asks to hold the controller up when the cameras do not see it. Only with
    /// position tracking off altogether (no camera can measure a controller) is a tap accepted as it comes, never
    /// refused, with the plate asking to point the controller straight ahead. Then the controller has a pose, points
    /// at the menu and is drawn in the hand.
    /// </summary>
    Tracked = 0,

    /// <summary>
    /// NO ALIGNMENT NEEDED: the application reads the controllers' INPUTS only - buttons, thumbstick, trackpad,
    /// trigger, grip. A connected controller is <see cref="HandStatus.Ready"/> as soon as its reports stream: it is
    /// never parked, there is no tap to make, no prompt, no judging, and nothing of it is drawn; it has NO pose
    /// (<see cref="HandInput.HasPose"/> false; no pointer ray). The hold-MENU menu works by thumbstick and trigger, and
    /// REALIGN is not offered (a realign asked for is ignored). Its LEDs are not tracked. For an application that only
    /// reads a thumbstick or buttons.
    /// </summary>
    InputsOnly = 1,
}
