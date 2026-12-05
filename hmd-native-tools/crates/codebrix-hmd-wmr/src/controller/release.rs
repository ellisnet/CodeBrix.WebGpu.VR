//! Handing a controller's LED ring back to the controller when this library stops using
//! it (the "release"), so that the ring is not left lit brightly after a program ends.
//!
//! The commands used here are the ones the driver already sends at start (ported from
//! Monado, see the headers of [`super::firmware`], [`super::protocol`] and [`super::led`]);
//! the release procedure itself, its order and its bounds are this project's.
//!
//! # The problem
//!
//! While a session runs, the LED sync ([`super::led`]) drives each controller's ring:
//! timesyncs (report 0x03) every camera cycle at an intensity up to 399, keepalives
//! (report 0x05) every 125 ms. When a program simply ends, nothing tells the controller
//! to go back to its own behaviour, and the ring stays lit as the last timesync left it
//! until the controller is switched off (seen on the development controllers after game
//! sessions: the bright LEDs stay on after the game has quit).
//!
//! # What is known, what is inferred, what only the hardware can confirm
//!
//! FROM THE REFERENCES (Monado at af5f17c, Jan Schmidt's branch at b1c850a, both
//! BSL-1.0; OpenHMD's WMR driver has no controller support): neither reference sends
//! anything to a controller when it stops using it. `wmr_controller_base_deinit` only
//! disconnects from the connection; there is no "LEDs off", "stop tracking" or "sleep"
//! command in either, and the timesync's fields are documented only as far as
//! [`super::led::timesync_packet`] says (intensity "clamped at 1..399" by the Windows
//! driver, train type "WMR always sends 1. Seems like 2 might be 'off'"; 2 was measured
//! here and is not off).
//!
//! OBSERVED IN THE DEVELOPMENT RECORDINGS (the raw controller report logs of every
//! recorded session of the two development controllers; status bytes 38-43 decoded as
//! [`LedSyncStatus`]):
//!
//! * the state BEFORE any program touches a controller (nine sessions that began right
//!   after the controllers were switched on): status reports already stream at 200 a
//!   second with motion data before any command is sent, and byte 38 reads state 3,
//!   timesync counter 0, bits 6 and 7 clear, bytes 40-43 zero: "following no timesync";
//! * after a program ended without a release, the controller still reports the LAST
//!   timesync it adopted (counter 1 to 3, bit 7 set, bytes 40-43 its time) when the next
//!   session starts: 38, 48, 67 and 65 s later in four sessions in a row, and 299 s
//!   later between two game sessions. So the controller does not time out of the sync
//!   by itself within five minutes, which matches the rings staying bright;
//! * the start commands re-initialise (`06 00`) and quiesce (`06 04 c1 02`) do NOT clear
//!   those fields (in one session counter 2 and the adopted time were still reported
//!   after both were answered); the quiesce stops the status reports (state 2) until the
//!   enable commands;
//! * after the clock reset (`06 21`, answered with a 0x06 reply) and the enable commands,
//!   the next report shows timesync counter 0 again (with bit 7 and a meaningless time);
//! * the intensity acts as a drive level: the LEDs' energy rose smoothly from intensity 1
//!   (dim, still seen by the cameras at half a metre in a 400 us exposure) to about 300.
//!
//! OBSERVED IN A LIVE TEST (the 2017 Samsung HMD Odyssey's two development controllers,
//! `hmd-tool led-release`, the rings judged by eye with the controllers lying still on a
//! desk). The END STATE WANTED is the controller's own idle behaviour, the one
//! it shows after connecting over Bluetooth before any program touches it: the ring lit
//! dimly only while the controller is moved, and off when it is still.
//!
//! * [`LedRelease::Reinit`]: BOTH rings went to that idle state (off while still), in two
//!   runs, the second starting from rings left bright by the control run. In that run the
//!   rings were also seen going idle briefly when the tool TOOK the controllers (its start
//!   commands, re-initialise and quiesce among them), before the timesyncs lit them: the
//!   start-up sequence itself hands the ring back to the controller until timesyncs come.
//!   This is the default;
//! * [`LedRelease::ResetSync`] (the last timesync at intensity 1, then the clock reset):
//!   the LEFT ring went idle, the RIGHT ring stayed lit STEADILY at a low brightness (not
//!   bright, not in the idle state). Not a reliable release;
//! * [`LedRelease::None`] (the control): both rings bright, and still bright after the
//!   program had exited (the fault this module exists for);
//! * [`LedRelease::Dim`] and [`LedRelease::OffPacket`] were not tried.
//!
//! WHAT THE STATUS BYTES DO NOT TELL: in the same `reset-sync` run, the RIGHT controller's
//! reports showed timesync counter 0 after the clock reset (as before any program took it)
//! while its ring stayed lit, and the LEFT controller's still showed counter 3 while its
//! ring went idle. So bytes 38-43 ([`LedSyncStatus`]) are NOT a test of the ring's state:
//! a release reports what was sent and what was answered, and mentions the status bytes
//! only as an observation.
//!
//! WHY THE LAST TIMESYNC AT INTENSITY 1 IS KEPT before the re-initialise: it was part of
//! the sequence that worked, it costs one 12-byte report and at most the 10 ms packet gap,
//! and should a controller model ignore the re-initialise, its ring is at least left at its
//! dimmest. Whether `reinit` also works without it was not tried.
//!
//! INFERRED (not proven): re-initialising and restarting the controller's tasks
//! (quiesce/restart, `06 04 c1 02`) returns its LED task to its own behaviour, which is why
//! the start-up commands alone did it, while the clock reset alone does not reliably. The
//! camera recordings cannot show any of this: they start after the start commands, and the
//! short controller frames only start with the sync (checked on one recording: the room
//! frames' blob counts during the quiesced start-up window cannot be told apart from the
//! room's lamps).
//!
//! # The procedure ([`LedRelease`], default [`LedRelease::Reinit`])
//!
//! Run by the driver ([`WmrController::release_leds`](super::WmrController::release_leds))
//! on the controller's own thread, after its last read of reports (so after the last
//! timesync and keepalive: both are only ever sent from that thread, after a read) and
//! before its hidraw device is closed: from [`Controller::stop`](codebrix_hmd_core::Controller::stop),
//! from the driver's `Drop` when `stop` was not called, and from the next read of reports
//! after [`request_release_all`] (signals, watchdogs). It is idempotent (a second call
//! sends nothing), it is bounded ([`RELEASE_BOUND`]: a controller that does not answer
//! is given up after the bound, never hanging an exit), and it is safe for a controller
//! whose LEDs this program never took over (the timesync step is then skipped; the other
//! commands are ones every start sends anyway). One line per controller says what
//! happened ([`set_release_reporter`]; standard output by default). A controller that
//! reconnects later is taken into use again by its next [`Controller::start`](codebrix_hmd_core::Controller::start).
//!
//! What it cannot cover: a hard kill (SIGKILL, a crash that ends the process at once, a
//! power cut). Nothing runs then; the ring keeps the last timesync's pulses until the
//! controller is switched off. Switching a controller off and on (long press, then a
//! short press of its Windows button) always restores its own behaviour.
//!
//! Choosing a variant without a rebuild (for example for another controller model): the
//! environment variable [`LED_RELEASE_ENV`] (`CODEBRIX_HMD_LED_RELEASE=reset-sync`, for
//! any program built on this library, the C# game included); a program may also set one
//! per controller ([`WmrController::set_led_release`](super::WmrController::set_led_release)),
//! as `hmd-tool led-release --variant NAME` does. (Not a headset-profile field: the
//! procedure is the protocol family's, and so far it has been seen on one model only.)

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use super::protocol::LedSyncStatus;

