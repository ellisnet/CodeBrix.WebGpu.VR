//! A scripted Bluetooth controller for tests (this crate's own, and other crates' with the
//! `testing` feature): a [`ReportIo`] link that streams status reports in real time,
//! answers the plain firmware commands the driver sends at start and at release, follows
//! the timesyncs in its status bytes 38-43 as the real controllers do (as far as the
//! development recordings show, see [`super::release`]), and records every report written
//! to it with the moment it arrived. Block reads (the factory calibration) are not
//! answered: use [`found_controller`], whose model carries an inline calibration.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use codebrix_hmd_core::{ControllerCalibration, Hand};
use codebrix_hmd_profile::{ControllerCalibrationSource, ControllerReportLayout};

use super::led::{KEEPALIVE_REPORT, LED_CONTROL_REPORT};
use super::models::{ControllerDecoding, WmrControllerModel};
use super::protocol::{COMMAND_REPORT, COMMAND_SIZE, FIRMWARE_RESPONSE_SIZE, STATUS_PAYLOAD_SIZE, STATUS_REPORT, firmware as fw};
use super::{BUS_BLUETOOTH, FoundController, HidDeviceInfo, LEFT_PRODUCT_NAME, RIGHT_PRODUCT_NAME, ReportIo};

/// What the scripted controller does and what it was sent (shared with the test).
#[derive(Debug)]
pub struct FakeControllerState {
    /// Every report written to it, with the moment it arrived.
    pub writes: Vec<(Instant, Vec<u8>)>,
    /// How long it takes to answer a firmware command (`None`: it never answers).
    pub reply_delay: Option<Duration>,
    /// Whether it streams status reports (it does from the start, as the real ones do;
    /// the quiesce command stops them, the status-enable command starts them again).
    pub streaming: bool,
    /// Writes fail with this OS error number (for example 19, `ENODEV`: switched off).
    pub write_error: Option<i32>,
    /// The timesync counter its status reports carry (0: it follows no timesync).
    pub ts_counter: u8,
    /// Whether its status reports carry an adopted time (bit 7 of byte 38).
    pub adopted: bool,
    /// The command counter its status reports echo.
    pub echo: u8,
    pending: VecDeque<(Instant, Vec<u8>)>,
    next_status: Option<Instant>,
    ticks: u32,
}

impl FakeControllerState {
    /// The reports written, without their arrival times.
    pub fn written(&self) -> Vec<Vec<u8>> {
        self.writes.iter().map(|(_, w)| w.clone()).collect()
    }

    fn status_report(&mut self) -> Vec<u8> {
        let mut r = vec![0u8; 1 + STATUS_PAYLOAD_SIZE];
        r[0] = STATUS_REPORT;
        let p = &mut r[1..];
        p[1..4].copy_from_slice(&[0xff, 0xf7, 0x7f]); // thumbstick near its centre
        p[5] = 0xff; // trackpad not touched
        p[6] = 0xff;
        p[7] = 200; // battery
        p[8..11].copy_from_slice(&(-480_200i32).to_le_bytes()[..3]); // accelerometer -Y: "up"
        p[28..32].copy_from_slice(&self.ticks.to_le_bytes());
        self.ticks = self.ticks.wrapping_add(50_000); // 5 ms in 100 ns ticks
        p[38] = 3 | ((self.ts_counter & 3) << 4) | if self.adopted { 0x80 } else { 0 };
        p[39] = self.echo;
        r
    }
}

/// The scripted controller's link (clone the state handle first: the link itself moves
/// into the driver).
#[derive(Debug, Clone)]
pub struct FakeControllerLink {
    state: Arc<Mutex<FakeControllerState>>,
}

impl Default for FakeControllerLink {
    fn default() -> Self {
        Self::new(Some(Duration::from_millis(5)))
    }
}

impl FakeControllerLink {
    /// A controller that answers firmware commands after `reply_delay` (`None`: never).
    pub fn new(reply_delay: Option<Duration>) -> Self {
        Self {
            state: Arc::new(Mutex::new(FakeControllerState {
                writes: Vec::new(),
                reply_delay,
                streaming: true,
                write_error: None,
                ts_counter: 0,
                adopted: false,
                echo: 0,
                pending: VecDeque::new(),
                next_status: None,
                ticks: 1_000_000,
            })),
        }
    }

