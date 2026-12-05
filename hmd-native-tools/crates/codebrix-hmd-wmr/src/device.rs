// Adapted from Monado (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, file src/xrt/drivers/wmr/wmr_hmd.c
// (hololens_sensors_read_packets, hololens_handle_sensors_all,
// control_read_packets, control_ipd_value_decode, hololens_sensors_enable_imu,
// wmr_hmd_activate_odyssey_plus, wmr_hmd_screen_enable_odyssey_plus).
// Copyright 2018, Philipp Zabel. Copyright 2020-2021, N Madsen.
// Copyright 2020-2023, Collabora, Ltd. Licensed under the Boost Software
// License 1.0 (BSL-1.0); see THIRD-PARTY-NOTICES.txt in the workspace root.

//! The headset driver proper ([`WmrHeadset`]): owns the two HID devices, the
//! HoloLens Sensors device (motion sensor reports, configuration read-out) and the
//! model's companion device (wear sensor, lens-separation dial, volume buttons, as its
//! profile describes them), and implements [`codebrix_hmd_core::Headset`]. It opens
//! only with a headset profile: the profile says which devices to look for, how the
//! control device is spoken to and where the calibration comes from.
//!
//! Report layouts are in [`crate::protocol`] (the family's sensor reports) and
//! [`crate::control`] (the profile's control reports), the configuration read-out in
//! `readout.rs`, the calibration in [`crate::config`].
//! Each motion sample is calibrated in Monado's order (mixing matrix, then bias,
//! then rotation into the core axes of the headset: +X right, +Y up, -Z forward) and
//! stamped with the sensor's own 100 ns clock; [`WmrHeadset::device_clock`]
//! relates that clock to the host's `CLOCK_MONOTONIC`, the clock the camera frames are
//! stamped in, so both streams can be put on one time line.
//!
//! Order of use: [`WmrHeadset::open`], then [`Headset::read_calibration`] (the
//! configuration read-out; it must come first, since the motion samples cannot be
//! calibrated without it), then [`Headset::start_sensors`] (the IMU-on output report),
//! then [`Headset::poll_events`] in a loop. [`Headset::set_screens_on`] runs the profile's
//! activation and screen command lists.

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use codebrix_hmd_core::{
    ClockEstimator, Headset, HeadsetButton, HeadsetCalibration, HeadsetEvent, HeadsetIdentity,
    HmdError, HmdResult, ImuSample, LensSeparationScale,
};
use codebrix_hmd_hidraw::{HidDevice, HidDeviceInfo, ReportKind};
use codebrix_hmd_profile::{
    CommandDevice, CommandStep, HeadsetCalibrationProcedure, HeadsetCalibrationSource, HeadsetProfile,
    MotionSensorProcedure, ProtocolFamily,
};

use crate::config::WmrConfig;
use crate::control::{ControlReport, decode_control_report, lens_separation_scale};
use crate::protocol::{
    DebugMessage, IMU_ON_COMMAND, MAX_REPORT_SIZE, NS_PER_TICK, SAMPLES_PER_REPORT, SensorReport,
    sensors_report,
};
use crate::readout::{ConfigBlock, ReportIo, read_config_block};

/// Most reports taken from one device in a single [`Headset::poll_events`]
/// call, so one busy device cannot starve the other.
const MAX_REPORTS_PER_POLL: usize = 64;

/// Most `video_timestamp` values kept until [`WmrHeadset::take_video_timestamps`]
/// is called (older ones are discarded first).
const MAX_VIDEO_TIMESTAMPS: usize = 4096;

/// Most raw sensor reports kept until [`WmrHeadset::take_raw_sensor_reports`]
/// is called (about 16 s of reports; older ones are discarded first).
const MAX_RAW_SENSOR_REPORTS: usize = 4096;

/// A motion sensor report exactly as it was read from the device, kept for
/// recording (see [`WmrHeadset::keep_raw_sensor_reports`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSensorReport {
    /// Host `CLOCK_MONOTONIC` time in nanoseconds at which the report was
    /// read: the host time the device clock estimate was fed with.
    pub host_ns: u64,
    /// The report, report number first.
    pub bytes: Vec<u8>,
}

/// What happened to one feature-report read during activation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivationOutcome {
    /// The device answered with these bytes (report number first).
    Data(Vec<u8>),
    /// The read failed.
    Failed(String),
    /// The read was skipped because the device's report descriptor does not
    /// declare this feature report (asking for it only runs into a USB
    /// timeout of several seconds).
    NotDeclared,
}

/// One feature-report read during activation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationReport {
    /// Report number that was asked for.
    pub report_id: u8,
    /// What happened.
    pub outcome: ActivationOutcome,
}

