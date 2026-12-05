// Ported from Monado (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, files in src/xrt/drivers/wmr/:
//   wmr_protocol.h, wmr_protocol.c: Copyright 2018, Philipp Zabel;
//     Copyright 2020-2021, N Madsen; Copyright 2020-2021, Collabora, Ltd.
//   wmr_common.h: Copyright 2020-2021, N Madsen; Copyright 2020-2023, Collabora, Ltd.
//   wmr_hmd.c (hololens_sensors_decode_packet, hololens_handle_debug,
//     control_ipd_value_decode): Copyright 2018, Philipp Zabel;
//     Copyright 2020-2021, N Madsen; Copyright 2020-2023, Collabora, Ltd.
// All licensed under the Boost Software License 1.0 (BSL-1.0); see
// THIRD-PARTY-NOTICES.txt in the workspace root.

//! Windows Mixed Reality ("HoloLens Sensors") USB HID protocol: constants,
//! report layouts and decoders. Nothing in here touches a device.
//!
//! Everything here is Monado's (see the header). Observed on the Samsung HMD
//! Odyssey (2017): the motion sensor report decodes as described, arriving about
//! 250 times per second with four samples each (1000 samples per second, counted in
//! a recording of the headset lying still); the companion device does not use Monado's IPD report
//! layout ([`IpdReport`]; its profile describes its own: see [`crate::control::decode_control_report`]).
//! The device that uses these decoders is in `device.rs` ([`crate::WmrHeadset`]);
//! the configuration read-out in `readout.rs` and [`crate::config_key`]; the cameras,
//! which arrive by another route on this headset, in [`crate::camera`].
//!
//! Motion sensor report (report 0x01, 497 or 381 bytes; little-endian; only the
//! first [`SENSOR_REPORT_DECODED_SIZE`] bytes are understood):
//!
//! ```text
//! offset  size        field
//! 0       1           report number 0x01
//! 1       4 x u16     temperature (unit unknown)
//! 9       4 x u64     gyroscope timestamp of each sample, 100 ns ticks
//! 41      3 x 32 i16  gyroscope, per axis 8 sub-samples for each of the 4 samples
//! 233     4 x u64     accelerometer timestamp of each sample, 100 ns ticks
//! 265     3 x 4 i32   accelerometer, per axis one value per sample
//! 313     4 x u64     video_timestamp (see WmrHeadset::take_video_timestamps)
//! 345     ...         not understood
//! ```
//!
//! The gyroscope values are scaled to rad/s ([`SensorReport::gyro_sample`]) and the
//! accelerometer values to m/s^2 ([`SensorReport::accel_sample`]), both in the sensor's
//! own axes; [`crate::config`] calibrates them and turns them into the core axes. Both
//! timestamps count 100 ns ticks of the sensor device's own clock (no relation to the
//! host's clock is given by the device: [`crate::WmrHeadset::device_clock`] learns it).
//! The output report [`IMU_ON_COMMAND`] starts the stream.

use std::fmt;

use glam::Vec3;

// The sensor device's identifiers (Microsoft's "HoloLens Sensors", 045e:0659 in every
// model Monado knows) are a fact of each headset profile (`headset.sensorDevice`).

/// Largest input report the sensors device sends, in bytes.
pub const MAX_REPORT_SIZE: usize = 497;
/// Size of the long form of a motion sensor report.
pub const SENSOR_REPORT_SIZE_LONG: usize = 497;
/// Size of the short form of a motion sensor report.
pub const SENSOR_REPORT_SIZE_SHORT: usize = 381;
/// Bytes of a motion sensor report that carry the fields decoded here.
pub const SENSOR_REPORT_DECODED_SIZE: usize =
    1 + 4 * 2 + 4 * 8 + 3 * 32 * 2 + 4 * 8 + 3 * 4 * 4 + 4 * 8;
/// Motion samples carried by one sensor report.
pub const SAMPLES_PER_REPORT: usize = 4;
/// Length of one device clock tick in nanoseconds.
pub const NS_PER_TICK: u64 = 100;

