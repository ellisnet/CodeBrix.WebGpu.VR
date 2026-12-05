// Adapted from Monado (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, files in src/xrt/drivers/wmr/:
//   wmr_prober.c (wmr_find_bt_controller_pair, classify_and_assign_controller,
//     is_left, is_right, wmr_create_bt_controller): Copyright 2020-2021,
//     N Madsen; Copyright 2020-2026, Collabora, Ltd.
//   wmr_bt_controller.c (read_packets, send_bytes, read_sync): Copyright
//     2020-2021, N Madsen; Copyright 2020-2021, Collabora, Ltd.; Copyright
//     2020-2023, Jan Schmidt.
//   wmr_controller_base.c (receive_bytes, wmr_controller_base_init,
//     wmr_controller_base_handle_imu_sample) and wmr_controller_og.c
//     (handle_input_packet): Copyright 2020-2021, N Madsen; Copyright
//     2020-2023, Collabora, Ltd.; Copyright 2020-2023, Jan Schmidt.
// All licensed under the Boost Software License 1.0 (BSL-1.0); see
// THIRD-PARTY-NOTICES.txt in the workspace root.

//! Driver for Windows Mixed Reality motion controllers connected over
//! Bluetooth.
//!
//! Each controller is a Bluetooth HID device of its own, found through hidraw by the
//! identifiers its headset profile accepts (`controllers.models`; on the Samsung HMD
//! Odyssey vendor 045e, product 065d or 065b); [`find_controllers`] lists them and
//! tells left from right by the device name. [`WmrController`] implements
//! [`codebrix_hmd_core::Controller`]: it reads the firmware information and
//! calibration over the controller's own connection, switches its reports on
//! and decodes them.
//!
//! # Ported versus discovered
//!
//! Everything in [`protocol`], [`firmware`] and [`config`] follows Monado; the
//! LED sync in [`led`] follows Jan Schmidt's Monado branch (see THIRD-PARTY-NOTICES.txt).
//! On the Samsung HMD Odyssey (2017) controllers (product 065d, firmware
//! revision 0x006bb2c4 as read from block 0 of both development controllers,
//! 32 LEDs, 200 motion samples per second) the input layout
//! was found to match; three things differ and are handled here: the
//! battery byte runs from 0 to 255, the first status report after the start
//! commands carries a stale timestamp ([`TimestampGuard`]), and the
//! thumbstick rests off centre ([`ThumbstickConfig`]). The controllers
//! connect over Bluetooth by themselves when switched on with their Windows
//! button, once paired and trusted (a connection started from the host times out).
//!
//! Neighbours: [`codebrix_hmd_core::Controller`] is the interface; the LED positions read
//! here feed `codebrix_hmd_constellation` (LED tracking) through `codebrix_hmd_tracking`, which also
//! drives the LED sync ([`led::LedControl`]).
//! Where this driver departs from Monado it does so only to be more
//! tolerant (status reports of another length are still decoded but counted,
//! names that merely contain "left" or "right" are accepted, missing
//! calibration sections are warnings) and to never wait without a deadline.
//! [`ControllerCounters`], [`WmrController::exchange_log`] and the raw
//! report capture ([`WmrController::keep_raw_reports`]) exist to show where
//! the real controllers differ.
//!
//! # The order of things on the link
//!
//! Every command is a 64-byte output report 0x06 written to the controller's hidraw
//! node; the controller answers on the same node, between its status reports. In order
//! (the order is the reference's; the clock reset is its LED-sync branch's):
//!
//! 1. [`Controller::read_calibration`]: queued input is thrown away; re-initialise
//!    (`06 00`) and quiesce/restart (`06 04 c1 02`), each answered by a 0x06 reply;
//!    then firmware blocks 0 (revision, calibration size), 3 (serial number) and 2 (the
//!    obfuscated calibration JSON), see [`firmware`];
//! 2. [`Controller::start`]: queued input is thrown away again; with an LED sync handed
//!    over ([`WmrController::set_led_control`]) the controller's clock is reset
//!    (`06 21`, answered by 0x06), so that the status reports' timestamps are the clock
//!    the timesyncs are written in; then status reports on (`06 03 01 00 02`) and motion
//!    sensor on (`06 03 02 e1 02`), neither answered. Status reports (0x01) then arrive
//!    at about 200 per second; the first one carries a stale timestamp
//!    ([`TimestampGuard`]);
//! 3. while running, after each read of reports at most one LED packet goes out: a
//!    timesync (0x03) or a keepalive (0x05), see [`led::LedSyncDriver`];
//! 4. at the end, the release ([`release`]).
//!
//! When the driver stops using a controller ([`Controller::stop`], dropping the driver,
//! or [`release::request_release_all`] when the process is ending), it hands the LED ring
//! back to the controller ([`release`]; without that the ring stayed lit brightly after
//! a program ended, until the controller was switched off).
//!
//! Haptics (vibration) are not implemented: Monado declares a haptic output
//! for these controllers but never sends anything to it, so the command is
//! not known.

pub mod config;
pub mod firmware;
pub mod led;
pub mod models;
pub mod protocol;
pub mod release;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec2;
use codebrix_hmd_core::{
    Controller, ControllerButton, ControllerCalibration, ControllerEvent, ControllerIdentity,
    ControllerInput, Hand, HmdError, HmdResult, ImuSample,
};
use codebrix_hmd_hidraw::HidDevice;
pub use codebrix_hmd_hidraw::{BUS_BLUETOOTH, BUS_USB, HidDeviceInfo};
use codebrix_hmd_profile::{ControllerCalibrationProcedure, ControllerCalibrationSource, HeadsetProfile};

use self::config::WmrControllerConfig;
use self::firmware::{ControllerConfigBlock, ExchangeLog, FirmwareInfo, FirmwareTiming};
use self::led::{CLOCK_RESET_COMMAND, LedControl, LedSyncCounters, LedSyncDriver, ReleaseTimesync};
use self::models::{ControllerDecoding, WmrControllerModel, controller_models};
use self::protocol::{
    COMMAND_SIZE, IMU_ON_COMMAND, LEFT_PRODUCT_NAME, LedSyncStatus, MAX_REPORT_SIZE, OgInputReport,
    RIGHT_PRODUCT_NAME, STATUS_ENABLE_COMMAND, STATUS_REPORT, TimestampGuard, firmware as fw, firmware_command,
};
use self::release::{
    LedRelease, LinkFailed, RELEASE_BOUND, RELEASE_CONFIRM_WINDOW, RELEASE_INTENSITY, RELEASE_REPLY_TIMEOUT,
    ReleaseOutcome, ReleaseResult,
};
pub use crate::readout::ReportIo;

/// Most reports taken in one [`Controller::poll_events`] call.
const MAX_REPORTS_PER_POLL: usize = 64;
/// Most raw reports kept until [`WmrController::take_raw_reports`] is called.
const MAX_RAW_REPORTS: usize = 65_536;
/// Default noise threshold for [`ControllerEvent::Input`] (thumbstick values
/// are 12-bit and jitter by a count or two).
pub const DEFAULT_INPUT_DEADBAND: f32 = 0.02;

