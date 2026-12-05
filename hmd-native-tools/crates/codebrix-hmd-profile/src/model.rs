//! The typed profile: one struct or enum per section of the schema
//! (`hmd-native-tools/specs/headset-profile-schema.md` has the field-by-field
//! description; the doc comment of each field here says the same in short), and the code
//! that reads each section from JSON and validates it.

use codebrix_hmd_core::{ControllerButton, ControllerCalibration, HeadsetCalibration, LensSeparationScale, PanelScanout};
use serde_json::Value;

use crate::error::{ProfileError, ProfileErrorKind as K, ProfileResult};
use crate::read::{Obj, hex_bytes_at, hex16_at, list_at, name_at, number_at, string_at, whole_at};

/// The protocol family: which native support drives the headset. A family is Rust code
/// in this library; a model of a family is a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProtocolFamily {
    /// Windows Mixed Reality headsets: the Microsoft "HoloLens Sensors" device (motion
    /// sensor, stored calibration, tracking cameras) plus a model-specific companion
    /// device, and Bluetooth motion controllers (`"wmr"`).
    Wmr,
}

impl ProtocolFamily {
    /// The family's name in profiles.
    pub fn name(self) -> &'static str {
        match self {
            Self::Wmr => "wmr",
        }
    }
}

/// Whether the profile describes a model this library was proven on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfileStatus {
    /// Proven on the real hardware (`"supported"`).
    Supported,
    /// Written from documentation or reference code, never run on the hardware: not a
    /// claim of support (`"untested"`).
    Untested,
}

/// The bus a device is found on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bus {
    /// USB (`"usb"`; the kernel's HID bus type 0x0003).
    Usb,
    /// Bluetooth (`"bluetooth"`; HID bus type 0x0005).
    Bluetooth,
}

impl Bus {
    /// The kernel's HID bus type number.
    pub fn hid_bus_type(self) -> u16 {
        match self {
            Self::Usb => 0x0003,
            Self::Bluetooth => 0x0005,
        }
    }

    /// The bus's name in profiles.
    pub fn name(self) -> &'static str {
        match self {
            Self::Usb => "usb",
            Self::Bluetooth => "bluetooth",
        }
    }
}

/// One device of the headset or a controller, by its identifiers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceId {
    /// The bus.
    pub bus: Bus,
    /// Vendor identifier.
    pub vendor_id: u16,
    /// Product identifier.
    pub product_id: u16,
    /// What the device is, in words (also written into the generated udev rules).
    pub description: String,
    /// Keep the desktop from taking the device's input (keys, pointer) for its own: the
    /// generated udev rules mark its input devices for libinput to ignore.
    pub hide_input_from_desktop: bool,
}

impl DeviceId {
    /// `vvvv:pppp`, lower-case hexadecimal.
    pub fn usb_id(&self) -> String {
        format!("{:04x}:{:04x}", self.vendor_id, self.product_id)
    }
}

/// The procedure that reads the headset's motion sensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MotionSensorProcedure {
    /// The HoloLens Sensors device's report 0x01 (four samples of gyroscope and
    /// accelerometer per report, 100 ns ticks), switched on by output report
    /// `02 07` (`"wmr-hololens-sensors"`).
    WmrHololensSensors,
}

/// One bit field of a report: `report[byte] & mask`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteMask {
    /// Byte offset in the report, report number at 0.
    pub byte: usize,
    /// The bits; set means pressed (or true).
    pub mask: u8,
}

/// The volume buttons' report of the control device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeButtonsReport {
    /// Report number.
    pub report_id: u8,
    /// The shortest report that carries the field, in bytes, report number included
    /// (a report of this number that is shorter is not decoded for it).
    pub length: usize,
    /// The volume-up button.
    pub up: ByteMask,
    /// The volume-down button.
    pub down: ByteMask,
}

/// The wear sensor's report of the control device: a byte that is non-zero while the
/// headset is worn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WearSensorReport {
    /// Report number.
    pub report_id: u8,
    /// The shortest report that carries the field, in bytes, report number included
    /// (a report of this number that is shorter is not decoded for it).
    pub length: usize,
    /// Byte offset of the value, report number at 0.
    pub byte: usize,
}

/// The lens-separation dial's report of the control device: an unsigned little-endian
/// field and how its raw value maps to the distance between the lenses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensSeparationReport {
    /// Report number.
    pub report_id: u8,
    /// The shortest report that carries the field, in bytes, report number included
    /// (a report of this number that is shorter is not decoded for it).
    pub length: usize,
    /// Byte offset of the field's first (least significant) byte, report number at 0.
    pub byte: usize,
    /// Width of the field in bits, from bit 0 of `byte` (1 to 16).
    pub bits: u32,
    /// How raw values map to the lens separation, when the profile gives the range.
    pub range: Option<LensSeparationScale>,
    /// Take the range from the device's own HID report descriptor when it declares this
    /// field with a usable logical and physical range (physical read as micrometres);
    /// `range` otherwise.
    pub prefer_descriptor: bool,
}

/// The control device's input reports the driver decodes. A report that matches none is
/// passed on as unknown.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ControlReports {
    /// The volume buttons, if the model has them.
    pub volume_buttons: Option<VolumeButtonsReport>,
    /// The wear (presence) sensor, if the model has one.
    pub wear_sensor: Option<WearSensorReport>,
    /// The lens-separation dial, if the model has one.
    pub lens_separation: Option<LensSeparationReport>,
    /// A device status report, passed on undecoded (any length).
    pub status_report_id: Option<u8>,
}

/// Which of the headset's HID devices a command step talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommandDevice {
    /// The sensor device (`"sensors"`).
    Sensors,
    /// The control (companion) device (`"control"`).
    Control,
}

