// Ported from Monado (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, files in src/xrt/drivers/wmr/:
//   wmr_controller_og.c (wmr_controller_og_packet_parse,
//     vec3_from_wmr_controller_accel, vec3_from_wmr_controller_gyro):
//     Copyright 2020-2021, N Madsen; Copyright 2020-2023, Collabora, Ltd.;
//     Copyright 2020-2023, Jan Schmidt.
//   wmr_controller_protocol.h (struct wmr_controller_fw_cmd,
//     struct wmr_controller_fw_cmd_response, WMR_MOTION_CONTROLLER_STATUS_MSG,
//     WMR_MOTION_CONTROLLER_NS_PER_TICK): Copyright 2020-2021, N Madsen;
//     Copyright 2020-2021, Collabora, Ltd.
//   wmr_controller_base.c (wmr_controller_base_init: the enable commands):
//     Copyright 2020-2021, N Madsen; Copyright 2020-2023, Collabora, Ltd.;
//     Copyright 2020-2023, Jan Schmidt.
//   wmr_common.h (product strings): Copyright 2020-2021,
//     N Madsen; Copyright 2020-2023, Collabora, Ltd.
//   wmr_protocol.h (read24: sign-extended little-endian 24-bit values):
//     Copyright 2018, Philipp Zabel; Copyright 2020-2021, N Madsen;
//     Copyright 2020-2021, Collabora, Ltd.
// All licensed under the Boost Software License 1.0 (BSL-1.0); see
// THIRD-PARTY-NOTICES.txt in the workspace root.

//! Windows Mixed Reality motion-controller protocol over Bluetooth: constants,
//! report layouts and decoders. Nothing in here touches a device.
//!
//! Everything here is as Monado implements it for the original (first
//! generation) controllers: the profile's `controllers.reportLayout` `"wmr-og"`. What
//! differs between models is in their profile: the identifiers, the meaning of the
//! button bits (`controllers.buttons`, passed to [`OgInputReport::input`]) and the
//! battery byte's scale (`controllers.battery`). Checked on the Samsung HMD Odyssey
//! (2017) controllers (product 065d; firmware revision 0x006bb2c4, observed: the
//! 32-bit value at offset 0x14 of firmware block 0, read from both development
//! controllers at every start): the input layout matches (status reports arrive as
//! 45-byte reports, 200 per second); the battery byte is a 0 to 255 scale; the
//! timestamp is right while streaming but stale in the first report after the start
//! commands ([`TimestampGuard`]); the last six payload bytes report the LED sync
//! ([`LedSyncStatus`], observed on these controllers, not from the reference).
//!
//! The controller's sensor axes are turned into the core axes (+Y up, -Z forward) by
//! the calibration in [`super::config`]; the values here are before that. Its clock is
//! a 32-bit count of 100 ns ticks (it wraps every 429.5 s), unrelated to the host's
//! and the headset's clocks: [`TimestampGuard`] extends it, and the LED sync
//! ([`super::led`]) learns its relation to the host clock. Decoding is deliberately
//! tolerant (see [`OgInputReport::decode`]) so that a different layout shows
//! up as odd values or counted length mismatches rather than as silence.

use glam::{Vec2, Vec3};
use codebrix_hmd_core::{BatteryLevel, ButtonSet, ControllerInput};
use codebrix_hmd_profile::ButtonBit;

use crate::protocol::DecodeError;

/// Product name of a left-hand controller, as Monado expects it.
pub const LEFT_PRODUCT_NAME: &str = "Motion controller - Left";
/// Product name of a right-hand controller, as Monado expects it.
pub const RIGHT_PRODUCT_NAME: &str = "Motion controller - Right";

/// Report number of the input/motion status report.
pub const STATUS_REPORT: u8 = 0x01;
/// Payload size of the status report (after the report number).
pub const STATUS_PAYLOAD_SIZE: usize = 44;
/// Payload bytes of the status report that carry the fields decoded here
/// (the rest, [`OgInputReport::tail`], is not understood).
pub const DECODED_PAYLOAD_SIZE: usize = 32;
/// Length of one controller clock tick, nanoseconds.
pub const NS_PER_TICK: u64 = 100;
/// Raw accelerometer counts per m/s^2 (Monado divides by 98000 / 2; its
/// comment: "Reverb G1 observation: 1g is approximately 490,000").
pub const ACCEL_COUNTS_PER_MS2: f32 = 98000.0 / 2.0;
/// Gyroscope rad/s per raw count.
pub const GYRO_RAD_S_PER_COUNT: f32 = 0.00001;
/// Size of the buffer to read controller reports into (Monado uses 256,
/// `WMR_MOTION_CONTROLLER_MSG_BUFFER_SIZE`; 512 is this project's margin, chosen
/// so that a longer report than expected is read whole and counted, not cut off).
pub const MAX_REPORT_SIZE: usize = 512;