/// Refuses a profile this driver cannot run: another protocol family, or a procedure of
/// the family that this library does not implement.
pub fn check_family(profile: &HeadsetProfile) -> HmdResult<()> {
    if profile.protocol_family != ProtocolFamily::Wmr {
        return Err(HmdError::InvalidState(format!(
            "the headset profile \"{}\" is for the protocol family \"{}\", not \"wmr\"",
            profile.id,
            profile.protocol_family.name()
        )));
    }
    match profile.headset.motion_sensor {
        MotionSensorProcedure::WmrHololensSensors => Ok(()),
    }
}

/// A connected Windows Mixed Reality headset.
#[derive(Debug)]
pub struct WmrHeadset {
    profile: Arc<HeadsetProfile>,
    sensors: HidDevice,
    control: HidDevice,
    block: Option<ConfigBlock>,
    config: Option<WmrConfig>,
    calibration: Option<HeadsetCalibration>,
    sensors_started: bool,
    activated: bool,
    activation_reports: Vec<ActivationReport>,
    last_proximity: Option<u8>,
    last_ipd: Option<u16>,
    lens_separation_scale: Option<LensSeparationScale>,
    volume_up: bool,
    volume_down: bool,
    sensor_reports: u64,
    bad_sensor_reports: u64,
    device_clock: ClockEstimator,
    video_timestamps: Vec<u64>,
    video_timestamps_discarded: u64,
    raw_reports: Option<Vec<RawSensorReport>>,
    raw_reports_discarded: u64,
    buffer: Vec<u8>,
}

impl WmrHeadset {
    /// Finds the headset the profile describes (its sensor device and its control
    /// device, by their identifiers) and opens both HID devices.
    pub fn open(profile: Arc<HeadsetProfile>) -> HmdResult<Self> {
        check_family(&profile)?;
        let devices = codebrix_hmd_hidraw::enumerate()?;
        let find = |id: &codebrix_hmd_profile::DeviceId, what: &str| {
            devices.iter().find(|d| d.vendor_id == id.vendor_id && d.product_id == id.product_id).ok_or_else(|| {
                HmdError::NotFound(format!(
                    "no {what} of a {} ({}, from the headset profile \"{}\"): is the headset plugged in, and are its udev rules installed?",
                    profile.name,
                    id.usb_id(),
                    profile.id
                ))
            })
        };
        let sensors = find(&profile.headset.sensor_device, "sensor device")?;
        let control = find(&profile.headset.control_device, "control device")?;
        Self::open_devices(profile.clone(), sensors, control)
    }

    /// Opens a headset from explicitly chosen devices, driven as `profile` says.
    pub fn open_devices(
        profile: Arc<HeadsetProfile>,
        sensors: &HidDeviceInfo,
        control: &HidDeviceInfo,
    ) -> HmdResult<Self> {
        check_family(&profile)?;
        // The control device reports the lens separation only when it
        // changes: it does not answer a Get_Report request for its input
        // reports (observed on the Samsung HMD Odyssey: the request times out
        // after 5 s), so nothing is asked for here; the first value arrives when
        // the dial is moved or the device reports on its own.
        let descriptor = control.report_descriptor().ok();
        let lens_separation_scale = profile
            .headset
            .control_reports
            .lens_separation
            .as_ref()
            .and_then(|l| lens_separation_scale(l, descriptor.as_deref()));
        Ok(Self {
            profile,
            sensors: HidDevice::open(sensors)?,
            control: HidDevice::open(control)?,
            block: None,
            config: None,
            calibration: None,
            sensors_started: false,
            activated: false,
            activation_reports: Vec::new(),
            last_proximity: None,
            last_ipd: None,
            lens_separation_scale,
            volume_up: false,
            volume_down: false,
            sensor_reports: 0,
            bad_sensor_reports: 0,
            device_clock: ClockEstimator::default(),
            video_timestamps: Vec::new(),
            video_timestamps_discarded: 0,
            raw_reports: None,
            raw_reports_discarded: 0,
            buffer: vec![0u8; MAX_REPORT_SIZE],
        })
    }

    /// The profile this headset is driven by.
    pub fn profile(&self) -> &Arc<HeadsetProfile> {
        &self.profile
    }

    /// The HID device descriptions of the sensors and companion devices.
    pub fn device_infos(&self) -> (&HidDeviceInfo, &HidDeviceInfo) {
        (self.sensors.info(), self.control.info())
    }

    /// The configuration block, once [`Headset::read_calibration`] succeeded.
    pub fn config_block(&self) -> Option<&ConfigBlock> {
        self.block.as_ref()
    }