/// One step of a command list: the closed vocabulary of the schema (no conditions, no
/// loops; `onlyIfDeclared` is the one exception, see there).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandStep {
    /// Pause (`{"op": "wait", "ms": N}`).
    Wait {
        /// Milliseconds, 0 to 10000.
        ms: u64,
    },
    /// Read a feature report and keep the answer for diagnostics
    /// (`{"op": "readFeature", "device", "reportId", "length", "onlyIfDeclared"}`).
    ReadFeature {
        /// The device.
        device: CommandDevice,
        /// Report number.
        report_id: u8,
        /// Buffer length, report number included (2 to 64).
        length: usize,
        /// Skip the step when the device's report descriptor can be read and does not
        /// declare this feature report (asking for an undeclared report runs into a USB
        /// timeout of several seconds).
        only_if_declared: bool,
    },
    /// Send a feature report (`{"op": "sendFeature", "device", "bytes", "onlyIfDeclared"}`).
    SendFeature {
        /// The device.
        device: CommandDevice,
        /// The report, report number first.
        bytes: Vec<u8>,
        /// As for [`CommandStep::ReadFeature`].
        only_if_declared: bool,
    },
    /// Send an output report (`{"op": "sendOutput", "device", "bytes"}`).
    SendOutput {
        /// The device.
        device: CommandDevice,
        /// The report, report number first.
        bytes: Vec<u8>,
    },
}

/// The headset section: its devices and how its control device is spoken to.
#[derive(Debug, Clone, PartialEq)]
pub struct HeadsetSection {
    /// The device that carries the motion sensor (and, in the WMR family, the stored
    /// calibration and the tracking cameras).
    pub sensor_device: DeviceId,
    /// The model's companion (control) device: the model is recognised by it.
    pub control_device: DeviceId,
    /// The headset's audio device, if it has one (only for the udev rules and the
    /// tools' sound output).
    pub audio_device: Option<DeviceId>,
    /// Model names the stored calibration may carry (informational: never used to match).
    pub calibration_names: Vec<String>,
    /// How the motion sensor is read.
    pub motion_sensor: MotionSensorProcedure,
    /// The control device's input reports.
    pub control_reports: ControlReports,
    /// Run once before the first screen-on command.
    pub activation: Vec<CommandStep>,
    /// Switch the panels on.
    pub screen_on: Vec<CommandStep>,
    /// Switch the panels off.
    pub screen_off: Vec<CommandStep>,
}

/// An EDID to recognise the headset's display output by. Every field given must match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdidMatch {
    /// The three-letter manufacturer id (for example `SEC`).
    pub manufacturer: String,
    /// The product code (EDID bytes 10 and 11, little-endian), if given.
    pub product_code: Option<u16>,
    /// The monitor name descriptor's text, if given.
    pub monitor_name: Option<String>,
}

/// How the display output is chosen: the output whose EDID matches when `edid` is
/// given, otherwise the first output marked non-desktop (RandR `non-desktop` = 1).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OutputMatch {
    /// The EDID to match.
    pub edid: Option<EdidMatch>,
}

/// The panel's native mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NativeMode {
    /// Width of the whole panel in pixels (both eyes).
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Refresh rate in hertz; absent: the highest the output offers at this size.
    pub refresh_hz: Option<f64>,
}

/// Which part of the panel each eye sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EyeLayout {
    /// One panel, left half for the left eye, right half for the right
    /// (`"sideBySideLeftEyeLeft"`).
    SideBySideLeftEyeLeft,
}

/// The display section.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplaySection {
    /// How the output is found.
    pub output: OutputMatch,
    /// The mode driven when the application asks for none.
    pub native_mode: NativeMode,
    /// Which half is which eye.
    pub eye_layout: EyeLayout,
    /// How the panel turns a frame into light.
    pub scanout: PanelScanout,
    /// Extra delay from scan-out to light in milliseconds; absent: the calibration's
    /// stated figure, else none.
    pub photon_latency_ms: Option<f64>,
}

/// The procedure that reads a stored headset calibration from the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeadsetCalibrationProcedure {
    /// The WMR configuration block of the sensor device: the multi-step read-out, the
    /// de-obfuscation and the JSON `CalibrationInformation` it holds
    /// (`"wmr-stored-calibration"`).
    WmrStoredCalibration,
}

/// Where the headset's calibration (optics, cameras, motion sensor) comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum HeadsetCalibrationSource {
    /// Read from the device by the named procedure (`{"source": "device", "procedure"}`).
    Device(HeadsetCalibrationProcedure),
    /// Written in the profile, in the model-independent form (`{"source": "inline",
    /// "headset": {...}}`): for a model that cannot supply its calibration.
    Inline(Box<HeadsetCalibration>),
}

/// How the camera images reach the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameTransport {
    /// The standard USB video interface (V4L2, kernel `uvcvideo`) (`"uvc"`).
    Uvc,
    /// Raw bulk transfers from the sensor device's vendor interface, as the reference
    /// driver reads them (`"usbBulk"`). Named so that profiles can state it; this library
    /// does not implement it and refuses to open such cameras.
    UsbBulk,
}

/// A USB interface and endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbEndpoint {
    /// Interface number.
    pub interface: u8,
    /// Endpoint number (an OUT endpoint: the direction bit is clear).
    pub endpoint: u8,
}

/// How the cameras' images are arranged in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameLayoutProcedure {
    /// The head-tracking cameras side by side in calibration order, below one metadata
    /// row (`"wmr-side-by-side"`).
    WmrSideBySide,
}

/// Byte offsets of the metadata fields in each camera's part of the metadata row
/// (16-bit fields big-endian).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetadataRow {
    /// Bytes of the row that must be present.
    pub size: usize,
    /// Analogue gain (one byte).
    pub gain: Option<usize>,
    /// Exposure in sensor lines (16 bits).
    pub exposure: usize,
    /// Image width (16 bits).
    pub width: Option<usize>,
    /// Image height (16 bits).
    pub height: Option<usize>,
    /// Frame length in lines (16 bits).
    pub frame_lines: Option<usize>,
    /// Line length in pixel clocks (16 bits).
    pub line_length: Option<usize>,
    /// Frame counter (one byte).
    pub sequence: usize,
}