/// Report number (first byte) of every command sent to the controller.
pub const COMMAND_REPORT: u8 = 0x06;
/// Size of every command sent to the controller, report number included.
pub const COMMAND_SIZE: usize = 64;
/// Size of a reply to a firmware command, report number included.
pub const FIRMWARE_RESPONSE_SIZE: usize = 78;
/// Bytes of a firmware reply before its data.
pub const FIRMWARE_RESPONSE_HEADER: usize = 10;

/// Firmware command numbers and block numbers.
pub mod firmware {
    /// "Zero command. Reinits controller internal state" (Monado).
    pub const CMD_REINIT: u8 = 0x00;
    /// Reads a firmware data block.
    pub const CMD_READ_BLOCK: u8 = 0x02;
    /// "Quiesce/restart controller tasks" (Monado), with block 0xc1 and
    /// address 2.
    pub const CMD_QUIESCE: u8 = 0x04;
    /// Reply code (first byte) of a block read.
    pub const RESPONSE_READ_BLOCK: u8 = 0x02;
    /// Reply code of the re-initialise and quiesce commands.
    pub const RESPONSE_COMMAND: u8 = 0x06;
    /// Block with the firmware revision (offset 0x14, 4 bytes) and the
    /// calibration size (offset 0x34, 2 bytes).
    pub const BLOCK_INFO: u8 = 0x00;
    /// Block with the obfuscated JSON calibration (after a 2-byte prefix).
    pub const BLOCK_CONFIG: u8 = 0x02;
    /// Block with the serial number (offset 0x84, 16 bytes).
    pub const BLOCK_SERIAL: u8 = 0x03;
    /// Address that asks for the start of a block (its header).
    pub const ADDRESS_START: u32 = 0xffff_ffff;
}

/// Builds a firmware command: `{0x06, command, block, address (LE u32)}`,
/// padded to [`COMMAND_SIZE`].
pub fn firmware_command(command: u8, block: u8, address: u32) -> [u8; COMMAND_SIZE] {
    let mut report = [0u8; COMMAND_SIZE];
    report[0] = COMMAND_REPORT;
    report[1] = command;
    report[2] = block;
    report[3..7].copy_from_slice(&address.to_le_bytes());
    report
}

/// Command that switches the status (input) reports on.
pub const STATUS_ENABLE_COMMAND: [u8; COMMAND_SIZE] = {
    let mut c = [0u8; COMMAND_SIZE];
    c[0] = 0x06;
    c[1] = 0x03;
    c[2] = 0x01;
    c[3] = 0x00;
    c[4] = 0x02;
    c
};

/// Command that switches the motion sensor on.
pub const IMU_ON_COMMAND: [u8; COMMAND_SIZE] = {
    let mut c = [0u8; COMMAND_SIZE];
    c[0] = 0x06;
    c[1] = 0x03;
    c[2] = 0x02;
    c[3] = 0xe1;
    c[4] = 0x02;
    c
};

/// A reply to a firmware command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirmwareResponse {
    /// First byte (the reply code).
    pub code: u8,
    /// The command number echoed.
    pub command_echo: u8,
    /// The block number echoed.
    pub block_echo: u8,
    /// Bytes of the block still to come after this reply.
    pub remaining: u32,
    /// The data carried (at most the declared length, and at most what the
    /// report holds).
    pub data: Vec<u8>,
    /// Length of the whole report.
    pub size: usize,
    /// The data length the reply declares.
    pub declared_length: u8,
}

impl FirmwareResponse {
    /// Decodes a reply (report number first). Accepts any report of at least
    /// [`FIRMWARE_RESPONSE_HEADER`] bytes; [`FirmwareResponse::is_standard_size`]
    /// tells whether it had the size Monado requires.
    pub fn decode(report: &[u8]) -> Result<Self, DecodeError> {
        if report.len() < FIRMWARE_RESPONSE_HEADER {
            return Err(DecodeError(format!(
                "firmware reply too short ({} bytes)",
                report.len()
            )));
        }
        let declared_length = report[9];
        let available = report.len() - FIRMWARE_RESPONSE_HEADER;
        let length = (declared_length as usize).min(available);
        Ok(Self {
            code: report[0],
            command_echo: report[2],
            block_echo: report[4],
            remaining: u32::from_le_bytes([report[5], report[6], report[7], report[8]]),
            data: report[FIRMWARE_RESPONSE_HEADER..FIRMWARE_RESPONSE_HEADER + length].to_vec(),
            size: report.len(),
            declared_length,
        })
    }