/// The environment variable that chooses the release variant for every controller of a
/// process ([`LedRelease::name`]: `none`, `dim`, `reset-sync`, `reinit`, `off-packet`);
/// unset or empty means the default, [`LedRelease::Reinit`].
pub const LED_RELEASE_ENV: &str = "CODEBRIX_HMD_LED_RELEASE";

/// The most one controller's release may take, from its first packet to its result.
/// Chosen (not derived from a measurement): a few command round trips (the controllers
/// answered firmware commands within 10 to 30 ms in the recordings; Monado allows 250 ms
/// because "the first can take longer") plus a short look at the status reports, while
/// staying short enough that an exit never feels stuck. Both controllers are released at
/// the same time, so an exit waits this long at most.
pub const RELEASE_BOUND: Duration = Duration::from_millis(400);
/// How long the release waits for the reply to one firmware command (chosen: about ten
/// times the replies' usual 10 to 30 ms; cut short by [`RELEASE_BOUND`]).
pub const RELEASE_REPLY_TIMEOUT: Duration = Duration::from_millis(150);
/// How long the release looks at the status reports for the controller's own
/// acknowledgement (chosen: the status reports come every 5 ms; the command echo lags one
/// or two packets, 15 to 30 ms in the recordings).
pub const RELEASE_CONFIRM_WINDOW: Duration = Duration::from_millis(120);
/// The intensity of a release's last timesync: 1, the lowest the reference sends (the
/// Windows driver clamps to 1..399).
pub const RELEASE_INTENSITY: u16 = 1;

