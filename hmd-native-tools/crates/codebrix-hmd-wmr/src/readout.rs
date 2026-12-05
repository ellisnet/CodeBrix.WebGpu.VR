// Ported from Monado (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, file src/xrt/drivers/wmr/wmr_hmd.c
// (wmr_config_command_sync, wmr_read_config_part, wmr_read_config_raw,
// wmr_read_config). Copyright 2018, Philipp Zabel. Copyright 2020-2021,
// N Madsen. Copyright 2020-2023, Collabora, Ltd. Licensed under the Boost
// Software License 1.0 (BSL-1.0); see THIRD-PARTY-NOTICES.txt in the
// workspace root.

//! Reading the configuration block out of the HoloLens Sensors device.
//!
//! The sequence (Monado's): each command is a 64-byte output report
//! `{0x02, command}`, answered by a 33-byte input report 0x02 (motion sensor
//! reports arriving meanwhile are skipped). For each of the two parts, 0x0b
//! (start), then 0x06 (metadata) or 0x04 (data), then 0x08 repeatedly: a reply
//! with second byte 0x01 carries `buf[2]` bytes from `buf[3]` (at most 30), one
//! with 0x02 ends the part. The metadata's first two bytes are the data part's
//! size, little-endian. The data part is the block: a [`ConfigHeader`], then the
//! obfuscated JSON ([`crate::config_key`]). Works unchanged on the Samsung HMD
//! Odyssey (2017).

use std::io;
use std::time::{Duration, Instant};

use codebrix_hmd_core::{HmdError, HmdResult};
use codebrix_hmd_hidraw::HidDevice;

use crate::config_key::decode_json_section;
use crate::protocol::{ConfigHeader, MAX_REPORT_SIZE, sensors_report};

/// Size of every reply to a configuration command.
const REPLY_SIZE: usize = 33;
/// How long one read may wait for a reply (Monado's 100 ms).
const READ_TIMEOUT: Duration = Duration::from_millis(100);
/// How long one command may take in total (other reports may arrive in
/// between and are skipped; not in Monado, which waits without a bound while
/// other reports arrive; 1 s is chosen, not derived from a measurement).
const COMMAND_DEADLINE: Duration = Duration::from_millis(1000);
/// Size of the buffer for the metadata part (Monado's 84 bytes).
const META_SIZE: usize = 84;

/// Configuration command types.
mod command {
    /// Start a transfer.
    pub const START: u8 = 0x0b;
    /// Select the data part.
    pub const DATA: u8 = 0x04;
    /// Select the metadata part.
    pub const META: u8 = 0x06;
    /// Fetch the next chunk.
    pub const NEXT: u8 = 0x08;
}

/// The minimal report interface the read-out and the controller driver need (lets tests
/// use a scripted device). Public as `codebrix_hmd_wmr::controller::ReportIo`, so that a
/// [`WmrController`](crate::controller::WmrController) can run over a scripted link in
/// other crates' tests too ([`WmrController::with_link`](crate::controller::WmrController::with_link)).
pub trait ReportIo {
    /// Sends an output report.
    fn write_report(&mut self, report: &[u8]) -> io::Result<usize>;
    /// Reads one input report, returning 0 on timeout.
    fn read_report(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize>;
}

impl ReportIo for HidDevice {
    fn write_report(&mut self, report: &[u8]) -> io::Result<usize> {
        self.write(report)
    }