    /// The parsed WMR configuration, once [`Headset::read_calibration`]
    /// succeeded.
    pub fn config(&self) -> Option<&WmrConfig> {
        self.config.as_ref()
    }

    /// What the feature-report reads during activation returned.
    pub fn activation_reports(&self) -> &[ActivationReport] {
        &self.activation_reports
    }

    /// Motion sensor reports decoded so far, and reports that could not be
    /// decoded.
    pub fn sensor_report_counts(&self) -> (u64, u64) {
        (self.sensor_reports, self.bad_sensor_reports)
    }

    /// Relation between the motion sensor's clock (the clock of
    /// [`ImuSample::timestamp_ns`]) and the host's `CLOCK_MONOTONIC`,
    /// learned from the arrival times of the motion sensor reports. Use it to
    /// put camera frames (stamped with host time) on the motion sensor's
    /// clock. It includes the shortest delay with which a report reaches
    /// the host (a fraction of a millisecond).
    pub fn device_clock(&self) -> &ClockEstimator {
        &self.device_clock
    }

    /// Takes the non-zero `video_timestamp` values seen in motion sensor
    /// reports since the last call, in nanoseconds on the motion sensor's
    /// clock, and the number discarded because too many had collected.
    ///
    /// Monado's comments say the camera footer timestamps come from this
    /// clock. On the Samsung HMD Odyssey (2017) these values mark events about
    /// every 20.8 ms, also while the cameras are off, with no fixed phase to
    /// the camera frames; each equals the timestamp of the gyroscope sample in
    /// the same slot.
    pub fn take_video_timestamps(&mut self) -> (Vec<u64>, u64) {
        let discarded = std::mem::take(&mut self.video_timestamps_discarded);
        (std::mem::take(&mut self.video_timestamps), discarded)
    }

    /// Starts (or stops) keeping a copy of every motion sensor report that
    /// decodes, as read, for [`take_raw_sensor_reports`](Self::take_raw_sensor_reports).
    /// Off by default. The calibrated samples of these reports are still
    /// delivered as [`HeadsetEvent::Imu`], in the same order.
    pub fn keep_raw_sensor_reports(&mut self, keep: bool) {
        match (keep, self.raw_reports.is_some()) {
            (true, false) => self.raw_reports = Some(Vec::new()),
            (false, true) => self.raw_reports = None,
            _ => {}
        }
    }

    /// Takes the raw motion sensor reports kept since the last call, oldest
    /// first, and the number discarded because too many had collected.
    pub fn take_raw_sensor_reports(&mut self) -> (Vec<RawSensorReport>, u64) {
        let discarded = std::mem::take(&mut self.raw_reports_discarded);
        let reports = self.raw_reports.as_mut().map(std::mem::take).unwrap_or_default();
        (reports, discarded)
    }

    /// Wakes the control device up: runs the profile's `headset.activation` command
    /// list. Done automatically before the first screen-on command. Feature reads are
    /// recorded in [`activation_reports`](Self::activation_reports); a read the device's
    /// descriptor does not declare is skipped when the step says `onlyIfDeclared` (asking
    /// for an undeclared report only runs into a USB timeout of several seconds).
    pub fn activate(&mut self) -> HmdResult<()> {
        self.activation_reports.clear();
        let steps = self.profile.headset.activation.clone();
        self.run_steps(&steps)?;
        self.activated = true;
        Ok(())
    }

    /// Whether the device's report descriptor declares the feature report `id` (true
    /// when the descriptor cannot be read: then every report is tried).
    fn declares_feature(&self, device: CommandDevice, id: u8) -> bool {
        let info = match device {
            CommandDevice::Control => self.control.info(),
            CommandDevice::Sensors => self.sensors.info(),
        };
        info.report_descriptor()
            .ok()
            .map(|d| codebrix_hmd_hidraw::declared_reports(&d))
            .is_none_or(|reports| reports.iter().any(|r| r.kind == ReportKind::Feature && r.id == id))
    }