    /// The shared state (what was written; change the behaviour at any time).
    pub fn state(&self) -> MutexGuard<'_, FakeControllerState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl ReportIo for FakeControllerLink {
    fn write_report(&mut self, report: &[u8]) -> io::Result<usize> {
        let mut s = self.state();
        if let Some(errno) = s.write_error {
            return Err(io::Error::from_raw_os_error(errno));
        }
        let now = Instant::now();
        s.writes.push((now, report.to_vec()));
        match report.first().copied() {
            Some(COMMAND_REPORT) if report.len() == COMMAND_SIZE => {
                let command = report[1];
                match command {
                    fw::CMD_REINIT | fw::CMD_QUIESCE | super::led::CLOCK_RESET => {
                        if let Some(delay) = s.reply_delay {
                            let mut reply = vec![0u8; FIRMWARE_RESPONSE_SIZE];
                            reply[0] = fw::RESPONSE_COMMAND;
                            reply[2] = command;
                            reply[4] = report[2];
                            s.pending.push_back((now + delay, reply));
                        }
                        if command == fw::CMD_QUIESCE {
                            s.streaming = false;
                        }
                    }
                    // Status reports on (06 03 01 00 02).
                    0x03 if report[2] == 0x01 => s.streaming = true,
                    _ => {}
                }
            }
            Some(LED_CONTROL_REPORT) if report.len() >= 12 => {
                s.ts_counter = report[2] & 3;
                s.adopted = true;
                s.echo = report[1];
            }
            Some(KEEPALIVE_REPORT) if report.len() >= 2 => s.echo = report[1],
            _ => {}
        }
        Ok(report.len())
    }

    fn read_report(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let deadline = Instant::now() + timeout;
        loop {
            let wait = {
                let mut s = self.state();
                let now = Instant::now();
                if s.pending.front().is_some_and(|(due, _)| *due <= now) {
                    let (_, reply) = s.pending.pop_front().expect("checked");
                    // The clock reset: the controller follows no timesync from now on (as the
                    // recordings show after it).
                    if reply[2] == super::led::CLOCK_RESET {
                        s.ts_counter = 0;
                    }
                    buffer[..reply.len()].copy_from_slice(&reply);
                    return Ok(reply.len());
                }
                let next_status = *s.next_status.get_or_insert(now);
                if s.streaming && next_status <= now {
                    s.next_status = Some(next_status + Duration::from_millis(5));
                    let r = s.status_report();
                    buffer[..r.len()].copy_from_slice(&r);
                    return Ok(r.len());
                }
                if !s.streaming {
                    s.next_status = None;
                }
                let mut due = deadline;
                if s.streaming {
                    due = due.min(next_status);
                }
                if let Some((t, _)) = s.pending.front() {
                    due = due.min(*t);
                }
                due.saturating_duration_since(now)
            };
            if Instant::now() >= deadline {
                return Ok(0);
            }
            std::thread::sleep(wait.max(Duration::from_micros(200)).min(Duration::from_millis(5)));
        }
    }
}

/// A controller "found" for `hand`, of the Samsung HMD Odyssey's identifiers, whose model
/// carries an inline (default) calibration, so that nothing is read from the scripted link.
pub fn found_controller(hand: Hand) -> FoundController {
    let name = if hand == Hand::Left { LEFT_PRODUCT_NAME } else { RIGHT_PRODUCT_NAME };
    FoundController {
        device: HidDeviceInfo {
            node: format!("/dev/fake-hidraw-{}", if hand == Hand::Left { "left" } else { "right" }).into(),
            bus: BUS_BLUETOOTH,
            vendor_id: 0x045e,
            product_id: 0x065d,
            name: name.to_string(),
        },
        model: WmrControllerModel {
            display_name: "Scripted controller".into(),
            vendor_id: 0x045e,
            product_id: 0x065d,
            layout: ControllerReportLayout::WmrOg,
            decoding: ControllerDecoding { buttons: Vec::new(), battery_raw_full: Some(255) },
            calibration: ControllerCalibrationSource::Inline {
                left: Box::new(ControllerCalibration::default()),
                right: Box::new(ControllerCalibration::default()),
            },
            led_sync: None,
        },
        hand: Some(hand),
    }
}
