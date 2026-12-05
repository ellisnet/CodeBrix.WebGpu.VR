//! Direct access to Linux `hidraw` devices.
//!
//! This talks to the kernel's hidraw character devices with plain system
//! calls, so no C HID library is involved. Devices are located by scanning
//! `/sys/class/hidraw`, which needs no special permission; opening one needs
//! read/write access to its `/dev/hidrawN` node (normally granted by a udev
//! rule; this repository's are generated from the headset profile, see
//! `hmd-native-tools/setup/70-odyssey-hmd.rules` and `codebrix_hmd_profile::udev_rules`).
//!
//! `codebrix_hmd_wmr` uses it for the headset's HoloLens Sensors and companion devices
//! (USB) and for the motion controllers (Bluetooth, one hidraw device each).
//! Report descriptors are parsed here ([`declared_fields`], [`declared_reports`])
//! because the Samsung HMD Odyssey's companion device is decoded from its own
//! descriptor and asking a device for a report it does not declare can block for
//! seconds (observed on that device: a feature or Get_Report request it does not
//! answer runs into a USB timeout of about 5 s).
//!
//! Nothing here is specific to a headset: a report read from a numbered-report device
//! starts with its report number, a write sends the bytes as given (report number
//! first), and the bus type tells a USB device from a Bluetooth one.

#![warn(missing_docs)]

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::time::Duration;

/// HID bus type for USB, as it appears in the `HID_ID` uevent field.
pub const BUS_USB: u16 = 0x0003;
/// HID bus type for Bluetooth, as it appears in the `HID_ID` uevent field.
pub const BUS_BLUETOOTH: u16 = 0x0005;

/// A hidraw device found on the system (not yet opened).
#[derive(Debug, Clone)]
pub struct HidDeviceInfo {
    /// Device node, for example `/dev/hidraw5`.
    pub node: PathBuf,
    /// Bus type (`BUS_USB`, `BUS_BLUETOOTH`, ...).
    pub bus: u16,
    /// Vendor identifier.
    pub vendor_id: u16,
    /// Product identifier.
    pub product_id: u16,
    /// Name reported by the kernel (`HID_NAME`).
    pub name: String,
}

/// Lists every hidraw device on the system.
pub fn enumerate() -> io::Result<Vec<HidDeviceInfo>> {
    let mut found = Vec::new();
    for entry in fs::read_dir("/sys/class/hidraw")? {
        let entry = entry?;
        let uevent = match fs::read_to_string(entry.path().join("device/uevent")) {
            Ok(text) => text,
            Err(_) => continue,
        };
        let mut ids = None;
        let mut name = String::new();
        for line in uevent.lines() {
            if let Some(value) = line.strip_prefix("HID_ID=") {
                ids = parse_hid_id(value);
            } else if let Some(value) = line.strip_prefix("HID_NAME=") {
                name = value.to_string();
            }
        }
        if let Some((bus, vendor_id, product_id)) = ids {
            found.push(HidDeviceInfo {
                node: PathBuf::from("/dev").join(entry.file_name()),
                bus,
                vendor_id,
                product_id,
                name,
            });
        }
    }
    found.sort_by(|a, b| a.node.cmp(&b.node));
    Ok(found)
}

/// Finds the first hidraw device with the given vendor and product identifier.
pub fn find(vendor_id: u16, product_id: u16) -> io::Result<Option<HidDeviceInfo>> {
    Ok(enumerate()?
        .into_iter()
        .find(|d| d.vendor_id == vendor_id && d.product_id == product_id))
}

impl HidDeviceInfo {
    /// Reads the device's HID report descriptor (from sysfs; needs no access
    /// to the device node).
    pub fn report_descriptor(&self) -> io::Result<Vec<u8>> {
        let name = self.node.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "device node has no file name")
        })?;
        fs::read(
            PathBuf::from("/sys/class/hidraw")
                .join(name)
                .join("device/report_descriptor"),
        )
    }
}

/// The three kinds of HID report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReportKind {
    /// Sent by the device (read with [`HidDevice::read_timeout`]).
    Input,
    /// Sent to the device (with [`HidDevice::write`]).
    Output,
    /// Read or written on request ([`HidDevice::get_feature`],
    /// [`HidDevice::set_feature`]).
    Feature,
}

/// A report declared in a report descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclaredReport {
    /// Input, output or feature.
    pub kind: ReportKind,
    /// Report number (0 when the device does not number its reports).
    pub id: u8,
    /// Payload size in bits, not counting the report number.
    pub bits: u32,
}

