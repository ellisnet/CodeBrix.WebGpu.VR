//! Hand-held motion controllers, described independently of any protocol.
//!
//! A [`Controller`] driver delivers [`ControllerEvent`]s: changes of the
//! buttons and axes ([`ControllerInput`]), calibrated motion samples
//! ([`ImuSample`], in the controller's own frame), battery readings and
//! reports it could not interpret. [`ControllerCalibration`] holds what the
//! controller knows about itself from the factory, including the tracking
//! LEDs that the positional tracking (`codebrix-hmd-constellation`) looks for in the
//! camera images. The driver for the Windows Mixed Reality controllers is
//! `codebrix_hmd_wmr::controller`; [`ControllerTrackingService`](crate::ControllerTrackingService)
//! runs one on a thread of its own.

use std::time::Duration;

use glam::{Vec2, Vec3};

use crate::calibration::{InertialSensorCalibration, InertialSensorKind};
use crate::error::HmdResult;
use crate::imu::ImuSample;

/// Which hand a controller is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hand {
    /// The left hand.
    Left,
    /// The right hand.
    Right,
}

impl Hand {
    /// Index used for per-hand arrays: 0 for left, 1 for right.
    pub fn index(self) -> usize {
        match self {
            Hand::Left => 0,
            Hand::Right => 1,
        }
    }

    /// `-1.0` for the left hand, `+1.0` for the right hand: the sign of the
    /// X coordinate of things on that side of the body.
    pub fn side(self) -> f32 {
        match self {
            Hand::Left => -1.0,
            Hand::Right => 1.0,
        }
    }
}

/// A digital (pressed or not) control on a controller.
///
/// The names describe what the control is, not what one vendor calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControllerButton {
    /// The application menu button.
    Menu,
    /// The system button (the "home" or operating-system button).
    System,
    /// The grip (squeeze) button, or the click of an analogue grip.
    Grip,
    /// Pressing the thumbstick down.
    ThumbstickClick,
    /// Pressing the trackpad down.
    TrackpadClick,
    /// A finger resting on the trackpad.
    TrackpadTouch,
    /// The Bluetooth pairing button (usually hidden, for example in the
    /// battery compartment).
    Pairing,
}

impl ControllerButton {
    /// Every button, in a fixed order.
    pub const ALL: [ControllerButton; 7] = [
        ControllerButton::Menu,
        ControllerButton::System,
        ControllerButton::Grip,
        ControllerButton::ThumbstickClick,
        ControllerButton::TrackpadClick,
        ControllerButton::TrackpadTouch,
        ControllerButton::Pairing,
    ];

    /// A short lower-case name, for printing.
    pub fn name(self) -> &'static str {
        match self {
            ControllerButton::Menu => "menu",
            ControllerButton::System => "system",
            ControllerButton::Grip => "grip",
            ControllerButton::ThumbstickClick => "thumbstick-click",
            ControllerButton::TrackpadClick => "trackpad-click",
            ControllerButton::TrackpadTouch => "trackpad-touch",
            ControllerButton::Pairing => "pairing",
        }
    }

    fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

/// A set of [`ControllerButton`]s (the ones currently held, for example).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ButtonSet(u32);

impl ButtonSet {
    /// The empty set.
    pub const EMPTY: ButtonSet = ButtonSet(0);

    /// Whether `button` is in the set.
    pub fn contains(self, button: ControllerButton) -> bool {
        self.0 & button.bit() != 0
    }

    /// Adds `button`.
    pub fn insert(&mut self, button: ControllerButton) {
        self.0 |= button.bit();
    }

    /// Removes `button`.
    pub fn remove(&mut self, button: ControllerButton) {
        self.0 &= !button.bit();
    }

    /// The set with `button` added or removed according to `present`.
    pub fn with(mut self, button: ControllerButton, present: bool) -> Self {
        if present {
            self.insert(button);
        } else {
            self.remove(button);
        }
        self
    }