/// What a frame of a camera cycle is exposed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameKind {
    /// Room tracking (`"room"`).
    Room,
    /// Controller tracking: a short exposure for the controllers' LEDs (`"controller"`).
    Controller,
}

/// An exposure and gain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExposureGain {
    /// Exposure in microseconds.
    pub exposure_us: u16,
    /// Analogue gain.
    pub gain: u8,
}

/// The controller-tracking frames interleaved with the room frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerFrames {
    /// The frame rate at which they occur.
    pub frame_rate: u32,
    /// The repeating order of frames (exactly one room frame per cycle).
    pub cycle: Vec<FrameKind>,
    /// The camera id that addresses each camera's controller frames in the exposure
    /// command, by camera location.
    pub camera_ids: Vec<(String, u16)>,
    /// Their exposure and gain after power-up, if known.
    pub power_up: Option<ExposureGain>,
}

impl ControllerFrames {
    /// The camera id of the controller frames of the camera at `location`.
    pub fn camera_id(&self, location: &str) -> Option<u16> {
        self.camera_ids.iter().find(|(l, _)| l == location).map(|(_, id)| *id)
    }
}

/// The cameras section.
#[derive(Debug, Clone, PartialEq)]
pub struct CamerasSection {
    /// How the images arrive.
    pub frame_transport: FrameTransport,
    /// Where exposure commands go (bulk OUT endpoint of the sensor device).
    pub command_channel: UsbEndpoint,
    /// How the images are arranged.
    pub frame_layout: FrameLayoutProcedure,
    /// The metadata row's fields.
    pub metadata_row: MetadataRow,
    /// The sensor's pixel clock (turns the metadata's line lengths into time).
    pub pixel_clock_hz: Option<u64>,
    /// Image bytes in the first USB payload of a frame (estimates when the exposure
    /// ended from the payload's arrival).
    pub first_payload_image_bytes: Option<usize>,
    /// Frame rates offered (required with the USB video transport; may be empty
    /// otherwise).
    pub frame_rates: Vec<u32>,
    /// The controller frames, if the model has them.
    pub controller_frames: Option<ControllerFrames>,
}

/// How the controllers connect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControllerConnection {
    /// Each controller is a Bluetooth HID device of its own (`"bluetooth"`).
    Bluetooth,
    /// The controllers talk to the headset, which passes their reports on through its
    /// sensor device, as the reference driver drives some WMR models
    /// (`"headsetTunnel"`). Named so that profiles can state it; this library does not
    /// implement it.
    HeadsetTunnel,
}

/// One accepted controller model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerModel {
    /// Display name.
    pub name: String,
    /// Its identifiers (bus Bluetooth).
    pub device: DeviceId,
}

/// The controllers' status report layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControllerReportLayout {
    /// The first-generation WMR controllers' report 0x01: buttons, thumbstick, trigger,
    /// trackpad, battery, accelerometer, gyroscope, timestamp (`"wmr-og"`).
    WmrOg,
}

/// The procedure that reads a controller's stored calibration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControllerCalibrationProcedure {
    /// The firmware block exchange of the WMR controllers: information, calibration and
    /// serial blocks, the calibration de-obfuscated (`"wmr-controller-firmware"`).
    WmrControllerFirmware,
}

/// Where the controllers' calibration (motion sensor, LED positions) comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum ControllerCalibrationSource {
    /// Read from each controller by the named procedure.
    Device(ControllerCalibrationProcedure),
    /// Written in the profile, in the model-independent form, per hand.
    Inline {
        /// The left controller.
        left: Box<ControllerCalibration>,
        /// The right controller.
        right: Box<ControllerCalibration>,
    },
}

/// Where the controllers' LED model comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LedModelSource {
    /// Each controller's own calibration (`"calibration"`).
    Calibration,
}

/// The procedure that pulses the controllers' LEDs in step with the controller frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LedSyncProcedure {
    /// The timesync and keepalive packets of the first-generation WMR controllers
    /// (`"wmr-og-timesync"`).
    WmrOgTimesync,
}

/// One button bit of the status report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonBit {
    /// The button.
    pub button: ControllerButton,
    /// Its bits in the button byte.
    pub mask: u8,
}

/// The measured light of one LED pulse as a function of where a controller frame's
/// exposure lies: energy per LED (1.0 on the lit plateau) against the offset of the
/// exposure's middle from the plateau's centre, microseconds; piecewise linear between
/// the points, 0 outside them.
#[derive(Debug, Clone, PartialEq)]
pub struct PulseModel {
    /// The LED train type it was measured with.
    pub train_type: u8,
    /// The exposure it was measured with, microseconds.
    pub exposure_us: f64,
    /// The points (offset in microseconds, level 0 to 1), offsets increasing.
    pub points: Vec<(f64, f64)>,
}

impl PulseModel {
    /// The level at `d_us` microseconds from the plateau's centre.
    pub fn level(&self, d_us: f64) -> f64 {
        let (Some(first), Some(last)) = (self.points.first(), self.points.last()) else {
            return 0.0;
        };
        if d_us < first.0 || d_us > last.0 {
            return 0.0;
        }
        for pair in self.points.windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            if d_us <= x1 {
                return y0 + (y1 - y0) * (d_us - x0) / (x1 - x0);
            }
        }
        last.1
    }
}