    /// Whether the reply had the 78 bytes Monado expects.
    pub fn is_standard_size(&self) -> bool {
        self.size == FIRMWARE_RESPONSE_SIZE
    }
}

/// Reads a little-endian, sign-extended 24-bit value.
fn i24(bytes: &[u8]) -> i32 {
    (i32::from(bytes[0]) << 8 | i32::from(bytes[1]) << 16 | i32::from(bytes[2]) << 24) >> 8
}

/// A decoded status report of an original (first generation) controller:
/// raw values, before calibration.
///
/// Payload layout (offsets after the report number, as Monado decodes it):
///
/// | bytes | field |
/// |-------|-------|
/// | 0     | buttons (their bits: the profile's `controllers.buttons`) |
/// | 1..4  | thumbstick: X in the low 12 bits, Y in the high 12 bits |
/// | 4     | trigger, 0..255 |
/// | 5, 6  | trackpad X, Y, 0..100, both 255 when not touched |
/// | 7     | battery |
/// | 8..17 | accelerometer X, Y, Z, signed 24-bit |
/// | 17..19| temperature, signed 16-bit (unit unknown) |
/// | 19..28| gyroscope X, Y, Z, signed 24-bit |
/// | 28..32| timestamp, 32-bit, 100 ns ticks |
/// | 32..38| not understood (Monado's comment guesses bytes 32-33 "probably mag", 34-37 unknown) |
/// | 38..44| LED sync status ([`LedSyncStatus`]; found by this project; Monado's comment guesses "device state" for 38-39) |
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OgInputReport {
    /// The button byte.
    pub buttons: u8,
    /// Raw thumbstick X and Y (12 bits each).
    pub thumbstick: [u16; 2],
    /// Raw trigger value.
    pub trigger: u8,
    /// Raw trackpad X and Y.
    pub trackpad: [u8; 2],
    /// Raw battery value.
    pub battery: u8,
    /// Raw accelerometer counts.
    pub accel: [i32; 3],
    /// Raw temperature.
    pub temperature: i16,
    /// Raw gyroscope counts.
    pub gyro: [i32; 3],
    /// Device timestamp (wraps every 429 s).
    pub timestamp_ticks: u32,
    /// Payload bytes after the decoded fields (not understood).
    pub tail: Vec<u8>,
    /// Length of the payload (after the report number).
    pub payload_len: usize,
}

impl OgInputReport {
    /// Decodes a status report (report number first).
    ///
    /// Monado accepts only a 44-byte payload. Here any payload of at least
    /// [`DECODED_PAYLOAD_SIZE`] bytes is decoded and its length kept in
    /// `payload_len`, so that a controller sending a longer or shorter report
    /// still shows its buttons; [`OgInputReport::has_expected_length`] tells
    /// the two apart.
    pub fn decode(report: &[u8]) -> Result<Self, DecodeError> {
        let Some((&id, payload)) = report.split_first() else {
            return Err(DecodeError("empty report".into()));
        };
        if id != STATUS_REPORT {
            return Err(DecodeError(format!("report 0x{id:02x} is not a status report")));
        }
        if payload.len() < DECODED_PAYLOAD_SIZE {
            return Err(DecodeError(format!(
                "status report payload has {} bytes, expected {STATUS_PAYLOAD_SIZE}",
                payload.len()
            )));
        }
        let p = payload;
        let stick_x = u16::from(p[1]) | (u16::from(p[2] & 0x0f) << 8);
        let stick_y = u16::from(p[2] >> 4) | (u16::from(p[3]) << 4);
        Ok(Self {
            buttons: p[0],
            thumbstick: [stick_x, stick_y],
            trigger: p[4],
            trackpad: [p[5], p[6]],
            battery: p[7],
            accel: [i24(&p[8..]), i24(&p[11..]), i24(&p[14..])],
            temperature: i16::from_le_bytes([p[17], p[18]]),
            gyro: [i24(&p[19..]), i24(&p[22..]), i24(&p[25..])],
            timestamp_ticks: u32::from_le_bytes([p[28], p[29], p[30], p[31]]),
            tail: p[DECODED_PAYLOAD_SIZE..].to_vec(),
            payload_len: p.len(),
        })
    }

    /// The controller's report on its LED sync, from the last six bytes of the
    /// payload ([`LedSyncStatus`]); `None` for a payload shorter than 44 bytes.
    pub fn led_sync_status(&self) -> Option<LedSyncStatus> {
        LedSyncStatus::from_tail(&self.tail)
    }

    /// Whether the payload had the 44 bytes Monado expects.
    pub fn has_expected_length(&self) -> bool {
        self.payload_len == STATUS_PAYLOAD_SIZE
    }

