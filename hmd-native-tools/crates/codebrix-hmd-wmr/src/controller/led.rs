// Adapted from the Monado branch dev-constellation-controller-tracking of
// Jan Schmidt (https://gitlab.freedesktop.org/thaytan/monado), commit
// b1c850a015d2d3776414b31168e8f135990c0d8f, file
// src/xrt/drivers/wmr/wmr_controller_base.c (fill_timesync_packet,
// wmr_controller_base_send_timesync, wmr_controller_base_notify_frame,
// wmr_controller_base_send_keepalive, the device-time reset in
// wmr_controller_base_init, and the LED brightness feedback):
// Copyright 2020-2021, N Madsen; Copyright 2020-2023, Collabora, Ltd.;
// Copyright 2020-2023, Jan Schmidt.
// Licensed under the Boost Software License 1.0 (BSL-1.0); see
// THIRD-PARTY-NOTICES.txt in the workspace root.

//! Synchronising the controllers' LED pulses with the headset's short
//! controller exposures: the LED-control ("timesync") and keepalive reports, and
//! the driver-side policy of when to send them ([`LedSyncDriver`]).
//!
//! The controllers' 32 tracking LEDs are meant to be lit only during the headset's
//! short "controller" exposures, which the cameras interleave with the long room
//! exposures (at 90 frames per second: one room frame, then two controller frames,
//! 11.1 ms apart; see [`crate::camera`]). Patent US10496157B2 describes
//! this design; the protocol below is the reference's (Jan Schmidt's Monado branch,
//! see the header). The host tells each controller, in the controller's own clock,
//! when a camera frame will be: an LED-control "timesync" report
//! ([`timesync_packet`], report 0x03), plus a keepalive ([`keepalive_packet`],
//! report 0x05) about every 125 ms, after the controller's clock has been reset at
//! start ([`CLOCK_RESET_COMMAND`]). The packet also carries an LED intensity
//! (1 to 399), a "train type" ([`LedSyncSettings::flags`]) and an 11-bit field of
//! unknown meaning.
//!
//! The reference names, on each second controller frame of a cycle, the moment 18 ms
//! after that frame: its comment calls it the next FIRST controller frame minus a third
//! of a frame period (2/90 s + 1/270 s = 5/270 s), its variable the next room ("SLAM")
//! frame time. Here the named frame is the [`FrameAnchor`] the application supplies: `codebrix_hmd_tracking::led_sync` uses the
//! middle of the exposure of the first controller frame of each cycle, so that
//! [`LedSyncSettings::offset_us`] is the pulse's offset from that moment. Each
//! controller's best offset is found from its LEDs by the phase loop there; this
//! module only sends what it is given.
//!
//! The controller clock the times are written in is estimated from the motion
//! samples' device times (the driver's extended 100 ns timestamps, see
//! `TimestampGuard` in [`super::protocol`]) against their host receive times, with
//! [`codebrix_hmd_core::ClockEstimator`], then smoothed ([`CLOCK_SLEW_NS_PER_S`]).
//!
//! # What the hardware showed
//!
//! Observed on the 2017 Odyssey controllers (product 065d), held still 40 to 60 cm in
//! front of the headset, cameras at 90 frames per second, controller frames at 400 us
//! and gain 24, in development recordings that are not part of this repository:
//!
//! * the timesync takes effect. With train type 1 each controller then gives **one
//!   pulse per camera frame period** (11.1 ms), so both controller frames of a cycle
//!   are lit alike (and the room frame too, see below). In the first synchronised
//!   session an offset sweep showed a bright plateau about every 5.5 ms: the two
//!   controllers, half a period apart;
//! * in that session the two controllers needed **different offsets**: the left lit the
//!   controller frames at -3.5 ms, the right at about +2.1 ms (equivalently -9.0 ms).
//!   Those numbers are skewed: the times in its timesyncs were anchored on the first
//!   status report after the start commands, which carries a stale timestamp (the same
//!   value in every session, see `TimestampGuard`), so they ran 172.04 s (left) or
//!   165.35 s (right) ahead of the controller's clock, and the lit offset moved from one
//!   start to the next. A first offline reduction with that shift taken out put the lit
//!   offsets of three sessions near -4.4 ms (left) and +4.4 ms (right). That reduction
//!   was WRONG: in the sessions recorded with the corrected clock (the guard as it is
//!   now) **both controllers' plateaus lay near -3.5 ms** (centres -3.53 and -3.59 ms in
//!   one session), +4.4 ms was dark, and the plateau moved by up to about 0.8 ms from
//!   one session to the next (see `codebrix_hmd_tracking`'s
//!   `ControllerPositionConfig::led_offsets_us`);
//! * at 400 us exposure the lit plateau was 1.5 ms wide in the first session (-4.23 to
//!   -2.73 ms for the left) and 1.75 ms in a later one, which suggests (INFERRED) a pulse
//!   of about 1.9 to 2.2 ms (the plateau of a pulse longer than the exposure is pulse
//!   minus exposure wide): an offset within 0.75 ms of the centre lights every frame
//!   fully;
//! * the pulse has a **dim tail**: for about 4.5 ms after the plateau the LEDs stay
//!   faintly lit, at 7 to 10 % of the plateau's energy per LED (at intensity 120: 2830
//!   per LED on the plateau, 194 to 273 from 0.5 to 1.5 ms after its later edge, still
//!   with 11 to 13 LEDs matched in every frame; at intensity 300 to 399 seen up to
//!   4.5 ms after it). Before the plateau the LEDs are dark within 0.5 ms. Whether the
//!   tail is a slow decay of the LED or a weak second drive is unknown. It matters
//!   because a pose is found in the tail too: the phase loop must look for the
//!   brightest offsets, not for any that show the LEDs (the profile's
//!   `controllers.ledPulse` records this pulse shape for simulations);
//! * the intensity acts as a drive level: with everything else fixed, the LEDs' blob
//!   energy rose smoothly from intensity 1 (peaks around 67, still clearly seen at
//!   half a metre, 400 us, gain 24) to about 300 (most blobs saturated). Its effect
//!   on the pulse length was not measured;
//! * without timesyncs (before the first one) the LEDs pulse on their own and are
//!   hardly seen in 100 to 400 us exposures;
//! * the room frames (6.3 ms, gain 255) see the LEDs with train type 1 in every case:
//!   unsynced as saturated dots, synced brighter and larger (a pulse each frame period
//!   also falls in the room frame's exposure);
//! * the train types differ in which frames are lit (see [`LedSyncSettings::flags`]);
//! * the controller reports its view of the sync in every status report
//!   ([`LedSyncStatus`]); those bytes echo what the host sent and say nothing about
//!   where the pulse really is.
//!
//! What is specific to this controller model: the offsets, the pulse shape, the
//! intensity's effect and the train types' behaviour above were seen only on these
//! controllers; the report layouts are the reference's for the family. The timing
//! arithmetic assumes the 90 frames per second cycle of one room frame and two
//! controller frames (other cycles are refused by the application's sync).
//!
//! When this library stops using a controller, the ring is handed back to the controller
//! by the release procedure of [`super::release`] (by default a last timesync at the
//! lowest intensity, then the start-up commands without the clock reset, which put both
//! development controllers' rings back into their own idle state): without it the
//! controller keeps the last timesync's bright pulses after the program has ended.
//!
//! Status: the sync works on the 2017 Odyssey controllers as described (it ran in every
//! later development session, games included). The send policy of [`LedSyncDriver`] (one
//! packet per read of reports, smoothed clock, restart after the controller stops
//! following) was written after the first synchronised session, in which the right
//! controller stopped following the timesyncs after 81 s and dropped its Bluetooth link
//! 18.7 s later while packets went out in bursts; why it stopped is not known. With this
//! policy a controller reported stopping only once more, in a game session, shortly
//! before it was switched off (see [`LedSyncDriver`]).