/// The controllers section.
#[derive(Debug, Clone, PartialEq)]
pub struct ControllersSection {
    /// How they connect.
    pub connection: ControllerConnection,
    /// The accepted models, in order of preference.
    pub models: Vec<ControllerModel>,
    /// Their report layout (required with a Bluetooth connection).
    pub report_layout: Option<ControllerReportLayout>,
    /// Where their calibration comes from.
    pub calibration: ControllerCalibrationSource,
    /// Where their LED model comes from, if they are tracked by LEDs.
    pub led_model: Option<LedModelSource>,
    /// How their LEDs are synchronised with the controller frames, if they can be.
    pub led_sync: Option<LedSyncProcedure>,
    /// The button bits.
    pub buttons: Vec<ButtonBit>,
    /// The battery byte's value for a full battery, if known.
    pub battery_raw_full: Option<u8>,
    /// The measured LED pulse, if known (simulations and offline comparisons).
    pub led_pulse: Option<PulseModel>,
}

impl ControllersSection {
    /// The accepted model with these identifiers.
    pub fn model(&self, vendor_id: u16, product_id: u16) -> Option<&ControllerModel> {
        self.models.iter().find(|m| m.device.vendor_id == vendor_id && m.device.product_id == product_id)
    }
}

/// The motion sensor's noise as continuous-time densities.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuNoiseFigures {
    /// Gyroscope white noise, rad/s/sqrt(Hz).
    pub gyro_noise: f64,
    /// Accelerometer white noise, m/s^2/sqrt(Hz).
    pub accel_noise: f64,
    /// Gyroscope bias random walk, rad/s^2/sqrt(Hz).
    pub gyro_bias_walk: f64,
    /// Accelerometer bias random walk, m/s^3/sqrt(Hz).
    pub accel_bias_walk: f64,
}

/// Tracking defaults and quirks of the model, measured or chosen for it (the profile's
/// `notes` say which, for each key).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackingSection {
    /// Added to every camera frame's exposure middle on the motion sensor's clock,
    /// milliseconds (the start value; the visual-inertial tracker refines it).
    pub camera_time_offset_ms: f64,
    /// The motion sensor's noise; absent: the figures the calibration states.
    pub motion_sensor_noise: Option<ImuNoiseFigures>,
    /// The controller tracking's defaults for this model, in the keys of the settings
    /// file's `controller_tracking` section (applied before the user's settings; the
    /// family code checks each key and value when it applies them).
    pub controller_tracking: serde_json::Map<String, Value>,
}

/// Vocabulary of protocol families.
pub(crate) const FAMILIES: &[(&str, ProtocolFamily)] = &[("wmr", ProtocolFamily::Wmr)];

fn device(o: &Obj, key: &str) -> ProfileResult<DeviceId> {
    let d = o.obj(key)?;
    let id = DeviceId {
        bus: d.name("bus", &[("usb", Bus::Usb), ("bluetooth", Bus::Bluetooth)], K::UnknownValue)?,
        vendor_id: hex16_at(d.req("vendorId")?, &d.at("vendorId"))?,
        product_id: hex16_at(d.req("productId")?, &d.at("productId"))?,
        description: d.opt_string("description")?.unwrap_or_default(),
        hide_input_from_desktop: d.bool_or("hideInputFromDesktop", false)?,
    };
    d.done();
    Ok(id)
}

fn report_id(o: &Obj, key: &str) -> ProfileResult<u8> {
    Ok(o.whole(key, 1, 255)? as u8)
}

fn byte_mask(o: &Obj, key: &str, length: usize) -> ProfileResult<ByteMask> {
    let b = o.obj(key)?;
    let byte = b.whole("byte", 1, 63)? as usize;
    if byte >= length {
        return Err(ProfileError::new(&b.at("byte"), K::OutOfRange, format!("byte {byte} lies outside the report's {length} bytes")));
    }
    let mask = b.whole("mask", 1, 255)? as u8;
    b.done();
    Ok(ByteMask { byte, mask })
}

fn control_reports(o: &Obj) -> ProfileResult<ControlReports> {
    let mut reports = ControlReports::default();
    if let Some(v) = o.opt_obj("volumeButtons")? {
        let report_id = report_id(&v, "reportId")?;
        let length = v.whole("length", 2, 64)? as usize;
        reports.volume_buttons =
            Some(VolumeButtonsReport { report_id, length, up: byte_mask(&v, "up", length)?, down: byte_mask(&v, "down", length)? });
        v.done();
    }
    if let Some(w) = o.opt_obj("wearSensor")? {
        let report_id = report_id(&w, "reportId")?;
        let length = w.whole("length", 2, 64)? as usize;
        let byte = w.whole("byte", 1, 63)? as usize;
        if byte >= length {
            return Err(ProfileError::new(&w.at("byte"), K::OutOfRange, format!("byte {byte} lies outside the report's {length} bytes")));
        }
        reports.wear_sensor = Some(WearSensorReport { report_id, length, byte });
        w.done();
    }
    if let Some(l) = o.opt_obj("lensSeparation")? {
        let report_id = report_id(&l, "reportId")?;
        let length = l.whole("length", 2, 64)? as usize;
        let byte = l.whole("byte", 1, 63)? as usize;
        let bits = l.whole("bits", 1, 16)? as u32;
        if byte + (bits as usize).div_ceil(8) > length {
            return Err(ProfileError::new(&l.at("bits"), K::OutOfRange, format!("{bits} bits from byte {byte} do not fit the report's {length} bytes")));
        }
        let max_raw = (1i64 << bits) - 1;
        let raw_min = l.opt_whole("rawMin", 0, max_raw)?;
        let raw_max = l.opt_whole("rawMax", 0, max_raw)?;
        let min_um = l.opt_whole("minMicrometres", 1, 1_000_000)?;
        let max_um = l.opt_whole("maxMicrometres", 1, 1_000_000)?;
        let range = match (raw_min, raw_max, min_um, max_um) {
            (Some(a), Some(b), Some(c), Some(d)) => {
                if a == b {
                    return Err(ProfileError::new(&l.at("rawMax"), K::Invalid, "rawMin and rawMax must differ"));
                }
                Some(LensSeparationScale { raw_min: a as u16, raw_max: b as u16, min_metres: c as f64 / 1e6, max_metres: d as f64 / 1e6 })
            }
            (None, None, None, None) => None,
            _ => {
                return Err(ProfileError::new(
                    l.path(),
                    K::Missing,
                    "rawMin, rawMax, minMicrometres and maxMicrometres go together: give all four or none",
                ));
            }
        };
        let prefer_descriptor = l.bool_or("preferDescriptor", false)?;
        reports.lens_separation = Some(LensSeparationReport { report_id, length, byte, bits, range, prefer_descriptor });
        l.done();
    }
    reports.status_report_id = o.opt_whole("statusReportId", 1, 255)?.map(|x| x as u8);
    Ok(reports)
}