    /// Button bits the profile's button map (`buttons`) assigns no meaning to
    /// (normally zero).
    pub fn unknown_button_bits(&self, buttons: &[ButtonBit]) -> u8 {
        self.buttons & !buttons.iter().fold(0, |known, b| known | b.mask)
    }

    /// The buttons (by the profile's button map, `buttons`) and axes, scaled as Monado
    /// scales them: thumbstick
    /// `(raw - 2047) / 2047`, trigger `raw / 255`, trackpad
    /// `(raw - 50) / 50` (absent when the coordinates read 255; Monado reports 0
    /// then). Each axis is clamped to -1..1 here (Monado clamps only the
    /// thumbstick, and only above 1). The signs of the axes are Monado's; that +Y
    /// means "away from the user" is not verified.
    pub fn input(&self, map: &[ButtonBit]) -> ControllerInput {
        let buttons = map.iter().fold(ButtonSet::EMPTY, |set, b| set.with(b.button, self.buttons & b.mask != 0));
        let stick = |raw: u16| ((f32::from(raw) - 2047.0) / 2047.0).clamp(-1.0, 1.0);
        let pad = |raw: u8| ((f32::from(raw) - 50.0) / 50.0).clamp(-1.0, 1.0);
        let [pad_x, pad_y] = self.trackpad;
        ControllerInput {
            buttons,
            trigger: f32::from(self.trigger) / 255.0,
            grip: None,
            thumbstick: Vec2::new(stick(self.thumbstick[0]), stick(self.thumbstick[1])),
            trackpad: (pad_x != 0xff && pad_y != 0xff).then(|| Vec2::new(pad(pad_x), pad(pad_y))),
        }
    }

    /// The battery value; `raw_full` is the value of a full battery (the profile's
    /// `controllers.battery.rawFull`), and the percentage is `raw * 100 / raw_full`,
    /// rounded (none when the profile does not know the scale). Monado does not interpret
    /// the byte. On the Samsung HMD Odyssey controllers it runs from 0 to 255 (observed:
    /// 212 read while the kernel's own battery report said 83 %).
    ///
    /// It is a LOADED reading: it falls with the load of the LEDs (and the radio), not
    /// only with the charge. Observed on the development controllers: their batteries read
    /// 61 and 64 % in a charger-style check right after a day of sessions, while during
    /// one session of play the left read raw 95 to 100 (37 to 39 %) with its LEDs at
    /// intensity 150 to 300, and 163 (64 %) when its link came back with the LEDs at the
    /// start intensity, falling to 130 (51 %) within 20 s as they were driven again; the
    /// right fell from 64 to 36 % within seconds when its LEDs went to intensity 399; the
    /// left ended another session at 26 %.
    /// So a single reading says little about the charge: the highest reading of the last
    /// minute (least load) is the better guide (`codebrix_hmd_runtime`'s status line prints both).
    pub fn battery_level(&self, raw_full: Option<u8>) -> BatteryLevel {
        BatteryLevel {
            raw: self.battery,
            percent: raw_full.map(|full| {
                let full = u32::from(full.max(1));
                ((u32::from(self.battery).min(full) * 100 + full / 2) / full) as u8
            }),
        }
    }

    /// Accelerometer reading in m/s^2, sensor axes, before calibration.
    pub fn accel_raw(&self) -> Vec3 {
        Vec3::from_array(self.accel.map(|v| v as f32 / ACCEL_COUNTS_PER_MS2))
    }

    /// Gyroscope reading in rad/s, sensor axes, before calibration.
    pub fn gyro_raw(&self) -> Vec3 {
        Vec3::from_array(self.gyro.map(|v| v as f32 * GYRO_RAD_S_PER_COUNT))
    }
}