/// Report numbers of input reports from the HoloLens Sensors device.
pub mod sensors_report {
    /// Motion sensor samples.
    pub const SENSORS: u8 = 0x01;
    /// Answer to a configuration command.
    pub const CONTROL: u8 = 0x02;
    /// Firmware debug text.
    pub const DEBUG: u8 = 0x03;
    /// Bluetooth interface message.
    pub const BT_IFACE: u8 = 0x05;
    /// Left motion controller (headsets with built-in controller radio).
    pub const LEFT_CONTROLLER: u8 = 0x06;
    /// Right motion controller (headsets with built-in controller radio).
    pub const RIGHT_CONTROLLER: u8 = 0x0e;
    /// Bluetooth control message (Monado: on the Reverb G2 and Odyssey+).
    pub const BT_CONTROL: u8 = 0x16;
    /// Motion controller status.
    pub const CONTROLLER_STATUS: u8 = 0x17;
}

/// Report numbers of input reports from a headset's companion (control) device,
/// as Monado names them. The Samsung HMD Odyssey (2017) uses 0x01 and 0x02
/// differently (0x01 volume buttons, 0x02 wear sensor and lens separation; see
/// [`crate::control::decode_control_report`] and the model's profile) and declares no 0x05.
pub mod control_report {
    /// Proximity sensor and IPD setting (Monado's layout).
    pub const IPD_VALUE: u8 = 0x01;
    /// Not understood by Monado; its comment: "Seen in relation to proximity events on
    /// Reverb G1".
    pub const UNKNOWN_02: u8 = 0x02;
    /// Device status; Monado's comment: "Seen in relation screen state changes on Reverb
    /// G1".
    pub const DEVICE_STATUS: u8 = 0x05;
}

/// Output report that switches the motion sensor stream on.
pub const IMU_ON_COMMAND: [u8; 64] = {
    let mut command = [0u8; 64];
    command[0] = 0x02;
    command[1] = 0x07;
    command
};

/// Magic number at the start of a firmware debug message ("Dlo+").
pub const DEBUG_MAGIC: u32 = u32::from_le_bytes(*b"Dlo+");

/// A report could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError(pub String);

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DecodeError {}

/// Little-endian reader over a byte slice. Callers check lengths first.
struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn take<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0u8; N];
        out.copy_from_slice(&self.bytes[self.offset..self.offset + N]);
        self.offset += N;
        out
    }

    fn u8(&mut self) -> u8 {
        self.take::<1>()[0]
    }

    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }

    fn i16(&mut self) -> i16 {
        i16::from_le_bytes(self.take())
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }

    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.take())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take())
    }
}

/// A decoded motion sensor report (raw values, before calibration).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SensorReport {
    /// Report number (always [`sensors_report::SENSORS`]).
    pub id: u8,
    /// Temperature readings (units unknown).
    pub temperature: [u16; 4],
    /// Timestamp of each gyroscope sample, in device ticks.
    pub gyro_timestamp: [u64; 4],
    /// Gyroscope readings per axis: eight sub-samples for each of the four
    /// samples.
    pub gyro: [[i16; 32]; 3],
    /// Timestamp of each accelerometer sample, in device ticks.
    pub accel_timestamp: [u64; 4],
    /// Accelerometer readings per axis, one per sample.
    pub accel: [[i32; 4]; 3],
    /// `video_timestamp` slots, in device ticks (0 when empty). Monado's comments tie
    /// them to the camera frames; on the Samsung HMD Odyssey (2017) they mark events
    /// about every 20.8 ms, also while the cameras are off, with no fixed phase to the
    /// frames, so they are not used for camera timing (see
    /// [`WmrHeadset::take_video_timestamps`](crate::WmrHeadset::take_video_timestamps)).
    pub video_timestamp: [u64; 4],
}

