// Ported from Monado (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, file
// src/xrt/drivers/wmr/wmr_controller_base.c (wmr_controller_send_fw_cmd,
// wmr_read_fw_block, read_controller_fw_info, read_controller_config,
// wmr_controller_base_init). Copyright 2020-2021, N Madsen. Copyright
// 2020-2023, Collabora, Ltd. Copyright 2020-2023, Jan Schmidt. Licensed under
// the Boost Software License 1.0 (BSL-1.0); see THIRD-PARTY-NOTICES.txt in
// the workspace root.

//! Reading the firmware information and the calibration block out of a
//! motion controller, over its own (Bluetooth) connection.
//!
//! The exchange (Monado's): commands are 64-byte reports 0x06 ([`firmware_command`]);
//! replies are 78-byte reports, 0x06 for plain commands and 0x02 for block reads,
//! carrying up to 68 data bytes each ([`FirmwareResponse`]). Block 0 holds the
//! firmware revision and the calibration size, block 2 the obfuscated calibration
//! JSON, block 3 the serial number. The Odyssey controllers answer exactly so
//! (observed: 78-byte replies in every recorded report log of the development
//! controllers). Reading a block: the first read-block command asks for address
//! 0xffffffff (the block's start); its reply says how many bytes remain, and each
//! further command, 10 ms after the previous reply, asks with the number of bytes
//! still missing as its address. At start-up the order is: re-initialise, quiesce,
//! block 0, block 3, block 2 (see [`super::WmrController`]). The clock-reset
//! command of the LED sync ([`super::led::CLOCK_RESET_COMMAND`]) uses the same
//! exchange.
//!
//! Differences from Monado, all on the defensive side: every wait is bounded
//! by a deadline even when other reports keep arriving; block sizes and chunk
//! counts are capped; a reply of unexpected size is accepted if its header is
//! complete and noted in [`ExchangeLog`]; a chunk without data is an error
//! instead of an endless loop.

use std::time::{Duration, Instant};

use codebrix_hmd_core::{HmdError, HmdResult};

use super::protocol::{
    COMMAND_SIZE, FirmwareResponse, MAX_REPORT_SIZE, firmware, firmware_command,
};
use crate::config_key::xor_with_key;
use crate::readout::ReportIo;

/// Largest firmware block accepted, bytes (chosen, not from Monado: a bound far
/// above any real block; the Odyssey controllers' calibration block is about 7 KB).
pub const MAX_BLOCK_SIZE: usize = 64 * 1024;

/// Timing of the firmware exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmwareTiming {
    /// How long one command may wait for its reply (Monado: 250 ms; "replies
    /// are usually in 10ms or so but the first can take longer").
    pub command_timeout: Duration,
    /// Pause before asking for the next chunk of a block (Monado: 10 ms).
    pub chunk_pause: Duration,
    /// How long reading one whole block may take (not in Monado; a bound so
    /// that a controller answering with tiny chunks cannot stall start-up; 20 s
    /// is chosen, not derived from a measurement).
    pub block_timeout: Duration,
}

impl Default for FirmwareTiming {
    fn default() -> Self {
        Self {
            command_timeout: Duration::from_millis(250),
            chunk_pause: Duration::from_millis(10),
            block_timeout: Duration::from_secs(20),
        }
    }
}

/// What happened during a firmware exchange besides the expected replies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExchangeLog {
    /// Other reports that arrived while waiting for replies (normally input
    /// reports) and were skipped.
    pub skipped_reports: usize,
    /// Deviations from what Monado expects that did not stop the exchange.
    pub notes: Vec<String>,
}

/// Firmware information of a controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirmwareInfo {
    /// Firmware revision (block 0, offset 0x14).
    pub revision: u32,
    /// Size of the calibration data, as block 0 states it (offset 0x34).
    pub calibration_size: u16,
    /// Serial number (block 3, offset 0x84, up to 16 characters).
    pub serial: String,
    /// Block 0 as read.
    pub block0: Vec<u8>,
    /// Block 3 as read.
    pub block3: Vec<u8>,
}

/// The calibration block of a controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerConfigBlock {
    /// Block 2 exactly as read (JSON still obfuscated).
    pub raw: Vec<u8>,
    /// The de-obfuscated JSON text (after the two-byte prefix, cut at the
    /// first NUL byte).
    pub json: Vec<u8>,
}