/// What a release sends (see the module documentation for the facts behind each, and what
/// was SEEN of each on the 2017 Samsung HMD Odyssey controllers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LedRelease {
    /// Nothing: the ring stays as the last timesync left it (the behaviour before the
    /// release existed; a control for checking the others by eye). SEEN: both rings stayed
    /// bright after the program had exited.
    None,
    /// One last timesync at intensity 1 ([`RELEASE_INTENSITY`]), nothing else: meant to
    /// leave the sync's pulses at their dimmest. Acknowledged when the controller echoes
    /// the timesync's command counter. NOT TRIED on the hardware.
    Dim,
    /// The last timesync at intensity 1, then the clock reset (`06 21 00 00`, answered with
    /// a 0x06 reply). Acknowledged by the reply. SEEN: one ring went idle, the other stayed
    /// lit steadily at a low brightness; not a reliable release.
    ResetSync,
    /// THE DEFAULT: the last timesync at intensity 1, then the driver's start-up sequence
    /// without the clock reset: re-initialise (`06 00`), quiesce/restart the controller's
    /// tasks (`06 04 c1 02`), status reports on (`06 03 01 00 02`), motion sensor on
    /// (`06 03 02 e1 02`; the controller streams both before any program touches it).
    /// Acknowledged by the two replies. SEEN: both rings went to the controller's own idle
    /// state (off while still), in two runs.
    #[default]
    Reinit,
    /// EXPERIMENTAL: an LED-control report with intensity 0 and train type 0
    /// ([`super::led::led_off_packet`]), values the reference never sends, then the clock
    /// reset as in [`ResetSync`](Self::ResetSync). Whether the controller reads it as "off"
    /// is unknown. NOT TRIED on the hardware.
    OffPacket,
}

impl LedRelease {
    /// Every variant, in the order the documentation lists them.
    pub const ALL: [LedRelease; 5] = [LedRelease::None, LedRelease::Dim, LedRelease::ResetSync, LedRelease::Reinit, LedRelease::OffPacket];

    /// The variant's name (as [`LED_RELEASE_ENV`] and `hmd-tool led-release --variant` take it).
    pub fn name(self) -> &'static str {
        match self {
            LedRelease::None => "none",
            LedRelease::Dim => "dim",
            LedRelease::ResetSync => "reset-sync",
            LedRelease::Reinit => "reinit",
            LedRelease::OffPacket => "off-packet",
        }
    }

    /// The variant named `name` (case and surrounding spaces ignored).
    pub fn parse(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|v| v.name() == name)
    }

    /// The variant [`LED_RELEASE_ENV`] chooses: the default when it is unset or empty, an
    /// error naming the accepted values when it names none of them.
    pub fn from_env() -> Result<Self, String> {
        match std::env::var(LED_RELEASE_ENV) {
            Ok(v) if !v.trim().is_empty() => Self::parse(&v).ok_or_else(|| {
                format!("{LED_RELEASE_ENV}={v} names no LED release variant (accepted: {})", Self::ALL.map(Self::name).join(", "))
            }),
            _ => Ok(Self::default()),
        }
    }
}

/// How a release ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseResult {
    /// Sent, and the controller acknowledged it (a reply, or the echo of the timesync).
    Released,
    /// Sent (or partly sent), but no acknowledgement came within [`RELEASE_BOUND`].
    NotAcknowledged,
    /// The link failed (the controller is switched off or out of range): nothing could be
    /// sent, and nothing is needed (a controller that reconnects starts in its own state).
    LinkGone(String),
    /// Nothing was needed: the controller was never started by this driver.
    NothingNeeded,
    /// Nothing was sent because the variant is [`LedRelease::None`].
    NothingSent,
}

/// What one release did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseOutcome {
    /// The variant used.
    pub variant: LedRelease,
    /// How it ended.
    pub result: ReleaseResult,
    /// The steps, in words ("dimmed to intensity 1", "clock reset answered in 12 ms", ...).
    pub steps: Vec<String>,
    /// From the first packet to the result.
    pub took: Duration,
}

impl ReleaseOutcome {
    /// Whether the controller acknowledged the release.
    pub fn acknowledged(&self) -> bool {
        self.result == ReleaseResult::Released
    }