impl SensorReport {
    /// Decodes a report as read from the device (report number first).
    pub fn decode(report: &[u8]) -> Result<Self, DecodeError> {
        if report.len() != SENSOR_REPORT_SIZE_LONG && report.len() != SENSOR_REPORT_SIZE_SHORT {
            return Err(DecodeError(format!(
                "sensor report has {} bytes, expected {SENSOR_REPORT_SIZE_SHORT} or {SENSOR_REPORT_SIZE_LONG}",
                report.len()
            )));
        }
        let mut r = Reader::new(report);
        let id = r.u8();
        if id != sensors_report::SENSORS {
            return Err(DecodeError(format!(
                "report 0x{id:02x} is not a sensor report"
            )));
        }
        let mut decoded = SensorReport {
            id,
            temperature: [0; 4],
            gyro_timestamp: [0; 4],
            gyro: [[0; 32]; 3],
            accel_timestamp: [0; 4],
            accel: [[0; 4]; 3],
            video_timestamp: [0; 4],
        };
        for t in &mut decoded.temperature {
            *t = r.u16();
        }
        for t in &mut decoded.gyro_timestamp {
            *t = r.u64();
        }
        for axis in &mut decoded.gyro {
            for value in axis.iter_mut() {
                *value = r.i16();
            }
        }
        for t in &mut decoded.accel_timestamp {
            *t = r.u64();
        }
        for axis in &mut decoded.accel {
            for value in axis.iter_mut() {
                *value = r.i32();
            }
        }
        for t in &mut decoded.video_timestamp {
            *t = r.u64();
        }
        debug_assert_eq!(r.offset, SENSOR_REPORT_DECODED_SIZE);
        Ok(decoded)
    }

    /// Raw gyroscope reading of sample `index` (0..4) in rad/s, in the
    /// sensor's own axes: the sum of the eight sub-samples, scaled by
    /// 0.001 * 0.125 (Monado's scaling: the mean of the eight, in mrad/s).
    pub fn gyro_sample(&self, index: usize) -> Vec3 {
        let axis = |a: usize| -> f32 {
            let sum: i32 = self.gyro[a][8 * index..8 * index + 8]
                .iter()
                .map(|&v| v as i32)
                .sum();
            sum as f32 * 0.001 * 0.125
        };
        Vec3::new(axis(0), axis(1), axis(2))
    }

    /// Raw accelerometer reading of sample `index` (0..4) in m/s^2, in the
    /// sensor's own axes.
    pub fn accel_sample(&self, index: usize) -> Vec3 {
        Vec3::new(
            self.accel[0][index] as f32 * 0.001,
            self.accel[1][index] as f32 * 0.001,
            self.accel[2][index] as f32 * 0.001,
        )
    }

    /// Timestamp of gyroscope sample `index` in nanoseconds.
    pub fn gyro_timestamp_ns(&self, index: usize) -> u64 {
        self.gyro_timestamp[index] * NS_PER_TICK
    }
}

/// A firmware debug text message (report [`sensors_report::DEBUG`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugMessage {
    /// Firmware time in milliseconds.
    pub timestamp_ms: u32,
    /// Sequence number.
    pub sequence: u16,
    /// Which firmware part sent it.
    pub source: u8,
    /// The text.
    pub text: String,
}

impl DebugMessage {
    /// Decodes a debug report (report number first).
    pub fn decode(report: &[u8]) -> Result<Self, DecodeError> {
        if report.len() < 12 {
            return Err(DecodeError(format!(
                "debug report too short ({} bytes)",
                report.len()
            )));
        }
        let mut r = Reader::new(&report[1..]);
        let magic = r.u32();
        if magic != DEBUG_MAGIC {
            return Err(DecodeError(format!("debug report has magic 0x{magic:08x}")));
        }
        let timestamp_ms = r.u32();
        let sequence = r.u16();
        let source = r.u8();
        let text_bytes = &report[12..];
        let end = text_bytes
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(text_bytes.len());
        Ok(Self {
            timestamp_ms,
            sequence,
            source,
            text: String::from_utf8_lossy(&text_bytes[..end])
                .trim_end()
                .to_string(),
        })
    }
}

/// Proximity and IPD report from the companion device
/// (report [`control_report::IPD_VALUE`]), in the layout Monado decodes for
/// Windows Mixed Reality headsets in general. The Samsung HMD Odyssey (2017)
/// declares a different layout; see
/// [`decode_control_report`](crate::control::decode_control_report), driven by its profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpdReport {
    /// Raw proximity sensor value.
    pub proximity: u8,
    /// Raw IPD value, present in the four-byte form of the report.
    pub ipd: Option<u16>,
}