/// Sends one firmware command and waits for the reply that starts with
/// `response_code`, skipping other reports, until the deadline.
pub(crate) fn command<D: ReportIo>(
    device: &mut D,
    timing: &FirmwareTiming,
    report: &[u8; COMMAND_SIZE],
    response_code: u8,
    log: &mut ExchangeLog,
) -> HmdResult<FirmwareResponse> {
    let written = device.write_report(report)?;
    if written != report.len() {
        return Err(HmdError::Protocol(format!(
            "firmware command 0x{:02x}: wrote {written} of {} bytes",
            report[1],
            report.len()
        )));
    }
    let started = Instant::now();
    let deadline = started + timing.command_timeout;
    let mut buffer = [0u8; MAX_REPORT_SIZE];
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(HmdError::Timeout(format!(
                "no reply 0x{response_code:02x} to firmware command 0x{:02x} (block 0x{:02x}) within {} ms",
                report[1],
                report[2],
                timing.command_timeout.as_millis()
            )));
        }
        let size = device.read_report(&mut buffer, deadline - now)?;
        if size == 0 {
            continue;
        }
        if buffer[0] != response_code {
            log.skipped_reports += 1;
            continue;
        }
        let reply = FirmwareResponse::decode(&buffer[..size]).map_err(|e| HmdError::Protocol(e.0))?;
        if reply.command_echo != report[1] {
            return Err(HmdError::Protocol(format!(
                "firmware command 0x{:02x}: the reply echoes command 0x{:02x} ({} bytes: {})",
                report[1],
                reply.command_echo,
                size,
                hex(&buffer[..size.min(16)])
            )));
        }
        if !reply.is_standard_size() {
            log.notes.push(format!(
                "firmware command 0x{:02x}: {size}-byte reply (Monado expects 78)",
                report[1]
            ));
        }
        return Ok(reply);
    }
}

/// Reads one firmware block.
pub(crate) fn read_block<D: ReportIo>(
    device: &mut D,
    timing: &FirmwareTiming,
    block: u8,
    log: &mut ExchangeLog,
) -> HmdResult<Vec<u8>> {
    let read = |device: &mut D, address: u32, log: &mut ExchangeLog| {
        let reply = command(
            device,
            timing,
            &firmware_command(firmware::CMD_READ_BLOCK, block, address),
            firmware::RESPONSE_READ_BLOCK,
            log,
        )?;
        if reply.block_echo != block {
            log.notes.push(format!(
                "block 0x{block:02x}: a reply echoes block 0x{:02x}",
                reply.block_echo
            ));
        }
        if usize::from(reply.declared_length) != reply.data.len() {
            log.notes.push(format!(
                "block 0x{block:02x}: a reply declares {} data bytes but carries {}",
                reply.declared_length,
                reply.data.len()
            ));
        }
        Ok::<_, HmdError>(reply)
    };
    let first = read(device, firmware::ADDRESS_START, log)?;
    let total = first.remaining as usize + first.data.len();
    if total == 0 {
        return Err(HmdError::Protocol(format!("firmware block 0x{block:02x} is empty")));
    }
    if total > MAX_BLOCK_SIZE {
        return Err(HmdError::Protocol(format!(
            "firmware block 0x{block:02x} claims {total} bytes (more than {MAX_BLOCK_SIZE})"
        )));
    }
    let mut data = first.data;
    data.truncate(total);
    // Chunks normally carry 68 bytes; allow much smaller ones before giving up.
    let max_chunks = total.div_ceil(8) + 8;
    let deadline = Instant::now() + timing.block_timeout;
    for _ in 0..max_chunks {
        if data.len() >= total {
            return Ok(data);
        }
        if Instant::now() >= deadline {
            return Err(HmdError::Timeout(format!(
                "firmware block 0x{block:02x}: {} of {total} bytes after {} s",
                data.len(),
                timing.block_timeout.as_secs_f64()
            )));
        }
        std::thread::sleep(timing.chunk_pause);
        let remaining = total - data.len();
        let reply = read(device, remaining as u32, log)?;
        if reply.data.is_empty() {
            return Err(HmdError::Protocol(format!(
                "firmware block 0x{block:02x}: a reply without data at offset {}",
                data.len()
            )));
        }
        let take = reply.data.len().min(remaining);
        data.extend_from_slice(&reply.data[..take]);
    }
    if data.len() >= total {
        Ok(data)
    } else {
        Err(HmdError::Protocol(format!(
            "firmware block 0x{block:02x} did not complete after {max_chunks} chunks ({} of {total} bytes)",
            data.len()
        )))
    }
}