impl DeclaredReport {
    /// Payload size in whole bytes, not counting the report number.
    pub fn bytes(&self) -> usize {
        self.bits.div_ceil(8) as usize
    }
}

/// One field (one Input, Output or Feature main item) of a report declared in
/// a report descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclaredField {
    /// Input, output or feature.
    pub kind: ReportKind,
    /// Report number (0 when the device does not number its reports).
    pub id: u8,
    /// Position of the field's first bit in the report payload (not counting
    /// the report number), counted from bit 0 of the first payload byte.
    pub bit_offset: u32,
    /// Size of one value, in bits (Report Size).
    pub bit_size: u32,
    /// Number of values (Report Count).
    pub count: u32,
    /// Whether the main item is marked Constant (padding or fixed data).
    pub constant: bool,
    /// The first usage declared for the field (from Usage or Usage Minimum),
    /// as `usage page << 16 | usage id`, if any.
    pub usage: Option<u32>,
    /// Logical Minimum: the smallest value the field reports.
    pub logical_min: i32,
    /// Logical Maximum: the largest value the field reports.
    pub logical_max: i32,
    /// Physical Minimum: the physical quantity at `logical_min` (equal to
    /// `logical_min` when the descriptor declares no physical range).
    pub physical_min: i32,
    /// Physical Maximum: the physical quantity at `logical_max` (equal to
    /// `logical_max` when the descriptor declares no physical range).
    pub physical_max: i32,
}

impl DeclaredField {
    /// Converts a value of this field to its physical quantity, linearly from
    /// the logical range to the physical range (in the physical range's own,
    /// device-defined unit). `None` if the logical range is empty.
    pub fn to_physical(&self, value: i32) -> Option<f64> {
        let logical = f64::from(self.logical_max) - f64::from(self.logical_min);
        if logical == 0.0 {
            return None;
        }
        let physical = f64::from(self.physical_max) - f64::from(self.physical_min);
        Some(f64::from(self.physical_min) + (f64::from(value) - f64::from(self.logical_min)) * physical / logical)
    }
}

/// Lists the fields a HID report descriptor declares, in descriptor order.
///
/// Interpreted: Usage Page, Logical and Physical Minimum and Maximum, Report
/// ID, Report Size, Report Count, Push and Pop, Usage and Usage Minimum, and
/// the Input, Output and Feature main items. Units are not interpreted.
pub fn declared_fields(descriptor: &[u8]) -> Vec<DeclaredField> {
    #[derive(Clone, Copy, Default)]
    struct Globals {
        id: u8,
        size: u32,
        count: u32,
        usage_page: u32,
        // Raw item data and data size, interpreted when a main item uses them.
        logical_min: (u32, usize),
        logical_max: (u32, usize),
        physical_min: (u32, usize),
        physical_max: (u32, usize),
    }
    // Item data is little-endian; minimums are signed, and so are maximums
    // unless that would put them below the minimum (a common shortcut in
    // descriptors, for example a maximum of 0xff with a minimum of 0).
    fn signed((value, size): (u32, usize)) -> i32 {
        match size {
            1 => value as u8 as i8 as i32,
            2 => value as u16 as i16 as i32,
            _ => value as i32,
        }
    }
    fn maximum(raw: (u32, usize), min: i32) -> i32 {
        let s = signed(raw);
        if s < min { raw.0.min(i32::MAX as u32) as i32 } else { s }
    }
    let mut globals = Globals::default();
    let mut stack = Vec::new();
    let mut usage: Option<u32> = None;
    let mut fields: Vec<DeclaredField> = Vec::new();
    let mut i = 0;
    while i < descriptor.len() {
        let prefix = descriptor[i];
        if prefix == 0xfe {
            // Long item: data size in the next byte, then a tag byte.
            let size = descriptor.get(i + 1).copied().unwrap_or(0) as usize;
            i += 3 + size;
            continue;
        }
        let size = [0, 1, 2, 4][(prefix & 0x03) as usize];
        let data = &descriptor[(i + 1).min(descriptor.len())..(i + 1 + size).min(descriptor.len())];
        let value = data
            .iter()
            .rev()
            .fold(0u32, |acc, &b| (acc << 8) | b as u32);
        i += 1 + size;
        let raw = (value, data.len());
        let kind = match prefix & 0xfc {
            0x04 => {
                globals.usage_page = value & 0xffff;
                None
            }
            0x14 => {
                globals.logical_min = raw;
                None
            }
            0x24 => {
                globals.logical_max = raw;
                None
            }
            0x34 => {
                globals.physical_min = raw;
                None
            }
            0x44 => {
                globals.physical_max = raw;
                None
            }
            0x84 => {
                globals.id = value as u8;
                None
            }
            0x74 => {
                globals.size = value;
                None
            }
            0x94 => {
                globals.count = value;
                None
            }
            0xa4 => {
                stack.push(globals);
                None
            }
            0xb4 => {
                globals = stack.pop().unwrap_or_default();
                None
            }
            0x08 | 0x18 => {
                // A four-byte usage carries its own usage page.
                let full = if data.len() == 4 { value } else { (globals.usage_page << 16) | value };
                usage = usage.or(Some(full));
                None
            }
            0x80 => Some(ReportKind::Input),
            0x90 => Some(ReportKind::Output),
            0xb0 => Some(ReportKind::Feature),
            // Collection and End Collection are main items too: they end the
            // local items (usages) gathered so far.
            0xa0 | 0xc0 => {
                usage = None;
                None
            }
            _ => None,
        };
        if let Some(kind) = kind {
            let bit_offset = fields
                .iter()
                .filter(|f| f.kind == kind && f.id == globals.id)
                .map(|f| f.bit_size.saturating_mul(f.count))
                .fold(0u32, u32::saturating_add);
            let logical_min = signed(globals.logical_min);
            let logical_max = maximum(globals.logical_max, logical_min);
            let (physical_min, physical_max) = if globals.physical_min.0 == 0 && globals.physical_max.0 == 0 {
                (logical_min, logical_max)
            } else {
                let min = signed(globals.physical_min);
                (min, maximum(globals.physical_max, min))
            };
            fields.push(DeclaredField {
                kind,
                id: globals.id,
                bit_offset,
                bit_size: globals.size,
                count: globals.count,
                constant: value & 0x01 != 0,
                usage: usage.take(),
                logical_min,
                logical_max,
                physical_min,
                physical_max,
            });
        }
    }
    fields
}

