//! What an application gets each frame: the head, both hands, the menu button's taps and
//! holds, and things that happened (recentres, alignments, the headset put on).
//!
//! # The menu button: tap or hold
//!
//! The menu button has two uses that must never be confused, so one detector
//! ([`MenuButton`]) decides for both:
//!
//! * a **tap** (pressed for at most [`MENU_TAP_MAX`], then released for at least
//!   [`MENU_SETTLE`]) aligns that controller's heading (with the head's, or, with LED
//!   tracking on, only when the cameras confirm the tap and then by default from their
//!   measurement: the menu button alignment rule of `codebrix_hmd_tracking::controllers`);
//!   while an application captures taps ([`crate::Control::capture_menu_taps`], for
//!   example while its menu is open) the tap goes to the application instead;
//! * a **hold** past [`MENU_TAP_MAX`] is never a tap: from then on its progress fills from 0
//!   to 1 over [`MENU_HOLD_FILL`] (for a "keep holding" ring) and completes once
//!   ([`MenuSignal::hold_completed`]); releasing early cancels it.
//!
//! The tap is reported on release (after the settle time), like `codebrix-hmd-tracking`'s
//! `ButtonTap`: a hold can therefore never align a controller.
//!
//! The times below are chosen (the tap limit and settle time are the same as
//! `ButtonTap`'s); none is derived from a measurement.

use codebrix_hmd_core::glam::Vec2;
use codebrix_hmd_core::{ButtonSet, ControllerButton, Hand, Pose};

/// The longest press that is still a tap, seconds.
pub const MENU_TAP_MAX: f64 = 0.6;
/// How long the button must stay released before a tap counts (a shorter release is
/// contact bounce and part of the same press), seconds.
pub const MENU_SETTLE: f64 = 0.15;
/// How long the "keep holding" progress takes to fill after the tap time has passed,
/// seconds (a complete hold is [`MENU_TAP_MAX`] + this).
pub const MENU_HOLD_FILL: f64 = 1.5;

/// Both controllers' Windows (system) buttons pressed together this long apart at most
/// count as one chord, seconds (chosen).
pub const CHORD_TOGETHER: f64 = 0.3;
/// A chord whose first press is held longer than this (until both are released) does
/// not count, seconds: holding a Windows button switches that controller off (chosen).
pub const CHORD_MAX: f64 = 1.0;

/// Detects the recentre chord: both controllers' Windows (system) buttons pressed
/// together (within [`CHORD_TOGETHER`] of each other) as a short press (both released
/// within [`CHORD_MAX`] of the first press); it fires once, on the release. A single
/// Windows press, or a long hold, does nothing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RecentreChord {
    down_at: [Option<f64>; 2],
    first: Option<f64>,
    both: bool,
    spoiled: bool,
}

impl RecentreChord {
    /// Feeds both buttons' states at `time` (seconds; `None`: that controller is absent);
    /// returns true when a chord has just been completed.
    pub fn update(&mut self, held: [Option<bool>; 2], time: f64) -> bool {
        let down = held.map(|h| h.unwrap_or(false));
        for i in 0..2 {
            if down[i] && self.down_at[i].is_none() {
                self.down_at[i] = Some(time);
                self.first.get_or_insert(time);
            }
        }
        let Some(first) = self.first else { return false };
        if let [Some(a), Some(b)] = self.down_at {
            if (a - b).abs() <= CHORD_TOGETHER {
                self.both = true;
            } else {
                self.spoiled = true;
            }
        }
        if time - first > CHORD_MAX {
            self.spoiled = true;
        }
        if !down[0] && !down[1] {
            let fired = self.both && !self.spoiled;
            *self = Self::default();
            return fired;
        }
        false
    }
}

/// What the menu button of one controller did this frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MenuSignal {
    /// While held past the tap time and not yet complete: the hold's progress, 0 to 1.
    pub hold_progress: Option<f32>,
    /// The hold completed this frame (reported once per press).
    pub hold_completed: bool,
    /// A tap completed this frame and was captured for the application (taps that are not
    /// captured align the controller and are reported as [`RuntimeEvent::Aligned`]).
    pub tap: bool,
}