/// How thumbstick readings are centred.
///
/// Observed on the two development Samsung HMD Odyssey controllers (the
/// median untouched reading of each recorded development session, scaled
/// as [`OgInputReport::input`]): an untouched stick rests off zero, the left at
/// x +0.03 to +0.08, y -0.01 to +0.06, the right at x -0.01 to +0.02, y +0.08
/// to +0.12; each stick's rest moves by a few hundredths from session to
/// session, so it is learnt at every start, never stored. The
/// driver learns that rest offset from the first reports after
/// [`Controller::start`] if the stick is untouched then (the readings stay
/// within [`ThumbstickConfig::rest_spread`] of each other, within
/// [`ThumbstickConfig::max_rest_offset`] of zero, stick not pressed),
/// subtracts it (stretching each side of each axis so the ends stay at -1
/// and 1), and reads anything within [`ThumbstickConfig::dead_zone`] of the
/// centre as zero, rescaling the rest so full deflection still reaches 1.
/// There is no range calibration: in one recording the right stick's
/// full "down" reached only -0.70, but in the recorded game sessions both
/// sticks reached -1 and +1 on both axes; [`WmrController::thumbstick_extremes`]
/// records the extremes seen so a calibration could be derived.
///
/// The default values (`ThumbstickConfig::default()`) are chosen, not derived
/// from a measurement, to cover the rests above: dead zone 0.06, rest spread
/// 0.03, largest rest offset 0.2, learning over 40 reports (0.2 s) and giving
/// up after 1000 (5 s).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThumbstickConfig {
    /// Radius around the centre read as zero.
    pub dead_zone: f32,
    /// Learn the rest offset at the start.
    pub learn_rest_offset: bool,
    /// Largest spread (per axis) of the readings over the learning window.
    pub rest_spread: f32,
    /// Largest rest offset accepted (per axis).
    pub max_rest_offset: f32,
    /// Reports in the learning window (40: 0.2 s).
    pub learning_reports: usize,
    /// Reports after which learning gives up (1000: 5 s).
    pub learning_limit: u64,
}

impl Default for ThumbstickConfig {
    fn default() -> Self {
        Self {
            dead_zone: 0.06,
            learn_rest_offset: true,
            rest_spread: 0.03,
            max_rest_offset: 0.2,
            learning_reports: 40,
            learning_limit: 1000,
        }
    }
}

/// The thumbstick's centring state.
#[derive(Debug, Clone, Default)]
struct Stick {
    config: ThumbstickConfig,
    offset: Option<Vec2>,
    window: Vec<Vec2>,
    seen: u64,
    extremes: Option<(Vec2, Vec2)>,
}

impl Stick {
    fn restart_learning(&mut self) {
        self.offset = None;
        self.window.clear();
        self.seen = 0;
    }

    /// Centres one raw reading (each axis -1 to 1).
    fn centre(&mut self, raw: Vec2, pressed: bool) -> Vec2 {
        self.extremes = Some(match self.extremes {
            None => (raw, raw),
            Some((lo, hi)) => (lo.min(raw), hi.max(raw)),
        });
        let c = self.config;
        if c.learn_rest_offset && self.offset.is_none() && self.seen < c.learning_limit {
            self.seen += 1;
            if pressed || raw.abs().max_element() > c.max_rest_offset {
                self.window.clear();
            } else {
                self.window.push(raw);
                if self.window.len() >= c.learning_reports.max(1) {
                    let lo = self.window.iter().fold(Vec2::splat(f32::INFINITY), |a, b| a.min(*b));
                    let hi = self.window.iter().fold(Vec2::splat(f32::NEG_INFINITY), |a, b| a.max(*b));
                    if (hi - lo).max_element() <= c.rest_spread {
                        self.offset = Some(self.window.iter().copied().sum::<Vec2>() / self.window.len() as f32);
                    }
                    self.window.clear();
                }
            }
        }
        // Remove the offset, stretching each side so the ends stay at -1 and 1.
        let o = self.offset.unwrap_or(Vec2::ZERO);
        let side = |v: f32, o: f32| if v >= o { (v - o) / (1.0 - o).max(1e-3) } else { (v - o) / (1.0 + o).max(1e-3) };
        let v = Vec2::new(side(raw.x, o.x), side(raw.y, o.y));
        let r = v.length();
        if r <= c.dead_zone || r == 0.0 {
            return Vec2::ZERO;
        }
        let scaled = v * ((r - c.dead_zone) / (1.0 - c.dead_zone).max(1e-3) / r);
        scaled.clamp(Vec2::splat(-1.0), Vec2::splat(1.0))
    }
}

/// A controller found among the hidraw devices (not yet opened).
#[derive(Debug, Clone)]
pub struct FoundController {
    /// The hidraw device.
    pub device: HidDeviceInfo,
    /// Its model (from the profile).
    pub model: WmrControllerModel,
    /// Which hand, from the device name, if it says.
    pub hand: Option<Hand>,
}

/// Which hand a device name belongs to.
///
/// Monado accepts exactly [`LEFT_PRODUCT_NAME`] and [`RIGHT_PRODUCT_NAME`];
/// as a fallback (not from Monado) a name containing "left" or "right"
/// (either case, but not both) is accepted too.
pub fn hand_from_name(name: &str) -> Option<Hand> {
    match name.trim() {
        LEFT_PRODUCT_NAME => return Some(Hand::Left),
        RIGHT_PRODUCT_NAME => return Some(Hand::Right),
        _ => {}
    }
    let lower = name.to_ascii_lowercase();
    match (lower.contains("left"), lower.contains("right")) {
        (true, false) => Some(Hand::Left),
        (false, true) => Some(Hand::Right),
        _ => None,
    }
}

/// The accepted controllers among `devices`: Bluetooth HID devices with the
/// identifiers of one of `models`, in the models' order (a model's own controllers
/// first when the profile lists them first, as Monado prefers the Odyssey's).
pub fn controllers_among(devices: &[HidDeviceInfo], models: &[WmrControllerModel]) -> Vec<FoundController> {
    let rank = |d: &HidDeviceInfo| models.iter().position(|m| m.vendor_id == d.vendor_id && m.product_id == d.product_id);
    let mut found: Vec<(usize, FoundController)> = devices
        .iter()
        .filter(|d| d.bus == BUS_BLUETOOTH)
        .filter_map(|d| {
            rank(d).map(|r| (r, FoundController { device: d.clone(), model: models[r].clone(), hand: hand_from_name(&d.name) }))
        })
        .collect();
    found.sort_by_key(|(r, _)| *r);
    found.into_iter().map(|(_, c)| c).collect()
}

/// Lists the connected controllers the profile accepts.
pub fn find_controllers(profile: &HeadsetProfile) -> HmdResult<Vec<FoundController>> {
    let models = controller_models(profile)?;
    Ok(controllers_among(&codebrix_hmd_hidraw::enumerate()?, &models))
}