/// Lists the reports a HID report descriptor declares, with their sizes.
///
/// The sizes are the sums of the fields' sizes ([`declared_fields`]). The
/// result is sorted by kind and report number.
pub fn declared_reports(descriptor: &[u8]) -> Vec<DeclaredReport> {
    let mut reports: Vec<DeclaredReport> = Vec::new();
    for field in declared_fields(descriptor) {
        let bits = field.bit_size.saturating_mul(field.count);
        match reports
            .iter_mut()
            .find(|r| r.kind == field.kind && r.id == field.id)
        {
            Some(report) => report.bits += bits,
            None => reports.push(DeclaredReport {
                kind: field.kind,
                id: field.id,
                bits,
            }),
        }
    }
    reports.sort_by_key(|r| (r.kind as u8, r.id));
    reports
}

/// Parses a `HID_ID` value of the form `0003:000004E8:00007310`.
fn parse_hid_id(value: &str) -> Option<(u16, u16, u16)> {
    let mut parts = value.trim().split(':');
    let bus = u32::from_str_radix(parts.next()?, 16).ok()?;
    let vendor = u32::from_str_radix(parts.next()?, 16).ok()?;
    let product = u32::from_str_radix(parts.next()?, 16).ok()?;
    Some((bus as u16, vendor as u16, product as u16))
}

/// An open hidraw device.
#[derive(Debug)]
pub struct HidDevice {
    file: File,
    info: HidDeviceInfo,
}