impl IpdReport {
    /// Decodes the report (report number first). Two- and four-byte forms
    /// exist.
    pub fn decode(report: &[u8]) -> Result<Self, DecodeError> {
        if report.len() != 2 && report.len() != 4 {
            return Err(DecodeError(format!(
                "IPD report has {} bytes, expected 2 or 4",
                report.len()
            )));
        }
        if report[0] != control_report::IPD_VALUE {
            return Err(DecodeError(format!(
                "report 0x{:02x} is not an IPD report",
                report[0]
            )));
        }
        let ipd = (report.len() == 4).then(|| u16::from_le_bytes([report[2], report[3]]));
        Ok(Self {
            proximity: report[1],
            ipd,
        })
    }
}

/// Size of the header at the start of the configuration block.
pub const CONFIG_HEADER_SIZE: usize = 4 + 4 + 0x40 + 0x40 + 0x40 + 0x26 + 0xd5 + 0x40 + 0x20 + 0x20;

/// Header at the start of the configuration block read from the headset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigHeader {
    /// Offset of the obfuscated JSON section within the block.
    pub json_start: u32,
    /// Size of the JSON section (including a two-byte prefix).
    pub json_size: u32,
    /// Manufacturer name.
    pub manufacturer: String,
    /// Device name.
    pub device: String,
    /// Serial number.
    pub serial: String,
    /// Unique identifier.
    pub uid: String,
    /// Model name, used to recognise the headset model.
    pub name: String,
    /// Revision.
    pub revision: String,
    /// Revision date.
    pub revision_date: String,
}

