//! Driver for the Windows Mixed Reality protocol family: headsets and their motion
//! controllers. Every model of the family is described by its headset profile
//! (`codebrix_hmd_profile`); this crate holds the family's procedures and never names a
//! model.
//!
//! A Windows Mixed Reality headset shows up as two USB HID devices: the
//! Microsoft "HoloLens Sensors" device (motion sensor, configuration storage)
//! and a model-specific companion (control) device, for example a wear sensor,
//! lens-separation dial and volume buttons. [`WmrHeadset`] drives both as the profile
//! says ([`control`]: the control device's report map and command lists) and
//! implements [`codebrix_hmd_core::Headset`].
//!
//! The head-tracking cameras are driven by [`camera::WmrCameras`] (through the USB
//! video interface; the reference driver's bulk path is not implemented), the Bluetooth
//! motion controllers and their LED sync by [`controller`].
//!
//! The protocol knowledge comes from Monado (BSL-1.0; each ported file says what it
//! took, THIRD-PARTY-NOTICES.txt lists all of it). Where the model this code was
//! developed on (the Samsung HMD Odyssey of 2017) was found to differ from the reference,
//! the difference is a fact of that model's profile and the code that consumes it says
//! what it does with it. The comments say how each fact is known: from the reference,
//! observed on the hardware (the development recordings of one Samsung HMD Odyssey and its
//! two controllers, which are not part of this repository), inferred (with what would
//! confirm it), or chosen by this code.
//!
//! # Where things come from
//!
//! What a sibling model of the family would change lives in its headset profile (see
//! `specs/headset-profile-schema.md`): device identifiers, the control device's report
//! map and command lists, the camera metadata layout and controller-frame cycle, the
//! controller identifiers, button bits and battery scale. Calibration (lens optics,
//! motion-sensor and camera extrinsics, the controllers' LED positions) is read from each
//! device. What stays in this code is the family's protocol: report layouts, the
//! configuration read-out, the firmware exchange, the timesync packet.
//!
//! # Modules, in reading order
//!
//! * [`protocol`]: the HoloLens Sensors device's reports (motion samples, debug text,
//!   the configuration header) and their decoders;
//! * `readout.rs` and [`config_key`]: reading the configuration block out of the sensor
//!   device and de-obfuscating its JSON;
//! * [`config`]: the stored calibration (displays and lens distortion, inertial sensors,
//!   cameras), the headset's native axes and their conversion into the core axes;
//! * [`control`]: the companion device's reports, decoded by the profile's report map;
//! * `device.rs`: [`WmrHeadset`], the headset driver over both HID devices, and the
//!   sensor clock's relation to the host clock;
//! * [`camera`]: the tracking cameras (USB video frames, the metadata row, the room and
//!   controller frames, exposure commands, frame timing) and [`camera::auto_exposure`];
//! * [`controller`]: the Bluetooth motion controllers: [`controller::protocol`] (their
//!   reports), [`controller::firmware`] (the firmware exchange), [`controller::config`]
//!   (their calibration and LEDs), [`controller::models`], [`controller::led`] (the LED
//!   sync with the camera frames) and [`controller::release`] (handing the LED rings back
//!   at the end).

#![warn(missing_docs)]

pub mod camera;
pub mod config;
pub mod config_key;
pub mod control;
pub mod controller;
mod device;
pub mod protocol;
mod readout;

pub use device::{ActivationOutcome, ActivationReport, RawSensorReport, WmrHeadset, check_family};
pub use codebrix_hmd_hidraw::{DeclaredReport, ReportKind, declared_reports};
pub use readout::ConfigBlock;

/// Reads the host's `CLOCK_MONOTONIC` in nanoseconds: the clock of
/// [`CameraFrame::host_arrival_ns`](codebrix_hmd_core::CameraFrame::host_arrival_ns)
/// and of [`WmrHeadset::device_clock`].
pub use codebrix_hmd_v4l2::monotonic_ns;
