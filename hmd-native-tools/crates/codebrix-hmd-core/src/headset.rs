//! The trait every headset driver implements.

use std::time::Duration;

use crate::calibration::HeadsetCalibration;
use crate::error::HmdResult;
use crate::imu::ImuSample;
use crate::lens::LensSeparationScale;

/// Something a running headset reported.
#[derive(Debug, Clone, PartialEq)]
pub enum HeadsetEvent {
    /// A calibrated motion sample.
    Imu(ImuSample),
    /// The proximity sensor (is the headset being worn?) reported a new
    /// value. `raw` is the device's own reading; `near` is the driver's
    /// interpretation of it.
    Proximity {
        /// Whether something is close to the sensor.
        near: bool,
        /// Raw value as reported by the device.
        raw: u8,
    },
    /// The interpupillary-distance (lens separation) setting reported a new
    /// value, in device units. [`Headset::lens_separation_scale`] says how
    /// to convert it to a distance.
    Ipd {
        /// Raw value as reported by the device.
        raw: u16,
    },
    /// A button on the headset changed state.
    Button {
        /// Which button.
        button: HeadsetButton,
        /// Whether it is now held down.
        pressed: bool,
    },
    /// A device status report the driver does not interpret further.
    Status {
        /// The raw report, report number first.
        report: Vec<u8>,
    },
    /// A debug text message from the headset firmware.
    DebugText {
        /// The message.
        text: String,
    },
    /// A report the driver did not recognise.
    Unknown {
        /// Which part of the headset sent it (driver specific name).
        source: &'static str,
        /// The raw report, report number first.
        report: Vec<u8>,
    },
}

/// A button on the headset itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeadsetButton {
    /// Volume up.
    VolumeUp,
    /// Volume down.
    VolumeDown,
}

/// A connected headset.
///
/// The usual order of use is: [`read_calibration`](Headset::read_calibration),
/// [`start_sensors`](Headset::start_sensors), then repeated calls to
/// [`poll_events`](Headset::poll_events).
pub trait Headset {
    /// Human-readable model name (for example "Samsung HMD Odyssey").
    fn model_name(&self) -> &str;

    /// Reads the factory calibration from the device (or returns the copy
    /// read earlier). Some headsets can only answer this before
    /// [`start_sensors`](Headset::start_sensors) is called.
    fn read_calibration(&mut self) -> HmdResult<HeadsetCalibration>;

    /// Switches the motion sensors on.
    fn start_sensors(&mut self) -> HmdResult<()>;

    /// Waits up to `timeout` for input and appends everything that arrived to
    /// `events`. Returns the number of events appended (0 on timeout).
    fn poll_events(
        &mut self,
        timeout: Duration,
        events: &mut Vec<HeadsetEvent>,
    ) -> HmdResult<usize>;

    /// Switches the displays on or off, where the model has such a command.
    /// Some models need none: the Samsung HMD Odyssey (2017) lights its panels
    /// whenever the computer sends a video signal, and whether the command its
    /// driver sends changes anything is unknown (`codebrix_hmd_wmr`'s
    /// `WmrHeadset`).
    fn set_screens_on(&mut self, on: bool) -> HmdResult<()>;

    /// How the raw value of [`HeadsetEvent::Ipd`] maps to the distance
    /// between the lenses, or `None` if the headset has no such setting or
    /// the driver does not know the mapping (the default).
    fn lens_separation_scale(&self) -> Option<LensSeparationScale> {
        None
    }
}