/// Lists every hidraw device, on any bus, whose vendor is one of the vendors of the
/// controller models the profile accepts (for diagnostics: shows controllers with
/// unexpected product identifiers too).
pub fn controller_vendor_hid_devices(profile: &HeadsetProfile) -> HmdResult<Vec<HidDeviceInfo>> {
    let models = controller_models(profile)?;
    Ok(codebrix_hmd_hidraw::enumerate()?
        .into_iter()
        .filter(|d| models.iter().any(|m| m.vendor_id == d.vendor_id))
        .collect())
}

/// Direction of a raw report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawDirection {
    /// Read from the controller.
    FromDevice,
    /// Written to the controller.
    ToDevice,
    /// A write to the controller failed: the bytes are the OS error number (one byte, 0
    /// when unknown). Logged so that a link failure can be traced: a failed write, its
    /// errno and the moment, beside the reports before it. (Observed: the Bluetooth link
    /// of one of the development controllers failed twice during play, and when one
    /// controller's link died the other's report rate fell from about 200 to about 70 a
    /// second; the cause was not found.)
    WriteError,
}

/// The first line of a raw report file (`hmd-tool controllers --raw`, and
/// the demo's `--record`): what the columns are.
pub const RAW_REPORTS_HEADER: &str =
    "# hmd-tool controllers raw reports: host CLOCK_MONOTONIC ns, controller, in|out, length, bytes (report number first)";

/// One line of a raw report file for `report` of the controller labelled
/// `label` (`Left` or `Right`, padded to 5 characters), without the newline.
pub fn raw_report_line(report: &RawControllerReport, label: &str) -> String {
    let direction = match report.direction {
        RawDirection::FromDevice => "in",
        RawDirection::ToDevice => "out",
        RawDirection::WriteError => "err",
    };
    let bytes: Vec<String> = report.bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{} {label:>5} {direction} {} {}", report.host_ns, report.bytes.len(), bytes.join(" "))
}

/// A report exactly as read from or written to the controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawControllerReport {
    /// Host `CLOCK_MONOTONIC` time in nanoseconds (just after the read, just
    /// before the write).
    pub host_ns: u64,
    /// Direction.
    pub direction: RawDirection,
    /// The report, report number first.
    pub bytes: Vec<u8>,
}

/// Counts of what the controller sent since it was opened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ControllerCounters {
    /// Status (input and motion) reports decoded.
    pub status_reports: u64,
    /// Of those, how many did not have the 44-byte payload Monado expects.
    pub length_mismatches: u64,
    /// Status reports too short to decode.
    pub undecodable: u64,
    /// Replies to firmware commands seen while streaming.
    pub command_replies: u64,
    /// Reports with any other report number.
    pub unknown_reports: u64,
    /// Status reports whose timestamp was implausible (their motion sample
    /// is dropped; see [`TimestampGuard`]).
    pub rejected_timestamps: u64,
}

/// Turns reports into events (no device involved): what [`WmrController`]
/// does with every report it reads, also usable on reports read back from a
/// file (`hmd-tool controllers --raw`), so that a recorded session can be
/// replayed through exactly the same decoding.
#[derive(Debug, Clone, Default)]
pub struct ReportDecoder {
    decoding: ControllerDecoding,
    config: WmrControllerConfig,
    clock: TimestampGuard,
    stick: Stick,
    emitted_input: Option<ControllerInput>,
    last_battery: Option<u8>,
    deadband: f32,
    counters: ControllerCounters,
    last_report: Option<OgInputReport>,
    first_length_mismatch: Option<Vec<u8>>,
}

impl ReportDecoder {
    /// A decoder for a model decoded as `decoding` says (from the profile, see
    /// [`WmrControllerModel::decoding`]) without a calibration (motion samples are then
    /// only scaled and turned into core axes), with the default input deadband.
    pub fn new(decoding: ControllerDecoding) -> Self {
        Self { decoding, deadband: DEFAULT_INPUT_DEADBAND, ..Default::default() }
    }

    /// A decoder that calibrates motion samples with `config`.
    pub fn with_config(decoding: ControllerDecoding, config: WmrControllerConfig) -> Self {
        Self { config, ..Self::new(decoding) }
    }

    /// What was decoded so far.
    pub fn counters(&self) -> ControllerCounters {
        self.counters
    }

    /// Decodes one report (report number first) into `events`.
    pub fn handle(&mut self, report: &[u8], events: &mut Vec<ControllerEvent>) {
        let Some(&id) = report.first() else { return };
        match id {
            STATUS_REPORT => match OgInputReport::decode(report) {
                Ok(decoded) => self.handle_status(report, decoded, events),
                Err(_) => {
                    self.counters.undecodable += 1;
                    events.push(ControllerEvent::Unknown { report: report.to_vec() });
                }
            },
            fw::RESPONSE_READ_BLOCK | fw::RESPONSE_COMMAND => {
                self.counters.command_replies += 1;
                events.push(ControllerEvent::Status { report: report.to_vec() });
            }
            _ => {
                self.counters.unknown_reports += 1;
                events.push(ControllerEvent::Unknown { report: report.to_vec() });
            }
        }
    }

    fn handle_status(&mut self, raw: &[u8], report: OgInputReport, events: &mut Vec<ControllerEvent>) {
        self.counters.status_reports += 1;
        if !report.has_expected_length() {
            self.counters.length_mismatches += 1;
            self.first_length_mismatch.get_or_insert_with(|| raw.to_vec());
        }
        let mut input = report.input(&self.decoding.buttons);
        input.thumbstick = self.stick.centre(input.thumbstick, input.buttons.contains(ControllerButton::ThumbstickClick));
        if self.emitted_input.is_none_or(|e| e.differs_from(&input, self.deadband)) {
            self.emitted_input = Some(input);
            events.push(ControllerEvent::Input(input));
        }
        if self.last_battery != Some(report.battery) {
            self.last_battery = Some(report.battery);
            events.push(ControllerEvent::Battery(report.battery_level(self.decoding.battery_raw_full)));
        }
        let rejected_before = self.clock.rejected();
        match self.clock.accept(report.timestamp_ticks) {
            Some(timestamp_ns) => events.push(ControllerEvent::Imu(ImuSample {
                timestamp_ns,
                accel: self.config.calibrate_accel(report.accel_raw()),
                gyro: self.config.calibrate_gyro(report.gyro_raw()),
            })),
            // (Not counted while the clock is being anchored at the start.)
            None => self.counters.rejected_timestamps += self.clock.rejected() - rejected_before,
        }
        self.last_report = Some(report);
    }
}

/// The hidraw connection (or a scripted link in tests), optionally recording every report.
struct Link {
    device: Box<dyn ReportIo + Send>,
    /// The kept reports, oldest first: a ring (a full buffer drops its oldest report in constant
    /// time; it used to be a `Vec` whose `remove(0)` moved all 65,535 others for every report).
    raw: Option<VecDeque<RawControllerReport>>,
    raw_discarded: u64,
    /// Writes that failed.
    write_errors: u64,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link").field("raw_discarded", &self.raw_discarded).field("write_errors", &self.write_errors).finish_non_exhaustive()
    }
}