    /// The line logged for the controller called `who` (for example "left controller").
    pub fn line(&self, who: &str) -> String {
        let steps = if self.steps.is_empty() { String::new() } else { format!(": {}", self.steps.join("; ")) };
        let ms = self.took.as_secs_f64() * 1000.0;
        let variant = self.variant.name();
        match &self.result {
            ReleaseResult::Released => format!("{who}: LEDs released ({variant}{steps}) in {ms:.0} ms"),
            ReleaseResult::NotAcknowledged => format!(
                "{who}: LED release not acknowledged ({variant}{steps}) after {ms:.0} ms; switching the controller off and on always restores it"
            ),
            ReleaseResult::LinkGone(e) => {
                format!("{who}: LED release not sent: the link is gone ({e}); nothing is needed (a controller that reconnects starts in its own state)")
            }
            ReleaseResult::NothingNeeded => format!("{who}: LED release not needed (the controller was never started)"),
            ReleaseResult::NothingSent => format!("{who}: LEDs not released (variant none: nothing sent; the ring stays as the last timesync left it)"),
        }
    }
}

// ---- process-wide: release on request, and the line reporter --------------------------

/// Set by [`request_release_all`]: every driver releases at its next read of reports.
static RELEASE_REQUESTED: AtomicBool = AtomicBool::new(false);
/// Controllers started by this process's drivers and not yet released.
static HELD: AtomicUsize = AtomicUsize::new(0);

/// Asks every controller driver in this process to release its controller at its next
/// read of reports (within a few milliseconds while its thread polls), on its own thread.
/// For a process that is about to end (signals, watchdogs); a controller started after
/// this keeps working but is released at its next read, too.
pub fn request_release_all() {
    RELEASE_REQUESTED.store(true, Ordering::SeqCst);
}

/// Whether [`request_release_all`] was called.
pub fn release_requested() -> bool {
    RELEASE_REQUESTED.load(Ordering::SeqCst)
}

/// How many controllers this process has started and not released yet.
pub fn held() -> usize {
    HELD.load(Ordering::SeqCst)
}

pub(crate) fn note_held() {
    HELD.fetch_add(1, Ordering::SeqCst);
}

pub(crate) fn note_let_go() {
    let _ = HELD.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
}

/// [`request_release_all`], then waits until no controller is held or `bound` has passed.
/// Returns whether every controller was released (or none was held).
pub fn release_all_and_wait(bound: Duration) -> bool {
    request_release_all();
    let until = Instant::now() + bound;
    while held() > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    held() == 0
}

/// Where the release lines go.
pub type ReleaseReporter = Arc<dyn Fn(&str) + Send + Sync>;

static REPORTER: RwLock<Option<ReleaseReporter>> = RwLock::new(None);

/// Sends the release lines ([`ReleaseOutcome::line`]) to `reporter` instead of standard
/// output (`None`: back to standard output). Process-wide; called on the controllers'
/// threads, so it must be quick.
pub fn set_release_reporter(reporter: Option<ReleaseReporter>) {
    *REPORTER.write().unwrap_or_else(|e| e.into_inner()) = reporter;
}

/// Reports one line (standard output unless a reporter is set).
pub(crate) fn report(line: &str) {
    let reporter = REPORTER.read().unwrap_or_else(|e| e.into_inner()).clone();
    match reporter {
        Some(r) => r(line),
        None => {
            use std::io::Write;
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{line}");
            let _ = out.flush();
        }
    }
}

// ---- signals, for programs (never for a library inside someone else's process) --------

/// Linux signal numbers.
const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;

unsafe extern "C" {
    /// The C library's `signal` (BSD semantics in glibc: the handler stays installed and
    /// interrupted calls restart). Returns `SIG_ERR` (-1) on failure.
    fn signal(signum: i32, handler: extern "C" fn(i32)) -> isize;
    /// The C library's `_exit`: ends the process at once (async-signal-safe).
    fn _exit(status: i32) -> !;
}

static SIGNALLED: AtomicI32 = AtomicI32::new(0);
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// The handler: notes the first signal (the watcher thread does the work); a second one
/// ends the process at once (a user pressing Ctrl+C twice is never kept waiting). Only
/// async-signal-safe operations: an atomic swap and `_exit`.
extern "C" fn on_signal(sig: i32) {
    if SIGNALLED.swap(sig, Ordering::SeqCst) != 0 {
        // SAFETY: `_exit` is async-signal-safe and takes a plain status.
        unsafe { _exit(128 + sig) }
    }
}