use std::sync::{Arc, Mutex};

use codebrix_hmd_core::{ClockEstimator, ControllerEvent};

use super::protocol::{COMMAND_SIZE, LedSyncStatus};

/// LED-control (timesync) report number.
pub const LED_CONTROL_REPORT: u8 = 0x03;
/// Keepalive report number.
pub const KEEPALIVE_REPORT: u8 = 0x05;
/// Firmware command that resets the controller's clock ("reset device time
/// before controller outputs").
pub const CLOCK_RESET: u8 = 0x21;
/// The clock-reset command (answered with a 0x06 reply).
pub const CLOCK_RESET_COMMAND: [u8; COMMAND_SIZE] = {
    let mut c = [0u8; COMMAND_SIZE];
    c[0] = super::protocol::COMMAND_REPORT;
    c[1] = CLOCK_RESET;
    c
};
/// How often a keepalive is sent while LED sync is on, nanoseconds.
pub const KEEPALIVE_PERIOD_NS: u64 = 125_000_000;
/// The LED intensity range the controllers accept.
pub const INTENSITY_RANGE: std::ops::RangeInclusive<u16> = 1..=399;

/// The 12-byte LED-control report, bit-packed little-endian as the reference's
/// `fill_timesync_packet` writes it:
///
/// ```text
/// byte 0      0x03 (report number)
/// byte 1      cmd_ctr: command counter, shared with the keepalives
/// byte 2      bits 0-1 ts_ctr (cycles 1, 2, 3; never 0), bits 2-7 intensity bits 0-5
/// byte 3      bits 0-2 intensity bits 6-8, bits 3-7 time bits 0-4
/// bytes 4-9   time bits 5-52
/// byte 10     bits 0-1 time bits 53-54, bits 2-7 u2 bits 0-5
/// byte 11     bits 0-4 u2 bits 6-10, bits 5-6 flags, bit 7 always zero
/// ```
///
/// The flags: the reference's bit diagram draws a 3-bit field in bits 5 to 7 of byte
/// 11, and its comment says "Allowed values seem to be 1,2,3,4"; but its code, like
/// this one, writes `(flags & 0x3) << 5`, only bits 5 and 6, so bit 7 is always zero
/// and a value of 4 would be sent as 0. Nothing here needs 4 (train types 1 to 3 are
/// documented at [`LedSyncSettings::flags`]); whether 4 means anything is unknown.
///
/// The time is 55 bits of microseconds in the controller's clock: when the named
/// frame is (see the module documentation). `intensity` is clamped to 1..399 (the
/// reference's comment: "clamped at 1..399 in setLEDPulseLengthMaybe()", a function
/// of the Windows driver). `u2` (meaning unknown; the reference sends 500) is clamped
/// to 0..1023 although its field has 11 bits (0..2047), exactly as the reference
/// clamps it: its comment reports Windows sending 800 first and then values from 0 to
/// 1023 only, so values above 1023 were never seen in use. `flags` is the train type
/// ([`LedSyncSettings::flags`]). All of this is the reference's; the byte layout was
/// confirmed only indirectly, by the controllers following the timesyncs (in every
/// synchronised session on the development controllers).
pub fn timesync_packet(cmd_ctr: u8, ts_ctr: u8, intensity: u16, ts_us: u64, u2: u16, flags: u8) -> [u8; 12] {
    let intensity = intensity.clamp(*INTENSITY_RANGE.start(), *INTENSITY_RANGE.end());
    pack_led_control(cmd_ctr, ts_ctr, intensity, ts_us, u2.min(1023), flags)
}

/// An LED-control report with intensity 0 and train type 0, values the reference never
/// sends (it clamps the intensity to 1..399 and always sends train type 1, see
/// [`timesync_packet`] and [`LedSyncSettings::flags`]); otherwise laid out as a timesync
/// (the time `ts_us` names a frame as usual). It exists only for the EXPERIMENTAL release
/// variant [`LedRelease::OffPacket`](super::release::LedRelease::OffPacket): whether a
/// controller takes it as "LEDs off" is not known (it has never been sent to one at the
/// time of writing); see [`super::release`].
pub fn led_off_packet(cmd_ctr: u8, ts_ctr: u8, ts_us: u64, u2: u16) -> [u8; 12] {
    pack_led_control(cmd_ctr, ts_ctr, 0, ts_us, u2.min(1023), 0)
}