impl HidDevice {
    /// Opens the device for reading and writing.
    pub fn open(info: &HidDeviceInfo) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&info.node)
            .map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("cannot open {} ({}): {e}", info.node.display(), info.name),
                )
            })?;
        Ok(Self {
            file,
            info: info.clone(),
        })
    }

    /// Description of the device this handle was opened from.
    pub fn info(&self) -> &HidDeviceInfo {
        &self.info
    }

    /// Sends an output report. The first byte is the report number.
    pub fn write(&mut self, report: &[u8]) -> io::Result<usize> {
        self.file.write(report)
    }

    /// Reads one input report, waiting at most `timeout`.
    ///
    /// Returns `Ok(0)` when no report arrived in time. The first byte of the
    /// buffer is the report number (for devices that use numbered reports).
    pub fn read_timeout(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let mut poll_fd = libc::pollfd {
            fd: self.file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // Round up, so a sub-millisecond timeout still waits instead of polling.
        let millis = timeout.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
        loop {
            // SAFETY: `poll_fd` is a valid pollfd for the duration of the call.
            let ready = unsafe { libc::poll(&mut poll_fd, 1, millis) };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if ready == 0 {
                return Ok(0);
            }
            if poll_fd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    format!("{} was disconnected", self.info.node.display()),
                ));
            }
            return self.file.read(buffer);
        }
    }

    /// Reads a feature report. `buffer[0]` must hold the report number; on
    /// return the buffer holds the report, and the result is its length.
    pub fn get_feature(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.report_ioctl(HIDIOC_GET_FEATURE_NR, buffer)
    }

    /// Sends a feature report. `report[0]` is the report number.
    pub fn set_feature(&mut self, report: &[u8]) -> io::Result<usize> {
        // The kernel only reads from the buffer for this request, but the
        // ioctl interface takes a mutable pointer, so work on a copy.
        let mut copy = report.to_vec();
        self.report_ioctl(HIDIOC_SET_FEATURE_NR, &mut copy)
    }

    /// Asks the device for the current state of an input report (a HID
    /// Get_Report request), instead of waiting for the device to send it.
    /// `buffer[0]` must hold the report number; on return the buffer holds
    /// the report, and the result is its length. Not every device answers
    /// this request.
    pub fn get_input_report(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.report_ioctl(HIDIOC_GET_INPUT_NR, buffer)
    }

    fn report_ioctl(&mut self, number: u32, buffer: &mut [u8]) -> io::Result<usize> {
        let request = hid_ioc_read_write(number, buffer.len());
        // SAFETY: every request number used here (get/set feature, get input
        // report) is a read-write request whose size field is the buffer
        // length; the buffer is valid for reads and writes of that length for
        // the whole call, and the kernel touches no more than that.
        let result = unsafe { libc::ioctl(self.file.as_raw_fd(), request, buffer.as_mut_ptr()) };
        if result < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(result as usize)
        }
    }
}

// The request numbers of the Linux hidraw ioctl interface: HIDIOCSFEATURE(len)
// is _IOC(_IOC_WRITE|_IOC_READ, 'H', 0x06, len) and HIDIOCGFEATURE(len) is
// _IOC(_IOC_WRITE|_IOC_READ, 'H', 0x07, len); HIDIOCGINPUT(len) is
// _IOC(_IOC_WRITE|_IOC_READ, 'H', 0x0A, len).
const HIDIOC_SET_FEATURE_NR: u32 = 0x06;
const HIDIOC_GET_FEATURE_NR: u32 = 0x07;
const HIDIOC_GET_INPUT_NR: u32 = 0x0A;