fn command_list(o: &Obj, key: &str) -> ProfileResult<Vec<CommandStep>> {
    let Some(v) = o.opt(key) else { return Ok(Vec::new()) };
    let path = o.at(key);
    let list = list_at(v, &path)?;
    if list.len() > 32 {
        return Err(ProfileError::new(&path, K::OutOfRange, format!("{} steps; at most 32 are allowed", list.len())));
    }
    let devices = [("control", CommandDevice::Control), ("sensors", CommandDevice::Sensors)];
    #[derive(Clone, Copy)]
    enum Op {
        Wait,
        ReadFeature,
        SendFeature,
        SendOutput,
    }
    let ops = [("wait", Op::Wait), ("readFeature", Op::ReadFeature), ("sendFeature", Op::SendFeature), ("sendOutput", Op::SendOutput)];
    let mut steps = Vec::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        let s = Obj::new(item, &format!("{path}[{i}]"), o.warnings())?;
        let step = match s.name("op", &ops, K::UnknownValue)? {
            Op::Wait => CommandStep::Wait { ms: s.whole("ms", 0, 10_000)? as u64 },
            Op::ReadFeature => CommandStep::ReadFeature {
                device: s.name("device", &devices, K::UnknownValue)?,
                report_id: report_id(&s, "reportId")?,
                length: s.whole("length", 2, 64)? as usize,
                only_if_declared: s.bool_or("onlyIfDeclared", false)?,
            },
            Op::SendFeature => CommandStep::SendFeature {
                device: s.name("device", &devices, K::UnknownValue)?,
                bytes: hex_bytes_at(s.req("bytes")?, &s.at("bytes"))?,
                only_if_declared: s.bool_or("onlyIfDeclared", false)?,
            },
            Op::SendOutput => CommandStep::SendOutput {
                device: s.name("device", &devices, K::UnknownValue)?,
                bytes: hex_bytes_at(s.req("bytes")?, &s.at("bytes"))?,
            },
        };
        s.done();
        steps.push(step);
    }
    Ok(steps)
}

pub(crate) fn headset_section(o: &Obj) -> ProfileResult<HeadsetSection> {
    let h = o.obj("headset")?;
    let sensor_device = device(&h, "sensorDevice")?;
    let control_device = device(&h, "controlDevice")?;
    for (key, d) in [("sensorDevice", &sensor_device), ("controlDevice", &control_device)] {
        if d.bus != Bus::Usb {
            return Err(ProfileError::new(&h.at(&format!("{key}.bus")), K::Invalid, "the headset's devices are USB devices"));
        }
    }
    let audio_device = if h.opt("audioDevice").is_some() { Some(device(&h, "audioDevice")?) } else { None };
    let calibration_names = match h.opt("calibrationNames") {
        None => Vec::new(),
        Some(v) => {
            let path = h.at("calibrationNames");
            list_at(v, &path)?.iter().enumerate().map(|(i, s)| string_at(s, &format!("{path}[{i}]"))).collect::<ProfileResult<_>>()?
        }
    };
    let m = h.obj("motionSensor")?;
    let motion_sensor = m.name("procedure", &[("wmr-hololens-sensors", MotionSensorProcedure::WmrHololensSensors)], K::UnknownProcedure)?;
    m.done();
    let control_reports = match h.opt_obj("controlReports")? {
        Some(c) => {
            let r = control_reports(&c)?;
            c.done();
            r
        }
        None => ControlReports::default(),
    };
    let section = HeadsetSection {
        sensor_device,
        control_device,
        audio_device,
        calibration_names,
        motion_sensor,
        control_reports,
        activation: command_list(&h, "activation")?,
        screen_on: command_list(&h, "screenOn")?,
        screen_off: command_list(&h, "screenOff")?,
    };
    h.done();
    Ok(section)
}