    fn read_report(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        self.read_timeout(buffer, timeout)
    }
}

/// The configuration block as read from the headset.
#[derive(Debug, Clone)]
pub struct ConfigBlock {
    /// The block exactly as stored (JSON section still obfuscated).
    pub raw: Vec<u8>,
    /// The decoded header.
    pub header: ConfigHeader,
    /// The de-obfuscated JSON text.
    pub json: Vec<u8>,
    /// Reports of other kinds that arrived during the read-out and were
    /// skipped.
    pub skipped_reports: usize,
}

/// Sends one configuration command and waits for its reply, skipping reports
/// of other kinds.
fn command_sync<D: ReportIo>(
    device: &mut D,
    kind: u8,
    reply: &mut [u8; MAX_REPORT_SIZE],
    skipped: &mut usize,
) -> HmdResult<usize> {
    let mut report = [0u8; 64];
    report[0] = sensors_report::CONTROL;
    report[1] = kind;
    device.write_report(&report)?;

    let deadline = Instant::now() + COMMAND_DEADLINE;
    loop {
        let size = device.read_report(reply, READ_TIMEOUT)?;
        if size == 0 {
            return Err(HmdError::Timeout(format!(
                "no reply to configuration command 0x{kind:02x}"
            )));
        }
        if reply[0] == sensors_report::CONTROL {
            return Ok(size);
        }
        *skipped += 1;
        if Instant::now() > deadline {
            return Err(HmdError::Timeout(format!(
                "no reply to configuration command 0x{kind:02x} among other reports"
            )));
        }
    }
}

/// Reads one part (metadata or data) of the configuration store.
fn read_part<D: ReportIo>(
    device: &mut D,
    kind: u8,
    capacity: usize,
    skipped: &mut usize,
) -> HmdResult<Vec<u8>> {
    let mut reply = [0u8; MAX_REPORT_SIZE];
    for step in [command::START, kind] {
        let size = command_sync(device, step, &mut reply, skipped)?;
        if size != REPLY_SIZE {
            return Err(HmdError::Protocol(format!(
                "command 0x{step:02x}: {size}-byte reply ({:02x} {:02x} {:02x})",
                reply[0], reply[1], reply[2]
            )));
        }
    }

    let mut data = Vec::with_capacity(capacity);
    // Each chunk carries at most 30 bytes; allow generous slack before giving up.
    let max_chunks = capacity / 30 + 16;
    for _ in 0..max_chunks {
        let size = command_sync(device, command::NEXT, &mut reply, skipped)?;
        if size != REPLY_SIZE || (reply[1] != 0x01 && reply[1] != 0x02) {
            return Err(HmdError::Protocol(format!(
                "command 0x08: {size}-byte reply ({:02x} {:02x} {:02x})",
                reply[0], reply[1], reply[2]
            )));
        }
        if reply[1] != 0x01 {
            return Ok(data);
        }
        let length = reply[2] as usize;
        if length > REPLY_SIZE - 3 || data.len() + length > capacity {
            return Err(HmdError::Protocol(format!(
                "configuration part 0x{kind:02x} is longer than the {capacity} bytes announced"
            )));
        }
        data.extend_from_slice(&reply[3..3 + length]);
    }
    Err(HmdError::Protocol(format!(
        "configuration part 0x{kind:02x} did not end after {max_chunks} chunks"
    )))
}

/// Reads and decodes the whole configuration block.
pub(crate) fn read_config_block<D: ReportIo>(device: &mut D) -> HmdResult<ConfigBlock> {
    let mut skipped = 0;
    let meta = read_part(device, command::META, META_SIZE, &mut skipped)?;
    if meta.len() < 2 {
        return Err(HmdError::Protocol(format!(
            "configuration metadata has only {} bytes",
            meta.len()
        )));
    }
    // Only the first two bytes of the metadata are understood: the size of the
    // data store, little-endian.
    let data_size = u16::from_le_bytes([meta[0], meta[1]]) as usize;
    let raw = read_part(device, command::DATA, data_size, &mut skipped)?;
    let header = ConfigHeader::decode(&raw).map_err(|e| HmdError::Calibration(e.0))?;
    let json = decode_json_section(&header, &raw).map_err(HmdError::Calibration)?;
    Ok(ConfigBlock {
        raw,
        header,
        json,
        skipped_reports: skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_key::xor_with_key;
    use crate::protocol::CONFIG_HEADER_SIZE;
    use std::collections::VecDeque;

    /// Simulates the configuration store of a headset, optionally with motion
    /// sensor reports interleaved.
    struct FakeHeadset {
        meta: Vec<u8>,
        data: Vec<u8>,
        selected: Option<u8>,
        position: usize,
        pending: VecDeque<Vec<u8>>,
        interleave_sensor_reports: bool,
        writes: Vec<u8>,
    }

    impl FakeHeadset {
        fn reply(&mut self, body: &[u8]) {
            if self.interleave_sensor_reports {
                let mut sensor = vec![0u8; 497];
                sensor[0] = sensors_report::SENSORS;
                self.pending.push_back(sensor);
            }
            let mut reply = vec![0u8; REPLY_SIZE];
            reply[0] = sensors_report::CONTROL;
            reply[1..1 + body.len()].copy_from_slice(body);
            self.pending.push_back(reply);
        }
    }

    impl ReportIo for FakeHeadset {
        fn write_report(&mut self, report: &[u8]) -> io::Result<usize> {
            assert_eq!(report.len(), 64);
            assert_eq!(report[0], 0x02);
            self.writes.push(report[1]);
            match report[1] {
                command::START => self.reply(&[0x00]),
                command::META | command::DATA => {
                    self.selected = Some(report[1]);
                    self.position = 0;
                    self.reply(&[0x00]);
                }
                command::NEXT => {
                    let source = match self.selected {
                        Some(command::META) => self.meta.clone(),
                        _ => self.data.clone(),
                    };
                    if self.position >= source.len() {
                        self.reply(&[0x02]);
                    } else {
                        let end = (self.position + 30).min(source.len());
                        let mut body = vec![0x01, (end - self.position) as u8];
                        body.extend_from_slice(&source[self.position..end]);
                        self.position = end;
                        self.reply(&body);
                    }
                }
                other => panic!("unexpected command 0x{other:02x}"),
            }
            Ok(report.len())
        }

        fn read_report(&mut self, buffer: &mut [u8], _timeout: Duration) -> io::Result<usize> {
            match self.pending.pop_front() {
                Some(report) => {
                    buffer[..report.len()].copy_from_slice(&report);
                    Ok(report.len())
                }
                None => Ok(0),
            }
        }
    }

    fn synthetic_block(json: &[u8]) -> Vec<u8> {
        let json_start = CONFIG_HEADER_SIZE + 21;
        let mut block = vec![0u8; json_start];
        let mut section = json.to_vec();
        section.push(0);
        xor_with_key(&mut section);
        block[0..4].copy_from_slice(&(json_start as u32).to_le_bytes());
        block[4..8].copy_from_slice(&((section.len() + 2) as u32).to_le_bytes());
        block[8..15].copy_from_slice(b"Samsung");
        block.extend_from_slice(&[0x55, 0xaa]);
        block.extend_from_slice(&section);
        block
    }

    fn fake(block: Vec<u8>, interleave: bool) -> FakeHeadset {
        let mut meta = vec![0u8; 66];
        meta[0..2].copy_from_slice(&(block.len() as u16).to_le_bytes());
        FakeHeadset {
            meta,
            data: block,
            selected: None,
            position: 0,
            pending: VecDeque::new(),
            interleave_sensor_reports: interleave,
            writes: Vec::new(),
        }
    }

    #[test]
    fn block_is_read_and_decoded() {
        let json = br#"{"CalibrationInformation":{}}"#;
        let block = synthetic_block(json);
        let mut device = fake(block.clone(), false);
        let read = read_config_block(&mut device).unwrap();
        assert_eq!(read.raw, block);
        assert_eq!(read.json, json.to_vec());
        assert_eq!(read.header.manufacturer, "Samsung");
        assert_eq!(read.skipped_reports, 0);
        assert_eq!(&device.writes[..3], &[0x0b, 0x06, 0x08]);
    }

    #[test]
    fn other_reports_are_skipped() {
        let json = br#"{"x":[1,2,3]}"#;
        let mut device = fake(synthetic_block(json), true);
        let read = read_config_block(&mut device).unwrap();
        assert_eq!(read.json, json.to_vec());
        assert!(read.skipped_reports > 10);
    }

    #[test]
    fn silent_device_times_out() {
        struct Silent;
        impl ReportIo for Silent {
            fn write_report(&mut self, report: &[u8]) -> io::Result<usize> {
                Ok(report.len())
            }
            fn read_report(&mut self, _: &mut [u8], _: Duration) -> io::Result<usize> {
                Ok(0)
            }
        }
        assert!(matches!(
            read_config_block(&mut Silent),
            Err(HmdError::Timeout(_))
        ));
    }
}