impl Link {
    fn record(&mut self, direction: RawDirection, bytes: &[u8]) {
        if let Some(raw) = &mut self.raw {
            if raw.len() >= MAX_RAW_REPORTS {
                raw.pop_front();
                self.raw_discarded += 1;
            }
            raw.push_back(RawControllerReport { host_ns: crate::monotonic_ns(), direction, bytes: bytes.to_vec() });
        }
    }
}

impl ReportIo for Link {
    fn write_report(&mut self, report: &[u8]) -> std::io::Result<usize> {
        self.record(RawDirection::ToDevice, report);
        let result = self.device.write_report(report);
        if let Err(e) = &result {
            self.record(RawDirection::WriteError, &[e.raw_os_error().unwrap_or(0).clamp(0, 255) as u8]);
            self.write_errors += 1;
        }
        result
    }

    fn read_report(&mut self, buffer: &mut [u8], timeout: Duration) -> std::io::Result<usize> {
        let size = self.device.read_report(buffer, timeout)?;
        if size > 0 {
            self.record(RawDirection::FromDevice, &buffer[..size]);
        }
        Ok(size)
    }
}

/// A connected Windows Mixed Reality motion controller.
#[derive(Debug)]
pub struct WmrController {
    found: FoundController,
    link: Link,
    timing: FirmwareTiming,
    log: ExchangeLog,
    reinitialised: bool,
    firmware: Option<FirmwareInfo>,
    config_block: Option<ControllerConfigBlock>,
    calibration: Option<ControllerCalibration>,
    decoder: ReportDecoder,
    buffer: Vec<u8>,
    led: Option<Arc<LedControl>>,
    led_state: LedSyncDriver,
    /// [`Controller::start`] succeeded: the controller is in use (and released when this
    /// driver stops using it, see [`release`]).
    started: bool,
    /// The release since the last start, once it ran (it then never runs again until the
    /// next start).
    released: Option<ReleaseOutcome>,
    /// Counted in [`release::held`].
    held: bool,
    /// The release variant chosen for this controller (`None`: [`release::LED_RELEASE_ENV`]
    /// or the default, read when the release runs).
    release_variant: Option<LedRelease>,
}

impl WmrController {
    /// Opens a controller found by [`find_controllers`]. Nothing is sent to
    /// it yet.
    pub fn open(found: &FoundController) -> HmdResult<Self> {
        let device = HidDevice::open(&found.device)?;
        Ok(Self::with_link(found, Box::new(device)))
    }

    /// A controller over another report link than its hidraw device: a scripted controller
    /// in tests and simulations (the module `testing`, with the `testing` feature). Nothing is sent
    /// to it yet.
    pub fn with_link(found: &FoundController, link: Box<dyn ReportIo + Send>) -> Self {
        Self {
            found: found.clone(),
            link: Link { device: link, raw: None, raw_discarded: 0, write_errors: 0 },
            timing: FirmwareTiming::default(),
            log: ExchangeLog::default(),
            reinitialised: false,
            firmware: None,
            config_block: None,
            calibration: None,
            decoder: ReportDecoder::new(found.model.decoding.clone()),
            buffer: vec![0u8; MAX_REPORT_SIZE],
            led: None,
            led_state: LedSyncDriver::default(),
            started: false,
            released: None,
            held: false,
            release_variant: None,
        }
    }

    /// Chooses what the release sends for this controller ([`release`]; `None`: the
    /// variant [`release::LED_RELEASE_ENV`] names, else the default
    /// [`LedRelease::Reinit`]).
    pub fn set_led_release(&mut self, variant: Option<LedRelease>) {
        self.release_variant = variant;
    }

    /// What the release since the last start did, once it ran.
    pub fn last_release(&self) -> Option<&ReleaseOutcome> {
        self.released.as_ref()
    }

    /// Hands the controller's LED ring back to the controller (see [`release`]): after the
    /// last timesync, a last one at the lowest intensity, then (by default) the start-up
    /// commands without the clock reset (re-initialise, quiesce/restart, reports and motion
    /// sensor on), each bounded ([`release::RELEASE_BOUND`] in all); logs one line
    /// ([`release::set_release_reporter`]) and returns what happened. Idempotent: once it
    /// has run, later calls (and [`Controller::stop`], and dropping the driver) send
    /// nothing and return the same outcome, until the controller is started again. Runs by
    /// itself from [`Controller::stop`], from `Drop` when `stop` was not called, and at the
    /// next read of reports after [`release::request_release_all`]; a program calls it
    /// directly only to release a controller it keeps open (as `hmd-tool led-release`
    /// does). After it, reads of reports go on but no timesync or keepalive is sent.
    pub fn release_leds(&mut self) -> ReleaseOutcome {
        if let Some(done) = &self.released {
            return done.clone();
        }
        if !self.started {
            return ReleaseOutcome {
                variant: self.release_variant.unwrap_or_default(),
                result: ReleaseResult::NothingNeeded,
                steps: vec!["the controller was never started".into()],
                took: Duration::ZERO,
            };
        }
        let variant = match self.release_variant {
            Some(v) => v,
            None => LedRelease::from_env().unwrap_or_else(|e| {
                release::report(&format!("warning: {e}; the default ({}) is used", LedRelease::default().name()));
                LedRelease::default()
            }),
        };
        let began = Instant::now();
        let deadline = began + RELEASE_BOUND;
        let mut steps = Vec::new();
        let result = match self.release_steps(variant, deadline, &mut steps) {
            Ok(r) => r,
            Err(LinkFailed(e)) => ReleaseResult::LinkGone(e),
        };
        let outcome = ReleaseOutcome { variant, result, steps, took: began.elapsed() };
        // Recorded before it is reported, so that nothing is ever sent twice.
        self.released = Some(outcome.clone());
        self.let_go();
        release::report(&outcome.line(&self.who()));
        outcome
    }

    /// "left controller", "right controller" or the device's name, for the log.
    fn who(&self) -> String {
        match self.found.hand {
            Some(Hand::Left) => "left controller".into(),
            Some(Hand::Right) => "right controller".into(),
            None => format!("controller \"{}\"", self.found.device.name),
        }
    }

    /// No longer counted as held ([`release::held`]).
    fn let_go(&mut self) {
        if self.held {
            self.held = false;
            release::note_let_go();
        }
    }