pub(crate) fn display_section(o: &Obj) -> ProfileResult<DisplaySection> {
    let d = o.obj("display")?;
    let output = match d.opt_obj("output")? {
        None => OutputMatch::default(),
        Some(out) => {
            let edid = match out.opt_obj("edid")? {
                None => None,
                Some(e) => {
                    let manufacturer = e.string("manufacturer")?;
                    if manufacturer.len() != 3 || !manufacturer.bytes().all(|b| b.is_ascii_uppercase()) {
                        return Err(ProfileError::new(&e.at("manufacturer"), K::Invalid, format!("\"{manufacturer}\" is not a three-letter upper-case EDID manufacturer id")));
                    }
                    let product_code = e.opt("productCode").map(|v| hex16_at(v, &e.at("productCode"))).transpose()?;
                    let monitor_name = e.opt_string("monitorName")?;
                    if monitor_name.as_ref().is_some_and(|n| n.len() > 13) {
                        return Err(ProfileError::new(&e.at("monitorName"), K::OutOfRange, "an EDID monitor name has at most 13 characters"));
                    }
                    e.done();
                    Some(EdidMatch { manufacturer, product_code, monitor_name })
                }
            };
            out.done();
            OutputMatch { edid }
        }
    };
    let m = d.obj("nativeMode")?;
    let native_mode = NativeMode {
        width: m.whole("width", 2, 16384)? as u32,
        height: m.whole("height", 1, 16384)? as u32,
        refresh_hz: m.opt_number("refreshRateHz", 1.0, 1000.0)?,
    };
    m.done();
    let eye_layout = d.name("eyeLayout", &[("sideBySideLeftEyeLeft", EyeLayout::SideBySideLeftEyeLeft)], K::UnknownValue)?;
    if eye_layout == EyeLayout::SideBySideLeftEyeLeft && native_mode.width % 2 != 0 {
        return Err(ProfileError::new(&d.at("nativeMode.width"), K::Invalid, "a side-by-side panel needs an even width"));
    }
    let scanout = d.name(
        "scanout",
        &[("global", PanelScanout::Global), ("rollingTopToBottom", PanelScanout::RollingTopToBottom)],
        K::UnknownValue,
    )?;
    let photon_latency_ms = d.opt_number("photonLatencyMs", 0.0, 100.0)?;
    d.done();
    Ok(DisplaySection { output, native_mode, eye_layout, scanout, photon_latency_ms })
}

pub(crate) fn calibration_section(o: &Obj) -> ProfileResult<HeadsetCalibrationSource> {
    let c = o.obj("calibration")?;
    #[derive(Clone, Copy)]
    enum Source {
        Device,
        Inline,
    }
    let source = match c.name("source", &[("device", Source::Device), ("inline", Source::Inline)], K::UnknownValue)? {
        Source::Device => HeadsetCalibrationSource::Device(c.name(
            "procedure",
            &[("wmr-stored-calibration", HeadsetCalibrationProcedure::WmrStoredCalibration)],
            K::UnknownProcedure,
        )?),
        Source::Inline => HeadsetCalibrationSource::Inline(Box::new(crate::inline::headset_calibration(c.obj("headset")?)?)),
    };
    c.done();
    Ok(source)
}

fn offset_in_row(r: &Obj, key: &str, size: usize, width: usize) -> ProfileResult<Option<usize>> {
    let Some(x) = r.opt_whole(key, 0, 4095)? else { return Ok(None) };
    let x = x as usize;
    if x + width > size {
        return Err(ProfileError::new(&r.at(key), K::OutOfRange, format!("a {width}-byte field at byte {x} does not fit the {size} bytes of the row")));
    }
    Ok(Some(x))
}

pub(crate) fn cameras_section(o: &Obj) -> ProfileResult<Option<CamerasSection>> {
    let Some(c) = o.opt_obj("cameras")? else { return Ok(None) };
    let frame_transport = c.name("frameTransport", &[("uvc", FrameTransport::Uvc), ("usbBulk", FrameTransport::UsbBulk)], K::UnknownValue)?;
    let ch = c.obj("commandChannel")?;
    let command_channel = UsbEndpoint { interface: ch.whole("interface", 0, 255)? as u8, endpoint: ch.whole("endpoint", 1, 15)? as u8 };
    ch.done();
    let frame_layout = c.name("frameLayout", &[("wmr-side-by-side", FrameLayoutProcedure::WmrSideBySide)], K::UnknownProcedure)?;
    let r = c.obj("metadataRow")?;
    let size = r.whole("size", 1, 4096)? as usize;
    let missing = |key: &str| ProfileError::new(&r.at(key), K::Missing, "required field is missing");
    let metadata_row = MetadataRow {
        size,
        gain: offset_in_row(&r, "gain", size, 1)?,
        exposure: offset_in_row(&r, "exposure", size, 2)?.ok_or_else(|| missing("exposure"))?,
        width: offset_in_row(&r, "width", size, 2)?,
        height: offset_in_row(&r, "height", size, 2)?,
        frame_lines: offset_in_row(&r, "frameLines", size, 2)?,
        line_length: offset_in_row(&r, "lineLength", size, 2)?,
        sequence: offset_in_row(&r, "sequence", size, 1)?.ok_or_else(|| missing("sequence"))?,
    };
    r.done();
    let pixel_clock_hz = c.opt_whole("pixelClockHz", 1, 10_000_000_000)?.map(|x| x as u64);
    let first_payload_image_bytes = c.opt_whole("firstPayloadImageBytes", 1, 16 * 1024 * 1024)?.map(|x| x as usize);
    if frame_transport == FrameTransport::Uvc {
        // The USB video path stamps frames by their arrival and needs these to place the
        // exposure in time; the metadata row's size fields are checked against the layout.
        let need = |present: bool, key: &str| {
            if present { Ok(()) } else { Err(ProfileError::new(&c.at(key), K::Missing, "required with frameTransport \"uvc\"")) }
        };
        need(pixel_clock_hz.is_some(), "pixelClockHz")?;
        need(first_payload_image_bytes.is_some(), "firstPayloadImageBytes")?;
        for (present, key) in [
            (metadata_row.gain.is_some(), "metadataRow.gain"),
            (metadata_row.width.is_some(), "metadataRow.width"),
            (metadata_row.height.is_some(), "metadataRow.height"),
            (metadata_row.frame_lines.is_some(), "metadataRow.frameLines"),
            (metadata_row.line_length.is_some(), "metadataRow.lineLength"),
        ] {
            need(present, key)?;
        }
    }
    let rates_path = c.at("frameRates");
    let frame_rates: Vec<u32> = match c.opt("frameRates") {
        // The USB video path chooses its rate from this list; other transports may not
        // offer a choice.
        None if frame_transport == FrameTransport::Uvc => {
            return Err(ProfileError::new(&rates_path, K::Missing, "required with frameTransport \"uvc\""));
        }
        None => Vec::new(),
        Some(v) => list_at(v, &rates_path)?
            .iter()
            .enumerate()
            .map(|(i, v)| whole_at(v, &format!("{rates_path}[{i}]"), 1, 1000).map(|x| x as u32))
            .collect::<ProfileResult<_>>()?,
    };
    if c.opt("frameRates").is_some() && frame_rates.is_empty() {
        return Err(ProfileError::new(&rates_path, K::OutOfRange, "at least one frame rate is needed"));
    }
    let controller_frames = match c.opt_obj("controllerFrames")? {
        None => None,
        Some(f) => {
            let frame_rate = f.whole("frameRate", 1, 1000)? as u32;
            if !frame_rates.is_empty() && !frame_rates.contains(&frame_rate) {
                return Err(ProfileError::new(&f.at("frameRate"), K::Invalid, format!("{frame_rate} is not one of frameRates")));
            }
            let cycle_path = f.at("cycle");
            let cycle: Vec<FrameKind> = list_at(f.req("cycle")?, &cycle_path)?
                .iter()
                .enumerate()
                .map(|(i, v)| name_at(v, &format!("{cycle_path}[{i}]"), &[("room", FrameKind::Room), ("controller", FrameKind::Controller)], K::UnknownValue))
                .collect::<ProfileResult<_>>()?;
            if !(2..=8).contains(&cycle.len()) {
                return Err(ProfileError::new(&cycle_path, K::OutOfRange, format!("{} frames; a cycle has 2 to 8", cycle.len())));
            }
            if cycle.iter().filter(|k| **k == FrameKind::Room).count() != 1 {
                return Err(ProfileError::new(&cycle_path, K::Invalid, "a cycle has exactly one room frame"));
            }
            let ids = f.obj("cameraIds")?;
            let mut camera_ids = Vec::new();
            if let Some(map) = f.req("cameraIds")?.as_object() {
                for key in map.keys() {
                    if !is_location(key) {
                        return Err(ProfileError::new(&ids.at(key), K::Invalid, format!("\"{key}\" is not a camera location (two capital letters and a digit, for example HT0)")));
                    }
                    camera_ids.push((key.clone(), ids.whole(key, 0, 65535)? as u16));
                }
            }
            if camera_ids.is_empty() {
                return Err(ProfileError::new(&ids.path().to_string(), K::OutOfRange, "at least one camera id is needed"));
            }
            ids.done();
            let power_up = match f.opt_obj("powerUp")? {
                None => None,
                Some(p) => {
                    let e = ExposureGain { exposure_us: p.whole("exposureUs", 0, 65535)? as u16, gain: p.whole("gain", 0, 255)? as u8 };
                    p.done();
                    Some(e)
                }
            };
            f.done();
            Some(ControllerFrames { frame_rate, cycle, camera_ids, power_up })
        }
    };
    c.done();
    Ok(Some(CamerasSection {
        frame_transport,
        command_channel,
        frame_layout,
        metadata_row,
        pixel_clock_hz,
        first_payload_image_bytes,
        frame_rates,
        controller_frames,
    }))
}