/// What [`MenuButton::update`] decided.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MenuDecision {
    /// Progress of a hold in progress (see [`MenuSignal::hold_progress`]).
    pub hold_progress: Option<f32>,
    /// A hold completed now.
    pub hold_completed: bool,
    /// A tap completed now.
    pub tap: bool,
}

/// Tells taps of the menu button from holds; see the [module documentation](self).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MenuButton {
    pressed_at: Option<f64>,
    released_at: Option<f64>,
    completed: bool,
    frozen: Option<f32>,
}

impl MenuButton {
    /// Feeds the button's state at `time` (seconds; `None`: no controller or no input yet).
    pub fn update(&mut self, held: Option<bool>, time: f64) -> MenuDecision {
        let Some(held) = held else {
            *self = Self::default();
            return MenuDecision::default();
        };
        let mut d = MenuDecision::default();
        if held {
            let pressed = *self.pressed_at.get_or_insert(time);
            self.released_at = None;
            let duration = time - pressed;
            if !self.completed && duration > MENU_TAP_MAX {
                let progress = ((duration - MENU_TAP_MAX) / MENU_HOLD_FILL).min(1.0) as f32;
                if progress >= 1.0 {
                    self.completed = true;
                    d.hold_completed = true;
                } else {
                    d.hold_progress = Some(progress);
                    self.frozen = Some(progress);
                }
            }
            return d;
        }
        match (self.pressed_at, self.released_at) {
            (Some(_), None) => {
                self.released_at = Some(time);
                if !self.completed {
                    d.hold_progress = self.frozen;
                }
            }
            (Some(pressed), Some(released)) => {
                if time - released >= MENU_SETTLE {
                    d.tap = !self.completed && released - pressed <= MENU_TAP_MAX;
                    *self = Self::default();
                } else if !self.completed {
                    d.hold_progress = self.frozen;
                }
            }
            _ => {}
        }
        d
    }
}

/// Where one controller is in its life, as the application needs to know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HandStatus {
    /// No controller for this hand.
    #[default]
    Absent,
    /// Connected; reading its calibration (no pose yet).
    Calibrating,
    /// Streaming but its heading is not aligned yet: shown hovering in front of the wearer
    /// (its pose is that parking place); it does not follow the hand until a menu tap
    /// aligns it. Seeing its LEDs does not un-park it.
    Parked,
    /// Following the physical controller.
    Ready,
}

/// What an application uses the controllers for - ONE choice, fixed when the run starts. The
/// rule behind it: an application chooses between no alignment at all, and alignment of the
/// controllers WITH their ghost controllers shown; alignment needed while nothing shows what to
/// line up with is not allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControllerUse {
    /// ALIGNMENT REQUIRED (the default): the menu button alignment rule in full. A controller is
    /// parked until its menu tap; with the cameras on, the tap is judged by them and the parked
    /// controller's camera GHOST is ALWAYS drawn beside its parked picture (no setting hides it);
    /// the central plate says what to do (and, when the cameras do not see the controller, to
    /// hold it up until its ghost shows). Only with camera position tracking off altogether (no
    /// camera can measure a controller) is a tap accepted as it comes - never refused - with the
    /// plate asking to point the controller straight ahead.
    #[default]
    Tracked,
    /// NO ALIGNMENT NEEDED: the application wants the controllers' INPUTS only (buttons, sticks,
    /// trackpad, trigger, grip). A connected controller is [`HandStatus::Ready`] as soon as its
    /// reports stream: never parked, no tap, no prompt, no judging, nothing of it drawn; it has NO
    /// pose (`pose_room` None) - no pointer ray, the hold-MENU menu works by stick and trigger,
    /// REALIGN is not offered and a realign asked for is ignored. Its LEDs are not tracked.
    InputsOnly,
}

/// Turns a controller's input into what [`ControllerUse::InputsOnly`] gives the application:
/// streaming (parked or ready) is ready; no pose, no ghost, no tap cue.
pub fn inputs_only(input: &mut HandInput) {
    if matches!(input.status, HandStatus::Parked | HandStatus::Ready) {
        input.status = HandStatus::Ready;
    }
    input.pose_room = None;
    input.position_tracked = false;
    input.tap_ready = false;
    input.ghost = None;
}