/// Packs the LED-control report's fields as laid out at [`timesync_packet`], without
/// clamping (the 9-bit intensity and 11-bit `u2` are masked to their fields, the flags to
/// two bits).
fn pack_led_control(cmd_ctr: u8, ts_ctr: u8, intensity: u16, ts_us: u64, u2: u16, flags: u8) -> [u8; 12] {
    let ts_ctr = ts_ctr & 0x3;
    let intensity = intensity & 0x1ff;
    let u2 = u2 & 0x7ff;
    let mut buf = [0u8; 12];
    buf[0] = LED_CONTROL_REPORT;
    buf[1] = cmd_ctr;
    buf[2] = ts_ctr | (((intensity & 0x3f) as u8) << 2);
    buf[3] = (((intensity >> 6) & 0x7) as u8) | (((ts_us & 0x1f) as u8) << 3);
    buf[4] = (ts_us >> 5) as u8;
    buf[5] = (ts_us >> 13) as u8;
    buf[6] = (ts_us >> 21) as u8;
    buf[7] = (ts_us >> 29) as u8;
    buf[8] = (ts_us >> 37) as u8;
    buf[9] = (ts_us >> 45) as u8;
    buf[10] = (((ts_us >> 53) & 0x3) as u8) | ((u2 << 2) as u8);
    buf[11] = (((u2 >> 6) & 0x1f) as u8) | ((flags & 0x3) << 5);
    buf
}

/// The keepalive report: report 0x05 and the shared command counter (the
/// reference's `wmr_controller_base_send_keepalive`, sent every 125 ms). What the
/// controller does without keepalives was not tested on purpose, but the development
/// recordings show what happens when they and the timesyncs simply stop (a program
/// ending): the controller goes on reporting the last timesync it adopted for minutes,
/// and its ring stays lit as the sync left it (see [`super::release`], which hands the
/// ring back when this library stops using a controller).
pub fn keepalive_packet(cmd_ctr: u8) -> [u8; 2] {
    [KEEPALIVE_REPORT, cmd_ctr]
}

/// The decoded fields of a timesync report (for checking recordings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimesyncFields {
    /// Command counter.
    pub cmd_ctr: u8,
    /// Timesync counter.
    pub ts_ctr: u8,
    /// LED intensity.
    pub intensity: u16,
    /// Time of the named frame plus the offset, controller clock, microseconds.
    pub ts_us: u64,
    /// The 11-bit field of unknown meaning.
    pub u2: u16,
    /// The LED train type ([`LedSyncSettings::flags`]).
    pub flags: u8,
}

/// Decodes a timesync report (`None` for anything else).
pub fn decode_timesync(buf: &[u8]) -> Option<TimesyncFields> {
    if buf.len() < 12 || buf[0] != LED_CONTROL_REPORT {
        return None;
    }
    let mut ts = u64::from(buf[3] >> 3);
    for (i, b) in buf[4..10].iter().enumerate() {
        ts |= u64::from(*b) << (5 + 8 * i);
    }
    ts |= u64::from(buf[10] & 0x3) << 53;
    Some(TimesyncFields {
        cmd_ctr: buf[1],
        ts_ctr: buf[2] & 0x3,
        intensity: u16::from(buf[2] >> 2) | (u16::from(buf[3] & 0x7) << 6),
        ts_us: ts,
        u2: u16::from(buf[10] >> 2) | (u16::from(buf[11] & 0x1f) << 6),
        flags: (buf[11] >> 5) & 0x3,
    })
}

/// What the LED sync does (shared between the application and the driver).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LedSyncSettings {
    /// Send timesyncs and keepalives at all (and reset the clock at start).
    pub enabled: bool,
    /// LED intensity, 1 to 399 (the reference calls it "intensity / pulse length" and
    /// starts at 200; on the Odyssey controllers it acts as a drive level, see the
    /// module documentation).
    pub intensity: u16,
    /// Added to the time of the named frame ([`FrameAnchor`]) in the packets,
    /// microseconds; may be negative (the reference offers 0 to 22 ms in 0.5 ms steps,
    /// starting at 0, from its own anchor: 18 ms after the second controller frame,
    /// see the module documentation).
    pub offset_us: i64,
    /// The 11-bit field of unknown meaning (the reference sends 500; its comment
    /// reports that Windows sends 800 first, then values from 0 to 1023, and guesses
    /// that the value "gets multiplied by 2 and has 1000 added before use").
    /// Not varied in any recording here: always the default 500.
    pub u2: u16,
    /// The flags ("LED train type" in the reference's comment, which says Windows always
    /// sends 1 and that 2 "might be 'off'"). Observed on the 2017 Odyssey controllers in
    /// one development recording (3 s of each, both controllers held still, intensity 120,
    /// controller frames at 400 us and gain 24, the cameras at 90 frames per second: one
    /// room frame, then two short controller frames per 33.3 ms cycle):
    ///
    /// * 1: a pulse every 11.1 ms frame period: both controller frames lit alike, and
    ///   the LEDs also show in the room frames;
    /// * 2: only the first controller frame of each cycle lit as with 1, the second nearly
    ///   dark (its few faint blobs, about 5 % of the first frame's energy, lie on the first
    ///   frame's LED blobs; nothing of the room shows at 400 us and gain 24: the recording
    ///   has 271 short frame sets without a single blob); so not "off";
    /// * 3: both controller frames lit, brighter and steadier than with 1 (a controller
    ///   whose offset was 1.4 ms off its plateau centre went from partly to fully lit, 12
    ///   to 17 LEDs matched; one already fully lit was unchanged). Whether that is a
    ///   longer pulse or a stronger drive is unknown (the fully lit controller's blobs
    ///   were saturated with either type).
    ///
    /// With 2 and 3 the room frames show far fewer blobs than with 1 (camera HT0: about
    /// 9 per frame against 21 to 25; HT1: about 19 against 28 to 30), so the LEDs are
    /// most likely not pulsed in the room frame; the few blobs left at LED positions
    /// were not identified (counted offline from the recording's blobs).
    ///
    /// Not yet seen with moving hands; 1 stays the default.
    pub flags: u8,
    /// Let [`LedControl::report_brightness`] steer the intensity.
    pub auto_intensity: bool,
}

impl Default for LedSyncSettings {
    fn default() -> Self {
        Self { enabled: false, intensity: 200, offset_us: 0, u2: 500, flags: 1, auto_intensity: true }
    }
}

/// The frames the timesyncs name: the host time (`CLOCK_MONOTONIC` nanoseconds) of
/// one of them and their period. `codebrix_hmd_tracking::led_sync` gives the exposure middle
/// of the first controller frame of a cycle and the cycle period (three camera
/// frames at 90 frames per second: about 33.3 ms); the reference named the moment 18 ms
/// after the second controller frame instead (see the module documentation). Since the controllers pulse once per camera frame period with
/// train type 1, any frame of the cycle would do; the choice fixes what
/// [`LedSyncSettings::offset_us`] counts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameAnchor {
    /// Host time of one named frame, nanoseconds.
    pub host_ns: u64,
    /// Time between named frames, nanoseconds.
    pub period_ns: u64,
}