fn is_location(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 3 && b[0].is_ascii_uppercase() && b[1].is_ascii_uppercase() && b[2].is_ascii_digit()
}

/// Vocabulary of controller buttons.
const BUTTONS: &[(&str, ControllerButton)] = &[
    ("menu", ControllerButton::Menu),
    ("system", ControllerButton::System),
    ("grip", ControllerButton::Grip),
    ("thumbstickClick", ControllerButton::ThumbstickClick),
    ("trackpadClick", ControllerButton::TrackpadClick),
    ("trackpadTouch", ControllerButton::TrackpadTouch),
    ("pairing", ControllerButton::Pairing),
];

pub(crate) fn controllers_section(o: &Obj, cameras: Option<&CamerasSection>) -> ProfileResult<Option<ControllersSection>> {
    let Some(c) = o.opt_obj("controllers")? else { return Ok(None) };
    let connection = c.name(
        "connection",
        &[("bluetooth", ControllerConnection::Bluetooth), ("headsetTunnel", ControllerConnection::HeadsetTunnel)],
        K::UnknownValue,
    )?;
    let mut models = Vec::new();
    if let Some(v) = c.opt("models") {
        let path = c.at("models");
        for (i, item) in list_at(v, &path)?.iter().enumerate() {
            let m = Obj::new(item, &format!("{path}[{i}]"), c.warnings())?;
            let name = m.string("name")?;
            let device = DeviceId {
                bus: m.name("bus", &[("usb", Bus::Usb), ("bluetooth", Bus::Bluetooth)], K::UnknownValue)?,
                vendor_id: hex16_at(m.req("vendorId")?, &m.at("vendorId"))?,
                product_id: hex16_at(m.req("productId")?, &m.at("productId"))?,
                description: m.opt_string("description")?.unwrap_or_else(|| name.clone()),
                hide_input_from_desktop: m.bool_or("hideInputFromDesktop", true)?,
            };
            if device.bus != Bus::Bluetooth {
                return Err(ProfileError::new(&m.at("bus"), K::Invalid, "controllers listed as models connect over Bluetooth"));
            }
            if models.iter().any(|x: &ControllerModel| x.device.vendor_id == device.vendor_id && x.device.product_id == device.product_id) {
                return Err(ProfileError::new(&m.at("productId"), K::Invalid, format!("{} is listed twice", device.usb_id())));
            }
            m.done();
            models.push(ControllerModel { name, device });
        }
    }
    let report_layout = match c.opt("reportLayout") {
        None => None,
        Some(v) => Some(name_at(v, &c.at("reportLayout"), &[("wmr-og", ControllerReportLayout::WmrOg)], K::UnknownValue)?),
    };
    if connection == ControllerConnection::Bluetooth {
        if models.is_empty() {
            return Err(ProfileError::new(&c.at("models"), K::Missing, "Bluetooth controllers are found by their identifiers: list at least one model"));
        }
        if report_layout.is_none() {
            return Err(ProfileError::new(&c.at("reportLayout"), K::Missing, "required with connection \"bluetooth\""));
        }
    }
    let cal = c.obj("calibration")?;
    #[derive(Clone, Copy)]
    enum Source {
        Device,
        Inline,
    }
    let calibration = match cal.name("source", &[("device", Source::Device), ("inline", Source::Inline)], K::UnknownValue)? {
        Source::Device => ControllerCalibrationSource::Device(cal.name(
            "procedure",
            &[("wmr-controller-firmware", ControllerCalibrationProcedure::WmrControllerFirmware)],
            K::UnknownProcedure,
        )?),
        Source::Inline => ControllerCalibrationSource::Inline {
            left: Box::new(crate::inline::controller_calibration(cal.obj("left")?, codebrix_hmd_core::Hand::Left)?),
            right: Box::new(crate::inline::controller_calibration(cal.obj("right")?, codebrix_hmd_core::Hand::Right)?),
        },
    };
    cal.done();
    let led_model = match c.opt("ledModel") {
        None => None,
        Some(v) => Some(name_at(v, &c.at("ledModel"), &[("calibration", LedModelSource::Calibration)], K::UnknownValue)?),
    };
    let led_sync = match c.opt_obj("ledSync")? {
        None => None,
        Some(s) => {
            let p = s.name("procedure", &[("wmr-og-timesync", LedSyncProcedure::WmrOgTimesync)], K::UnknownProcedure)?;
            s.done();
            if cameras.and_then(|c| c.controller_frames.as_ref()).is_none() {
                return Err(ProfileError::new(&c.at("ledSync"), K::Invalid, "LED sync needs controller frames (cameras.controllerFrames)"));
            }
            if led_model.is_none() {
                return Err(ProfileError::new(&c.at("ledModel"), K::Missing, "LED sync needs an LED model"));
            }
            Some(p)
        }
    };
    let mut buttons = Vec::new();
    if let Some(b) = c.opt_obj("buttons")? {
        for &(name, button) in BUTTONS {
            if let Some(mask) = b.opt_whole(name, 1, 255)? {
                buttons.push(ButtonBit { button, mask: mask as u8 });
            }
        }
        b.done();
    }
    let battery_raw_full = match c.opt_obj("battery")? {
        None => None,
        Some(b) => {
            let full = b.whole("rawFull", 1, 255)? as u8;
            b.done();
            Some(full)
        }
    };
    let led_pulse = match c.opt_obj("ledPulse")? {
        None => None,
        Some(p) => {
            let train_type = p.whole("trainType", 1, 3)? as u8;
            let exposure_us = p.number("exposureUs", 1.0, 100_000.0)?;
            let path = p.at("points");
            let mut points = Vec::new();
            for (i, v) in list_at(p.req("points")?, &path)?.iter().enumerate() {
                let at = format!("{path}[{i}]");
                let pair = list_at(v, &at)?;
                if pair.len() != 2 {
                    return Err(ProfileError::new(&at, K::OutOfRange, "a point is [offset in microseconds, level]"));
                }
                let x = number_at(&pair[0], &format!("{at}[0]"), -1e6, 1e6)?;
                let y = number_at(&pair[1], &format!("{at}[1]"), 0.0, 1.0)?;
                if points.last().is_some_and(|&(px, _)| x <= px) {
                    return Err(ProfileError::new(&format!("{at}[0]"), K::Invalid, "offsets must increase from point to point"));
                }
                points.push((x, y));
            }
            if points.len() < 2 {
                return Err(ProfileError::new(&path, K::OutOfRange, "at least two points are needed"));
            }
            p.done();
            Some(PulseModel { train_type, exposure_us, points })
        }
    };
    c.done();
    Ok(Some(ControllersSection { connection, models, report_layout, calibration, led_model, led_sync, buttons, battery_raw_full, led_pulse }))
}