/// What a controller says about its LED sync in every status report: payload bytes 38
/// to 43 (bytes 6 to 11 of [`OgInputReport::tail`]). Not in any reference; read off the
/// Samsung HMD Odyssey controllers in a recording of the first synchronised session,
/// where it was checked against every timesync sent (the meanings below are INFERRED
/// from that comparison; bytes 32 to 37 remain unknown):
///
/// * byte 38, low nibble, a **state**: 3 while streaming normally (before the first
///   timesync too), 2 or 0 in the first report after the start commands (the one with
///   the stale timestamp, see [`TimestampGuard`]; 3 again from the second report on, in
///   every recorded session), and 1 when it has stopped following the timesyncs:
///   observed once, when the right controller went to 1 after 81 s of a session; from
///   then its LEDs were dark in every frame (the room frames too) and its echoed counter
///   stayed 0 although timesyncs kept arriving; 18.7 s later its Bluetooth link dropped
///   (the cause was not established);
/// * byte 38, bits 4 and 5: the timesync counter of the last timesync it accepted
///   (1 to 3; 0 while it follows none);
/// * byte 38, bit 7 set: bytes 40 to 43 are the time it adopted from the last
///   timesync; bit 6 set instead: a time near "now". In both cases in the
///   controller's 100 ns ticks on the clock of its status reports (the timesync's
///   microseconds minus a constant per controller session: the controller's clock
///   reset moved one of its two clocks). Checked against two later recordings: the
///   adopted time is the time sent (10th to 90th percentile
///   -24 to +37 us from it, after the offset is taken out) and the bit-6 times are spread evenly
///   over the frame period, so neither tells anything about where the pulse
///   really is: these bytes echo the host's timesyncs;
/// * byte 39: an echo of the command counter of the packets it received (it lags
///   one or two packets behind).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedSyncStatus {
    /// State: 3 streaming normally, 1 stopped following the timesyncs (LEDs dark),
    /// others while starting.
    pub state: u8,
    /// Timesync counter of the last accepted timesync (0: none).
    pub ts_counter: u8,
    /// Bytes 40 to 43 hold the adopted time (bit 7 of byte 38) rather than a
    /// pulse-schedule time (bit 6).
    pub adopted: bool,
    /// Bytes 40 to 43: a time in the controller's 100 ns ticks.
    pub time_ticks: u32,
    /// Echo of the command counter.
    pub command_echo: u8,
}

impl LedSyncStatus {
    /// The state value of a controller streaming normally.
    pub const RUNNING: u8 = 3;
    /// The state value of a controller that stopped following them (LEDs dark).
    pub const STOPPED: u8 = 1;

    /// Decodes the status from the 12 undecoded payload bytes ([`OgInputReport::tail`]).
    pub fn from_tail(tail: &[u8]) -> Option<Self> {
        if tail.len() < 12 {
            return None;
        }
        Some(Self {
            state: tail[6] & 0x0f,
            ts_counter: (tail[6] >> 4) & 0x3,
            adopted: tail[6] & 0x80 != 0,
            time_ticks: u32::from_le_bytes([tail[8], tail[9], tail[10], tail[11]]),
            command_echo: tail[7],
        })
    }

    /// Whether the controller follows the timesyncs (streaming normally with an
    /// accepted timesync).
    pub fn synced(&self) -> bool {
        self.state == Self::RUNNING && self.ts_counter != 0
    }

    /// Whether the controller has stopped following the timesyncs.
    pub fn stopped(&self) -> bool {
        self.state == Self::STOPPED
    }
}

/// Extends the controller's 32-bit tick counter to 64 bits across wraps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TickExtender {
    last: Option<u32>,
    high: u64,
}

impl TickExtender {
    /// The extended tick count for a new 32-bit reading. A reading lower
    /// than the previous one counts as a wrap (as in Monado).
    pub fn extend(&mut self, ticks: u32) -> u64 {
        if let Some(last) = self.last
            && ticks < last
        {
            self.high += 1 << 32;
        }
        self.last = Some(ticks);
        self.high + u64::from(ticks)
    }
}

/// Turns the controller's 32-bit timestamps into a 64-bit nanosecond time
/// and keeps implausible ones out.
///
/// Measured on the Samsung HMD Odyssey controllers: the first status report
/// after the start commands carries a timestamp that has nothing to do with the
/// stream after it, which a plain [`TickExtender`] takes for a wrap (adding 429 s
/// to every later sample). With the clock reset of the LED sync it is the same
/// value in every session: 1721966092 ticks for the left controller, 1655053330
/// for the right, in every development recording made with the clock reset
/// (fourteen sessions of the two development controllers); the next report follows
/// 128 to 144 ms later (about 140 ms) at about 1.4e6 to 1.7e6 ticks, the reset
/// clock. What the stale value is (a time latched before an earlier reset?) is
/// unknown. Without the clock reset (one recording) the first report carried
/// 2222994704 and 2239771159 against about 1.67e9 and 1.69e9 for the streams that
/// followed (right, left).
///
/// So the clock is anchored only by [`TimestampGuard::RESYNC_AFTER`] (three)
/// timestamps that continue one another. Anchored on the stale one, the extended
/// time stepped by the nominal period where about 140 ms had passed, and that one
/// sample, far off the line through the rest, skewed the controller clock estimate
/// fitted through it (the LED timesyncs' clock was 30 ms off at the start, 8 ms off
/// after 9 s, and jumped when the sample left the estimator's window at 10 s; it
/// also put every timesync 165 to 172 s ahead of the controller's clock, see
/// [`super::led`]).
///
/// Once anchored, a timestamp counts only if it lies at most
/// [`TimestampGuard::MAX_STEP_TICKS`] ahead of the previous accepted one
/// (wrapping arithmetic, so real wraps pass); others are rejected and
/// counted. Three rejected timestamps that continue one another
/// re-anchor the clock (the controller restarted its counter), and the
/// extended time then moves on by one nominal sample period.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TimestampGuard {
    last: Option<u32>,
    extended_ticks: u64,
    candidate: Option<(u32, u32)>,
    rejected: u64,
}