/// A function giving the newest [`FrameAnchor`], if any.
pub type FrameAnchorSource = Arc<dyn Fn() -> Option<FrameAnchor> + Send + Sync>;

/// The LED sync of one controller, shared between the application (which changes
/// the settings at any time) and the controller's driver (which reads them for
/// every packet): its settings and where the named frames are.
pub struct LedControl {
    settings: Mutex<LedSyncSettings>,
    anchor: FrameAnchorSource,
}

impl std::fmt::Debug for LedControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LedControl").field("settings", &self.settings()).finish_non_exhaustive()
    }
}

impl LedControl {
    /// LED sync with `settings`, the named frames from `anchor`.
    pub fn new(settings: LedSyncSettings, anchor: FrameAnchorSource) -> Self {
        Self { settings: Mutex::new(settings), anchor }
    }

    /// The settings now.
    pub fn settings(&self) -> LedSyncSettings {
        *self.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes the settings.
    pub fn set(&self, settings: LedSyncSettings) {
        *self.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    }

    /// The newest frame anchor.
    pub fn anchor(&self) -> Option<FrameAnchor> {
        (self.anchor)()
    }

    /// The reference's brightness feedback: given the mean peak (0 to 255) of
    /// the blobs matched to this controller's LEDs in the newest frame set
    /// (`None`: no LED seen), lowers the intensity by 3 above 70, raises it by 10
    /// below 30 or when nothing was seen (within 1..399), when
    /// [`LedSyncSettings::auto_intensity`] is on. Returns the new intensity.
    ///
    /// The rule and its thresholds (70, 30, -3, +10, at most 399) are the reference's
    /// `wmr_controller_base_push_brightness_update`, in the file named in this file's
    /// header. What the brightness it is given means (how the branch's tracker averages
    /// it) was not read; the mean matched-blob peak here is this project's reading of it,
    /// as is treating "nothing seen" like a dim report. The reference subtracts at most
    /// the intensity itself (it can reach 0, sent as 1); here the floor is 1 directly.
    /// Only the scripted `hmd-tool led-session` uses this rule; the application's own
    /// brightness loop, with other limits and steps, is in
    /// `codebrix_hmd_tracking::led_sync`.
    pub fn report_brightness(&self, mean_peak: Option<f32>) -> u16 {
        let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        if s.auto_intensity {
            let peak = mean_peak.unwrap_or(0.0);
            if peak > 70.0 {
                s.intensity = s.intensity.saturating_sub(3).max(*INTENSITY_RANGE.start());
            } else if peak < 30.0 {
                s.intensity = (s.intensity + 10).min(*INTENSITY_RANGE.end());
            }
        }
        s.intensity
    }
}

/// Least time between sending a timesync and the frame it names, nanoseconds (the
/// reference names a frame about 18 ms after the frame that triggers the update and
/// sends it with the next status report; 10 ms is this project's choice). How much
/// lead the controller needs was not measured.
pub const MIN_LEAD_NS: u64 = 10_000_000;

/// The time, in microseconds of the controller's clock, to put into the next
/// timesync: the first anchor frame after `now_host_ns` + [`MIN_LEAD_NS`],
/// mapped with `host_to_device` (host to controller clock, nanoseconds), plus
/// `offset_us` (clamped at 0). `None` when the clocks are not known yet.
pub fn next_timesync_us(anchor: FrameAnchor, now_host_ns: u64, offset_us: i64, host_to_device: impl Fn(u64) -> Option<u64>) -> Option<u64> {
    let period = anchor.period_ns.max(1);
    let horizon = now_host_ns + MIN_LEAD_NS;
    let steps = horizon.saturating_sub(anchor.host_ns).div_ceil(period);
    let next = anchor.host_ns + steps * period;
    let device_ns = host_to_device(next)?;
    Some((device_ns as i64 / 1000 + offset_us).max(0) as u64)
}

/// What the LED sync of one controller has done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LedSyncCounters {
    /// The clock reset was answered at start.
    pub clock_reset: bool,
    /// The clock reset failed (no or a wrong reply); the sync still runs.
    pub clock_reset_failed: bool,
    /// Timesync reports sent.
    pub timesyncs: u64,
    /// Keepalive reports sent.
    pub keepalives: u64,
    /// Timesyncs or keepalives not sent because the link's queue was full (EAGAIN).
    pub writes_skipped: u64,
    /// Status reports at which no timesync could be computed (no frame anchor
    /// yet, or the controller clock not known yet).
    pub waiting: u64,
    /// The last time sent, controller clock, microseconds.
    pub last_ts_us: u64,
    /// The last intensity sent.
    pub last_intensity: u16,
    /// Packets held back because one had been sent less than
    /// [`MIN_PACKET_GAP_NS`] before (or in the same read of reports).
    pub held_back: u64,
    /// Times the smoothed controller clock was set afresh (start, or the estimate
    /// moved by more than [`CLOCK_JUMP_NS`]).
    pub clock_jumps: u64,
    /// Status reports in which the controller said it follows the timesyncs.
    pub status_synced: u64,
    /// Status reports in which it said it stopped following them
    /// ([`LedSyncStatus::stopped`]).
    pub status_stopped: u64,
    /// Restarts of the timesync sequence after the controller stopped following it.
    pub restarts: u64,
}