/// One controller for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandInput {
    /// The hand.
    pub hand: Hand,
    /// Where it is in its life.
    pub status: HandStatus,
    /// Its pose in room coordinates, once it has one ([`HandStatus::Parked`] or
    /// [`HandStatus::Ready`]). The position is a stand-in unless `position_tracked`.
    pub pose_room: Option<Pose>,
    /// Whether the position is measured (not the stand-in elbow model).
    pub position_tracked: bool,
    /// Trigger pull, 0 to 1.
    pub trigger: f32,
    /// Grip, 0 to 1 (the grip button counts as 1).
    pub grip: f32,
    /// Thumbstick: x right, y forward (up), -1 to 1.
    pub thumbstick: Vec2,
    /// Where a finger rests on the trackpad, each axis -1 to 1 (`None`: nothing touches
    /// it, or the controller has none). From the controller's report (raw 0 to 100 per
    /// axis, 255 while untouched), scaled and signed as the reference driver does it;
    /// that +X is right and +Y away from the wearer is NOT verified on a controller yet
    /// (see `codebrix_hmd_wmr::controller::protocol`).
    pub trackpad: Option<Vec2>,
    /// Buttons held.
    pub buttons: ButtonSet,
    /// The menu button's taps and holds.
    pub menu: MenuSignal,
    /// A parked controller that a menu tap would align now (camera position tracking
    /// on); for a "ready" cue on its parked picture.
    pub tap_ready: bool,
    /// A parked controller's ghost: where the cameras see it (room coordinates) and how
    /// visible (0 to 1). FOR DRAWING ONLY: it is not the controller's pose and must not be
    /// used for pointing, picking up, menus or anything else (menu button alignment rule,
    /// `codebrix_hmd_tracking::controllers::GhostPose`).
    pub ghost: Option<(Pose, f32)>,
    /// The controller is connected but its motion reports have stopped arriving (for more
    /// than half a second, `ControllerManagerConfig::silent_after`): its link is failing or
    /// gone; it is dropped after 5 s (`drop_after`; both CHOSEN) and adopted again (parked)
    /// when it comes back.
    pub silent: bool,
    /// The battery charge in percent, as the controller reports it (`None`: no reading
    /// yet; the report's battery byte scaled by the profile's `controllers.battery`). It falls
    /// with the LED load while the LEDs pulse for the cameras, so a reading under load is
    /// lower than the batteries' charge (OBSERVED on the Odyssey's controllers: 64 % on
    /// reconnecting fell to 51 % within 20 s with the LEDs pulsing, 37-39 % was read in play
    /// from batteries found at 61-64 % afterwards; the status lines therefore print the
    /// highest reading of the last minute beside the newest).
    pub battery_percent: Option<u8>,
}

impl HandInput {
    /// No controller for `hand`.
    pub fn absent(hand: Hand) -> Self {
        Self {
            hand,
            status: HandStatus::Absent,
            pose_room: None,
            position_tracked: false,
            trigger: 0.0,
            grip: 0.0,
            thumbstick: Vec2::ZERO,
            trackpad: None,
            buttons: ButtonSet::EMPTY,
            menu: MenuSignal::default(),
            tap_ready: false,
            ghost: None,
            silent: false,
            battery_percent: None,
        }
    }

    /// Whether `button` is held.
    pub fn held(&self, button: ControllerButton) -> bool {
        self.buttons.contains(button)
    }
}