/// Sends the two start-up commands Monado sends before reading the
/// firmware: "re-initialise internal state" and "quiesce/restart tasks".
pub(crate) fn reinitialise<D: ReportIo>(
    device: &mut D,
    timing: &FirmwareTiming,
    log: &mut ExchangeLog,
) -> HmdResult<()> {
    command(
        device,
        timing,
        &firmware_command(firmware::CMD_REINIT, 0, 0),
        firmware::RESPONSE_COMMAND,
        log,
    )?;
    command(
        device,
        timing,
        &firmware_command(firmware::CMD_QUIESCE, 0xc1, 0x02),
        firmware::RESPONSE_COMMAND,
        log,
    )?;
    Ok(())
}

/// Reads blocks 0 and 3: firmware revision, calibration size, serial number.
pub(crate) fn read_info<D: ReportIo>(
    device: &mut D,
    timing: &FirmwareTiming,
    log: &mut ExchangeLog,
) -> HmdResult<FirmwareInfo> {
    let block0 = read_block(device, timing, firmware::BLOCK_INFO, log)?;
    if block0.len() < 0x36 {
        return Err(HmdError::Protocol(format!(
            "firmware block 0 has {} bytes, expected at least {}",
            block0.len(),
            0x36
        )));
    }
    let block3 = read_block(device, timing, firmware::BLOCK_SERIAL, log)?;
    if block3.len() < 0x94 {
        return Err(HmdError::Protocol(format!(
            "firmware block 3 has {} bytes, expected at least {}",
            block3.len(),
            0x94
        )));
    }
    let serial = &block3[0x84..0x94];
    let end = serial.iter().position(|&b| b == 0).unwrap_or(serial.len());
    Ok(FirmwareInfo {
        revision: u32::from_le_bytes([block0[0x14], block0[0x15], block0[0x16], block0[0x17]]),
        calibration_size: u16::from_le_bytes([block0[0x34], block0[0x35]]),
        serial: String::from_utf8_lossy(&serial[..end]).trim().to_string(),
        block0,
        block3,
    })
}

/// Reads block 2 and de-obfuscates its JSON with the key table the headset
/// configuration uses.
pub(crate) fn read_config<D: ReportIo>(
    device: &mut D,
    timing: &FirmwareTiming,
    log: &mut ExchangeLog,
) -> HmdResult<ControllerConfigBlock> {
    let raw = read_block(device, timing, firmware::BLOCK_CONFIG, log)?;
    Ok(ControllerConfigBlock { json: decode_config_block(&raw)?, raw })
}