/// Builds an `_IOC(_IOC_WRITE | _IOC_READ, 'H', number, length)` request code.
fn hid_ioc_read_write(number: u32, length: usize) -> libc::c_ulong {
    const IOC_WRITE: u32 = 1;
    const IOC_READ: u32 = 2;
    let direction = IOC_WRITE | IOC_READ;
    let code = (direction << 30) | ((length as u32 & 0x3fff) << 16) | ((b'H' as u32) << 8) | number;
    code as libc::c_ulong
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hid_id_is_parsed() {
        assert_eq!(
            parse_hid_id("0003:000004E8:00007310"),
            Some((0x0003, 0x04e8, 0x7310))
        );
        assert_eq!(parse_hid_id("garbage"), None);
    }

    #[test]
    fn declared_reports_are_listed_with_sizes() {
        // Report descriptor of the companion device of a Samsung HMD Odyssey
        // (04e8:7310), as read from the device.
        let descriptor = [
            0x06, 0x01, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0xa0, 0x15, 0x00, 0x25, 0xff, 0x19,
            0x00, 0x29, 0xff, 0x95, 0x3f, 0x75, 0x08, 0x81, 0x02, 0x19, 0x00, 0x29, 0xff, 0x95,
            0x3f, 0x75, 0x08, 0x91, 0x20, 0xc0, 0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x01,
            0x15, 0x00, 0x25, 0x01, 0x09, 0xe9, 0x09, 0xea, 0x75, 0x01, 0x95, 0x02, 0x81, 0x06,
            0x95, 0x06, 0x81, 0x07, 0xc0, 0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x00, 0x85, 0x02,
            0x05, 0x20, 0x0a, 0xb1, 0x04, 0x15, 0x00, 0x25, 0x01, 0x75, 0x08, 0x95, 0x01, 0x81,
            0x03, 0x05, 0x03, 0x09, 0x22, 0x37, 0x6b, 0xe8, 0x00, 0x00, 0x47, 0x17, 0x1a, 0x01,
            0x00, 0x15, 0x00, 0x26, 0x40, 0x07, 0x75, 0x0c, 0x95, 0x01, 0x81, 0x22, 0x75, 0x04,
            0x95, 0x01, 0x81, 0x07, 0xc0,
        ];
        let reports = declared_reports(&descriptor);
        let summary: Vec<(ReportKind, u8, usize)> =
            reports.iter().map(|r| (r.kind, r.id, r.bytes())).collect();
        assert_eq!(
            summary,
            vec![
                (ReportKind::Input, 0x01, 1),
                (ReportKind::Input, 0x02, 3),
                (ReportKind::Input, 0xa0, 63),
                (ReportKind::Output, 0xa0, 63),
            ]
        );
    }

    #[test]
    fn declared_fields_carry_offsets_usages_and_ranges() {
        // The part of the Samsung HMD Odyssey companion device's descriptor
        // that declares input report 0x02 (see the test above).
        let descriptor = [
            0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x00, 0x85, 0x02, 0x05, 0x20, 0x0a, 0xb1, 0x04,
            0x15, 0x00, 0x25, 0x01, 0x75, 0x08, 0x95, 0x01, 0x81, 0x03, 0x05, 0x03, 0x09, 0x22,
            0x37, 0x6b, 0xe8, 0x00, 0x00, 0x47, 0x17, 0x1a, 0x01, 0x00, 0x15, 0x00, 0x26, 0x40,
            0x07, 0x75, 0x0c, 0x95, 0x01, 0x81, 0x22, 0x75, 0x04, 0x95, 0x01, 0x81, 0x07, 0xc0,
        ];
        let fields = declared_fields(&descriptor);
        assert_eq!(fields.len(), 3);
        // Presence byte: no physical range, so physical equals logical.
        assert_eq!(
            (fields[0].id, fields[0].bit_offset, fields[0].bit_size, fields[0].usage),
            (0x02, 0, 8, Some(0x0020_04b1))
        );
        assert!(fields[0].constant);
        assert_eq!((fields[0].physical_min, fields[0].physical_max), (0, 1));
        // The 12-bit value: logical 0..1856, physical 59499..72215.
        let value = fields[1];
        assert_eq!((value.bit_offset, value.bit_size, value.count, value.usage), (8, 12, 1, Some(0x0003_0022)));
        assert!(!value.constant);
        assert_eq!((value.logical_min, value.logical_max), (0, 1856));
        assert_eq!((value.physical_min, value.physical_max), (59499, 72215));
        assert_eq!(value.to_physical(0), Some(59499.0));
        assert_eq!(value.to_physical(1856), Some(72215.0));
        // Padding keeps the physical range (a global) but has no usage.
        assert_eq!((fields[2].bit_offset, fields[2].bit_size, fields[2].usage), (20, 4, None));
    }

    #[test]
    fn signed_and_unsigned_ranges_are_read() {
        // Logical -127..127 (one-byte items), then 0..255 written as 0xff.
        let descriptor = [
            0x15, 0x81, 0x25, 0x7f, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02, 0x15, 0x00, 0x25, 0xff,
            0x81, 0x02,
        ];
        let fields = declared_fields(&descriptor);
        assert_eq!((fields[0].logical_min, fields[0].logical_max), (-127, 127));
        assert_eq!((fields[1].logical_min, fields[1].logical_max), (0, 255));
        assert_eq!(fields[1].bit_offset, 8);
    }

    #[test]
    fn push_and_pop_restore_the_globals() {
        // Report size 8, push, size 16, input x1, pop, input x1 (size 8 again).
        let descriptor = [
            0x75, 0x08, 0x95, 0x01, 0xa4, 0x75, 0x10, 0x81, 0x02, 0xb4, 0xb1, 0x02,
        ];
        let reports = declared_reports(&descriptor);
        assert_eq!(reports[0].kind, ReportKind::Input);
        assert_eq!(reports[0].bits, 16);
        assert_eq!(reports[1].kind, ReportKind::Feature);
        assert_eq!(reports[1].bits, 8);
    }

    #[test]
    fn feature_request_codes_match_the_kernel_macros() {
        // HIDIOCSFEATURE(64) and HIDIOCGFEATURE(64) as computed by the C macros.
        assert_eq!(hid_ioc_read_write(HIDIOC_SET_FEATURE_NR, 64), 0xC040_4806);
        assert_eq!(hid_ioc_read_write(HIDIOC_GET_FEATURE_NR, 64), 0xC040_4807);
        // HIDIOCGINPUT(4).
        assert_eq!(hid_ioc_read_write(HIDIOC_GET_INPUT_NR, 4), 0xC004_480A);
    }
}