impl TimestampGuard {
    /// Largest accepted step between consecutive timestamps (1 s: far above the
    /// 5 ms sample period, so a Bluetooth stall of up to a second still passes).
    pub const MAX_STEP_TICKS: u32 = 10_000_000;
    /// The nominal sample period, in ticks (200 samples per second; observed: the
    /// recorded streams step by 49 900 to 50 400 ticks, one controller near the low
    /// end, the other near the high end).
    pub const NOMINAL_STEP_TICKS: u64 = 50_000;
    /// Consecutive mutually consistent rejected timestamps that re-anchor.
    pub const RESYNC_AFTER: u32 = 3;

    /// Takes a timestamp; returns the extended time in nanoseconds, or
    /// `None` when the timestamp is rejected.
    pub fn accept(&mut self, ticks: u32) -> Option<u64> {
        let plausible = |from: u32| {
            let step = ticks.wrapping_sub(from);
            step > 0 && step <= Self::MAX_STEP_TICKS
        };
        match self.last {
            None => {
                let run = match self.candidate {
                    Some((previous, n)) if plausible(previous) => n + 1,
                    _ => 1,
                };
                if run < Self::RESYNC_AFTER {
                    self.candidate = Some((ticks, run));
                    return None;
                }
                self.last = Some(ticks);
                self.extended_ticks = u64::from(ticks);
                self.candidate = None;
            }
            Some(last) if plausible(last) => {
                self.extended_ticks += u64::from(ticks.wrapping_sub(last));
                self.last = Some(ticks);
                self.candidate = None;
            }
            Some(_) => {
                self.rejected += 1;
                let run = match self.candidate {
                    Some((previous, n)) if plausible(previous) => n + 1,
                    _ => 1,
                };
                if run < Self::RESYNC_AFTER {
                    self.candidate = Some((ticks, run));
                    return None;
                }
                self.extended_ticks += Self::NOMINAL_STEP_TICKS;
                self.last = Some(ticks);
                self.candidate = None;
            }
        }
        Some(self.extended_ticks * NS_PER_TICK)
    }

    /// Timestamps rejected so far.
    pub fn rejected(&self) -> u64 {
        self.rejected
    }

    /// Forgets everything (the next timestamp anchors the clock again).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use codebrix_hmd_core::ControllerButton;

    /// The Samsung HMD Odyssey controllers' button map, from its profile.
    pub(crate) fn odyssey_buttons() -> Vec<ButtonBit> {
        codebrix_hmd_profile::testing::odyssey().controllers.unwrap().buttons
    }

    /// The bits of `button` in the Odyssey's map.
    pub(crate) fn mask(button: ControllerButton) -> u8 {
        odyssey_buttons().iter().find(|b| b.button == button).unwrap().mask
    }

    /// The Odyssey controllers' battery scale.
    const FULL: Option<u8> = Some(255);

    #[test]
    fn the_led_sync_status_is_read_from_the_tail() {
        let hex = |s: &str| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
        // From a recorded session: the left controller synced, timesync counter 2, adopted time.
        let s = LedSyncStatus::from_tail(&hex("f3ff06fca5fda3115033dc0d")).unwrap();
        assert_eq!((s.state, s.ts_counter, s.adopted, s.command_echo, s.time_ticks), (3, 2, true, 0x11, 0x0ddc_3350));
        assert!(s.synced() && !s.stopped());
        // The right controller after it stopped following: state 1, no counter.
        let s = LedSyncStatus::from_tail(&hex("8eff9efd62fd41805049a638")).unwrap();
        assert_eq!((s.state, s.ts_counter, s.adopted, s.command_echo, s.time_ticks), (1, 0, false, 0x80, 0x38a6_4950));
        assert!(s.stopped());
        // Before any timesync.
        let s = LedSyncStatus::from_tail(&hex("f3ff06fca5fd030200000000")).unwrap();
        assert_eq!(s.state, 3);
        assert!(!s.synced() && !s.stopped());
        assert!(LedSyncStatus::from_tail(&[0; 8]).is_none());
    }

    /// Encodes a status report (report number first) the way Monado decodes it.
    pub(crate) struct Fields {
        pub buttons: u8,
        pub stick: [u16; 2],
        pub trigger: u8,
        pub trackpad: [u8; 2],
        pub battery: u8,
        pub accel: [i32; 3],
        pub temperature: i16,
        pub gyro: [i32; 3],
        pub ticks: u32,
    }