/// Least time between two packets sent to one controller, nanoseconds. Under an earlier
/// send policy (one packet per status report) packets went out in bursts of up to 27
/// within a millisecond (one per status report of a burst read at once, the estimate of
/// the clock having moved by a few microseconds in between), in the session in which a
/// controller stopped following; so at most one goes per [`LedSyncDriver::after_report`]
/// call and never two closer than this. 10 ms is chosen, not derived from a
/// measurement; it still lets one timesync per 33.3 ms cycle and the keepalives
/// through.
pub const MIN_PACKET_GAP_NS: u64 = 10_000_000;
/// A timesync for the frame already named is sent again only when its time moved
/// by more than this, microseconds (chosen; not derived from a measurement; it is
/// a tenth of the 1.5 ms lit plateau).
pub const RESEND_SHIFT_US: u64 = 150;
/// The controller clock used for the timesyncs follows the estimate at most this
/// fast, nanoseconds per second (0.2 ms/s) ...
///
/// Why: the real drift between two quartz clocks is far below 0.1 ms/s (observed: the
/// replayed controller clocks of two recorded sessions drifted by 1 to 14 us/s), but the
/// estimate steps whenever a 250 ms bucket of the lower envelope fills or leaves the
/// fit's window. Replaying the recorded reports of three sessions offline through the
/// present timestamp guard and estimator (with its outlier rejection), the estimate
/// stepped by up to about 0.6 ms (99th percentile of the changes between reports), at
/// most 1.9 ms. Without smoothing, each step would move the named times, and with them
/// the pulses, by that much; the lit plateau is only 1.5 ms wide. (With the stale first
/// timestamp in the fit, before the guard anchored on three consistent timestamps, the
/// steps were larger: 2 to 4 ms at times.) The value 0.2 ms/s itself is chosen, not
/// derived from a measurement; it lies well above any real drift.
pub const CLOCK_SLEW_NS_PER_S: f64 = 200_000.0;
/// ... unless it moved by more than this, nanoseconds: then it is set afresh (a
/// controller clock restart or a stray estimate, not drift; 3 ms is above the largest
/// step seen in the replays described at [`CLOCK_SLEW_NS_PER_S`]).
pub const CLOCK_JUMP_NS: f64 = 3_000_000.0;
/// For this long after the first motion sample the clock follows the estimate without
/// the slew limit, nanoseconds: the first estimates come from a second or two of
/// samples and are off by one to three milliseconds, which the slew limit took ten
/// seconds to work off (while the LED phase loop was finding the phase against it).
/// Those figures were observed during development; the run they come from is not
/// recorded. The 3 s is chosen, not derived from a measurement.
pub const CLOCK_SETTLE_NS: u64 = 3_000_000_000;
/// A controller that reports [`LedSyncStatus::stopped`] for this long while
/// timesyncs are sent gets its timesync sequence restarted, nanoseconds (chosen; not
/// derived from a measurement: long enough not to react to a single odd report) ...
pub const STOPPED_RESTART_AFTER_NS: u64 = 400_000_000;
/// ... at most once per this long, nanoseconds (chosen; not derived from a
/// measurement).
pub const RESTART_INTERVAL_NS: u64 = 3_000_000_000;

/// What the last LED-control report of a release carries ([`LedSyncDriver::release_timesync`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseTimesync {
    /// A normal timesync (the current train type) at this intensity (clamped to 1..399).
    Dim {
        /// The intensity (the release uses 1, the lowest the reference sends).
        intensity: u16,
    },
    /// Intensity 0 and train type 0 ([`led_off_packet`]; EXPERIMENTAL, never seen on a
    /// controller).
    Off,
}

/// A release's LED-control report, ready to send ([`LedSyncDriver::release_timesync`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleasePacket {
    /// The 12-byte report.
    pub bytes: [u8; 12],
    /// Its command counter (byte 1).
    pub cmd_ctr: u8,
    /// Host time (`CLOCK_MONOTONIC` ns) before which it must not be sent.
    pub not_before_ns: u64,
}

/// The driver's side of the LED sync of one controller: the command counters, the
/// controller clock against host time, what was sent. [`WmrController`](super::WmrController)
/// runs one; public so that simulations can run the same logic.
///
/// What is sent, and when (chosen after the first synchronised session, in which the
/// right controller stopped following the timesyncs and later dropped off Bluetooth
/// while about 75 packets per second went to each controller, many in bursts):
///
/// * a timesync when the frame it names changes (once per camera cycle, about 30 per
///   second, as the reference does), when the settings change, or when the time for
///   the same frame moved by more than [`RESEND_SHIFT_US`];
/// * a keepalive every [`KEEPALIVE_PERIOD_NS`];
/// * at most one packet per call and none within [`MIN_PACKET_GAP_NS`] of the last
///   (a held-back packet goes with the next status report);
/// * the times come from a smoothed controller clock ([`CLOCK_SLEW_NS_PER_S`],
///   [`CLOCK_JUMP_NS`]), so that the named times do not jump back and forth with the
///   clock estimate;
/// * when the controller says it stopped following ([`LedSyncStatus::stopped`]) for
///   [`STOPPED_RESTART_AFTER_NS`], the timesync sequence restarts at counter 1
///   (at most every [`RESTART_INTERVAL_NS`]). Whether that brings it back is not
///   known. With this policy a controller reported stopping only once in all the
///   development recordings (thirteen sessions, guided tests and games): in one game
///   session the right controller went to state 1 at 259.6 s and the restart ran 0.4 s
///   later, as designed (the only time it has run on the hardware). The controller
///   went on reporting state 1 until its reports stopped at 261.1 s: it was being
///   switched off by hand, so state 1 there was most likely part of switching off (an
///   inference), and the restart could not have helped. Whether a restart brings back
///   a controller that stops following while it stays on is still unknown.
#[derive(Debug, Clone, Default)]
pub struct LedSyncDriver {
    /// Command counter shared by timesyncs and keepalives.
    cmd_counter: u8,
    /// Timesync counter, cycles 1, 2, 3.
    ts_counter: u8,
    next_keepalive_ns: u64,
    /// The last timesync: (time, intensity, offset, u2, flags).
    sent: Option<(u64, u16, i64, u16, u8)>,
    last_packet_ns: Option<u64>,
    /// Controller clock (device ns after the clock reset) against host time.
    clock: Option<ClockEstimator>,
    /// Host time of the first motion sample fed to the clock.
    clock_since_ns: Option<u64>,
    /// The smoothed (device - host) nanoseconds, and when it was last updated.
    smoothed: Option<(f64, u64)>,
    stopped_since: Option<u64>,
    last_restart_ns: Option<u64>,
    counters: LedSyncCounters,
}

impl LedSyncDriver {
    /// What was done so far.
    pub fn counters(&self) -> LedSyncCounters {
        self.counters
    }

    /// The smoothed (controller - host) clock difference the newest timesync was
    /// written with, nanoseconds (`None` before the first motion sample). Offline tools
    /// replay the driver over a report file and use it to turn the recorded timesyncs'
    /// times back into the offsets they carried (`hmd-tool led-sync-trace`).
    pub fn clock_difference_ns(&self) -> Option<f64> {
        self.smoothed.map(|(value, _)| value)
    }