/// Something the runtime did or noticed, for the application to react to.
#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeEvent {
    /// The head was recentred (both Windows buttons, the application's request, put on,
    /// start): its heading is straight
    /// ahead and its position the origin of the room again. The play space has been
    /// adjusted so that the world stays where it was (only the eye height above the play
    /// space's floor is re-calibrated; the altitude is kept).
    Recentred,
    /// A controller was aligned (activated, or re-aligned) by an accepted menu tap: its
    /// heading set to the head's, or, with LED tracking on, by default to the cameras'
    /// measurement at the tap (`codebrix_hmd_tracking::controller_position::TapConfig::heading_from_cameras`).
    Aligned(Hand),
    /// A menu tap could not align a controller (the message says why).
    AlignFailed(Hand, String),
    /// A menu tap was refused because the cameras did not see the controller held where
    /// it is shown (menu button alignment rule). Nothing changed. The hand, a short hint of
    /// what to change ("bring it closer", "point it as shown", ...), and the full reason
    /// with what was measured.
    TapRefused(Hand, String, String),
    /// HOLD TO STRAIGHTEN set an active controller's heading from the cameras (turned by
    /// this many radians, glided in): for a small confirmation.
    Straightened(Hand, f32),
    /// STRAIGHTEN ON RETURN set a controller's heading (radians; automatic: confirm it
    /// quietly).
    StraightenedOnReturn(Hand, f32),
    /// The wear sensor says the headset was put on.
    PutOn,
    /// The wear sensor says the headset was taken off.
    TakenOff,
    /// The headset's volume-up button was pressed (the application decides what it does,
    /// for example stepping its own sound volume; the runtime never touches the system's
    /// audio settings).
    VolumeUp,
    /// The headset's volume-down button was pressed.
    VolumeDown,
    /// A line about the controllers worth showing (appeared, ready, gone, a menu tap
    /// accepted with the heading turn, straightened).
    ControllerNotice(String),
    /// The runtime's hold-MENU menu opened (a completed hold of a menu button); the
    /// application pauses its world while it is open ([`crate::menu`]).
    MenuOpened,
    /// The menu's highlight moved to the entry with this id.
    MenuMoved(i32),
    /// The menu closed (a choice, a tap, another completed hold, or the application's
    /// request).
    MenuClosed,
    /// An entry was chosen (trigger): its id (the built-ins are negative,
    /// [`crate::menu::MenuEntry`]). Built-ins have already acted when this arrives; the
    /// menu closes with the choice ([`RuntimeEvent::MenuClosed`] follows).
    MenuChosen(i32),
    /// REALIGN began: every connected controller is parked and waits for its menu tap.
    RealignStarted,
    /// REALIGN is done: no connected controller is parked any more.
    RealignFinished,
}

/// Everything the application gets for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameInput {
    /// Seconds since the run started (simulated in offscreen mode).
    pub time: f64,
    /// Seconds since the previous frame (0 for the first), at most 0.1.
    pub dt: f32,
    /// The head pose for the frame's photon time, room coordinates.
    pub head_room: Pose,
    /// Whether the head position is tracked now (cameras); otherwise it is held still and
    /// only the rotation is tracked.
    pub head_position_tracked: bool,
    /// Both controllers: index with [`Hand::index`].
    pub hands: [HandInput; 2],
    /// What happened since the previous frame.
    pub events: Vec<RuntimeEvent>,
    /// The wear sensor's newest reading (`None`: no reading yet; offscreen: worn).
    pub worn: Option<bool>,
    /// The lens separation the headset's dial reports, metres (`None`: no reading yet).
    pub lens_separation: Option<f32>,
    /// The eye separation used for the stereo views this frame, metres.
    pub eye_separation: f32,
    /// The eye resolution scale this frame (relative to the panel half).
    pub render_scale: f32,
    /// Whether the runtime's menu is open ([`crate::menu`]; filled in by the runtime before
    /// the application's update).
    pub menu_open: bool,
    /// The menu's highlighted entry (id) while it is open.
    pub menu_highlighted: Option<i32>,
    /// Whether a REALIGN is under way (a connected controller still parked after it).
    pub realigning: bool,
}