    /// Runs a command list of the profile (the closed vocabulary of
    /// [`CommandStep`]). A failed read is recorded and the list goes on; a failed send
    /// stops it with the error.
    fn run_steps(&mut self, steps: &[CommandStep]) -> HmdResult<()> {
        for step in steps {
            match step {
                CommandStep::Wait { ms } => thread::sleep(Duration::from_millis(*ms)),
                CommandStep::ReadFeature { device, report_id, length, only_if_declared } => {
                    let outcome = if *only_if_declared && !self.declares_feature(*device, *report_id) {
                        ActivationOutcome::NotDeclared
                    } else {
                        let mut buffer = vec![0u8; *length];
                        buffer[0] = *report_id;
                        let dev = match device {
                            CommandDevice::Control => &mut self.control,
                            CommandDevice::Sensors => &mut self.sensors,
                        };
                        match dev.get_feature(&mut buffer) {
                            Ok(n) => ActivationOutcome::Data(buffer[..n.min(buffer.len())].to_vec()),
                            Err(e) => ActivationOutcome::Failed(e.to_string()),
                        }
                    };
                    self.activation_reports.push(ActivationReport { report_id: *report_id, outcome });
                }
                CommandStep::SendFeature { device, bytes, only_if_declared } => {
                    if *only_if_declared && !self.declares_feature(*device, bytes[0]) {
                        continue;
                    }
                    match device {
                        CommandDevice::Control => self.control.set_feature(bytes)?,
                        CommandDevice::Sensors => self.sensors.set_feature(bytes)?,
                    };
                }
                CommandStep::SendOutput { device, bytes } => {
                    match device {
                        CommandDevice::Control => self.control.write(bytes)?,
                        CommandDevice::Sensors => self.sensors.write(bytes)?,
                    };
                }
            }
        }
        Ok(())
    }

    /// Throws away input that is already queued on both devices.
    fn drain(&mut self) -> HmdResult<usize> {
        let mut drained = 0;
        for _ in 0..4096 {
            let a = self
                .sensors
                .read_timeout(&mut self.buffer, Duration::ZERO)?;
            let b = self
                .control
                .read_timeout(&mut self.buffer, Duration::ZERO)?;
            if a == 0 && b == 0 {
                break;
            }
            drained += (a > 0) as usize + (b > 0) as usize;
        }
        Ok(drained)
    }

    fn handle_sensors_report(&mut self, size: usize, host_ns: u64, events: &mut Vec<HeadsetEvent>) {
        let report = &self.buffer[..size];
        match report[0] {
            sensors_report::SENSORS => match (SensorReport::decode(report), &self.config) {
                (Ok(packet), Some(config)) => {
                    self.sensor_reports += 1;
                    // Taken (INFERRED, not measured) as leaving the device right after its
                    // last sample: the clock estimate's lower envelope then holds that
                    // sample's time against the earliest arrival seen.
                    self.device_clock
                        .add(packet.gyro_timestamp_ns(SAMPLES_PER_REPORT - 1), host_ns);
                    for &ticks in packet.video_timestamp.iter().filter(|&&t| t != 0) {
                        if self.video_timestamps.len() >= MAX_VIDEO_TIMESTAMPS {
                            self.video_timestamps.remove(0);
                            self.video_timestamps_discarded += 1;
                        }
                        self.video_timestamps.push(ticks * NS_PER_TICK);
                    }
                    if let Some(raw) = &mut self.raw_reports {
                        if raw.len() >= MAX_RAW_SENSOR_REPORTS {
                            raw.remove(0);
                            self.raw_reports_discarded += 1;
                        }
                        raw.push(RawSensorReport {
                            host_ns,
                            bytes: report.to_vec(),
                        });
                    }
                    for i in 0..SAMPLES_PER_REPORT {
                        events.push(HeadsetEvent::Imu(ImuSample {
                            timestamp_ns: packet.gyro_timestamp_ns(i),
                            accel: config.calibrate_accel(packet.accel_sample(i)),
                            gyro: config.calibrate_gyro(packet.gyro_sample(i)),
                        }));
                    }
                }
                _ => self.bad_sensor_reports += 1,
            },
            sensors_report::DEBUG => match DebugMessage::decode(report) {
                Ok(message) => events.push(HeadsetEvent::DebugText { text: message.text }),
                Err(_) => events.push(HeadsetEvent::Unknown {
                    source: "sensors",
                    report: report.to_vec(),
                }),
            },
            // Replies to commands (for example to the IMU-on command) arrive
            // as report 0x02; nothing is waiting for them here.
            sensors_report::CONTROL => events.push(HeadsetEvent::Unknown {
                source: "sensors (command reply)",
                report: report.to_vec(),
            }),
            _ => events.push(HeadsetEvent::Unknown {
                source: "sensors",
                report: report.to_vec(),
            }),
        }
    }