/// For PROGRAMS (this repository's tools), never for a library hosted in another
/// application's process: turns SIGINT (Ctrl+C), SIGTERM and SIGHUP (the terminal window
/// closed) into "release the controllers' LEDs, then exit". On the first signal a watcher
/// thread calls [`release_all_and_wait`] with `bound`, prints what it did on standard error
/// (which may be gone after a SIGHUP; the release does not depend on it), runs
/// `before_exit` (for example closing a session log) and ends the process with status 128
/// plus the signal number (129 for SIGHUP, 130 for SIGINT, 143 for SIGTERM), as a shell
/// expects. A second signal ends the process at once. A second call does nothing.
///
/// A library inside someone else's process does not take over the process's signals: there
/// the release runs when the session is closed or dropped, and the application decides
/// what a signal does.
pub fn install_signal_release(bound: Duration, before_exit: Option<fn()>) -> std::io::Result<()> {
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    std::thread::Builder::new().name("hmd-sig-release".into()).spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(10));
            let sig = SIGNALLED.load(Ordering::SeqCst);
            if sig == 0 {
                continue;
            }
            let name = match sig {
                SIGHUP => "SIGHUP",
                SIGINT => "SIGINT",
                _ => "SIGTERM",
            };
            use std::io::Write;
            // (Written without panicking: after a SIGHUP the terminal is gone.)
            if held() > 0 {
                let _ = writeln!(std::io::stderr(), "{name}: releasing the controllers' LEDs (at most {} ms), then exiting", bound.as_millis());
            }
            if !release_all_and_wait(bound) {
                let _ = writeln!(std::io::stderr(), "{name}: {} controller(s) did not finish releasing within {} ms", held(), bound.as_millis());
            }
            if let Some(f) = before_exit {
                f();
            }
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            std::process::exit(128 + sig);
        }
    })?;
    for sig in [SIGHUP, SIGINT, SIGTERM] {
        // SAFETY: installs a handler that only does async-signal-safe work (see `on_signal`).
        if unsafe { signal(sig, on_signal) } == -1 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

// ---- the procedure (runs on the controller's thread; see WmrController::release_leds) -

/// Why a step stopped the release: the link failed.
pub(crate) struct LinkFailed(pub(crate) String);

/// Whether `status` (a status report's LED sync status) shows timesync counter 0, as a
/// controller does before any program touches it. Used only to stop watching the reports
/// early and to report what was observed: it is NOT a sign of the ring's state (see the
/// module documentation, WHAT THE STATUS BYTES DO NOT TELL).
pub(crate) fn follows_no_timesync(status: &LedSyncStatus) -> bool {
    status.ts_counter == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_have_names_and_the_default_is_reinit() {
        assert_eq!(LedRelease::default(), LedRelease::Reinit);
        for v in LedRelease::ALL {
            assert_eq!(LedRelease::parse(v.name()), Some(v));
        }
        assert_eq!(LedRelease::parse(" Reset-Sync "), Some(LedRelease::ResetSync));
        assert_eq!(LedRelease::parse("off"), None);
    }

    #[test]
    fn outcome_lines_say_what_happened() {
        let o = ReleaseOutcome {
            variant: LedRelease::ResetSync,
            result: ReleaseResult::Released,
            steps: vec!["dimmed to intensity 1".into(), "clock reset answered in 12 ms".into()],
            took: Duration::from_millis(41),
        };
        assert_eq!(o.line("left controller"), "left controller: LEDs released (reset-sync: dimmed to intensity 1; clock reset answered in 12 ms) in 41 ms");
        let n = ReleaseOutcome { result: ReleaseResult::NotAcknowledged, ..o.clone() };
        assert!(n.line("right controller").starts_with("right controller: LED release not acknowledged (reset-sync"), "{}", n.line("x"));
        let g = ReleaseOutcome { result: ReleaseResult::LinkGone("No such device".into()), steps: vec![], ..o };
        assert!(g.line("left controller").contains("the link is gone (No such device)"));
    }

    // ---- the procedure, on a scripted controller -------------------------------------

    use super::super::led::{CLOCK_RESET_COMMAND, FrameAnchor, LedControl, LedSyncSettings, decode_timesync};
    use super::super::protocol::{IMU_ON_COMMAND, STATUS_ENABLE_COMMAND, firmware as fw, firmware_command};
    use super::super::testing::{FakeControllerLink, found_controller};
    use super::super::WmrController;
    use codebrix_hmd_core::{Controller, Hand};

    /// A started controller over `fake`; with `led`, its LEDs synchronised at intensity 200
    /// to frames every 33.3 ms (a fixed anchor: no cameras needed).
    fn running(fake: &FakeControllerLink, led: bool, variant: Option<LedRelease>) -> WmrController {
        let mut c = WmrController::with_link(&found_controller(Hand::Left), Box::new(fake.clone()));
        c.set_led_release(variant);
        if led {
            let t0 = crate::monotonic_ns();
            let anchor = Arc::new(move || Some(FrameAnchor { host_ns: t0, period_ns: 33_333_333 }));
            let settings = LedSyncSettings { enabled: true, intensity: 200, auto_intensity: false, ..LedSyncSettings::default() };
            c.set_led_control(Some(Arc::new(LedControl::new(settings, anchor))));
        }
        c.read_calibration().expect("inline calibration");
        c.start().expect("start");
        c
    }

    /// Polls until `timesyncs` timesyncs have been sent (at most 5 s), or for 100 ms
    /// without LED sync.
    fn poll_until(c: &mut WmrController, timesyncs: u64) {
        let started = Instant::now();
        let mut events = Vec::new();
        while started.elapsed() < Duration::from_secs(5) {
            events.clear();
            c.poll_events(Duration::from_millis(10), &mut events).expect("poll");
            if (timesyncs == 0 && started.elapsed() > Duration::from_millis(100)) || (timesyncs > 0 && c.led_sync_counters().timesyncs >= timesyncs) {
                return;
            }
        }
        panic!("only {} timesyncs in 5 s", c.led_sync_counters().timesyncs);
    }

    fn timesyncs_in(writes: &[(Instant, Vec<u8>)]) -> Vec<(Instant, super::super::led::TimesyncFields)> {
        writes.iter().filter_map(|(t, w)| decode_timesync(w).map(|f| (*t, f))).collect()
    }

    /// The commands after the release's timesync in the default variant (`reinit`): the
    /// start-up sequence without the clock reset, each exactly as the start sends it.
    fn reinit_commands() -> Vec<Vec<u8>> {
        vec![
            firmware_command(fw::CMD_REINIT, 0, 0).to_vec(),
            firmware_command(fw::CMD_QUIESCE, 0xc1, 0x02).to_vec(),
            STATUS_ENABLE_COMMAND.to_vec(),
            IMU_ON_COMMAND.to_vec(),
        ]
    }

    /// THE DEFAULT RELEASE (`reinit`, the variant that put both rings of the development
    /// controllers into their idle state), byte for byte: after the last timesync of the
    /// session, one timesync at intensity 1 (same train type, `u2`, next counters, at least
    /// 10 ms after the last packet, naming a frame no earlier than the last one), then
    /// re-initialise, quiesce/restart, reports on, motion sensor on, then nothing;
    /// acknowledged by the two replies; the line says what was sent and answered and claims
    /// nothing from the status bytes; idempotent.
    #[test]
    fn the_default_release_dims_then_reinitialises_and_is_idempotent() {
        let fake = FakeControllerLink::default();
        let mut c = running(&fake, true, None);
        poll_until(&mut c, 4);
        let before = fake.state().writes.clone();
        let last_session_packet = before.last().cloned().expect("packets were sent");
        let last_timesync = *timesyncs_in(&before).last().expect("timesyncs were sent");
        assert_eq!(last_timesync.1.intensity, 200);
        c.stop().unwrap();
        let after: Vec<(Instant, Vec<u8>)> = fake.state().writes[before.len()..].to_vec();
        assert_eq!(after.len(), 5, "{after:?}");
        // 1: the dimming timesync.
        let dim = decode_timesync(&after[0].1).expect("a timesync first");
        assert_eq!(after[0].1.len(), 12);
        assert_eq!(dim.intensity, RELEASE_INTENSITY);
        assert_eq!((dim.flags, dim.u2), (last_timesync.1.flags, last_timesync.1.u2));
        assert_eq!(dim.cmd_ctr, last_session_packet.1[1].wrapping_add(1), "the command counter runs on");
        assert_eq!(dim.ts_ctr, last_timesync.1.ts_ctr % 3 + 1, "the timesync counter runs on");
        assert!(dim.ts_us >= last_timesync.1.ts_us, "names a frame no earlier than the last");
        assert!(after[0].0 >= last_session_packet.0 + Duration::from_millis(9), "at least the packet gap after the last packet");
        // 2-5: the start-up sequence without the clock reset, exactly.
        assert_eq!(after[1..].iter().map(|(_, w)| w.clone()).collect::<Vec<_>>(), reinit_commands());
        assert_eq!(&after[1].1[..3], &[0x06, 0x00, 0x00]);
        assert_eq!(&after[2].1[..4], &[0x06, 0x04, 0xc1, 0x02]);
        assert!(!after.iter().any(|(_, w)| *w == CLOCK_RESET_COMMAND.to_vec()), "no clock reset");
        let outcome = c.last_release().expect("released").clone();
        assert_eq!(outcome.variant, LedRelease::Reinit);
        assert_eq!(outcome.result, ReleaseResult::Released, "{outcome:?}");
        let line = outcome.line("left controller");
        assert!(line.contains("dimmed to intensity 1; re-initialise answered in"), "{line}");
        assert!(line.contains("quiesce/restart answered in"), "{line}");
        assert!(!line.contains("following no timesync"), "no claim from the status bytes: {line}");
        assert!(outcome.took <= RELEASE_BOUND);
        // Idempotent: again, by stop, by a read of reports, by drop: nothing more is sent.
        assert_eq!(c.release_leds(), outcome);
        c.stop().unwrap();
        let mut events = Vec::new();
        for _ in 0..20 {
            c.poll_events(Duration::from_millis(10), &mut events).unwrap();
        }
        drop(c);
        assert_eq!(fake.state().writes.len(), before.len() + 5, "nothing after the release");
    }

    /// A controller that never answers: the release gives up within its bound and says so.
    #[test]
    fn a_silent_controller_is_given_up_within_the_bound() {
        let fake = FakeControllerLink::new(None);
        let mut c = running(&fake, false, Some(LedRelease::ResetSync));
        poll_until(&mut c, 0);
        fake.state().streaming = false;
        let n = fake.state().writes.len();
        let began = Instant::now();
        let outcome = c.release_leds();
        let took = began.elapsed();
        assert_eq!(outcome.result, ReleaseResult::NotAcknowledged, "{outcome:?}");
        assert!(took <= RELEASE_BOUND + Duration::from_millis(50), "{took:?}");
        assert!(took >= RELEASE_REPLY_TIMEOUT, "{took:?}");
        assert!(outcome.line("left controller").contains("not acknowledged"));
        // Never synchronised (no LED sync handed to it): no timesync, only the clock reset.
        let after = fake.state().written()[n..].to_vec();
        assert_eq!(after, vec![CLOCK_RESET_COMMAND.to_vec()]);
        assert!(outcome.steps.iter().any(|s| s.contains("no timesync")), "{:?}", outcome.steps);
    }

    /// A controller started again after a release is taken into use again (the sync starts
    /// afresh at timesync counter 1 and the old intensity), and released again at the end.
    #[test]
    fn a_controller_started_again_is_taken_into_use_again() {
        let fake = FakeControllerLink::default();
        let mut c = running(&fake, true, None);
        poll_until(&mut c, 2);
        c.release_leds();
        let n = fake.state().writes.len();
        c.start().unwrap();
        assert!(c.last_release().is_none());
        poll_until(&mut c, 2);
        let again = timesyncs_in(&fake.state().writes[n..]);
        assert_eq!(again.first().map(|(_, f)| (f.ts_ctr, f.intensity)), Some((1, 200)), "{again:?}");
        drop(c);
        let writes = fake.state().written();
        assert_eq!(writes[writes.len() - 4..].to_vec(), reinit_commands(), "released again when dropped");
        assert_eq!(decode_timesync(&writes[writes.len() - 5]).map(|f| f.intensity), Some(RELEASE_INTENSITY));
    }

    /// The alternatives' bytes.
    #[test]
    fn each_variant_sends_its_sequence() {
        let tail = |variant: LedRelease| {
            let fake = FakeControllerLink::default();
            let mut c = running(&fake, true, Some(variant));
            poll_until(&mut c, 2);
            let n = fake.state().writes.len();
            let outcome = c.release_leds();
            drop(c);
            (fake.state().written()[n..].to_vec(), outcome)
        };
        let (dim, o) = tail(LedRelease::Dim);
        assert_eq!(dim.len(), 1);
        assert_eq!(decode_timesync(&dim[0]).unwrap().intensity, 1);
        assert_eq!(o.result, ReleaseResult::Released, "echoed: {o:?}");
        let (off, o) = tail(LedRelease::OffPacket);
        let f = decode_timesync(&off[0]).unwrap();
        assert_eq!((f.intensity, f.flags), (0, 0), "intensity 0 and train type 0");
        assert_eq!(off[1], CLOCK_RESET_COMMAND.to_vec());
        assert_eq!((off.len(), o.result), (2, ReleaseResult::Released));
        let (reinit, o) = tail(LedRelease::Reinit);
        assert_eq!(decode_timesync(&reinit[0]).unwrap().intensity, 1);
        assert_eq!(reinit[1..].to_vec(), reinit_commands());
        assert_eq!(o.result, ReleaseResult::Released, "{o:?}");
        assert!(o.steps.iter().any(|s| s == "observed: status reports stream again"), "{:?}", o.steps);
        let (reset, o) = tail(LedRelease::ResetSync);
        assert_eq!(decode_timesync(&reset[0]).unwrap().intensity, 1);
        assert_eq!(reset[1..].to_vec(), vec![CLOCK_RESET_COMMAND.to_vec()]);
        assert_eq!(o.result, ReleaseResult::Released, "{o:?}");
        // The status bytes are an observation only, never a confirmation.
        assert!(o.steps.iter().any(|s| s == "observed: its status reports show timesync counter 0"), "{:?}", o.steps);
        assert!(!o.line("x").contains("following no timesync"));
        let (none, o) = tail(LedRelease::None);
        assert!(none.is_empty(), "variant none sends nothing, not even when dropped");
        assert_eq!(o.result, ReleaseResult::NothingSent);
    }

    /// A controller whose link is gone (switched off): nothing to send, said at once.
    #[test]
    fn a_lost_link_needs_nothing() {
        let fake = FakeControllerLink::default();
        let mut c = running(&fake, true, None);
        poll_until(&mut c, 1);
        fake.state().write_error = Some(19);
        let began = Instant::now();
        let outcome = c.release_leds();
        assert!(matches!(outcome.result, ReleaseResult::LinkGone(_)), "{outcome:?}");
        assert!(began.elapsed() < Duration::from_millis(100));
        // A controller never started needs nothing either.
        let fresh = WmrController::with_link(&found_controller(Hand::Right), Box::new(FakeControllerLink::default()));
        drop(fresh);
    }

    // ---- a real signal, in a child process (the process-wide state stays out of the
    // other tests) ----------------------------------------------------------------------

    const CHILD: &str = "CODEBRIX_HMD_TEST_SIGNAL_CHILD";
    static CHILD_LINK: std::sync::OnceLock<FakeControllerLink> = std::sync::OnceLock::new();

    fn print_last_write() {
        if let Some(fake) = CHILD_LINK.get() {
            let last = fake.state().written().last().cloned().unwrap_or_default();
            println!("last write: {}", last.iter().take(4).map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "));
        }
    }

    /// SIGINT (Ctrl+C) and SIGHUP (the terminal window closed) in a program that installed
    /// [`install_signal_release`]: the controller (polled on its own thread) is released on
    /// that thread, the program exits with 130 or 129.
    #[test]
    fn a_signal_releases_the_controllers_then_ends_the_program() {
        for (sig, status) in [(SIGINT, 130), (SIGHUP, 129)] {
            let exe = std::env::current_exe().unwrap();
            let out = std::process::Command::new(exe)
                .args(["controller::release::tests::signal_child", "--exact", "--ignored", "--nocapture", "--test-threads=1"])
                .env(CHILD, sig.to_string())
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert_eq!(out.status.code(), Some(status), "signal {sig}: stdout: {stdout}\nstderr: {}", String::from_utf8_lossy(&out.stderr));
            assert!(stdout.contains("left controller: LEDs released (reinit: dimmed to intensity 1; re-initialise answered"), "{stdout}");
            assert!(stdout.contains("last write: 06 03 02 e1"), "{stdout}");
        }
    }

    #[test]
    #[ignore = "the child of a_signal_releases_the_controllers_then_ends_the_program"]
    fn signal_child() {
        let Some(sig) = std::env::var(CHILD).ok().and_then(|v| v.parse::<i32>().ok()) else {
            return;
        };
        unsafe extern "C" {
            fn raise(sig: i32) -> i32;
        }
        install_signal_release(Duration::from_millis(800), Some(print_last_write)).unwrap();
        let fake = CHILD_LINK.get_or_init(FakeControllerLink::default).clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut c = running(&fake, true, None);
            poll_until(&mut c, 3);
            let _ = ready_tx.send(());
            let mut events = Vec::new();
            loop {
                events.clear();
                let _ = c.poll_events(Duration::from_millis(10), &mut events);
            }
        });
        ready_rx.recv_timeout(Duration::from_secs(10)).expect("the controller took its LEDs");
        // SAFETY: raises the signal in this (child) process; its handler only stores a number.
        unsafe { raise(sig) };
        std::thread::sleep(Duration::from_secs(5));
        panic!("the signal did not end the program");
    }
}