/// De-obfuscates the JSON of a calibration block (block 2 as read): skips the
/// two-byte prefix, XORs with the key table from its first byte on, and cuts
/// at the first NUL byte.
pub fn decode_config_block(raw: &[u8]) -> HmdResult<Vec<u8>> {
    if raw.len() < 2 {
        return Err(HmdError::Calibration(format!(
            "calibration block has only {} bytes",
            raw.len()
        )));
    }
    let mut json = raw[2..].to_vec();
    xor_with_key(&mut json);
    if let Some(end) = json.iter().position(|&b| b == 0) {
        json.truncate(end);
    }
    Ok(json)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::controller::protocol::{FIRMWARE_RESPONSE_SIZE, STATUS_REPORT};
    use std::collections::{HashMap, VecDeque};
    use std::io;

    /// Simulates the firmware side of a controller.
    pub(crate) struct FakeController {
        pub blocks: HashMap<u8, Vec<u8>>,
        pub pending: VecDeque<Vec<u8>>,
        /// Queue this many status reports before every reply.
        pub interleave: usize,
        /// Bytes per chunk (68 on real controllers, per Monado).
        pub chunk: usize,
        /// Size of each reply report.
        pub reply_size: usize,
        pub writes: Vec<Vec<u8>>,
    }

    impl FakeController {
        pub(crate) fn new(blocks: HashMap<u8, Vec<u8>>) -> Self {
            Self {
                blocks,
                pending: VecDeque::new(),
                interleave: 0,
                chunk: 68,
                reply_size: FIRMWARE_RESPONSE_SIZE,
                writes: Vec::new(),
            }
        }

        fn queue(&mut self, reply: Vec<u8>) {
            for _ in 0..self.interleave {
                let mut status = vec![0u8; 45];
                status[0] = STATUS_REPORT;
                self.pending.push_back(status);
            }
            self.pending.push_back(reply);
        }
    }

    impl ReportIo for FakeController {
        fn write_report(&mut self, report: &[u8]) -> io::Result<usize> {
            assert_eq!(report.len(), COMMAND_SIZE);
            assert_eq!(report[0], 0x06);
            self.writes.push(report.to_vec());
            let (command, block) = (report[1], report[2]);
            let address = u32::from_le_bytes([report[3], report[4], report[5], report[6]]);
            let mut reply = vec![0u8; self.reply_size.max(FIRMWARE_RESPONSE_SIZE)];
            reply[2] = command;
            reply[4] = block;
            match command {
                firmware::CMD_READ_BLOCK => {
                    reply[0] = firmware::RESPONSE_READ_BLOCK;
                    let data = self.blocks.get(&block).cloned().unwrap_or_default();
                    let offset = if address == firmware::ADDRESS_START {
                        0
                    } else {
                        data.len().saturating_sub(address as usize)
                    };
                    let end = (offset + self.chunk).min(data.len());
                    let chunk = &data[offset..end];
                    reply[5..9].copy_from_slice(&((data.len() - end) as u32).to_le_bytes());
                    reply[9] = chunk.len() as u8;
                    reply[10..10 + chunk.len()].copy_from_slice(chunk);
                }
                firmware::CMD_REINIT | firmware::CMD_QUIESCE => reply[0] = firmware::RESPONSE_COMMAND,
                // Enable commands get no reply here.
                _ => return Ok(report.len()),
            }
            reply.truncate(self.reply_size);
            self.queue(reply);
            Ok(report.len())
        }

        fn read_report(&mut self, buffer: &mut [u8], _timeout: std::time::Duration) -> io::Result<usize> {
            match self.pending.pop_front() {
                Some(r) => {
                    buffer[..r.len()].copy_from_slice(&r);
                    Ok(r.len())
                }
                None => Ok(0),
            }
        }
    }

    pub(crate) fn fast() -> FirmwareTiming {
        FirmwareTiming {
            command_timeout: Duration::from_millis(40),
            chunk_pause: Duration::ZERO,
            block_timeout: Duration::from_secs(5),
        }
    }

    /// Blocks 0, 2 and 3 of a synthetic controller with the given JSON.
    pub(crate) fn synthetic_blocks(json: &[u8]) -> HashMap<u8, Vec<u8>> {
        let mut block0 = vec![0u8; 0x40];
        block0[0x14..0x18].copy_from_slice(&0x0102_0304u32.to_le_bytes());
        block0[0x34..0x36].copy_from_slice(&1234u16.to_le_bytes());
        let mut block3 = vec![0u8; 0xa0];
        block3[0x84..0x84 + 10].copy_from_slice(b"SERIAL0001");
        let mut section = json.to_vec();
        section.push(0);
        xor_with_key(&mut section);
        let mut block2 = vec![0x34, 0x12];
        block2.extend_from_slice(&section);
        HashMap::from([(0, block0), (2, block2), (3, block3)])
    }

    #[test]
    fn info_and_config_are_read() {
        let json = br#"{"CalibrationInformation":{"ControllerLeds":[]}}"#;
        let mut fake = FakeController::new(synthetic_blocks(json));
        fake.interleave = 3;
        let mut log = ExchangeLog::default();
        reinitialise(&mut fake, &fast(), &mut log).unwrap();
        let info = read_info(&mut fake, &fast(), &mut log).unwrap();
        assert_eq!(info.revision, 0x0102_0304);
        assert_eq!(info.calibration_size, 1234);
        assert_eq!(info.serial, "SERIAL0001");
        let config = read_config(&mut fake, &fast(), &mut log).unwrap();
        assert_eq!(config.json, json.to_vec());
        assert_eq!(&config.raw[..2], &[0x34, 0x12]);
        assert!(log.skipped_reports > 10);
        assert!(log.notes.is_empty(), "{:?}", log.notes);
        // Re-initialise, quiesce, then block 0 asked for from the start.
        assert_eq!(&fake.writes[0][..3], &[0x06, 0x00, 0x00]);
        assert_eq!(&fake.writes[1][..4], &[0x06, 0x04, 0xc1, 0x02]);
        assert_eq!(&fake.writes[2][..7], &[0x06, 0x02, 0x00, 0xff, 0xff, 0xff, 0xff]);
    }

    #[test]
    fn small_chunks_and_odd_reply_sizes_still_read() {
        let json = br#"{"x":1}"#;
        let mut fake = FakeController::new(synthetic_blocks(json));
        fake.chunk = 20;
        fake.reply_size = 64;
        let mut log = ExchangeLog::default();
        let config = read_config(&mut fake, &fast(), &mut log).unwrap();
        assert_eq!(config.json, json.to_vec());
        assert!(log.notes.iter().any(|n| n.contains("64-byte reply")), "{:?}", log.notes);
    }

    #[test]
    fn silent_or_busy_controllers_time_out() {
        struct Silent;
        impl ReportIo for Silent {
            fn write_report(&mut self, r: &[u8]) -> io::Result<usize> {
                Ok(r.len())
            }
            fn read_report(&mut self, _: &mut [u8], t: std::time::Duration) -> io::Result<usize> {
                std::thread::sleep(t.min(std::time::Duration::from_millis(5)));
                Ok(0)
            }
        }
        let mut log = ExchangeLog::default();
        assert!(matches!(reinitialise(&mut Silent, &fast(), &mut log), Err(HmdError::Timeout(_))));

        /// Streams input reports and never answers.
        struct Busy;
        impl ReportIo for Busy {
            fn write_report(&mut self, r: &[u8]) -> io::Result<usize> {
                Ok(r.len())
            }
            fn read_report(&mut self, b: &mut [u8], _: std::time::Duration) -> io::Result<usize> {
                b[0] = STATUS_REPORT;
                Ok(45)
            }
        }
        let started = Instant::now();
        assert!(matches!(read_block(&mut Busy, &fast(), 0, &mut log), Err(HmdError::Timeout(_))));
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(log.skipped_reports > 0);
    }

    #[test]
    fn malformed_blocks_are_rejected() {
        let mut log = ExchangeLog::default();
        // An empty block.
        let mut fake = FakeController::new(HashMap::from([(0, vec![])]));
        assert!(read_block(&mut fake, &fast(), 0, &mut log).is_err());
        // A block too short for the firmware information.
        let mut fake = FakeController::new(HashMap::from([(0, vec![1u8; 10])]));
        assert!(read_info(&mut fake, &fast(), &mut log).is_err());
        // A reply that echoes another command.
        struct Confused;
        impl ReportIo for Confused {
            fn write_report(&mut self, r: &[u8]) -> io::Result<usize> {
                Ok(r.len())
            }
            fn read_report(&mut self, b: &mut [u8], _: std::time::Duration) -> io::Result<usize> {
                b[..FIRMWARE_RESPONSE_SIZE].fill(0);
                b[0] = 0x02;
                b[2] = 0x07;
                Ok(FIRMWARE_RESPONSE_SIZE)
            }
        }
        assert!(matches!(read_block(&mut Confused, &fast(), 0, &mut log), Err(HmdError::Protocol(_))));
        // A block claiming an absurd size.
        struct Huge;
        impl ReportIo for Huge {
            fn write_report(&mut self, r: &[u8]) -> io::Result<usize> {
                Ok(r.len())
            }
            fn read_report(&mut self, b: &mut [u8], _: std::time::Duration) -> io::Result<usize> {
                b[..FIRMWARE_RESPONSE_SIZE].fill(0);
                b[0] = 0x02;
                b[2] = 0x02;
                b[5..9].copy_from_slice(&u32::MAX.to_le_bytes());
                Ok(FIRMWARE_RESPONSE_SIZE)
            }
        }
        assert!(read_block(&mut Huge, &fast(), 0, &mut log).is_err());
        assert!(decode_config_block(&[1]).is_err());
    }
}