    /// Whether the set is empty.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The buttons in the set, in the order of [`ControllerButton::ALL`].
    pub fn iter(self) -> impl Iterator<Item = ControllerButton> {
        ControllerButton::ALL.into_iter().filter(move |b| self.contains(*b))
    }

    /// The buttons that are in exactly one of the two sets.
    pub fn changed(self, other: ButtonSet) -> ButtonSet {
        ButtonSet(self.0 ^ other.0)
    }
}

/// The state of a controller's buttons and axes at one moment.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ControllerInput {
    /// Buttons currently held (or touched, for [`ControllerButton::TrackpadTouch`]).
    pub buttons: ButtonSet,
    /// How far the trigger is pulled, 0 (released) to 1 (fully pulled).
    pub trigger: f32,
    /// How firmly the grip is squeezed, 0 to 1, for controllers with an
    /// analogue grip; `None` when the grip is only a button.
    pub grip: Option<f32>,
    /// Thumbstick deflection, each axis -1 to 1 (+X right, +Y away from the
    /// user, if the driver knows the device's sign convention).
    pub thumbstick: Vec2,
    /// Finger position on the trackpad, each axis -1 to 1, or `None` when
    /// nothing touches it (or the controller has no trackpad).
    pub trackpad: Option<Vec2>,
}

impl ControllerInput {
    /// Whether `other` differs from `self` by more than noise: any button
    /// changed, the trackpad was touched or released, or an analogue value
    /// moved by more than `deadband` (in the -1..1 or 0..1 units above).
    pub fn differs_from(&self, other: &ControllerInput, deadband: f32) -> bool {
        let moved = |a: f32, b: f32| (a - b).abs() > deadband;
        let moved2 = |a: Vec2, b: Vec2| moved(a.x, b.x) || moved(a.y, b.y);
        self.buttons != other.buttons
            || moved(self.trigger, other.trigger)
            || match (self.grip, other.grip) {
                (Some(a), Some(b)) => moved(a, b),
                (None, None) => false,
                _ => true,
            }
            || moved2(self.thumbstick, other.thumbstick)
            || match (self.trackpad, other.trackpad) {
                (Some(a), Some(b)) => moved2(a, b),
                (None, None) => false,
                _ => true,
            }
    }
}

/// A battery reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryLevel {
    /// The value as the device reported it.
    pub raw: u8,
    /// The driver's interpretation of `raw` as a percentage (0 to 100), or
    /// `None` when it cannot interpret it.
    pub percent: Option<u8>,
}

/// Something a running controller reported.
#[derive(Debug, Clone, PartialEq)]
pub enum ControllerEvent {
    /// The buttons or axes changed (by more than the driver's noise
    /// threshold); carries the complete new state.
    Input(ControllerInput),
    /// A calibrated motion sample, in the controller's own frame.
    Imu(ImuSample),
    /// The battery reading changed.
    Battery(BatteryLevel),
    /// A status or command-reply report the driver recognises but does not
    /// interpret further.
    Status {
        /// The raw report, report number first.
        report: Vec<u8>,
    },
    /// A report the driver did not recognise.
    Unknown {
        /// The raw report, report number first.
        report: Vec<u8>,
    },
}

/// One tracking LED on a controller, for optical (positional) tracking.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackingLed {
    /// Position in the controller's frame, in metres.
    pub position: Vec3,
    /// Unit vector in the controller's frame in which the LED shines most
    /// brightly.
    pub normal: Vec3,
}

/// Identification of a controller.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ControllerIdentity {
    /// Which hand it is made for, if known.
    pub hand: Option<Hand>,
    /// Human-readable model name.
    pub model_name: String,
    /// Name the operating system reports for the device.
    pub device_name: String,
    /// Serial number (empty if unknown).
    pub serial: String,
    /// Firmware revision, if the driver could read it.
    pub firmware_revision: Option<u32>,
}