    /// A timesync or keepalive could not be written (the link's queue was full): skipped.
    pub fn note_write_skipped(&mut self) {
        self.counters.writes_skipped += 1;
    }

    /// Records the outcome of the clock reset at start.
    pub fn note_clock_reset(&mut self, answered: bool) {
        if answered {
            self.counters.clock_reset = true;
        } else {
            self.counters.clock_reset_failed = true;
        }
    }

    /// Whether a timesync has been sent since this sync state was started: the controller's
    /// LEDs have then been taken over by this program (until it is released, see
    /// [`super::release`]).
    pub fn has_taken_over(&self) -> bool {
        self.counters.timesyncs > 0
    }

    /// The last LED-control report of a release ([`super::release`]): a timesync for the
    /// next named frame, exactly as [`after_report`](Self::after_report) would write it
    /// (same clock, offset, `u2`, counters), but with `kind`'s intensity and train type.
    /// `None` when there is nothing to send it with: no timesync was ever sent (the LEDs
    /// were never taken over), or there is no frame anchor or controller clock (then no
    /// timesync could have been sent either). Returns the report, its command counter (the
    /// controller echoes it in its status reports, [`LedSyncStatus::command_echo`]) and the
    /// host time before which it must not go out ([`MIN_PACKET_GAP_NS`] after the last
    /// packet). Counts as a timesync sent.
    pub fn release_timesync(&mut self, led: &LedControl, host_ns: u64, kind: ReleaseTimesync) -> Option<ReleasePacket> {
        if !self.has_taken_over() {
            return None;
        }
        let not_before_ns = self.last_packet_ns.map_or(host_ns, |t| t + MIN_PACKET_GAP_NS).max(host_ns);
        let settings = led.settings();
        let (difference, _) = self.smoothed?;
        let ts_us = next_timesync_us(led.anchor()?, not_before_ns, settings.offset_us, |h| Some((h as f64 + difference).max(0.0) as u64))?;
        self.ts_counter = if (1..3).contains(&self.ts_counter) { self.ts_counter + 1 } else { 1 };
        let cmd_ctr = self.cmd_counter;
        let bytes = match kind {
            ReleaseTimesync::Dim { intensity } => timesync_packet(cmd_ctr, self.ts_counter, intensity, ts_us, settings.u2, settings.flags),
            ReleaseTimesync::Off => led_off_packet(cmd_ctr, self.ts_counter, ts_us, settings.u2),
        };
        self.cmd_counter = self.cmd_counter.wrapping_add(1);
        self.counters.timesyncs += 1;
        self.counters.last_ts_us = ts_us;
        self.counters.last_intensity = decode_timesync(&bytes).map_or(0, |f| f.intensity);
        self.last_packet_ns = Some(not_before_ns);
        Some(ReleasePacket { bytes, cmd_ctr, not_before_ns })
    }

    /// Updates the smoothed (controller - host) clock difference from the estimate at
    /// `host_ns` (now) and returns it, nanoseconds (see the type's documentation).
    fn smoothed_difference(&mut self, host_ns: u64) -> Option<f64> {
        let estimate = self.clock.as_ref()?.host_to_device(host_ns)? as f64 - host_ns as f64;
        let settling = self.clock_since_ns.is_none_or(|t| host_ns.saturating_sub(t) < CLOCK_SETTLE_NS);
        let value = match self.smoothed {
            Some(_) if settling => estimate,
            Some((value, at)) if (estimate - value).abs() <= CLOCK_JUMP_NS => {
                let dt = host_ns.saturating_sub(at) as f64 * 1e-9;
                let step = CLOCK_SLEW_NS_PER_S * dt.min(0.1);
                value + (estimate - value).clamp(-step, step)
            }
            _ => {
                self.counters.clock_jumps += 1;
                estimate
            }
        };
        self.smoothed = Some((value, host_ns));
        Some(value)
    }