    fn handle_control_report(&mut self, size: usize, events: &mut Vec<HeadsetEvent>) {
        let report = &self.buffer[..size];
        match decode_control_report(&self.profile.headset.control_reports, report) {
            ControlReport::PresenceIpd { proximity, ipd } => {
                if let Some(proximity) = proximity
                    && self.last_proximity != Some(proximity)
                {
                    self.last_proximity = Some(proximity);
                    events.push(HeadsetEvent::Proximity {
                        near: proximity != 0,
                        raw: proximity,
                    });
                }
                if let Some(raw) = ipd
                    && self.last_ipd != Some(raw)
                {
                    self.last_ipd = Some(raw);
                    events.push(HeadsetEvent::Ipd { raw });
                }
            }
            ControlReport::VolumeButtons { up, down } => {
                for (button, pressed, last) in [
                    (HeadsetButton::VolumeUp, up, &mut self.volume_up),
                    (HeadsetButton::VolumeDown, down, &mut self.volume_down),
                ] {
                    if *last != pressed {
                        *last = pressed;
                        events.push(HeadsetEvent::Button { button, pressed });
                    }
                }
            }
            ControlReport::Status => events.push(HeadsetEvent::Status {
                report: report.to_vec(),
            }),
            ControlReport::Unknown => events.push(HeadsetEvent::Unknown {
                source: "control",
                report: report.to_vec(),
            }),
        }
    }
}

impl Headset for WmrHeadset {
    fn model_name(&self) -> &str {
        &self.profile.name
    }

    /// From the source the profile names: the device's stored calibration (read once,
    /// then kept), or the profile's inline calibration.
    fn read_calibration(&mut self) -> HmdResult<HeadsetCalibration> {
        if let Some(calibration) = &self.calibration {
            return Ok(calibration.clone());
        }
        match &self.profile.calibration {
            HeadsetCalibrationSource::Device(HeadsetCalibrationProcedure::WmrStoredCalibration) => {}
            HeadsetCalibrationSource::Inline(inline) => {
                let calibration = (**inline).clone();
                self.config = Some(WmrConfig::from_core(&calibration));
                self.calibration = Some(calibration.clone());
                return Ok(calibration);
            }
        }
        self.drain()?;
        let block = read_config_block(&mut self.sensors)?;
        let config = WmrConfig::parse(&block.json).map_err(HmdError::Calibration)?;
        let header = &block.header;
        let identity = HeadsetIdentity {
            manufacturer: header.manufacturer.clone(),
            device: header.device.clone(),
            serial: header.serial.clone(),
            uid: header.uid.clone(),
            name: header.name.clone(),
            revision: header.revision.clone(),
            revision_date: header.revision_date.clone(),
        };
        let calibration = config.to_core(identity);
        self.block = Some(block);
        self.config = Some(config);
        self.calibration = Some(calibration.clone());
        Ok(calibration)
    }

    fn start_sensors(&mut self) -> HmdResult<()> {
        if self.config.is_none() {
            return Err(HmdError::InvalidState(
                "read the calibration before starting the sensors".to_string(),
            ));
        }
        let written = self.sensors.write_report(&IMU_ON_COMMAND)?;
        if written != IMU_ON_COMMAND.len() {
            return Err(HmdError::Protocol(format!(
                "IMU-on command: wrote {written} of {} bytes",
                IMU_ON_COMMAND.len()
            )));
        }
        self.sensors_started = true;
        Ok(())
    }

    fn poll_events(
        &mut self,
        timeout: Duration,
        events: &mut Vec<HeadsetEvent>,
    ) -> HmdResult<usize> {
        let before = events.len();
        for _ in 0..MAX_REPORTS_PER_POLL {
            let size = self
                .control
                .read_timeout(&mut self.buffer, Duration::ZERO)?;
            if size == 0 {
                break;
            }
            self.handle_control_report(size, events);
        }
        let mut wait = if events.len() > before {
            Duration::ZERO
        } else {
            timeout
        };
        for _ in 0..MAX_REPORTS_PER_POLL {
            let size = self.sensors.read_timeout(&mut self.buffer, wait)?;
            if size == 0 {
                break;
            }
            let host_ns = codebrix_hmd_v4l2::monotonic_ns();
            self.handle_sensors_report(size, host_ns, events);
            wait = Duration::ZERO;
        }
        Ok(events.len() - before)
    }

    /// Runs the profile's `headset.screenOn` (or `screenOff`) command list, after
    /// [`activate`](Self::activate) the first time the screens are switched on. Whether
    /// the command does anything depends on the model (its profile's notes say what is
    /// known); a failed send is returned.
    fn set_screens_on(&mut self, on: bool) -> HmdResult<()> {
        if on && !self.activated {
            self.activate()?;
        }
        let steps = if on { self.profile.headset.screen_on.clone() } else { self.profile.headset.screen_off.clone() };
        self.run_steps(&steps)
    }

    fn lens_separation_scale(&self) -> Option<LensSeparationScale> {
        self.lens_separation_scale
    }
}