    /// The steps of `variant` (see [`LedRelease`]); `Err` when the link failed.
    fn release_steps(&mut self, variant: LedRelease, deadline: Instant, steps: &mut Vec<String>) -> Result<ReleaseResult, LinkFailed> {
        let dim = ReleaseTimesync::Dim { intensity: RELEASE_INTENSITY };
        match variant {
            LedRelease::None => Ok(ReleaseResult::NothingSent),
            LedRelease::Dim => {
                let Some(cmd) = self.release_timesync(dim, deadline, steps)? else {
                    return Ok(ReleaseResult::NothingNeeded);
                };
                let sent = Instant::now();
                let until = deadline.min(sent + RELEASE_CONFIRM_WINDOW);
                let (echoed, _) = self.watch_status(until, |s| s.command_echo == cmd)?;
                if echoed {
                    steps.push(format!("echoed by the controller after {} ms", sent.elapsed().as_millis()));
                    Ok(ReleaseResult::Released)
                } else {
                    steps.push(format!("no echo within {} ms", until.saturating_duration_since(sent).as_millis()));
                    Ok(ReleaseResult::NotAcknowledged)
                }
            }
            LedRelease::ResetSync | LedRelease::OffPacket => {
                let kind = if variant == LedRelease::OffPacket { ReleaseTimesync::Off } else { dim };
                self.release_timesync(kind, deadline, steps)?;
                if !self.release_command(&CLOCK_RESET_COMMAND, "clock reset", deadline, steps)? {
                    return Ok(ReleaseResult::NotAcknowledged);
                }
                // An observation only: the status bytes do not tell the ring's state (see
                // `release`, WHAT THE STATUS BYTES DO NOT TELL).
                let until = deadline.min(Instant::now() + RELEASE_CONFIRM_WINDOW);
                match self.watch_status(until, release::follows_no_timesync)? {
                    (_, Some(s)) => steps.push(format!("observed: its status reports show timesync counter {}", s.ts_counter)),
                    (_, None) => steps.push("observed: no status report came".into()),
                }
                Ok(ReleaseResult::Released)
            }
            LedRelease::Reinit => {
                self.release_timesync(dim, deadline, steps)?;
                let reinit = self.release_command(&firmware_command(fw::CMD_REINIT, 0, 0), "re-initialise", deadline, steps)?;
                let quiesce = self.release_command(&firmware_command(fw::CMD_QUIESCE, 0xc1, 0x02), "quiesce/restart", deadline, steps)?;
                // Reports and motion sensor on again, as before any program touched it
                // (Monado pauses 20 ms between the two).
                self.release_write(&STATUS_ENABLE_COMMAND)?;
                std::thread::sleep(Duration::from_millis(20).min(deadline.saturating_duration_since(Instant::now())));
                self.release_write(&IMU_ON_COMMAND)?;
                steps.push("status reports and motion sensor switched on again".into());
                let until = deadline.min(Instant::now() + RELEASE_CONFIRM_WINDOW);
                let (streaming, _) = self.watch_status(until, |_| true)?;
                steps.push(if streaming { "observed: status reports stream again".into() } else { "observed: no status report came yet".into() });
                Ok(if reinit && quiesce { ReleaseResult::Released } else { ReleaseResult::NotAcknowledged })
            }
        }
    }

    /// Sends the release's last LED-control report ([`LedSyncDriver::release_timesync`])
    /// once the least gap after the previous packet has passed; returns its command counter
    /// (`None`: nothing to send, or the link's queue stayed full).
    fn release_timesync(&mut self, kind: ReleaseTimesync, deadline: Instant, steps: &mut Vec<String>) -> Result<Option<u8>, LinkFailed> {
        let Some(led) = self.led.clone() else {
            steps.push("no timesync (no LED sync was handed to this controller)".into());
            return Ok(None);
        };
        let Some(packet) = self.led_state.release_timesync(&led, crate::monotonic_ns(), kind) else {
            steps.push("no timesync (this program never synchronised its LEDs)".into());
            return Ok(None);
        };
        let wait = Duration::from_nanos(packet.not_before_ns.saturating_sub(crate::monotonic_ns()));
        std::thread::sleep(wait.min(deadline.saturating_duration_since(Instant::now())));
        for attempt in 0..3 {
            match self.link.write_report(&packet.bytes) {
                Ok(_) => {
                    steps.push(match kind {
                        ReleaseTimesync::Dim { intensity } => format!("dimmed to intensity {intensity}"),
                        ReleaseTimesync::Off => "LED-off report sent (intensity 0, train type 0)".into(),
                    });
                    return Ok(Some(packet.cmd_ctr));
                }
                // The link's queue is full: try twice more, 5 ms apart.
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && attempt < 2 && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(LinkFailed(e.to_string())),
            }
        }
        steps.push("the last timesync could not be written (the link's queue stayed full)".into());
        Ok(None)
    }