pub(crate) fn tracking_section(o: &Obj) -> ProfileResult<TrackingSection> {
    let Some(t) = o.opt_obj("tracking")? else { return Ok(TrackingSection::default()) };
    let camera_time_offset_ms = t.opt_number("cameraTimeOffsetMs", -50.0, 50.0)?.unwrap_or(0.0);
    let motion_sensor_noise = match t.opt_obj("motionSensorNoise")? {
        None => None,
        Some(n) => {
            let figures = ImuNoiseFigures {
                gyro_noise: n.number("gyroNoise", 1e-9, 1.0)?,
                accel_noise: n.number("accelNoise", 1e-9, 10.0)?,
                gyro_bias_walk: n.number("gyroBiasWalk", 1e-12, 1.0)?,
                accel_bias_walk: n.number("accelBiasWalk", 1e-12, 10.0)?,
            };
            n.done();
            Some(figures)
        }
    };
    let controller_tracking = match t.opt("controllerTracking") {
        None => serde_json::Map::new(),
        Some(Value::Object(map)) => {
            for (key, value) in map {
                if matches!(value, Value::Object(_) | Value::Array(_) | Value::Null) {
                    return Err(ProfileError::new(
                        &t.at(&format!("controllerTracking.{key}")),
                        K::WrongType,
                        format!("expected a number, a string or true/false, found {}", crate::read::kind_of(value)),
                    ));
                }
            }
            map.clone()
        }
        Some(other) => {
            return Err(ProfileError::new(&t.at("controllerTracking"), K::WrongType, format!("expected an object, found {}", crate::read::kind_of(other))));
        }
    };
    t.done();
    Ok(TrackingSection { camera_time_offset_ms, motion_sensor_noise, controller_tracking })
}