    pub(crate) fn encode(f: &Fields, payload_len: usize) -> Vec<u8> {
        let mut r = vec![STATUS_REPORT, f.buttons];
        r.push(f.stick[0] as u8);
        r.push(((f.stick[0] >> 8) as u8 & 0x0f) | ((f.stick[1] as u8 & 0x0f) << 4));
        r.push((f.stick[1] >> 4) as u8);
        r.push(f.trigger);
        r.extend_from_slice(&f.trackpad);
        r.push(f.battery);
        for v in f.accel {
            r.extend_from_slice(&v.to_le_bytes()[..3]);
        }
        r.extend_from_slice(&f.temperature.to_le_bytes());
        for v in f.gyro {
            r.extend_from_slice(&v.to_le_bytes()[..3]);
        }
        r.extend_from_slice(&f.ticks.to_le_bytes());
        assert_eq!(r.len(), 1 + DECODED_PAYLOAD_SIZE);
        r.resize(1 + payload_len, 0xa5);
        r
    }

    pub(crate) fn fields() -> Fields {
        Fields {
            buttons: mask(ControllerButton::Menu) | mask(ControllerButton::TrackpadTouch),
            stick: [0x0fff, 0x0000],
            trigger: 0xff,
            trackpad: [100, 0],
            battery: 87,
            accel: [0, 480_200, -1_000],
            temperature: -42,
            gyro: [100_000, -200_000, 0x7f_ffff],
            ticks: 0x1234_5678,
        }
    }

    #[test]
    fn status_report_is_decoded() {
        let report = OgInputReport::decode(&encode(&fields(), STATUS_PAYLOAD_SIZE)).unwrap();
        assert!(report.has_expected_length());
        assert_eq!(report.thumbstick, [0x0fff, 0x0000]);
        assert_eq!(report.accel, [0, 480_200, -1_000]);
        assert_eq!(report.gyro, [100_000, -200_000, 0x7f_ffff]);
        assert_eq!(report.temperature, -42);
        assert_eq!(report.timestamp_ticks, 0x1234_5678);
        assert_eq!(report.tail, vec![0xa5; 12]);
        assert_eq!(report.unknown_button_bits(&odyssey_buttons()), 0);

        let input = report.input(&odyssey_buttons());
        assert_eq!(
            input.buttons.iter().collect::<Vec<_>>(),
            vec![ControllerButton::Menu, ControllerButton::TrackpadTouch]
        );
        assert_eq!(input.trigger, 1.0);
        // Full deflection is clamped to the range.
        assert_eq!(input.thumbstick, Vec2::new(1.0, -1.0));
        assert_eq!(input.trackpad, Some(Vec2::new(1.0, -1.0)));
        assert_eq!(report.battery_level(FULL), BatteryLevel { raw: 87, percent: Some(34) });
        assert_eq!(report.battery_level(None), BatteryLevel { raw: 87, percent: None });

        // 480200 counts are 9.8 m/s^2.
        let a = report.accel_raw();
        assert!((a.y - 9.8).abs() < 1e-4, "{a}");
        let g = report.gyro_raw();
        assert!((g - Vec3::new(1.0, -2.0, 83.88607)).length() < 1e-3, "{g}");
    }

    #[test]
    fn untouched_trackpad_and_centred_stick() {
        let mut f = fields();
        f.trackpad = [0xff, 0xff];
        f.stick = [2047, 2047];
        f.buttons = mask(ControllerButton::Pairing) | 0x80;
        f.battery = 200;
        let report = OgInputReport::decode(&encode(&f, STATUS_PAYLOAD_SIZE)).unwrap();
        let input = report.input(&odyssey_buttons());
        assert_eq!(input.trackpad, None);
        assert_eq!(input.thumbstick, Vec2::ZERO);
        assert!(input.buttons.contains(ControllerButton::Pairing));
        assert_eq!(report.unknown_button_bits(&odyssey_buttons()), 0x80);
        assert_eq!(report.battery_level(FULL).percent, Some(78));
        f.battery = 212;
        let report = OgInputReport::decode(&encode(&f, STATUS_PAYLOAD_SIZE)).unwrap();
        assert_eq!(report.battery_level(FULL).percent, Some(83));
        f.battery = 255;
        let report = OgInputReport::decode(&encode(&f, STATUS_PAYLOAD_SIZE)).unwrap();
        assert_eq!(report.battery_level(FULL).percent, Some(100));
    }