impl ConfigHeader {
    /// Decodes the header from the start of a configuration block.
    pub fn decode(block: &[u8]) -> Result<Self, DecodeError> {
        if block.len() < CONFIG_HEADER_SIZE {
            return Err(DecodeError(format!(
                "configuration block too short for its header ({} bytes)",
                block.len()
            )));
        }
        let mut offset = 8;
        let mut text = |length: usize| {
            let field = &block[offset..offset + length];
            offset += length;
            let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
            String::from_utf8_lossy(&field[..end]).trim().to_string()
        };
        let manufacturer = text(0x40);
        let device = text(0x40);
        let serial = text(0x40);
        let uid = text(0x26);
        let _unknown = text(0xd5);
        let name = text(0x40);
        let revision = text(0x20);
        let revision_date = text(0x20);
        Ok(Self {
            json_start: u32::from_le_bytes(block[0..4].try_into().expect("4 bytes")),
            json_size: u32::from_le_bytes(block[4..8].try_into().expect("4 bytes")),
            manufacturer,
            device,
            serial,
            uid,
            name,
            revision,
            revision_date,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a synthetic sensor report with recognisable values.
    fn synthetic_sensor_report(size: usize) -> Vec<u8> {
        let mut report = vec![sensors_report::SENSORS];
        for t in 0..4u16 {
            report.extend_from_slice(&(3000 + t).to_le_bytes());
        }
        for i in 0..4u64 {
            report.extend_from_slice(&(1_000_000 + i * 10_000).to_le_bytes());
        }
        for axis in 0..3i16 {
            for j in 0..32i16 {
                // Sample i of axis a sums to 8 * (100 * (a + 1) * (i + 1)) - but
                // negative for the z axis, to exercise the sign.
                let sample = j / 8;
                let value = 100 * (axis + 1) * (sample + 1);
                let value = if axis == 2 { -value } else { value };
                report.extend_from_slice(&value.to_le_bytes());
            }
        }
        for i in 0..4u64 {
            report.extend_from_slice(&(1_000_005 + i * 10_000).to_le_bytes());
        }
        for axis in 0..3i32 {
            for i in 0..4i32 {
                let value = if axis == 1 { -9810 - i } else { 10 * axis + i };
                report.extend_from_slice(&value.to_le_bytes());
            }
        }
        for i in 0..4u64 {
            report.extend_from_slice(&(77 + i).to_le_bytes());
        }
        assert_eq!(report.len(), SENSOR_REPORT_DECODED_SIZE);
        report.resize(size, 0xee);
        report
    }

    #[test]
    fn sensor_report_is_decoded() {
        for size in [SENSOR_REPORT_SIZE_LONG, SENSOR_REPORT_SIZE_SHORT] {
            let report = SensorReport::decode(&synthetic_sensor_report(size)).unwrap();
            assert_eq!(report.temperature, [3000, 3001, 3002, 3003]);
            assert_eq!(report.gyro_timestamp[3], 1_030_000);
            assert_eq!(report.gyro_timestamp_ns(1), 1_010_000 * 100);
            assert_eq!(report.accel_timestamp[0], 1_000_005);
            assert_eq!(report.video_timestamp, [77, 78, 79, 80]);

            let gyro = report.gyro_sample(2);
            // Axis x, sample 2: eight values of 300, sum 2400 -> 0.3 rad/s.
            assert!((gyro.x - 0.3).abs() < 1e-6);
            assert!((gyro.y - 0.6).abs() < 1e-6);
            assert!((gyro.z + 0.9).abs() < 1e-6);

            let accel = report.accel_sample(3);
            assert!((accel.x - 0.003).abs() < 1e-6);
            assert!((accel.y + 9.813).abs() < 1e-5);
            assert!((accel.z - 0.023).abs() < 1e-6);
        }
    }

    #[test]
    fn sensor_report_with_wrong_size_or_id_is_rejected() {
        assert!(SensorReport::decode(&synthetic_sensor_report(400)).is_err());
        let mut report = synthetic_sensor_report(SENSOR_REPORT_SIZE_LONG);
        report[0] = 0x02;
        assert!(SensorReport::decode(&report).is_err());
    }

    #[test]
    fn imu_on_command_matches_the_protocol() {
        assert_eq!(&IMU_ON_COMMAND[..2], &[0x02, 0x07]);
        assert!(IMU_ON_COMMAND[2..].iter().all(|&b| b == 0));
    }

    #[test]
    fn debug_message_is_decoded() {
        let mut report = vec![sensors_report::DEBUG];
        report.extend_from_slice(b"Dlo+");
        report.extend_from_slice(&1234u32.to_le_bytes());
        report.extend_from_slice(&7u16.to_le_bytes());
        report.push(3);
        report.extend_from_slice(b"hello\0\0\0");
        let message = DebugMessage::decode(&report).unwrap();
        assert_eq!(message.timestamp_ms, 1234);
        assert_eq!(message.sequence, 7);
        assert_eq!(message.source, 3);
        assert_eq!(message.text, "hello");
    }

    #[test]
    fn ipd_report_is_decoded() {
        assert_eq!(
            IpdReport::decode(&[0x01, 0x01, 0x34, 0x12]).unwrap(),
            IpdReport {
                proximity: 1,
                ipd: Some(0x1234)
            }
        );
        assert_eq!(IpdReport::decode(&[0x01, 0x00]).unwrap().ipd, None);
        assert!(IpdReport::decode(&[0x01, 0, 0]).is_err());
    }

    #[test]
    fn config_header_is_decoded() {
        assert_eq!(CONFIG_HEADER_SIZE, 579);
        let mut block = vec![0u8; 600];
        block[0..4].copy_from_slice(&700u32.to_le_bytes());
        block[4..8].copy_from_slice(&1234u32.to_le_bytes());
        let mut put = |offset: usize, text: &str| {
            block[offset..offset + text.len()].copy_from_slice(text.as_bytes());
        };
        put(8, "Samsung");
        put(8 + 0x40, "HMD");
        put(8 + 0x80, "SERIAL123");
        put(8 + 0xc0, "uid");
        put(
            8 + 0xc0 + 0x26 + 0xd5,
            "Samsung Windows Mixed Reality XE700X3AI",
        );
        put(8 + 0xc0 + 0x26 + 0xd5 + 0x40, "rev");
        put(8 + 0xc0 + 0x26 + 0xd5 + 0x60, "2017-10-01");
        let header = ConfigHeader::decode(&block).unwrap();
        assert_eq!(header.json_start, 700);
        assert_eq!(header.json_size, 1234);
        assert_eq!(header.manufacturer, "Samsung");
        assert_eq!(header.device, "HMD");
        assert_eq!(header.serial, "SERIAL123");
        assert_eq!(header.uid, "uid");
        assert_eq!(header.name, "Samsung Windows Mixed Reality XE700X3AI");
        assert_eq!(header.revision, "rev");
        assert_eq!(header.revision_date, "2017-10-01");
        assert!(ConfigHeader::decode(&block[..100]).is_err());
    }
}