    /// After a status report: feeds the controller clock with the motion samples'
    /// device times (the controller's clock: the driver's extended timestamps) and the
    /// receive time `host_ns`, takes note of the controller's own report on its LED
    /// sync (`status`, from the same report), then appends to `out` at most one packet:
    /// a timesync when one is due, else a keepalive when one is due (see the type's
    /// documentation). Call it once per read of reports, with the newest report's
    /// status and every motion sample read.
    pub fn after_report(&mut self, led: &LedControl, events: &[ControllerEvent], status: Option<LedSyncStatus>, host_ns: u64, out: &mut Vec<Vec<u8>>) {
        let settings = led.settings();
        if !settings.enabled {
            return;
        }
        // The lower envelope of (host - device) per 250 ms of device time over the
        // last 10 s (40 buckets): at 200 status reports per second each bucket holds
        // about 50 samples, enough for one of them to have come through Bluetooth
        // with close to the least delay.
        let clock = self.clock.get_or_insert_with(|| ClockEstimator::new(250_000_000, 40));
        for e in events {
            if let ControllerEvent::Imu(s) = e {
                clock.add(s.timestamp_ns, host_ns);
                self.clock_since_ns.get_or_insert(host_ns);
            }
        }
        if let Some(status) = status {
            if status.synced() {
                self.counters.status_synced += 1;
            }
            if status.stopped() && self.counters.timesyncs > 0 {
                self.counters.status_stopped += 1;
                let since = *self.stopped_since.get_or_insert(host_ns);
                let restart_allowed = self.last_restart_ns.is_none_or(|t| host_ns.saturating_sub(t) >= RESTART_INTERVAL_NS);
                if host_ns.saturating_sub(since) >= STOPPED_RESTART_AFTER_NS && restart_allowed {
                    // Start the sequence afresh, as at start: counter 1, the time sent again.
                    self.ts_counter = 0;
                    self.sent = None;
                    self.last_restart_ns = Some(host_ns);
                    self.stopped_since = None;
                    self.counters.restarts += 1;
                }
            } else {
                self.stopped_since = None;
            }
        }
        let difference = self.smoothed_difference(host_ns);
        let next = led.anchor().zip(difference).and_then(|(anchor, d)| {
            next_timesync_us(anchor, host_ns, settings.offset_us, |h| Some((h as f64 + d).max(0.0) as u64))
        });
        let gap_ok = self.last_packet_ns.is_none_or(|t| host_ns.saturating_sub(t) >= MIN_PACKET_GAP_NS);
        let mut sent_now = false;
        match next {
            Some(ts_us) => {
                let key = (ts_us, settings.intensity, settings.offset_us, settings.u2, settings.flags);
                let due = match self.sent {
                    None => true,
                    Some((last_ts, intensity, offset, u2, flags)) => {
                        (intensity, offset, u2, flags) != (key.1, key.2, key.3, key.4) || last_ts.abs_diff(ts_us) > RESEND_SHIFT_US
                    }
                };
                if due && gap_ok {
                    self.ts_counter = if (1..3).contains(&self.ts_counter) { self.ts_counter + 1 } else { 1 };
                    out.push(timesync_packet(self.cmd_counter, self.ts_counter, settings.intensity, ts_us, settings.u2, settings.flags).to_vec());
                    self.cmd_counter = self.cmd_counter.wrapping_add(1);
                    self.sent = Some(key);
                    self.counters.timesyncs += 1;
                    self.counters.last_ts_us = ts_us;
                    self.counters.last_intensity = settings.intensity;
                    sent_now = true;
                } else if due {
                    self.counters.held_back += 1;
                }
            }
            None => self.counters.waiting += 1,
        }
        if host_ns >= self.next_keepalive_ns {
            if sent_now || !gap_ok {
                self.counters.held_back += 1;
            } else {
                out.push(keepalive_packet(self.cmd_counter).to_vec());
                self.cmd_counter = self.cmd_counter.wrapping_add(1);
                self.counters.keepalives += 1;
                sent_now = true;
                let late = host_ns - self.next_keepalive_ns > KEEPALIVE_PERIOD_NS;
                self.next_keepalive_ns =
                    if self.next_keepalive_ns == 0 || late { host_ns + KEEPALIVE_PERIOD_NS } else { self.next_keepalive_ns + KEEPALIVE_PERIOD_NS };
            }
        }
        if sent_now {
            self.last_packet_ns = Some(host_ns);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::protocol::firmware_command;
    use super::*;
    use glam::Vec3;
    use codebrix_hmd_core::ImuSample;

    #[test]
    fn timesync_packets_have_the_reference_layout() {
        // Hand-computed from the reference's fill_timesync_packet for
        // cmd_ctr 0x2a, ts_ctr 2, intensity 200, ts 0x0012_3456_789a_bcde cut to 55 bits,
        // U2 500, flags 1.
        let ts: u64 = 0x0012_3456_789a_bcde & ((1 << 55) - 1);
        let p = timesync_packet(0x2a, 2, 200, ts, 500, 1);
        assert_eq!(p[0], 0x03);
        assert_eq!(p[1], 0x2a);
        assert_eq!(p[2], 2 | ((200 & 0x3f) << 2) as u8);
        assert_eq!(p[3], ((200 >> 6) & 0x7) as u8 | (((ts & 0x1f) as u8) << 3));
        for (i, shift) in [5, 13, 21, 29, 37, 45].into_iter().enumerate() {
            assert_eq!(p[4 + i], (ts >> shift) as u8);
        }
        assert_eq!(p[10], ((ts >> 53) & 0x3) as u8 | ((500u16 << 2) as u8));
        assert_eq!(p[11], ((500 >> 6) & 0x1f) as u8 | (1 << 5));
        // And it decodes back.
        let d = decode_timesync(&p).unwrap();
        assert_eq!(d, TimesyncFields { cmd_ctr: 0x2a, ts_ctr: 2, intensity: 200, ts_us: ts, u2: 500, flags: 1 });
        // Clamping as the reference does.
        assert_eq!(decode_timesync(&timesync_packet(0, 1, 0, 0, 2000, 1)).unwrap().intensity, 1);
        assert_eq!(decode_timesync(&timesync_packet(0, 1, 1000, 0, 2000, 1)).unwrap().intensity, 399);
        assert_eq!(decode_timesync(&timesync_packet(0, 1, 10, 0, 2000, 1)).unwrap().u2, 1023);
        assert_eq!(keepalive_packet(7), [0x05, 7]);
        assert_eq!(&CLOCK_RESET_COMMAND[..4], &[0x06, 0x21, 0x00, 0x00]);
        assert_eq!(CLOCK_RESET_COMMAND, firmware_command(CLOCK_RESET, 0, 0));
    }

    #[test]
    fn the_next_room_frame_is_mapped_into_the_controller_clock() {
        // Anchor frames every 33.3 ms from host 1 s; the controller's clock is the
        // host's minus 0.4 s.
        let anchor = FrameAnchor { host_ns: 1_000_000_000, period_ns: 33_333_333 };
        let map = |h: u64| h.checked_sub(400_000_000);
        // At host 1.05 s the next frame (10 ms ahead at least) is 1.0667 s.
        let ts = next_timesync_us(anchor, 1_050_000_000, 0, map).unwrap();
        assert_eq!(ts, (1_066_666_666 - 400_000_000) / 1000);
        assert_eq!(next_timesync_us(anchor, 1_050_000_000, 1500, map).unwrap(), ts + 1500);
        assert!(next_timesync_us(anchor, 1_050_000_000, 0, |_| None).is_none());
    }

    #[test]
    fn brightness_feedback_follows_the_reference_rule() {
        let c = LedControl::new(LedSyncSettings { enabled: true, ..Default::default() }, Arc::new(|| None));
        assert_eq!(c.report_brightness(Some(100.0)), 197);
        assert_eq!(c.report_brightness(Some(50.0)), 197);
        assert_eq!(c.report_brightness(Some(10.0)), 207);
        assert_eq!(c.report_brightness(None), 217);
        c.set(LedSyncSettings { intensity: 395, ..c.settings() });
        assert_eq!(c.report_brightness(None), 399);
        c.set(LedSyncSettings { auto_intensity: false, ..c.settings() });
        assert_eq!(c.report_brightness(None), 399);
    }

    #[test]
    fn led_sync_sends_timesyncs_on_change_and_keepalives_every_125_ms() {
        // Controller clock = host - 3 s (after its reset); anchor frames every
        // 33.3 ms from host 3.0 s.
        let anchor = FrameAnchor { host_ns: 3_000_000_000, period_ns: 33_333_333 };
        let led = LedControl::new(LedSyncSettings { enabled: true, offset_us: 500, ..Default::default() }, Arc::new(move || Some(anchor)));
        let mut state = LedSyncDriver::default();
        let mut sent: Vec<(u64, Vec<u8>)> = Vec::new();
        // 200 status reports per second for one second, each 2 ms after its sample.
        for i in 0..200u64 {
            let device_ns = 100_000_000 + i * 5_000_000;
            let host_ns = device_ns + 3_000_000_000 + 2_000_000;
            let events = [ControllerEvent::Imu(ImuSample { timestamp_ns: device_ns, accel: Vec3::ZERO, gyro: Vec3::ZERO })];
            let mut out = Vec::new();
            state.after_report(&led, &events, None, host_ns, &mut out);
            sent.extend(out.into_iter().map(|p| (host_ns, p)));
        }
        let timesyncs: Vec<_> = sent.iter().filter(|(_, p)| p[0] == 0x03).collect();
        let keepalives: Vec<_> = sent.iter().filter(|(_, p)| p[0] == 0x05).collect();
        // One timesync per cycle (the target moves every 33.3 ms), 8 keepalives, never
        // two packets within 10 ms.
        assert!((29..=31).contains(&timesyncs.len()), "{} timesyncs", timesyncs.len());
        assert_eq!(keepalives.len(), 8);
        assert!(sent.windows(2).all(|w| w[1].0 - w[0].0 >= MIN_PACKET_GAP_NS), "packets too close");
        // The command counter runs through all packets; the timesync counter cycles 1, 2, 3.
        for (i, (_, p)) in sent.iter().enumerate() {
            assert_eq!(p[1], i as u8);
        }
        let fields: Vec<_> = timesyncs.iter().map(|(_, p)| decode_timesync(p).unwrap()).collect();
        assert_eq!(fields.iter().take(4).map(|f| f.ts_ctr).collect::<Vec<_>>(), [1, 2, 3, 1]);
        // Each names the next anchor frame (at least 10 ms ahead) in the controller
        // clock (here host - 3 s - the 2 ms transport delay the estimator cannot see), plus 0.5 ms.
        for ((host, _), f) in timesyncs.iter().zip(&fields) {
            let frame_host = f.ts_us as i64 * 1000 - 500_000 + 3_002_000_000;
            let ahead = frame_host - *host as i64;
            assert!((10_000_000..43_400_000).contains(&ahead), "{ahead}");
            let phase = (frame_host - 3_000_000_000).rem_euclid(33_333_333);
            assert!(phase.min(33_333_333 - phase) < 2_000, "{frame_host}");
            assert_eq!(f.intensity, 200);
        }
        // Off: nothing at all.
        led.set(LedSyncSettings { enabled: false, ..led.settings() });
        let mut out = Vec::new();
        state.after_report(&led, &[], None, 5_000_000_000, &mut out);
        assert!(out.is_empty());
    }

    /// Reports arriving in bursts with a jittery transport delay (2 to 12 ms, as over
    /// Bluetooth): at most one packet per call, the named times move smoothly (no
    /// jumps back and forth with the clock estimate), and a controller that says it
    /// stopped following gets its sequence restarted at counter 1.
    #[test]
    fn bursts_send_one_packet_and_the_named_times_stay_smooth() {
        let anchor = FrameAnchor { host_ns: 3_000_000_000, period_ns: 33_333_333 };
        let led = LedControl::new(LedSyncSettings { enabled: true, ..Default::default() }, Arc::new(move || Some(anchor)));
        let mut state = LedSyncDriver::default();
        let mut seed = 17u64;
        let mut rnd = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut sent: Vec<(u64, Vec<u8>)> = Vec::new();
        let mut device_ns = 100_000_000u64;
        // 10 s: bursts of 1 to 4 reports, each sample 5 ms apart, delivered together.
        while device_ns < 10_100_000_000 {
            let n = 1 + (rnd() * 4.0) as u64;
            let samples: Vec<ControllerEvent> = (0..n)
                .map(|k| ControllerEvent::Imu(ImuSample { timestamp_ns: device_ns + k * 5_000_000, accel: Vec3::ZERO, gyro: Vec3::ZERO }))
                .collect();
            let last = device_ns + (n - 1) * 5_000_000;
            let host_ns = last + 3_000_000_000 + 2_000_000 + (rnd() * 10e6) as u64;
            let mut out = Vec::new();
            state.after_report(&led, &samples, None, host_ns, &mut out);
            assert!(out.len() <= 1, "{} packets in one call", out.len());
            sent.extend(out.into_iter().map(|p| (host_ns, p)));
            device_ns += n * 5_000_000;
        }
        let times: Vec<u64> = sent.iter().filter_map(|(_, p)| decode_timesync(p)).map(|f| f.ts_us).collect();
        assert!(times.len() > 250, "{} timesyncs", times.len());
        // After the clock's settling time (3 s, about 90 cycles), consecutive named times
        // differ by whole cycles plus at most a few microseconds per cycle of slew.
        let late: Vec<u64> = times[110..].to_vec();
        for w in late.windows(2) {
            let d = w[1] as f64 - w[0] as f64;
            let cycles = (d / 33_333.333).round();
            assert!(cycles >= 1.0, "a named time went back or repeated: {d}");
            assert!((d - cycles * 33_333.333).abs() < 30.0 * cycles + 5.0, "named time jumped by {:.0} us", d - cycles * 33_333.333);
        }
        // The controller stops following: after 0.4 s the sequence restarts at 1.
        let before = state.counters().restarts;
        let stopped = LedSyncStatus { state: LedSyncStatus::STOPPED, ts_counter: 0, adopted: true, time_ticks: 0, command_echo: 0 };
        let mut counters_seen = Vec::new();
        for k in 0..120u64 {
            let device = device_ns + k * 5_000_000;
            let host_ns = device + 3_005_000_000;
            let mut out = Vec::new();
            let e = [ControllerEvent::Imu(ImuSample { timestamp_ns: device, accel: Vec3::ZERO, gyro: Vec3::ZERO })];
            state.after_report(&led, &e, Some(stopped), host_ns, &mut out);
            counters_seen.extend(out.iter().filter_map(|p| decode_timesync(p)).map(|f| (k, f.ts_ctr)));
        }
        assert_eq!(state.counters().restarts, before + 1);
        let restart = counters_seen.iter().find(|(k, _)| *k >= 80).expect("a timesync after the restart");
        assert_eq!(restart.1, 1, "{counters_seen:?}");
    }
}