    /// Sends a firmware command and waits for its reply, within the release's bounds;
    /// returns whether it was answered.
    fn release_command(&mut self, command: &[u8; COMMAND_SIZE], what: &str, deadline: Instant, steps: &mut Vec<String>) -> Result<bool, LinkFailed> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            steps.push(format!("{what} not sent (out of time)"));
            return Ok(false);
        }
        let timing = FirmwareTiming { command_timeout: left.min(RELEASE_REPLY_TIMEOUT), ..self.timing };
        let sent = Instant::now();
        match firmware::command(&mut self.link, &timing, command, fw::RESPONSE_COMMAND, &mut self.log) {
            Ok(_) => {
                steps.push(format!("{what} answered in {} ms", sent.elapsed().as_millis()));
                Ok(true)
            }
            Err(HmdError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {
                steps.push(format!("{what} could not be written (the link's queue was full)"));
                Ok(false)
            }
            Err(HmdError::Io(e)) => Err(LinkFailed(e.to_string())),
            Err(HmdError::Timeout(_)) => {
                steps.push(format!("no reply to the {what} within {} ms", timing.command_timeout.as_millis()));
                Ok(false)
            }
            Err(e) => {
                steps.push(format!("{what}: {e}"));
                Ok(false)
            }
        }
    }

    /// Writes a command that gets no reply (the enable commands).
    fn release_write(&mut self, command: &[u8; COMMAND_SIZE]) -> Result<(), LinkFailed> {
        match self.link.write_report(command) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
            Err(e) => Err(LinkFailed(e.to_string())),
        }
    }

    /// Reads reports until a status report's LED sync status satisfies `wanted` or `until`
    /// has passed: whether one did, and the last status seen.
    fn watch_status(&mut self, until: Instant, wanted: impl Fn(&LedSyncStatus) -> bool) -> Result<(bool, Option<LedSyncStatus>), LinkFailed> {
        let mut last = None;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok((false, last));
            }
            let size = self.link.read_report(&mut self.buffer, left).map_err(|e| LinkFailed(e.to_string()))?;
            if size == 0 || self.buffer[0] != STATUS_REPORT {
                continue;
            }
            if let Some(status) = OgInputReport::decode(&self.buffer[..size]).ok().and_then(|r| r.led_sync_status()) {
                if wanted(&status) {
                    return Ok((true, Some(status)));
                }
                last = Some(status);
            }
        }
    }

    /// Hands the controller its LED sync (before
    /// [`Controller::start`]; `None` switches it off). With one,
    /// [`Controller::start`] resets the controller's clock (as the reference does);
    /// while its settings say enabled, each read of reports may be followed by one
    /// packet: a timesync (when the named frame or the settings changed) or a
    /// keepalive (every 125 ms); see [`led::LedSyncDriver`]. Works on the 2017 Odyssey
    /// controllers; see [`led`].
    pub fn set_led_control(&mut self, led: Option<Arc<LedControl>>) {
        self.led = led;
    }

    /// What the LED sync has done.
    pub fn led_sync_counters(&self) -> LedSyncCounters {
        self.led_state.counters()
    }

    /// After a read of reports: feeds the controller clock with the motion samples'
    /// device times and the receive time, takes note of the newest status report's
    /// LED sync status, then sends at most one packet (a timesync or a keepalive when
    /// due; see [`LedSyncDriver`]).
    fn led_after_reports(&mut self, events: &[ControllerEvent], host_ns: u64) -> HmdResult<()> {
        let Some(led) = self.led.clone() else { return Ok(()) };
        let mut packets: Vec<Vec<u8>> = Vec::new();
        let status = self.decoder.last_report.as_ref().and_then(protocol::OgInputReport::led_sync_status);
        self.led_state.after_report(&led, events, status, host_ns, &mut packets);
        for packet in packets {
            match self.link.write_report(&packet) {
                Ok(_) => {}
                // The link's queue is full (EAGAIN): drop this timesync or keepalive (the
                // next one goes when due; no retry, no storm) and go on reading.
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    self.led_state.note_write_skipped();
                    break;
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    /// What was found (device, model, hand).
    pub fn found(&self) -> &FoundController {
        &self.found
    }

    /// Changes the timing of the firmware exchange.
    pub fn set_firmware_timing(&mut self, timing: FirmwareTiming) {
        self.timing = timing;
    }

    /// Changes how the thumbstick is centred (takes effect from the next
    /// [`Controller::start`] for the rest offset).
    pub fn set_thumbstick_config(&mut self, config: ThumbstickConfig) {
        self.decoder.stick.config = config;
    }

    /// The thumbstick rest offset learnt at the start, if it was learnt.
    pub fn thumbstick_rest_offset(&self) -> Option<Vec2> {
        self.decoder.stick.offset
    }

    /// The smallest and largest raw thumbstick readings seen (each axis -1
    /// to 1, before centring), for deriving a range calibration.
    pub fn thumbstick_extremes(&self) -> Option<(Vec2, Vec2)> {
        self.decoder.stick.extremes
    }

    /// Changes how far an analogue value must move before a new
    /// [`ControllerEvent::Input`] is emitted (default
    /// [`DEFAULT_INPUT_DEADBAND`]; button changes are always emitted).
    pub fn set_input_deadband(&mut self, deadband: f32) {
        self.decoder.deadband = deadband.max(0.0);
    }

    /// Starts or stops keeping every report read from or written to the
    /// controller (including the firmware exchange) for
    /// [`take_raw_reports`](Self::take_raw_reports).
    pub fn keep_raw_reports(&mut self, keep: bool) {
        self.link.raw = keep.then(VecDeque::new);
    }

    /// Takes the reports kept since the last call, and how many older ones
    /// were discarded because the buffer was full.
    pub fn take_raw_reports(&mut self) -> (Vec<RawControllerReport>, u64) {
        let discarded = std::mem::take(&mut self.link.raw_discarded);
        (self.link.raw.as_mut().map(|raw| Vec::from(std::mem::take(raw))).unwrap_or_default(), discarded)
    }

    /// Deviations noted, and reports skipped, during the firmware exchange.
    pub fn exchange_log(&self) -> &ExchangeLog {
        &self.log
    }

    /// The firmware information, once read.
    pub fn firmware_info(&self) -> Option<&FirmwareInfo> {
        self.firmware.as_ref()
    }

    /// The calibration block, once read.
    pub fn config_block(&self) -> Option<&ControllerConfigBlock> {
        self.config_block.as_ref()
    }

    /// The parsed calibration, once read (before that, identity calibration
    /// is used for the motion samples).
    pub fn config(&self) -> Option<&WmrControllerConfig> {
        self.calibration.as_ref().map(|_| &self.decoder.config)
    }

    /// Counts of what the controller sent.
    pub fn counters(&self) -> ControllerCounters {
        self.decoder.counters
    }

    /// The newest status report, decoded but not calibrated.
    pub fn last_report(&self) -> Option<&OgInputReport> {
        self.decoder.last_report.as_ref()
    }

    /// The first status report whose payload was not 44 bytes long, if any.
    pub fn first_length_mismatch(&self) -> Option<&[u8]> {
        self.decoder.first_length_mismatch.as_deref()
    }

    /// Throws away input that is already queued.
    fn drain(&mut self) -> HmdResult<usize> {
        let mut drained = 0;
        for _ in 0..4096 {
            if self.link.read_report(&mut self.buffer, Duration::ZERO)? == 0 {
                break;
            }
            drained += 1;
        }
        Ok(drained)
    }

    /// Sends Monado's two start-up commands (once) and reads blocks 0 and 3:
    /// firmware revision, calibration size and serial number.
    pub fn read_firmware_info(&mut self) -> HmdResult<&FirmwareInfo> {
        if self.firmware.is_none() {
            self.drain()?;
            if !self.reinitialised {
                firmware::reinitialise(&mut self.link, &self.timing, &mut self.log)?;
                self.reinitialised = true;
            }
            self.firmware = Some(firmware::read_info(&mut self.link, &self.timing, &mut self.log)?);
        }
        Ok(self.firmware.as_ref().expect("just read"))
    }

    fn identity(&self) -> ControllerIdentity {
        ControllerIdentity {
            hand: self.found.hand,
            model_name: self.found.model.display_name.clone(),
            device_name: self.found.device.name.clone(),
            serial: self.firmware.as_ref().map(|f| f.serial.clone()).unwrap_or_default(),
            firmware_revision: self.firmware.as_ref().map(|f| f.revision),
        }
    }
}

impl Controller for WmrController {
    fn model_name(&self) -> &str {
        &self.found.model.display_name
    }

    fn hand(&self) -> Option<Hand> {
        self.found.hand
    }

    /// From the source the profile names. From the device: sends the start-up commands,
    /// reads the firmware information (blocks 0 and 3) and the calibration (block 2), as
    /// Monado does; on failure, what was read so far stays available
    /// ([`WmrController::firmware_info`], [`WmrController::config_block`]). Inline: the
    /// profile's calibration of this controller's hand (nothing is read from it).
    fn read_calibration(&mut self) -> HmdResult<ControllerCalibration> {
        if let Some(calibration) = &self.calibration {
            return Ok(calibration.clone());
        }
        match &self.found.model.calibration {
            ControllerCalibrationSource::Device(ControllerCalibrationProcedure::WmrControllerFirmware) => {}
            ControllerCalibrationSource::Inline { left, right } => {
                let inline = match self.found.hand {
                    Some(Hand::Left) => left,
                    Some(Hand::Right) => right,
                    None => {
                        return Err(HmdError::InvalidState(format!(
                            "the controller \"{}\" does not say which hand it is for, so its inline calibration cannot be chosen",
                            self.found.device.name
                        )));
                    }
                };
                self.decoder.config = WmrControllerConfig::from_core(inline);
                let calibration = ControllerCalibration { identity: self.identity(), ..(**inline).clone() };
                self.calibration = Some(calibration.clone());
                return Ok(calibration);
            }
        }
        self.read_firmware_info()?;
        if self.config_block.is_none() {
            self.config_block = Some(firmware::read_config(&mut self.link, &self.timing, &mut self.log)?);
        }
        let block = self.config_block.as_ref().expect("just read");
        let config = WmrControllerConfig::parse(&block.json).map_err(HmdError::Calibration)?;
        self.decoder.config = config;
        let calibration = self.decoder.config.to_core(self.identity());
        self.calibration = Some(calibration.clone());
        Ok(calibration)
    }

    /// Sends Monado's two enable commands (status reports, motion sensor).
    /// Works without a calibration too (motion samples are then only scaled
    /// and turned into core axes).
    ///
    /// Reports queued during the firmware exchange are thrown away, and the
    /// device clock and the thumbstick's rest offset start afresh: the
    /// timestamps of the reports around the exchange are not to be trusted
    /// (see [`TimestampGuard`]).
    fn start(&mut self) -> HmdResult<()> {
        self.drain()?;
        self.decoder.clock.reset();
        self.decoder.stick.restart_learning();
        if self.led.is_some() {
            // The reference resets the controller's clock before switching the
            // reports on, so that its timestamps are the clock the timesyncs
            // are written in. A missing reply is counted, not fatal.
            self.led_state = LedSyncDriver::default();
            match firmware::command(&mut self.link, &self.timing, &CLOCK_RESET_COMMAND, fw::RESPONSE_COMMAND, &mut self.log) {
                Ok(_) => self.led_state.note_clock_reset(true),
                Err(_) => self.led_state.note_clock_reset(false),
            }
        }
        for command in [&STATUS_ENABLE_COMMAND, &IMU_ON_COMMAND] {
            let written = self.link.write_report(command)?;
            if written != command.len() {
                return Err(HmdError::Protocol(format!(
                    "enable command {:02x} {:02x} {:02x}: wrote {written} of {} bytes",
                    command[1],
                    command[2],
                    command[3],
                    command.len()
                )));
            }
        }
        // In use from now on (again, after a release): released when this driver stops
        // using it (see `release`).
        self.started = true;
        self.released = None;
        if !self.held {
            self.held = true;
            release::note_held();
        }
        Ok(())
    }

    fn poll_events(&mut self, timeout: Duration, events: &mut Vec<ControllerEvent>) -> HmdResult<usize> {
        let before = events.len();
        let mut wait = timeout;
        let mut read_any = false;
        for _ in 0..MAX_REPORTS_PER_POLL {
            let size = self.link.read_report(&mut self.buffer, wait)?;
            if size == 0 {
                break;
            }
            read_any = true;
            self.decoder.handle(&self.buffer[..size], events);
            wait = Duration::ZERO;
        }
        // Once per read of reports (a burst of reports read at once used to send a
        // burst of packets: one per report). Never after the release.
        if read_any && self.led.is_some() && self.released.is_none() {
            let host_ns = crate::monotonic_ns();
            self.led_after_reports(&events[before..], host_ns)?;
        }
        // The process is ending (a signal, a watchdog): release now, on this thread.
        if self.started && self.released.is_none() && release::release_requested() {
            self.release_leds();
        }
        Ok(events.len() - before)
    }

    /// Releases the controller's LED ring ([`WmrController::release_leds`], see
    /// [`release`]; nothing more is sent once it has run). No command that switches the
    /// status reports off is sent (Monado only closes the device): the controller streams
    /// them before any program touches it too, and stays connected over Bluetooth after
    /// the device is closed (when this driver is dropped).
    fn stop(&mut self) -> HmdResult<()> {
        self.release_leds();
        Ok(())
    }
}

impl Drop for WmrController {
    /// Releases the LED ring if [`Controller::stop`] was not called (a program that just
    /// drops its controllers, a panic unwinding), before the hidraw device closes.
    fn drop(&mut self) {
        if self.started && self.released.is_none() {
            self.release_leds();
        }
        self.let_go();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::firmware::tests::{FakeController, fast, synthetic_blocks};
    use crate::controller::protocol::tests::{encode, fields, mask};
    use crate::controller::protocol::STATUS_PAYLOAD_SIZE;
    use glam::Vec3;
    use codebrix_hmd_core::{BatteryLevel, ControllerButton, STANDARD_GRAVITY};
    use std::path::PathBuf;

    fn info(bus: u16, product_id: u16, name: &str) -> HidDeviceInfo {
        HidDeviceInfo {
            node: PathBuf::from(format!("/dev/hidraw-{name}")),
            bus,
            vendor_id: 0x045e,
            product_id,
            name: name.to_string(),
        }
    }

    #[test]
    fn controllers_are_found_and_told_apart() {
        let devices = vec![
            info(BUS_BLUETOOTH, 0x065b, "Motion controller - Left"),
            info(0x0003, 0x0659, "HoloLens Sensors"),
            info(BUS_BLUETOOTH, 0x065d, "Motion controller - Right"),
            info(0x0003, 0x065d, "Motion controller - Left"),
            info(BUS_BLUETOOTH, 0x065d, "Motion controller - Left"),
        ];
        let found = controllers_among(&devices, &controller_models(&codebrix_hmd_profile::testing::odyssey()).unwrap());
        // USB devices are skipped; Odyssey controllers come first.
        let summary: Vec<_> = found.iter().map(|c| (c.device.product_id, c.hand)).collect();
        assert_eq!(
            summary,
            vec![(0x065d, Some(Hand::Right)), (0x065d, Some(Hand::Left)), (0x065b, Some(Hand::Left))]
        );
    }

    #[test]
    fn a_full_raw_report_buffer_drops_its_oldest_reports_first() {
        struct Silent;
        impl ReportIo for Silent {
            fn write_report(&mut self, report: &[u8]) -> std::io::Result<usize> {
                Ok(report.len())
            }
            fn read_report(&mut self, _buffer: &mut [u8], _timeout: Duration) -> std::io::Result<usize> {
                Ok(0)
            }
        }
        let mut link = Link { device: Box::new(Silent), raw: Some(VecDeque::new()), raw_discarded: 0, write_errors: 0 };
        let extra = 5u32;
        for i in 0..(MAX_RAW_REPORTS as u32 + extra) {
            link.record(RawDirection::FromDevice, &i.to_le_bytes());
        }
        assert_eq!(link.raw_discarded, u64::from(extra));
        let kept: Vec<RawControllerReport> = Vec::from(link.raw.take().unwrap());
        assert_eq!(kept.len(), MAX_RAW_REPORTS);
        // The newest MAX_RAW_REPORTS reports, in the order they came.
        assert_eq!(kept.first().unwrap().bytes, extra.to_le_bytes());
        assert_eq!(kept.last().unwrap().bytes, (MAX_RAW_REPORTS as u32 + extra - 1).to_le_bytes());
        assert!(kept.windows(2).all(|w| u32::from_le_bytes(w[0].bytes[..4].try_into().unwrap()) + 1 == u32::from_le_bytes(w[1].bytes[..4].try_into().unwrap())));
    }

    #[test]
    fn hands_are_read_from_names() {
        assert_eq!(hand_from_name("Motion controller - Left"), Some(Hand::Left));
        assert_eq!(hand_from_name("Motion controller - Right"), Some(Hand::Right));
        assert_eq!(hand_from_name("Odyssey Controller (RIGHT)"), Some(Hand::Right));
        assert_eq!(hand_from_name("Motion controller"), None);
        assert_eq!(hand_from_name("left or right"), None);
    }

    #[test]
    fn status_reports_become_events() {
        let mut decoder = ReportDecoder::new(controller_models(&codebrix_hmd_profile::testing::odyssey()).unwrap()[0].decoding.clone());
        let mut events = Vec::new();
        let mut f = fields();
        f.accel = [0, -480_200, 0]; // sensor -Y: native "up"
        f.gyro = [0, 0, 100_000];
        let ticks = f.ticks;
        f.ticks = ticks - 100_000;
        decoder.handle(&encode(&f, STATUS_PAYLOAD_SIZE), &mut events);
        // First report: input and battery; no motion sample until three timestamps
        // that continue one another have anchored the clock.
        assert_eq!(events.len(), 2, "{events:?}");
        let ControllerEvent::Input(input) = events[0] else { panic!("{:?}", events[0]) };
        assert!(input.buttons.contains(ControllerButton::Menu));
        assert_eq!(events[1], ControllerEvent::Battery(BatteryLevel { raw: 87, percent: Some(34) }));
        events.clear();
        f.ticks = ticks - 50_000;
        decoder.handle(&encode(&f, STATUS_PAYLOAD_SIZE), &mut events);
        assert!(events.is_empty(), "{events:?}");
        f.ticks = ticks;
        decoder.handle(&encode(&f, STATUS_PAYLOAD_SIZE), &mut events);
        assert_eq!(events.len(), 1, "{events:?}");
        let ControllerEvent::Imu(sample) = events[0] else { panic!() };
        assert_eq!(sample.timestamp_ns, 0x1234_5678 * 100);
        // Identity calibration: native -Y (up) comes out as core +Y.
        assert!((sample.accel - Vec3::new(0.0, 9.8, 0.0)).length() < 1e-3, "{}", sample.accel);
        assert!((sample.gyro - Vec3::new(0.0, 0.0, -1.0)).length() < 1e-5, "{}", sample.gyro);
        assert!((sample.accel.length() - STANDARD_GRAVITY).abs() < 0.01);

        // Jitter below the deadband and an unchanged battery give only a sample.
        events.clear();
        f.stick[1] += 2;
        f.ticks += 20_000;
        decoder.handle(&encode(&f, STATUS_PAYLOAD_SIZE), &mut events);
        assert_eq!(events.len(), 1);
        // A button press gives an input event; a stray timestamp loses its
        // sample (counted), the next good one goes on.
        events.clear();
        f.buttons |= mask(ControllerButton::System);
        f.ticks = 5;
        decoder.handle(&encode(&f, 40), &mut events);
        assert!(matches!(events[0], ControllerEvent::Input(i) if i.buttons.contains(ControllerButton::System)));
        assert_eq!(events.len(), 1);
        assert_eq!(decoder.counters.rejected_timestamps, 1);
        events.clear();
        f.ticks = 0x1234_5678 + 70_000;
        decoder.handle(&encode(&f, 40), &mut events);
        let ControllerEvent::Imu(next) = events[0] else { panic!("{events:?}") };
        assert_eq!(next.timestamp_ns, (0x1234_5678 + 70_000) * 100);
        assert_eq!(decoder.counters.length_mismatches, 2);
        assert_eq!(decoder.first_length_mismatch.as_ref().unwrap().len(), 41);

        // Replies and unknown reports are passed on raw.
        events.clear();
        decoder.handle(&[0x02, 0, 2], &mut events);
        decoder.handle(&[0x42, 1, 2, 3], &mut events);
        decoder.handle(&[0x01, 1, 2], &mut events);
        assert!(matches!(&events[0], ControllerEvent::Status { report } if report.len() == 3));
        assert!(matches!(&events[1], ControllerEvent::Unknown { report } if report[0] == 0x42));
        assert!(matches!(&events[2], ControllerEvent::Unknown { .. }));
        let c = decoder.counters;
        assert_eq!((c.status_reports, c.command_replies, c.unknown_reports, c.undecodable), (6, 1, 1, 1));
    }

    #[test]
    fn the_thumbstick_is_centred() {
        let mut stick = Stick::default();
        // Resting at (+0.04, +0.08) with a little jitter: learnt, then zero.
        for i in 0..40 {
            let jitter = if i % 2 == 0 { 0.005 } else { -0.005 };
            stick.centre(Vec2::new(0.04 + jitter, 0.08), false);
        }
        let offset = stick.offset.expect("learnt");
        assert!((offset - Vec2::new(0.04, 0.08)).length() < 1e-3, "{offset}");
        assert_eq!(stick.centre(Vec2::new(0.06, 0.1), false), Vec2::ZERO);
        // Full deflection still reaches 1 on that axis.
        assert_eq!(stick.centre(Vec2::new(1.0, 0.08), false).x, 1.0);
        let half = stick.centre(Vec2::new(0.54, 0.08), false);
        let expected = (0.5 / (1.0 - offset.x) - 0.06) / 0.94;
        assert!((half.x - expected).abs() < 1e-3, "{half} {expected}");
        let (lo, hi) = stick.extremes.unwrap();
        assert_eq!((lo.x, hi.x), (0.035, 1.0));
        // A stick held off-centre at the start is not taken as its rest.
        let mut held = Stick::default();
        for _ in 0..100 {
            held.centre(Vec2::new(0.0, -0.7), false);
        }
        assert!(held.offset.is_none());
        // Without learning, only the dead zone applies.
        let mut plain = Stick { config: ThumbstickConfig { learn_rest_offset: false, ..Default::default() }, ..Default::default() };
        assert_eq!(plain.centre(Vec2::new(0.05, 0.0), false), Vec2::ZERO);
        assert!(plain.centre(Vec2::new(0.0, 0.5), false).y > 0.4);
    }

    #[test]
    fn calibration_is_read_through_the_firmware_exchange() {
        let json = serde_json::to_vec(&config::tests::synthetic_json()).unwrap();
        let mut fake = FakeController::new(synthetic_blocks(&json));
        fake.interleave = 2;
        let mut log = ExchangeLog::default();
        firmware::reinitialise(&mut fake, &fast(), &mut log).unwrap();
        let info = firmware::read_info(&mut fake, &fast(), &mut log).unwrap();
        let block = firmware::read_config(&mut fake, &fast(), &mut log).unwrap();
        let config = WmrControllerConfig::parse(&block.json).unwrap();
        let calibration = config.to_core(ControllerIdentity {
            hand: Some(Hand::Left),
            serial: info.serial.clone(),
            firmware_revision: Some(info.revision),
            ..Default::default()
        });
        assert_eq!(calibration.leds.len(), 2);
        assert_eq!(calibration.identity.serial, "SERIAL0001");
        assert_eq!(calibration.inertial_sensors.len(), 2);
    }
}