impl FrameInput {
    /// The input for `hand`.
    pub fn hand(&self, hand: Hand) -> &HandInput {
        &self.hands[hand.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `pressed(t)` at 90 Hz from 0 to `until` and collects the decisions.
    fn run(pressed: impl Fn(f64) -> bool, until: f64) -> Vec<(f64, MenuDecision)> {
        let mut b = MenuButton::default();
        let mut out = Vec::new();
        let mut t = 0.0;
        while t < until {
            out.push((t, b.update(Some(pressed(t)), t)));
            t += 1.0 / 90.0;
        }
        out
    }

    #[test]
    fn a_short_press_is_one_tap_on_release_and_never_a_hold() {
        let d = run(|t| (0.1..0.4).contains(&t), 1.0);
        let taps: Vec<f64> = d.iter().filter(|(_, d)| d.tap).map(|(t, _)| *t).collect();
        assert_eq!(taps.len(), 1);
        assert!(taps[0] >= 0.4 + MENU_SETTLE - 0.02, "after release and settle: {}", taps[0]);
        assert!(d.iter().all(|(_, d)| d.hold_progress.is_none() && !d.hold_completed));
    }

    #[test]
    fn a_bouncy_tap_counts_once() {
        let d = run(|t| (0.1..0.4).contains(&t) && !(0.2..0.24).contains(&t), 1.0);
        assert_eq!(d.iter().filter(|(_, d)| d.tap).count(), 1);
    }

    #[test]
    fn a_hold_fills_and_completes_once_without_a_tap() {
        let d = run(|t| (0.1..3.5).contains(&t), 4.0);
        assert!(d.iter().all(|(_, d)| !d.tap));
        let completed: Vec<f64> = d.iter().filter(|(_, d)| d.hold_completed).map(|(t, _)| *t).collect();
        assert_eq!(completed.len(), 1);
        assert!((completed[0] - (0.1 + MENU_TAP_MAX + MENU_HOLD_FILL)).abs() < 0.03, "{}", completed[0]);
        // Progress rises from 0 after the tap time and is not shown after completing.
        let progress: Vec<(f64, f32)> = d.iter().filter_map(|(t, d)| d.hold_progress.map(|p| (*t, p))).collect();
        assert!(progress.first().unwrap().0 > 0.1 + MENU_TAP_MAX - 0.02);
        assert!(progress.windows(2).all(|w| w[1].1 >= w[0].1));
        assert!(progress.last().unwrap().0 < completed[0]);
        let half = progress.iter().find(|(t, _)| *t >= 0.1 + MENU_TAP_MAX + 0.75).unwrap().1;
        assert!((half - 0.5).abs() < 0.02, "{half}");
    }

    #[test]
    fn releasing_a_hold_early_cancels_it_without_a_tap() {
        let d = run(|t| (0.1..1.3).contains(&t), 2.5);
        assert!(d.iter().all(|(_, d)| !d.tap && !d.hold_completed));
        assert!(d.iter().any(|(_, d)| d.hold_progress.is_some()));
        // Gone once the release has settled.
        assert!(d.iter().filter(|(t, _)| *t > 1.3 + MENU_SETTLE + 0.02).all(|(_, d)| d.hold_progress.is_none()));
    }

    /// Runs the chord detector at 90 Hz with `pressed(hand, t)`; returns the fire times.
    fn chord(pressed: impl Fn(usize, f64) -> bool, until: f64) -> Vec<f64> {
        let mut c = RecentreChord::default();
        let mut fired = Vec::new();
        let mut t = 0.0;
        while t < until {
            if c.update([Some(pressed(0, t)), Some(pressed(1, t))], t) {
                fired.push(t);
            }
            t += 1.0 / 90.0;
        }
        fired
    }

    #[test]
    fn both_windows_buttons_together_recentre_once_on_release() {
        let f = chord(|h, t| if h == 0 { (0.1..0.5).contains(&t) } else { (0.25..0.6).contains(&t) }, 1.5);
        assert_eq!(f.len(), 1);
        assert!(f[0] >= 0.6 && f[0] < 0.62, "{f:?}");
        // One button alone: nothing.
        assert!(chord(|h, t| h == 0 && (0.1..0.4).contains(&t), 1.0).is_empty());
        // Too far apart: nothing.
        assert!(chord(|h, t| if h == 0 { (0.1..0.9).contains(&t) } else { (0.6..0.9).contains(&t) }, 1.5).is_empty());
        // Held too long (a controller being switched off): nothing.
        assert!(chord(|_, t| (0.1..1.5).contains(&t), 2.0).is_empty());
        // Twice: twice.
        assert_eq!(chord(|_, t| (0.1..0.3).contains(&t) || (1.0..1.2).contains(&t), 2.0).len(), 2);
    }

    #[test]
    fn losing_the_controller_resets() {
        let mut b = MenuButton::default();
        b.update(Some(true), 0.0);
        assert_eq!(b.update(None, 0.2), MenuDecision::default());
        assert_eq!(b.update(Some(false), 0.3), MenuDecision::default());
        assert_eq!(b.update(Some(false), 0.6), MenuDecision::default());
    }
}