/// Everything a controller knows about itself from the factory.
///
/// Poses, LED positions and normals are in the controller's own reference
/// frame, converted into the crate-wide convention (+X right, +Y up, -Z
/// forward); which physical direction of the controller each axis points to
/// is driver specific. The mixing matrices and biases of the inertial
/// sensors apply to raw readings in the sensor's own axes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ControllerCalibration {
    /// Identification.
    pub identity: ControllerIdentity,
    /// Calibrated inertial sensors.
    pub inertial_sensors: Vec<InertialSensorCalibration>,
    /// Tracking LEDs, in stored order.
    pub leds: Vec<TrackingLed>,
}

impl ControllerCalibration {
    /// The calibration of one inertial sensor, if present.
    pub fn inertial_sensor(&self, kind: InertialSensorKind) -> Option<&InertialSensorCalibration> {
        self.inertial_sensors.iter().find(|s| s.kind == kind)
    }
}

/// A connected motion controller.
///
/// The usual order of use is: [`read_calibration`](Controller::read_calibration),
/// [`start`](Controller::start), repeated calls to
/// [`poll_events`](Controller::poll_events), then [`stop`](Controller::stop).
pub trait Controller {
    /// Human-readable model name.
    fn model_name(&self) -> &str;

    /// Which hand the controller is made for, if known.
    fn hand(&self) -> Option<Hand>;

    /// Reads the factory calibration from the device (or returns the copy
    /// read earlier).
    fn read_calibration(&mut self) -> HmdResult<ControllerCalibration>;

    /// Asks the controller to send its input and motion reports.
    fn start(&mut self) -> HmdResult<()>;

    /// Waits up to `timeout` for input and appends everything that arrived to
    /// `events`. Returns the number of events appended (0 on timeout).
    fn poll_events(
        &mut self,
        timeout: Duration,
        events: &mut Vec<ControllerEvent>,
    ) -> HmdResult<usize>;

    /// Ends the session with the controller (the default does nothing; the
    /// device is closed when the driver is dropped).
    fn stop(&mut self) -> HmdResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_sets_hold_buttons() {
        let mut set = ButtonSet::EMPTY;
        assert!(set.is_empty());
        set.insert(ControllerButton::Menu);
        set.insert(ControllerButton::TrackpadTouch);
        assert!(set.contains(ControllerButton::Menu));
        assert!(!set.contains(ControllerButton::System));
        assert_eq!(
            set.iter().collect::<Vec<_>>(),
            vec![ControllerButton::Menu, ControllerButton::TrackpadTouch]
        );
        let other = set.with(ControllerButton::Menu, false).with(ControllerButton::Grip, true);
        assert_eq!(
            set.changed(other).iter().collect::<Vec<_>>(),
            vec![ControllerButton::Menu, ControllerButton::Grip]
        );
        // Every button has its own bit.
        let all = ControllerButton::ALL
            .iter()
            .fold(ButtonSet::EMPTY, |s, b| s.with(*b, true));
        assert_eq!(all.iter().count(), ControllerButton::ALL.len());
    }

    #[test]
    fn input_changes_beyond_the_deadband_are_noticed() {
        let base = ControllerInput {
            trigger: 0.5,
            thumbstick: Vec2::new(0.1, -0.2),
            ..Default::default()
        };
        let mut jitter = base;
        jitter.trigger += 0.004;
        jitter.thumbstick.x -= 0.004;
        assert!(!base.differs_from(&jitter, 0.01));
        let mut moved = base;
        moved.thumbstick.y += 0.05;
        assert!(base.differs_from(&moved, 0.01));
        let mut touched = base;
        touched.trackpad = Some(Vec2::ZERO);
        assert!(base.differs_from(&touched, 0.01));
        let mut pressed = base;
        pressed.buttons.insert(ControllerButton::System);
        assert!(base.differs_from(&pressed, 0.01));
        let mut grip = base;
        grip.grip = Some(0.0);
        assert!(base.differs_from(&grip, 0.01));
    }

    #[test]
    fn hands_have_sides() {
        assert_eq!(Hand::Left.side(), -1.0);
        assert_eq!(Hand::Right.index(), 1);
    }
}