    #[test]
    fn implausible_timestamps_are_rejected() {
        let mut guard = TimestampGuard::default();
        // The first report after the start: the clock from before the reset, then the
        // new one; the clock is anchored by three consistent timestamps.
        assert_eq!(guard.accept(1_721_966_092), None);
        assert_eq!(guard.accept(3_057_700_000), None);
        assert_eq!(guard.accept(3_057_750_000), None);
        assert_eq!(guard.accept(3_057_800_000), Some(3_057_800_000 * 100));
        // The stray timestamp seen after the firmware exchange: rejected.
        assert_eq!(guard.accept(2_222_994_704), None);
        assert_eq!(guard.accept(3_057_850_000), Some(3_057_850_000 * 100));
        // A real wrap passes.
        let mut guard = TimestampGuard::default();
        for t in [u32::MAX - 120_000, u32::MAX - 70_000, u32::MAX - 20_000] {
            guard.accept(t);
        }
        assert_eq!(guard.accept(29_999), Some((u64::from(u32::MAX) + 30_000) * 100));
        // A counter that restarted is taken after three consistent values.
        let base = guard.accept(79_999).unwrap();
        assert_eq!(guard.accept(1_000_000_000), None);
        assert_eq!(guard.accept(1_000_050_000), None);
        assert_eq!(guard.accept(1_000_100_000), Some(base + 5_000_000));
        assert_eq!(guard.accept(1_000_150_000), Some(base + 10_000_000));
        assert_eq!(guard.rejected(), 3);
    }

    #[test]
    fn other_lengths_are_decoded_but_flagged() {
        let long = OgInputReport::decode(&encode(&fields(), 48)).unwrap();
        assert!(!long.has_expected_length());
        assert_eq!(long.tail.len(), 16);
        let short = OgInputReport::decode(&encode(&fields(), DECODED_PAYLOAD_SIZE)).unwrap();
        assert!(short.tail.is_empty());
        let mut too_short = encode(&fields(), DECODED_PAYLOAD_SIZE);
        too_short.pop();
        assert!(OgInputReport::decode(&too_short).is_err());
        let mut other = encode(&fields(), STATUS_PAYLOAD_SIZE);
        other[0] = 0x02;
        assert!(OgInputReport::decode(&other).is_err());
        assert!(OgInputReport::decode(&[]).is_err());
    }

    #[test]
    fn signed_24_bit_values() {
        assert_eq!(i24(&[0xff, 0xff, 0xff]), -1);
        assert_eq!(i24(&[0x00, 0x00, 0x80]), -8_388_608);
        assert_eq!(i24(&[0x01, 0x02, 0x03]), 0x03_0201);
    }

    #[test]
    fn ticks_are_extended_across_wraps() {
        let mut ticks = TickExtender::default();
        assert_eq!(ticks.extend(0xffff_fff0), 0xffff_fff0);
        assert_eq!(ticks.extend(0x10), 0x1_0000_0010);
        assert_eq!(ticks.extend(0x20), 0x1_0000_0020);
    }

    #[test]
    fn commands_have_the_documented_bytes() {
        let c = firmware_command(firmware::CMD_READ_BLOCK, firmware::BLOCK_CONFIG, firmware::ADDRESS_START);
        assert_eq!(&c[..7], &[0x06, 0x02, 0x02, 0xff, 0xff, 0xff, 0xff]);
        assert!(c[7..].iter().all(|&b| b == 0));
        let c = firmware_command(firmware::CMD_QUIESCE, 0xc1, 2);
        assert_eq!(&c[..7], &[0x06, 0x04, 0xc1, 0x02, 0x00, 0x00, 0x00]);
        assert_eq!(&STATUS_ENABLE_COMMAND[..6], &[0x06, 0x03, 0x01, 0x00, 0x02, 0x00]);
        assert_eq!(&IMU_ON_COMMAND[..6], &[0x06, 0x03, 0x02, 0xe1, 0x02, 0x00]);
    }

    #[test]
    fn firmware_replies_are_decoded() {
        let mut reply = vec![0u8; FIRMWARE_RESPONSE_SIZE];
        reply[0] = 0x02;
        reply[2] = 0x02;
        reply[4] = 0x03;
        reply[5..9].copy_from_slice(&1000u32.to_le_bytes());
        reply[9] = 68;
        reply[10] = 0xab;
        let r = FirmwareResponse::decode(&reply).unwrap();
        assert_eq!((r.code, r.command_echo, r.block_echo, r.remaining), (0x02, 0x02, 0x03, 1000));
        assert_eq!(r.data.len(), 68);
        assert_eq!(r.data[0], 0xab);
        assert!(r.is_standard_size());
        // A short reply carries only what it holds.
        let r = FirmwareResponse::decode(&reply[..20]).unwrap();
        assert_eq!(r.data.len(), 10);
        assert!(!r.is_standard_size());
        assert!(FirmwareResponse::decode(&reply[..9]).is_err());
    }
}
