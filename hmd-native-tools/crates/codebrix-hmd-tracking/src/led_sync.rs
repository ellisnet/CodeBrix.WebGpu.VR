//! The controllers' LED sync as the application sees it: where the headset's
//! controller frames are (from the sensor pipeline), one
//! [`LedControl`] per hand for the controller
//! drivers, and per hand a loop ([`HandLoop`]) that finds the LEDs' phase and keeps
//! their brightness in range from what the tracker sees of that controller
//! ([`LedSync::observe`]).
//!
//! Where it sits. The sensor pipeline ([`crate::source`], on the one thread that reads
//! the headset) reports every camera frame set's kind, sequence and exposure middle to
//! [`LedSync::note_frame_set`], which keeps the anchor (the exposure middle of the first
//! controller frame of each cycle, [`FrameAnchor`]) that each controller driver's
//! [`LedControl`] turns into timesync reports. [`crate::controller_position`] feeds
//! [`LedSync::observe`] with what it found of each controller in each short-exposure
//! (controller) frame set, and the loops here answer by moving that controller's pulse
//! offset and LED intensity. The protocol, the packet layout and what the hardware showed
//! of it are in [`codebrix_hmd_wmr::controller::led`]; the settings that start these loops
//! (per-controller start offsets, intensity, exposure) are in
//! [`ControllerPositionConfig`](crate::controller_position::ControllerPositionConfig).
//! What is specific to a controller model is data of its headset profile (the pulse
//! shape, `controllers.ledPulse`, and the start settings); the loops themselves assume
//! only that each controller pulses once per camera frame period and that a pose found
//! among its LEDs, with its matched blobs' brightness, can be reported per frame set.
//!
//! How it is known. The figures below were OBSERVED with one Samsung HMD Odyssey (2017)
//! and its two controllers, in guided LED sessions of `hmd-tool led-check` (fixed phases:
//! hands still, moving slowly, at arm's length, turning the wrists, moving fast, out of
//! view, resting on the lap; and a re-run that holds both still while the offset and the
//! intensity are stepped) and in recorded play sessions; the recordings are not part of
//! this repository. Where a figure comes from one kind of session the text says what was
//! being done in it. The timesync itself works on these controllers. Earlier forms of
//! these loops ran live first; the present loop (brightest-plateau centring, sag test per
//! LED, bounded shifts once locked, distance floor for the intensity) was proven offline
//! first, in simulation (the tests in this file) and by replaying it over the
//! observations of the earlier guided sessions with a model of the pulse (`hmd-tool
//! led-sync-shadow`), and then ran live in guided and play sessions, where its locks
//! held and a reconnected controller started afresh. Its centring gates, the return to
//! the locked offset, the idle intensity and the fresh start on reconnection were each
//! added after a live session showed the fault they answer; each is described where it
//! is set.
//!
//! # What the LEDs do (measured)
//!
//! Per controller one pulse per 11.1 ms camera frame period (LED train type 1). Against
//! the pulse offset the matched LEDs' energy shows (OBSERVED in the re-run that steps the
//! offset with both controllers held still, intensity 120, both controllers alike): dark
//! until about 1.6 ms before the plateau's centre, a steep
//! rise, a **lit plateau** about 1.75 ms wide (energies within 5 % of each other), a
//! steep fall, then a **dim tail** at 7 to 10 % of the plateau's energy per LED that
//! lasts about 4.5 ms (a session with fast hands at intensity 300 to 399 saw poses up to
//! 4.5 ms after the plateau). Poses are found in the tail too (11 to 13 LEDs matched in
//! every frame of the re-run's tail steps), so "seen" alone does not tell the plateau
//! from the tail. With the controller clock anchored on consistent timestamps (the
//! `TimestampGuard` of `codebrix_hmd_wmr`'s controller driver), the plateau's centre was
//! -3.53 and -3.59 ms (left, right) in one session and about -3.3 and -4.3 ms in another
//! an hour later (see
//! [`ControllerPositionConfig::led_offsets_us`](crate::controller_position::ControllerPositionConfig::led_offsets_us)).
//!
//! A DEAD END: the loop that came before this one (reconstructed from the timesyncs it
//! sent, `hmd-tool led-sync-trace`). In a guided session both controllers came into view
//! 2.3 s after the start, by which time their sweeps stood in the dim tail; the old
//! centring took the energy at the first offset seen as its reference and looked for
//! where it fell to 60 % of that, so from the tail it found no edge within 1.75 ms
//! either side and stayed; the brightness loop raised the dim LEDs' intensity to 399
//! (boosts while centring, uncapped before an in-range intensity was known, did the
//! rest); and every later centring, started by a "sag" of the summed energy (fewer LEDs
//! facing the cameras, or the brightness loop's own intensity changes), wandered within
//! the tail. The right ended 3.5 ms after its plateau with 7 LEDs per pose; in a 443 s
//! play session with that loop the right controller wandered over the whole period at
//! 399 (77 centrings).
//!
//! # Phase
//!
//! The loop of each hand:
//!
//! * starts at the configured start offset and **holds** it while the controller is
//!   seen (a pose was found among its LEDs in a controller frame);
//! * **centres** when it first sees the controller steadily (seen in every usable frame
//!   with at least [`PhaseLoopConfig::centre_min_leds`] LEDs for
//!   [`PhaseLoopConfig::centre_after_ns`], or seen at all for
//!   [`PhaseLoopConfig::centre_persist_ns`] without a gap longer than
//!   [`PhaseLoopConfig::centre_gap_ns`]), after a sweep found it elsewhere, and when its
//!   brightness sags (below): it probes offsets in [`PhaseLoopConfig::edge_step_us`] steps, first to
//!   earlier offsets (the tail lies after the plateau, so from the tail this leads back
//!   across the plateau) until [`PhaseLoopConfig::edge_probes`] probes in a row are dark
//!   (the LEDs are dark just before the plateau), then to later ones until as many probes
//!   in a row are below [`PhaseLoopConfig::edge_fraction`] of the **brightest probe so
//!   far** (each side at most [`PhaseLoopConfig::max_edge_us`]; a probe that shows
//!   nothing is followed by one at the origin, and nothing there either means the
//!   controller left the view: the centring is abandoned), and sets the offset
//!   half-way across the stretch of
//!   probes around the brightest that stay above that fraction. Probes are compared by
//!   the brightness per matched LED with the distance taken out (energy per LED times the
//!   squared distance), so that neither the number of LEDs facing the cameras nor the
//!   hand's distance passes for a change of phase; the brightness loop and the boost are
//!   held meanwhile;
//! * once seen for [`PhaseLoopConfig::lock_after_ns`] in all while holding, the loop is
//!   **locked**, but only on an offset that a completed centring found (or the offset
//!   locked before) and in a frame whose mean matched peak reaches
//!   [`BrightnessConfig::low_peak`], so that a lock holds the plateau and not the dim
//!   tail. Locked, the offset is held however long the controller goes unseen (hidden,
//!   turned away, out of view, on the lap). The pulse timing is a matter of the
//!   controller's clock and the timesyncs, not of whether its LEDs are in view (a DEAD
//!   END: the earlier loops swept whenever a hand was out of view, and a controller
//!   coming back took seconds to be found again: figures of 1.4 to 3.9 s were noted at
//!   the time, but how they were derived is not recorded and they may include time the
//!   controller was truly out of view; with the lock, a right controller taken out of
//!   view and brought back was tracked again 0.25 s after its first LED image
//!   reappeared, and its LEDs were lit in the first frame back). Only after
//!   [`PhaseLoopConfig::relock_after_ns`] unseen does a locked loop sweep again;
//! * while followed, re-centres when the brightness per LED (distance taken out, frames
//!   with at least [`PhaseLoopConfig::sag_min_leds`] LEDs only, at an unchanged
//!   intensity) stays below [`PhaseLoopConfig::sag_fraction`] of its reference for
//!   [`PhaseLoopConfig::sag_for_ns`] (drift); once locked, a centring may move the offset
//!   by at most [`PhaseLoopConfig::max_locked_shift_us`]. The controller clock the
//!   timesyncs are written in wandered by at most 0.66 ms within each of two guided
//!   sessions (residuals of a straight-line fit to the replayed clock), so the plateau
//!   does move a little within a session;
//! * before a lock, after [`PhaseLoopConfig::acquire_after_ns`] without a sighting
//!   ([`PhaseLoopConfig::first_acquire_after_ns`] while it has not swept since its
//!   (re)start, or after a centring), **sweeps**: the offset steps through one frame
//!   period in [`PhaseLoopConfig::step_us`] steps, alternately after and before the last
//!   good offset (the last LOCKED offset when there is one) and farther each time, each
//!   step held [`PhaseLoopConfig::dwell_ns`], and after every
//!   [`PhaseLoopConfig::home_every`] such steps one step goes back to that offset. The
//!   first sighting ends the sweep: back at that offset the loop simply holds it;
//!   elsewhere it starts a centring (which finds the plateau even when the sighting was
//!   in the tail), unless the controller was locked before and is seen there only dimly
//!   (mean matched peak below [`PhaseLoopConfig::dim_find_peak`]: the dim tail), in which
//!   case the loop returns to the locked offset.
//!
//! Frames exposed less than [`PhaseLoopConfig::settle_ns`] after a change still show the
//! old offset (the timesync goes out with the next status report and names a frame
//! ahead) and are not used.
//!
//! # Brightness
//!
//! From the mean peak of the blobs matched to the controller ([`BrightnessConfig`]): too
//! dim raises the intensity, too bright (blobs bloom into each other) lowers it a little,
//! but never below a floor that grows with the square of the controller's distance
//! ([`BrightnessConfig::floor_at`]; at 33 cm every intensity from 20 to 399 matched 16
//! LEDs in the re-run with both hands still, so the floor costs nothing near and keeps
//! the side-on LEDs
//! bright enough at arm's length); while the controller is not seen the intensity rises
//! towards an acquisition level (also when locked: a controller held at 20 near the face
//! is too dim to be found again at arm's length), and after
//! [`BrightnessConfig::idle_after_ns`] unseen a higher intensity is brought down to that
//! level, [`BrightnessConfig::lower`] per controller frame. The boost on brisk motion
//! ([`LedSync::report_acceleration`]) comes at most every
//! [`BrightnessConfig::boost_interval_ns`], never during a centring, and goes at most
//! [`BrightnessConfig::boost_above_good`] above the last intensity at which the LEDs were
//! seen in range (above the acquisition level before that).

use std::sync::{Arc, Mutex};

use codebrix_hmd_core::{CameraFrameKind, Hand};
pub use codebrix_hmd_wmr::controller::led::{FrameAnchor, LedControl, LedSyncSettings};

/// Nominal time between two first controller frames at 90 frames per second (one
/// room frame and two controller frames per cycle), nanoseconds.
pub const NOMINAL_CYCLE_NS: u64 = 33_333_333;

/// Where the cycles of one room frame and two controller frames are. At 90 frames per
/// second with controller frames on, the headset delivers one room frame followed by two
/// controller frames, in frame-counter order (measured on the hardware; see
/// `codebrix_hmd_wmr`'s camera module). The anchor the timesyncs count from is the exposure
/// middle of the first controller frame after a room frame.
#[derive(Debug, Clone, Copy, Default)]
struct Cadence {
    previous_kind: Option<CameraFrameKind>,
    /// The newest first controller frame: sequence, host exposure midpoint.
    last: Option<(u64, u64)>,
    period_ns: f64,
}

impl Cadence {
    /// Takes one frame set; returns the anchor when it is a first controller frame.
    fn note(&mut self, kind: CameraFrameKind, sequence: u64, host_midpoint_ns: u64) -> Option<FrameAnchor> {
        let previous = self.previous_kind.replace(kind);
        if kind != CameraFrameKind::ControllerTracking || previous != Some(CameraFrameKind::RoomTracking) {
            return None;
        }
        if self.period_ns <= 0.0 {
            self.period_ns = NOMINAL_CYCLE_NS as f64;
        }
        if let Some((seq, host)) = self.last {
            let frames = sequence.saturating_sub(seq);
            if frames > 0 && frames % 3 == 0 && host_midpoint_ns > host {
                let cycles = (frames / 3) as f64;
                let measured = (host_midpoint_ns - host) as f64 / cycles;
                // Only plausible measurements, slowly (exposure-midpoint estimates jitter).
                // The 2 % window and the 0.05 smoothing factor are CHOSEN values: they keep
                // the period near the nominal one while following the cycle as the host
                // clock measures it (a mis-counted or dropped frame cannot pull it away).
                if (measured - NOMINAL_CYCLE_NS as f64).abs() < 0.02 * NOMINAL_CYCLE_NS as f64 {
                    self.period_ns += (measured - self.period_ns) * 0.05;
                }
            }
        }
        self.last = Some((sequence, host_midpoint_ns));
        Some(FrameAnchor { host_ns: host_midpoint_ns, period_ns: self.period_ns.round() as u64 })
    }
}

/// Settings of the phase part of a [`HandLoop`] (see the module documentation). Values
/// marked "chosen" are this project's choices, set with the observations described where
/// one is described; none is a measured optimum. None of them comes from the reference
/// driver (Jan Schmidt's Monado branch has no phase loop: its offset is set by hand, a
/// debugging slider in 0.5 ms steps starting at 0). They depend on the pulse's shape
/// (plateau width, tail length) and so on the controller model: a sibling controller
/// with a different pulse would need them checked against its own `controllers.ledPulse`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhaseLoopConfig {
    /// Find and keep the phase at all (off: the offset stays as set).
    pub enabled: bool,
    /// The pulse period: one camera frame at 90 frames per second, microseconds (with LED
    /// train type 1 each controller pulses once per camera frame period, OBSERVED in the
    /// first session with the timesync, hands still; offsets are equivalent modulo this
    /// period).
    pub period_us: i64,
    /// Sweep step, microseconds (chosen: the first session with the timesync showed the
    /// LEDs fully lit over 1.5 ms at 400 us exposure, the stepped re-run over 1.75 ms; a
    /// 1.25 ms grid always has a point within 0.63 ms of the centre, so one step of a
    /// sweep lights them fully).
    pub step_us: i64,
    /// How long each sweep step is held, nanoseconds (chosen, 200 ms; not derived from a
    /// measurement: after the [`settle_ns`](Self::settle_ns) that are not used it leaves
    /// about 7 usable controller frames per step, and with the defaults a sweep visits
    /// its 7 probe offsets and returns home twice in 9 steps, about 1.8 s).
    pub dwell_ns: u64,
    /// After every this many sweep steps, one step goes back to the last good offset
    /// (0: never). Chosen, 3; not derived from a measurement.
    pub home_every: u32,
    /// Time without a sighting before a sweep starts once a sweep has run without a
    /// centring since, nanoseconds (chosen, 0.6 s; not derived from a measurement).
    pub acquire_after_ns: u64,
    /// Time without a sighting before the first sweep since the (re)start (at the start
    /// offset), or after a centring before the lock, nanoseconds (chosen, 3 s). The start
    /// offset lies on the plateau measured in the sessions with the corrected controller
    /// clock (see
    /// [`ControllerPositionConfig::led_offsets_us`](crate::controller_position::ControllerPositionConfig::led_offsets_us)),
    /// so a controller not seen at the start is most likely not in view yet: in one
    /// guided session both came into view 2.3 s after the start, by which time the sweep
    /// of an earlier loop, which started sooner, had walked their offsets away from where
    /// they would have been lit.
    pub first_acquire_after_ns: u64,
    /// Frames exposed within this time after a change are not used, nanoseconds (chosen,
    /// 80 ms). By the driver's send policy
    /// (`codebrix_hmd_wmr::controller::led::LedSyncDriver`: the packet goes with the next
    /// status report, at most one per 10 ms, and names a frame at least 10 ms ahead, so up
    /// to one 33.3 ms cycle later) a change reaches the LEDs within about 60 ms (inferred
    /// from that code); measured later, a change showed in the images 0 to 35 ms after the
    /// first timesync that carried it in all but one of 192 changes (one at 140 ms; see
    /// [`verify_max_frames`](Self::verify_max_frames)).
    pub settle_ns: u64,
    /// Centre after finding the LEDs (and when their brightness sags).
    pub centre: bool,
    /// Probe step of the centring, microseconds (chosen, 250 us: a sixth of the 1.5 ms lit
    /// plateau seen in the first session with the timesync, so that each edge is known to
    /// a quarter of a millisecond and the centre, half-way between them, to about an
    /// eighth).
    pub edge_step_us: i64,
    /// A probe whose brightness per LED is below this fraction of the brightest probe of
    /// the centring so far lies outside the lit plateau (chosen, 0.6; in the stepped re-run
    /// at intensity 120 the plateau's probes were within 5 % of each other, the partly lit
    /// ones 250 us outside it at 44 % and 79 %, the dim tail at 7 to 10 %).
    pub edge_fraction: f32,
    /// A side of the centring ends after this many probes in a row outside the plateau:
    /// dark ones on the earlier side, ones below [`edge_fraction`](Self::edge_fraction) of
    /// the brightest on the later side (chosen, 2: one stray probe, a hand turning away
    /// for a moment, does not end it).
    pub edge_probes: u32,
    /// Largest distance probed to each side, microseconds (chosen, 6.5 ms: the LEDs stay
    /// faintly visible for about 4.5 ms after the lit plateau (the dim tail, see the
    /// module documentation), so a controller first seen at the end of the tail is 4.5
    /// ms plus the plateau's width after the plateau's far edge).
    pub max_edge_us: i64,
    /// Controller frames in which the controller must be seen for one probe (chosen, 2;
    /// not derived from a measurement) ...
    pub probe_frames: u32,
    /// ... or this many (usable) frames at most; a probe that saw it in none reads 0
    /// (chosen, 6: 0.1 s; not derived from a measurement).
    pub probe_max_frames: u32,
    /// The origin, measured again after a probe that showed nothing (and the first probe
    /// at the origin), is given this many usable frames before the controller counts as
    /// out of view (chosen, 18: 0.3 s). In one guided session's start one of five
    /// abandoned start-up centrings came from a gap of four frames in which the tracker
    /// found no pose although the controller's LEDs were in the images (blob counts); the
    /// other four were the controller leaving the view (no blobs of it at all). An offset
    /// change itself showed in the frames 0 to 35 ms after the first timesync that
    /// carried it, whatever its size or direction (OBSERVED over two guided sessions, 192
    /// changes with the controller in view: 1250 us and larger jumps 0 to 21 ms, 250 us
    /// steps 0 to 22 ms, one at 140 ms), so a jump back to the origin needs no settling of
    /// its own beyond [`settle_ns`](Self::settle_ns).
    pub verify_max_frames: u32,
    /// A centring starts only once the controller has been seen in every usable frame
    /// for this long, nanoseconds (chosen, 0.25 s) ...
    pub centre_after_ns: u64,
    /// ... with at least this many LEDs matched in each (chosen, 8). In the guided
    /// session above, the start-up centrings that were abandoned began on sightings of 4
    /// to 7 LEDs of a controller just being raised (it left the view again within 0.2 to
    /// 0.6 s); the ones that succeeded began on 10 to 16.
    pub centre_min_leds: usize,
    /// A controller seen with any number of LEDs for this long, with no gap longer than
    /// [`centre_gap_ns`](Self::centre_gap_ns), is centred too, nanoseconds (chosen, 1 s).
    /// Without it the rule above deadlocked in a 69 s play session: the left controller's
    /// start offset lay on the edge of its lit plateau, it was seen steadily for the whole
    /// session with only 4 to 6 LEDs (partly lit, 1.0 to 1.2 px), never reached 8, and was
    /// never centred (nor swept: it was seen); every menu tap of it was refused for too
    /// few LEDs.
    pub centre_persist_ns: u64,
    /// See [`centre_persist_ns`](Self::centre_persist_ns), nanoseconds (chosen, 0.2 s).
    pub centre_gap_ns: u64,
    /// A controller found by a sweep at an offset other than the last LOCKED one with a
    /// mean peak below this is taken to be lit by the pulse's dim tail, not its plateau:
    /// the loop goes back to the locked offset instead of adopting the find (chosen, 90).
    /// OBSERVED in a play session in which a second player let the controllers hang out of
    /// view much of the time: the left, after 30 s out of view, swept and was found by the
    /// sweeps at -50, -1300 and +4811 us with mean peaks 21 to 37 at intensity 347, took
    /// each as its new home, and locked at +4811 us (peak 43, intensity 399) for the rest
    /// of the session, 8.6 ms from the -3800 us it had held for 7 minutes; finds on the
    /// plateau in this project's recordings had mean peaks of 140 to 250 (173 and 248 for
    /// that same left controller earlier and later in that session), the brightness loop
    /// keeping them at 60 to 140.
    pub dim_find_peak: f32,
    /// Seen for this long in all (while holding, on a centred offset: see the module
    /// documentation) locks the loop, nanoseconds (chosen, 1 s; not derived from a
    /// measurement).
    pub lock_after_ns: u64,
    /// A locked loop sweeps again only after this long without a sighting, nanoseconds
    /// (chosen, 30 s; not derived from a measurement; 0: never). In the play session
    /// described at [`dim_find_peak`](Self::dim_find_peak) it fired after a 30 s absence,
    /// and the sweep's finds in the dim tail led to that setting.
    pub relock_after_ns: u64,
    /// Re-centre when the followed controller's brightness per LED (distance taken out)
    /// stays below this fraction of its reference (chosen, 0.6, as
    /// [`edge_fraction`](Self::edge_fraction)) ...
    pub sag_fraction: f32,
    /// ... for this long, nanoseconds (chosen, 0.6 s; not derived from a measurement).
    /// A DEAD END: the earlier test (summed energy below 80 % for 300 ms) started
    /// centrings from the dim tail in a guided session whenever fewer LEDs faced the
    /// cameras or the brightness loop changed the intensity ...
    pub sag_for_ns: u64,
    /// ... counting only frames in which at least this many LEDs were matched (chosen, 8:
    /// with fewer the brightness per LED is dominated by which LEDs happen to face the
    /// cameras; in that guided session and in a 443 s play session the earlier loops
    /// re-centred on such frames dozens of times and walked off their plateau).
    pub sag_min_leds: usize,
    /// Once locked, a centring may move the offset by at most this much; a larger result
    /// is taken for a mis-measurement and the offset kept, microseconds (chosen, 750 us:
    /// the controller clock the timesyncs are written in wandered by at most 0.66 ms
    /// within each of two guided sessions, residuals of a straight-line fit to the
    /// replayed clock, so a real drift of the plateau is smaller than this).
    pub max_locked_shift_us: i64,
}

impl Default for PhaseLoopConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            period_us: 11_111,
            step_us: 1_250,
            dwell_ns: 200_000_000,
            home_every: 3,
            acquire_after_ns: 600_000_000,
            first_acquire_after_ns: 3_000_000_000,
            settle_ns: 80_000_000,
            centre: true,
            edge_step_us: 250,
            edge_fraction: 0.6,
            edge_probes: 2,
            max_edge_us: 6_500,
            probe_frames: 2,
            probe_max_frames: 6,
            verify_max_frames: 18,
            centre_after_ns: 250_000_000,
            centre_min_leds: 8,
            centre_persist_ns: 1_000_000_000,
            centre_gap_ns: 200_000_000,
            dim_find_peak: 90.0,
            lock_after_ns: 1_000_000_000,
            relock_after_ns: 30_000_000_000,
            sag_fraction: 0.6,
            sag_for_ns: 600_000_000,
            sag_min_leds: 8,
            max_locked_shift_us: 750,
        }
    }
}

/// Settings of the brightness part of a [`HandLoop`]. The defaults are this project's
/// choice, not measured optima (the peak limits 60 and 140 and the steps +6 and -2 were
/// chosen, not derived from a measurement); the reference's rule (mean peak below 30:
/// +10, above 70: -3; Jan Schmidt's Monado branch) remains in
/// [`LedControl::report_brightness`](codebrix_hmd_wmr::controller::led::LedControl::report_brightness).
/// "Peak" is a blob's brightest pixel in the 8-bit camera image (0 to 255), so the peak
/// limits depend on the cameras' exposure and gain for the controller frames as well as on
/// the LEDs; "intensity" is the LED drive value of the timesync report (1 to 399, no
/// unit). The steps apply per controller frame set observed (60 a second at 90 frames per
/// second).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrightnessConfig {
    /// Steer the intensity at all.
    pub enabled: bool,
    /// Mean matched peak below which the intensity rises ...
    pub low_peak: f32,
    /// ... by this much per controller frame.
    pub raise: u16,
    /// Mean matched peak above which the intensity falls (not below the floor for the
    /// distance) ...
    pub high_peak: f32,
    /// ... by this much per controller frame.
    pub lower: u16,
    /// Lowest intensity (chosen, 20: in the first session with the timesync, hands still
    /// at half a metre, exposure 400 us, gain 24, intensity 1 still gave peaks around 67,
    /// but fewer of the side-on LEDs than 20 and more did).
    pub min_intensity: u16,
    /// Highest intensity (399, the protocol's largest, as the reference clamps it).
    pub max_intensity: u16,
    /// While the controller is not seen the intensity rises towards this level; after
    /// [`idle_after_ns`](Self::idle_after_ns) unseen a higher one is lowered to it, by
    /// [`lower`](Self::lower) per controller frame (chosen, 120: the start intensity, at
    /// which every session's start found the controllers).
    pub acquire_intensity: u16,
    /// Unseen this long, a controller at a higher intensity is brought down to
    /// [`acquire_intensity`](Self::acquire_intensity), nanoseconds (chosen, 5 s). That
    /// level finds controllers coming back at arm's length (every session's start was
    /// found at it, one at 0.65 m with mean peaks over 200), and the brightness loop
    /// raises it again from the first sighting. A DEAD END: without this, an unseen
    /// controller kept whatever it had: in a play session where a second player let the
    /// controllers hang at their sides out of view about half the time, the left spent
    /// 322 of its 424 unseen seconds at intensity 300 to 399 and the right 98 of 464 (in
    /// a session with the controllers held up, both spent 79 to 84 % of the time at 120
    /// to 199 and none at 300 or more). A high LED drive costs battery: the controllers'
    /// battery readings fell under it in those sessions.
    pub idle_after_ns: u64,
    /// The boost on brisk motion goes at most this far above the last intensity at
    /// which the LEDs were seen in range (or above [`acquire_intensity`](Self::acquire_intensity)
    /// before that) (chosen, 60; not derived from a measurement).
    pub boost_above_good: u16,
    /// At most one boost per this long, nanoseconds (chosen, 100 ms: the reference's boost
    /// came with every motion report, 200 a second; in a guided session with fast hands
    /// that took the right controller from 180 to 370 in 0.7 s while it was being
    /// centred, at accelerations of only 20.0 to 22.4 m/s^2).
    pub boost_interval_ns: u64,
    /// The intensity is not lowered below this at [`floor_distance_m`](Self::floor_distance_m)
    /// from the head ...
    pub floor_intensity: u16,
    /// ... and below `floor_intensity * (distance / floor_distance_m)^2` at other
    /// distances, metres (the light a camera gets from an LED falls with the square of
    /// the distance). Chosen (60 at 0.35 m) from the stepped re-run with both hands still at
    /// about 0.33 m: at intensity 60 the matched LEDs' energy was 2.7 times that at 20
    /// (1605 against 597 per LED on the left), with 16 LEDs matched at every intensity from
    /// 20 to 399; at twice the distance 20 leaves a quarter of that, which is about the dim
    /// tail's level, while 60 scaled by four (240) keeps it. Without a floor the loop drove
    /// the intensity to 20 for near, still hands, and the left controller in a 443 s play
    /// session (hands 50 to 65 cm away) spent long stretches at 20 to 40 with 5 to 8 LEDs
    /// per pose.
    pub floor_distance_m: f32,
}

impl Default for BrightnessConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            low_peak: 60.0,
            raise: 6,
            high_peak: 140.0,
            lower: 2,
            min_intensity: 20,
            max_intensity: 399,
            acquire_intensity: 120,
            idle_after_ns: 5_000_000_000,
            boost_above_good: 60,
            boost_interval_ns: 100_000_000,
            floor_intensity: 60,
            floor_distance_m: 0.35,
        }
    }
}

impl BrightnessConfig {
    /// The lowest intensity the brightness loop sets for a controller `distance_m` from
    /// the head (see [`floor_distance_m`](Self::floor_distance_m)).
    pub fn floor_at(&self, distance_m: f32) -> u16 {
        let scale = (distance_m / self.floor_distance_m.max(0.05)).powi(2);
        ((f32::from(self.floor_intensity) * scale).round() as u16).clamp(self.min_intensity, self.max_intensity)
    }
}

/// What the tracker saw of one controller in one controller frame set.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LedObservation {
    /// Host time of the middle of the frames' exposure, nanoseconds.
    pub host_ns: u64,
    /// A pose was found among this controller's LEDs.
    pub seen: bool,
    /// LEDs matched.
    pub matched: usize,
    /// Mean peak of the matched blobs (0 to 255).
    pub mean_peak: f32,
    /// Summed energy of the matched blobs.
    pub energy: f32,
    /// Distance of the pose from the head, metres (0: not known).
    pub distance_m: f32,
}

/// Where a [`HandLoop`]'s phase stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PhaseState {
    /// Holding the offset.
    Hold,
    /// Stepping through the period (step number).
    Sweep(u32),
    /// Probing for the edges of the lit plateau.
    Centre,
}

#[derive(Debug, Clone, PartialEq)]
struct Centring {
    /// The offset found (the probes' origin).
    origin_us: i64,
    /// The offset before the centring began (kept when a locked loop's result is
    /// rejected).
    before_us: i64,
    /// Current side (-1 first, then +1) and distance, microseconds (0: the origin).
    side: i64,
    distance_us: i64,
    /// Every probe so far: signed distance from the origin, brightness per LED.
    probes: Vec<(i64, f32)>,
    /// The brightest probe so far.
    max: f32,
    /// Probes in a row below the edge on this side.
    below: u32,
    /// Set while the origin is measured again after a probe that showed nothing: the
    /// side, distance and count of outside probes to go on with if it is seen there.
    verifying: Option<(i64, i64, u32)>,
    /// This probe: usable frames, frames seen, summed brightness per LED.
    frames: u32,
    seen: u32,
    sum: f32,
}

/// One entry of a loop's timeline ([`LedSync::set_timeline`]): what changed in one
/// observation (or by a boost, a restart, a note), the loop's state after it, and the
/// measurement that caused it. Live commands write these to `NAME-sync.txt` beside the
/// recording ([`crate::sync_timeline`]).
#[derive(Debug, Clone, PartialEq)]
pub struct SyncEvent {
    /// Host time (`CLOCK_MONOTONIC` ns) at which the loop acted.
    pub host_ns: u64,
    /// The hand.
    pub hand: Hand,
    /// What changed, comma-separated (`offset`, `intensity`, `state`, `lock`,
    /// `unlock`, `sweep`, `centred`, `boost`, `restart`, `note`).
    pub what: String,
    /// The phase state after the change.
    pub state: PhaseState,
    /// Locked after the change.
    pub locked: bool,
    /// Offset and intensity after the change.
    pub offset_us: i64,
    /// Intensity after the change.
    pub intensity: u16,
    /// The offset known to light the LEDs, after the change.
    pub good_us: Option<i64>,
    /// Sweeps started and centrings finished so far.
    pub sweeps: u32,
    /// Centrings finished so far.
    pub centrings: u32,
    /// The observation that caused it (`None` for boosts, restarts and notes).
    pub observation: Option<LedObservation>,
    /// The followed controller's reference energy (sag test), if any.
    pub reference_energy: Option<f32>,
    /// Why, in words (with the numbers that decided it).
    pub why: String,
}

impl PhaseState {
    /// A short name for logs (`hold`, `sweep3`, `centre`).
    pub fn name(&self) -> String {
        match self {
            PhaseState::Hold => "hold".into(),
            PhaseState::Sweep(k) => format!("sweep{k}"),
            PhaseState::Centre => "centre".into(),
        }
    }
}

impl SyncEvent {
    /// The event as one line of `NAME-sync.txt` (see [`crate::sync_timeline`] for the
    /// format).
    pub fn line(&self) -> String {
        let hand = match self.hand {
            Hand::Left => "Left",
            Hand::Right => "Right",
        };
        let mut s = format!(
            "{} {hand} {} state={} locked={} offset_us={} intensity={} good_us={} sweeps={} centrings={}",
            self.host_ns,
            if self.what.is_empty() { "-" } else { &self.what },
            self.state.name(),
            u8::from(self.locked),
            self.offset_us,
            self.intensity,
            self.good_us.map_or("-".to_string(), |g| g.to_string()),
            self.sweeps,
            self.centrings
        );
        if let Some(o) = &self.observation {
            s += &format!(" | frame_ns={} seen={} leds={} peak={:.0} energy={:.0}", o.host_ns, u8::from(o.seen), o.matched, o.mean_peak, o.energy);
        }
        if let Some(r) = self.reference_energy {
            s += &format!(" ref={r:.0}");
        }
        if !self.why.is_empty() {
            s += " | ";
            s += &self.why;
        }
        s
    }
}

/// Most timeline events kept between two [`LedSync::take_events`] calls (beyond it the
/// oldest are dropped and counted; a live command drains them every 100 ms, so this is
/// only reached when nobody drains).
const MAX_TIMELINE_EVENTS: usize = 100_000;

/// The loop of one hand: phase and brightness (see the module documentation).
#[derive(Debug, Clone)]
pub struct HandLoop {
    phase: PhaseLoopConfig,
    brightness: BrightnessConfig,
    state: PhaseState,
    /// The offset known to light the LEDs, microseconds.
    good_us: Option<i64>,
    /// The offset last LOCKED: sweeps start there and come back to it, and dim finds
    /// elsewhere return to it. Kept over unlocks (a locked loop sweeps after
    /// [`PhaseLoopConfig::relock_after_ns`] unseen; the controller's pulse timing did not
    /// change while it ran in any recording); forgotten at a controller restart, which is
    /// a fresh start ([`HandLoop::restart`]), although in one play session a controller
    /// restarted after its link dropped was found back at its old locked offset.
    locked_us: Option<i64>,
    /// The offset held now comes from a completed centring or is the locked one: only
    /// then may the loop lock (a lock must hold the plateau's centre).
    centred_here: bool,
    /// The offset and intensity of the first observation (the configured start), for a
    /// fresh start when the controller reconnects.
    start_settings: Option<(i64, u16)>,
    /// Centrings and sweeps since the last (re)start (the loop's decisions use these; the
    /// totals `centrings` and `sweeps` are for the summary).
    fresh_centrings: u32,
    fresh_sweeps: u32,
    /// When the offset last changed (host ns).
    changed_ns: u64,
    last_seen_ns: Option<u64>,
    step_started_ns: u64,
    centring: Option<Centring>,
    /// Brightness per LED (distance taken out) of the followed controller, the intensity
    /// it was measured at, and since when it sags.
    reference_energy: Option<(f32, u16)>,
    sag_since: Option<u64>,
    /// Locked (see the module documentation), and the time seen while holding since
    /// the last unlock, nanoseconds.
    locked: bool,
    seen_ns: u64,
    last_observed_ns: Option<u64>,
    /// The last intensity at which the LEDs were seen in range.
    good_intensity: Option<u16>,
    /// The newest distance of the controller from the head, metres.
    distance_m: Option<f32>,
    /// When the last boost was applied (host ns).
    last_boost_ns: Option<u64>,
    /// Since when the controller has been seen with enough LEDs in every usable frame
    /// (for [`PhaseLoopConfig::centre_after_ns`]).
    steady_since: Option<u64>,
    /// Since when it has been seen at all without a gap longer than
    /// [`PhaseLoopConfig::centre_gap_ns`] (for [`PhaseLoopConfig::centre_persist_ns`]).
    persist_since: Option<u64>,
    /// Counters.
    sweeps: u32,
    centrings: u32,
    /// The hand (for the timeline).
    hand: Hand,
    /// The timeline, when kept ([`LedSync::set_timeline`]), and events dropped from it.
    timeline: Option<Vec<SyncEvent>>,
    timeline_dropped: u64,
    /// Why the phase or brightness step changed something (for the timeline).
    why: String,
}

/// Counters of a [`HandLoop`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandLoopStatus {
    /// The phase state.
    pub state: PhaseState,
    /// The offset known to light the LEDs, microseconds.
    pub good_offset_us: Option<i64>,
    /// Sweeps started.
    pub sweeps: u32,
    /// Centrings finished.
    pub centrings: u32,
    /// Locked: the offset is held while the controller is not seen.
    pub locked: bool,
}

fn wrap_us(offset: i64, period: i64) -> i64 {
    // Into [-period/2, period/2).
    (offset + period / 2).rem_euclid(period) - period / 2
}

// The measured light of one LED pulse against the exposure's position is a fact of the
// controller model: its headset profile's `controllers.ledPulse`
// (`codebrix_hmd_profile::PulseModel`). For the Samsung HMD Odyssey (2017) controllers
// with LED train type 1 (MEASURED, see the module documentation): the re-run that steps the
// offset with both hands still, intensity 120, exposure 400 us, both controllers alike,
// gave the plateau (energies within 5 % over about
// 1.75 ms: modelled as 1.0 within 0.875 ms of the centre), the partly lit steps 250 us
// outside it (79 % before, 44 % after) and the dim tail (7 to 10 % of the plateau:
// modelled as 9 %); 0.75 ms before the plateau the LEDs were dark (1 of 48 frames lit;
// modelled as a straight rise over 0.75 ms from 1.625 ms before the centre); after it the
// energy falls steeply (modelled as a straight fall to the tail over 0.5 ms). How long the
// tail lasts is known only roughly: a guided session with fast hands (intensity 300 to 399)
// still found poses about 4.5 ms after the plateau; the model ends it 4.5 ms after the
// plateau's centre (the profile's points: [-1625, 0], [-875, 1], [875, 1], [1375, 0.09],
// [4500, 0.09], microseconds from the centre against the plateau's level). The
// model is a function of the exposure's position, as the sweeps measured it, not of the
// instantaneous light; a caller integrating it over a longer exposure widens its edges by
// that exposure. It is used by this module's tests, the scripted-session tests of
// `led_session` and `hmd-tool led-sync-shadow` (all from the profile), so that all of them
// simulate the same hardware; live tracking never uses it.

impl HandLoop {
    /// A loop with these settings.
    pub fn new(phase: PhaseLoopConfig, brightness: BrightnessConfig) -> Self {
        Self {
            phase,
            brightness,
            state: PhaseState::Hold,
            good_us: None,
            locked_us: None,
            centred_here: false,
            start_settings: None,
            fresh_centrings: 0,
            fresh_sweeps: 0,
            changed_ns: 0,
            last_seen_ns: None,
            step_started_ns: 0,
            centring: None,
            reference_energy: None,
            sag_since: None,
            locked: false,
            seen_ns: 0,
            last_observed_ns: None,
            good_intensity: None,
            distance_m: None,
            last_boost_ns: None,
            steady_since: None,
            persist_since: None,
            sweeps: 0,
            centrings: 0,
            hand: Hand::Left,
            timeline: None,
            timeline_dropped: 0,
            why: String::new(),
        }
    }

    /// The same loop, its timeline entries labelled with `hand`.
    pub fn for_hand(self, hand: Hand) -> Self {
        Self { hand, ..self }
    }

    /// Keeps a timeline of every change from now on (or stops keeping it).
    pub fn set_timeline(&mut self, keep: bool) {
        if keep {
            self.timeline.get_or_insert_with(Vec::new);
        } else {
            self.timeline = None;
        }
    }

    /// Takes the timeline events kept since the last call, and how many were dropped
    /// because nobody took them.
    pub fn take_events(&mut self) -> (Vec<SyncEvent>, u64) {
        let dropped = std::mem::take(&mut self.timeline_dropped);
        (self.timeline.as_mut().map(std::mem::take).unwrap_or_default(), dropped)
    }

    /// Adds one event to the timeline (when kept).
    fn record(&mut self, host_ns: u64, what: String, settings: &LedSyncSettings, observation: Option<LedObservation>, why: String) {
        let event = SyncEvent {
            host_ns,
            hand: self.hand,
            what,
            state: self.state,
            locked: self.locked,
            offset_us: settings.offset_us,
            intensity: settings.intensity,
            good_us: self.good_us,
            sweeps: self.sweeps,
            centrings: self.centrings,
            observation,
            reference_energy: self.reference_energy.map(|r| r.0),
            why,
        };
        if let Some(t) = self.timeline.as_mut() {
            if t.len() >= MAX_TIMELINE_EVENTS {
                t.remove(0);
                self.timeline_dropped += 1;
            }
            t.push(event);
        }
    }

    /// Records a note in the timeline (a scripted change of the settings, say).
    pub fn note(&mut self, host_ns: u64, settings: &LedSyncSettings, text: &str) {
        if self.timeline.is_some() {
            self.record(host_ns, "note".into(), settings, None, text.to_string());
        }
    }

    /// Switches the phase and the brightness parts on or off (a scripted measurement
    /// holds the settings it sets).
    pub fn set_enabled(&mut self, phase: bool, brightness: bool) {
        self.phase.enabled = phase;
        self.brightness.enabled = brightness;
    }

    /// Where it stands.
    pub fn status(&self) -> HandLoopStatus {
        HandLoopStatus { state: self.state, good_offset_us: self.good_us, sweeps: self.sweeps, centrings: self.centrings, locked: self.locked }
    }

    /// The controller (re)started (switched on again, or its link dropped and came back:
    /// its clock is new): exactly a fresh start. The start offset and intensity
    /// (the first observation's, returned for the caller to apply), no lock, no good or
    /// locked offset, no centring done, no brightness reference: it is centred on its
    /// plateau before it can lock again. The counters sweeps and centrings are kept for
    /// the summary only. (A DEAD END: an earlier form reset the lock state but kept the
    /// last good offset, the centring count and the intensity: in a play session the left,
    /// whose Bluetooth link dropped, came back 22 s later holding the old offset at
    /// intensity 148 with its old centring counted, so that a lock no longer needed a
    /// centring of its own.)
    pub fn restart(&mut self) -> Option<(i64, u16)> {
        self.state = PhaseState::Hold;
        self.locked = false;
        self.seen_ns = 0;
        self.last_observed_ns = None;
        self.last_seen_ns = None;
        self.changed_ns = 0;
        self.step_started_ns = 0;
        self.centring = None;
        self.reference_energy = None;
        self.sag_since = None;
        self.good_us = None;
        self.locked_us = None;
        self.centred_here = false;
        self.good_intensity = None;
        self.distance_m = None;
        self.last_boost_ns = None;
        self.steady_since = None;
        self.persist_since = None;
        self.fresh_centrings = 0;
        self.fresh_sweeps = 0;
        self.start_settings
    }

    /// The wearer activated the controller (its menu tap, see
    /// `crate::controllers`' menu button alignment rule): what the loop measured of its
    /// brightness while it dangled (the sag test's reference, the steady-view timer) is
    /// dropped. The pulse timing (offset, lock, centrings) and the intensity are kept:
    /// they are about the controller's clock and LEDs, not about where it was, and in a
    /// guided session with the present loop the offsets locked during the start never
    /// moved again.
    pub fn activated(&mut self) {
        self.reference_energy = None;
        self.sag_since = None;
        self.steady_since = None;
        self.persist_since = None;
    }

    fn set_offset(&mut self, settings: &mut LedSyncSettings, offset_us: i64, now: u64) {
        let o = wrap_us(offset_us, self.phase.period_us);
        if o != settings.offset_us {
            settings.offset_us = o;
            self.changed_ns = now;
        }
    }

    /// The brightness per matched LED of an observation with the distance taken out
    /// (energy per LED times the squared distance in metres; the energy per LED alone
    /// when the distance is not known): what the phase decisions compare, so that
    /// neither the number of LEDs facing the cameras nor the hand's distance passes for
    /// a change of phase.
    fn brightness_per_led(obs: &LedObservation) -> f32 {
        if obs.matched == 0 {
            return 0.0;
        }
        let per_led = obs.energy / obs.matched as f32;
        if obs.distance_m > 0.05 { per_led * obs.distance_m * obs.distance_m } else { per_led }
    }

    /// Takes one observation of a controller frame set; changes `settings` (offset,
    /// intensity) as needed. `now_ns` is the host time now (offset changes count
    /// from it).
    pub fn observe(&mut self, settings: &mut LedSyncSettings, obs: &LedObservation, now_ns: u64) {
        let before = (self.state, self.locked, settings.offset_us, settings.intensity, self.sweeps, self.centrings);
        self.why.clear();
        self.observe_inner(settings, obs, now_ns);
        if self.timeline.is_some() {
            let after = (self.state, self.locked, settings.offset_us, settings.intensity, self.sweeps, self.centrings);
            if after != before {
                let mut what = Vec::new();
                if after.2 != before.2 {
                    what.push("offset");
                }
                if after.3 != before.3 {
                    what.push("intensity");
                }
                if after.0 != before.0 {
                    what.push("state");
                }
                if after.1 && !before.1 {
                    what.push("lock");
                }
                if before.1 && !after.1 {
                    what.push("unlock");
                }
                if after.4 != before.4 {
                    what.push("sweep");
                }
                if after.5 != before.5 {
                    what.push("centred");
                }
                let why = std::mem::take(&mut self.why);
                self.record(now_ns, what.join(","), settings, Some(*obs), why);
            }
        }
    }

    /// Notes why something changed (for the timeline).
    fn because(&mut self, text: impl AsRef<str>) {
        if self.timeline.is_some() {
            if !self.why.is_empty() {
                self.why.push_str("; ");
            }
            self.why.push_str(text.as_ref());
        }
    }

    fn observe_inner(&mut self, settings: &mut LedSyncSettings, obs: &LedObservation, now_ns: u64) {
        let start_of_life = self.last_seen_ns.is_none() && self.changed_ns == 0;
        self.start_settings.get_or_insert((settings.offset_us, settings.intensity));
        if start_of_life {
            self.changed_ns = now_ns;
            self.step_started_ns = now_ns;
        }
        // Frames exposed before the last change had settled still show the old offset.
        let valid = obs.host_ns >= self.changed_ns + self.phase.settle_ns;
        let seen = valid && obs.seen;
        let since_last = self.last_observed_ns.map_or(0, |t| now_ns.saturating_sub(t).min(50_000_000));
        self.last_observed_ns = Some(now_ns);
        if valid {
            if seen && obs.matched >= self.phase.centre_min_leds {
                self.steady_since.get_or_insert(now_ns);
            } else {
                self.steady_since = None;
            }
            if seen {
                self.persist_since.get_or_insert(now_ns);
            } else if self.last_seen_ns.is_none_or(|t| now_ns.saturating_sub(t) > self.phase.centre_gap_ns) {
                self.persist_since = None;
            }
        }
        if seen {
            self.last_seen_ns = Some(now_ns);
            if obs.distance_m > 0.05 {
                self.distance_m = Some(obs.distance_m);
            }
            if self.state == PhaseState::Hold {
                self.seen_ns += since_last;
                // (Only after a centring: a lock must hold the plateau's centre, not the
                // first offset that showed the LEDs, which may be in the dim tail.)
                // And on the plateau: centred here (a completed centring, or the offset
                // locked before), and lit brightly enough to be the plateau.
                let centred = (self.fresh_centrings > 0 && self.centred_here) || !self.phase.centre;
                if self.seen_ns >= self.phase.lock_after_ns && centred && !self.locked && obs.mean_peak >= self.brightness.low_peak {
                    self.locked = true;
                    self.locked_us = Some(settings.offset_us);
                    self.because(format!("seen {:.2} s in all while holding: locked", self.seen_ns as f64 * 1e-9));
                }
            }
        }
        if self.phase.enabled {
            self.phase_step(settings, obs, seen, valid, now_ns);
        }
        if self.brightness.enabled && settings.auto_intensity && self.state != PhaseState::Centre {
            self.brightness_step(settings, obs, seen, valid);
        }
    }

    /// The brightness loop (held while a centring measures).
    fn brightness_step(&mut self, settings: &mut LedSyncSettings, obs: &LedObservation, seen: bool, valid: bool) {
        let b = self.brightness;
        let i = settings.intensity;
        let floor = self.distance_m.map_or(b.floor_intensity.clamp(b.min_intensity, b.max_intensity), |d| b.floor_at(d));
        if seen && (b.low_peak..=b.high_peak).contains(&obs.mean_peak) {
            self.good_intensity = Some(i);
        }
        let (target, text) = if seen {
            if obs.mean_peak < b.low_peak {
                ((i + b.raise).min(b.max_intensity), format!("mean peak {:.0} below {:.0}: intensity up", obs.mean_peak, b.low_peak))
            } else if i < floor {
                ((i + b.raise).min(floor), format!("below the floor {floor} for {:.2} m: intensity up", self.distance_m.unwrap_or(0.0)))
            } else if obs.mean_peak > b.high_peak {
                (i.saturating_sub(b.lower).max(floor), format!("mean peak {:.0} above {:.0}: intensity down (floor {floor})", obs.mean_peak, b.high_peak))
            } else {
                (i, String::new())
            }
        } else if valid && i > b.acquire_intensity && self.last_seen_ns.is_none_or(|t| obs.host_ns.saturating_sub(t) >= b.idle_after_ns) && self.last_seen_ns.is_some() {
            // Unseen for a while (hanging at the side, out of view): back to the
            // acquisition level, not to save the search but the batteries. (KNOWN, harmless:
            // `last_seen_ns` holds the PROCESSING time of the last observation, `obs.host_ns`
            // an exposure time about 25 ms earlier, so the idle time is measured short by that
            // much - nothing against `idle_after_ns`'s seconds; kept as it runs on the headset.)
            ((i.saturating_sub(b.lower)).max(b.acquire_intensity), format!("not seen for {:.0} s: intensity down to {}", b.idle_after_ns as f64 * 1e-9, b.acquire_intensity))
        } else if valid && i < b.acquire_intensity {
            // Not seen (hidden, out of view, too dim to find): towards the acquisition
            // level, locked or not. (Holding it while locked kept the left controller of
            // a play session at 20 to 40, too dim to be found again at arm's length.)
            ((i + b.raise).min(b.acquire_intensity), format!("not seen: intensity towards {}", b.acquire_intensity))
        } else {
            (i, String::new())
        };
        settings.intensity = target.clamp(b.min_intensity.max(1), b.max_intensity.min(399));
        if settings.intensity != i {
            self.because(text);
        }
    }

    /// The boost on brisk motion (see [`LedSync::report_acceleration`]): returns the new
    /// intensity and the cap that bounded it, or `None` when no boost applies.
    fn boost(&mut self, settings: &LedSyncSettings, host_ns: u64) -> Option<(u16, u16)> {
        if self.state == PhaseState::Centre {
            // (A centring compares brightnesses: the intensity must not change meanwhile.
            // In a guided session with fast hands, boosts during the start's centring took
            // the right controller from 180 to 370.)
            return None;
        }
        if self.last_boost_ns.is_some_and(|t| host_ns.saturating_sub(t) < self.brightness.boost_interval_ns) {
            return None;
        }
        let cap = self.boost_cap();
        let raised = (settings.intensity + 10).min(cap).min(399);
        if raised <= settings.intensity {
            return None;
        }
        self.last_boost_ns = Some(host_ns);
        Some((raised, cap))
    }

    fn phase_step(&mut self, settings: &mut LedSyncSettings, obs: &LedObservation, seen: bool, valid: bool, now: u64) {
        let p = self.phase;
        match self.state {
            PhaseState::Hold => {
                if seen {
                    // Not yet centred since the (re)start (first seen, or seen again after a
                    // centring was abandoned because the controller left the view): centre,
                    // once the view is steady (see `PhaseLoopConfig::centre_after_ns` and
                    // `centre_persist_ns`). Otherwise the sag test.
                    let steady = self.steady_since.is_some_and(|t| now.saturating_sub(t) >= p.centre_after_ns)
                        || self.persist_since.is_some_and(|t| now.saturating_sub(t) >= p.centre_persist_ns);
                    if self.good_us.is_none() || (p.centre && self.fresh_centrings == 0) {
                        self.good_us = Some(settings.offset_us);
                        if p.centre && !steady {
                            // (Waiting for a steady view before centring.)
                            return;
                        }
                        if p.centre {
                            self.because("seen, not yet centred: centring");
                            self.begin_centring(settings.offset_us, now);
                            return;
                        }
                    }
                    self.sag_test(settings, obs, now);
                    return;
                }
                let unseen_for = now.saturating_sub(self.last_seen_ns.unwrap_or(self.changed_ns.min(self.step_started_ns)));
                let after = if self.locked {
                    p.relock_after_ns
                } else if self.fresh_sweeps == 0 || self.fresh_centrings > 0 {
                    // Still at the start offset (never swept), or centred on its plateau but
                    // not yet locked: the offset is most likely right and the controller only
                    // out of view (in a replay of a guided session with the 0.6 s wait here,
                    // the left, seen in the first second and then out of view, swept after
                    // 0.6 s and was found in the dim tail).
                    p.first_acquire_after_ns
                } else {
                    p.acquire_after_ns
                };
                if after > 0 && unseen_for >= after {
                    // (A locked loop gets here only after a very long time unseen: the lock
                    // may have been on a false sighting.)
                    self.because(format!("not seen for {:.2} s: sweeping", unseen_for as f64 * 1e-9));
                    self.locked = false;
                    self.seen_ns = 0;
                    self.state = PhaseState::Sweep(0);
                    self.sweeps += 1;
                    self.fresh_sweeps += 1;
                    self.step_started_ns = now;
                    self.reference_energy = None;
                    // (The sweep is centred on the offset locked last, if any: it held the
                    // plateau before, and finds elsewhere must not move the sweep's home.)
                    let first = self.locked_us.or(self.good_us).unwrap_or(settings.offset_us);
                    self.good_us = Some(first);
                    self.centred_here = self.locked_us == Some(first);
                    self.set_offset(settings, first + p.step_us, now);
                    // (Step 0 is the first probe after the good offset.)
                }
            }
            PhaseState::Sweep(k) => {
                if seen {
                    // Found elsewhere than the locked offset but only dimly: the pulse's
                    // tail lights it there; go back to the locked offset and hold it.
                    if let Some(home) = self.locked_us
                        && home != settings.offset_us
                        && obs.mean_peak < p.dim_find_peak
                    {
                        self.because(format!("seen dimly (mean peak {:.0} below {:.0}) {:+} us from the locked offset: the pulse's tail; back to the locked offset", obs.mean_peak, p.dim_find_peak, settings.offset_us - home));
                        self.good_us = Some(home);
                        self.centred_here = true;
                        self.state = PhaseState::Hold;
                        self.seen_ns = 0;
                        self.reference_energy = None;
                        self.set_offset(settings, home, now);
                        return;
                    }
                    // Found back at the known offset (it was only out of view): hold it;
                    // found elsewhere: centre on the new one.
                    let known = self.good_us == Some(settings.offset_us);
                    if !known {
                        self.centred_here = false;
                    }
                    if !known {
                        self.seen_ns = 0;
                    }
                    self.good_us = Some(settings.offset_us);
                    self.state = PhaseState::Hold;
                    self.reference_energy = None;
                    if p.centre && !known {
                        self.because("found by the sweep: centring");
                        self.begin_centring(settings.offset_us, now);
                    } else {
                        self.because("found back at the known offset");
                    }
                    return;
                }
                if now.saturating_sub(self.step_started_ns) < p.dwell_ns {
                    return;
                }
                let k = k + 1;
                self.state = PhaseState::Sweep(k);
                self.step_started_ns = now;
                let good = self.good_us.unwrap_or(settings.offset_us);
                let steps = (p.period_us / p.step_us.max(1)).max(2);
                let home = p.home_every > 0 && k % (p.home_every + 1) == p.home_every;
                let target = if home {
                    good
                } else {
                    // Probes so far (homes left out), alternately after and before the
                    // last good offset, farther and farther (a phase that drifted off is
                    // found first), cycling through the period.
                    let probe = i64::from(k - if p.home_every > 0 { k / (p.home_every + 1) } else { 0 }) % (steps - 1);
                    let distance = probe / 2 + 1;
                    good + if probe % 2 == 0 { distance } else { -distance } * p.step_us
                };
                self.set_offset(settings, target, now);
            }
            PhaseState::Centre => {
                if valid {
                    self.centring_step(settings, obs, now);
                }
            }
        }
    }

    /// The sag test while following (see [`PhaseLoopConfig::sag_fraction`]).
    fn sag_test(&mut self, settings: &LedSyncSettings, obs: &LedObservation, now: u64) {
        let p = self.phase;
        if obs.matched < p.sag_min_leds {
            return;
        }
        let value = Self::brightness_per_led(obs);
        match self.reference_energy {
            // A new reference: none yet, or the intensity changed since it was taken (the
            // brightness loop's own changes are no sign of a phase drift; in a guided
            // session with an earlier loop the left's intensity fell from 343 to 31 within
            // 2.6 s and the loop took the falling energy for a drift). Outside a sag the
            // reference follows the brightness slowly (2 % per frame, CHOSEN), so that slow
            // changes move the reference instead of adding up to a sag.
            None => self.reference_energy = Some((value, settings.intensity)),
            Some((_, at)) if at != settings.intensity => {
                self.reference_energy = Some((value, settings.intensity));
                self.sag_since = None;
            }
            Some((r, at)) if value < p.sag_fraction * r => {
                let since = *self.sag_since.get_or_insert(now);
                if p.centre && now.saturating_sub(since) >= p.sag_for_ns {
                    self.sag_since = None;
                    self.because(format!("brightness per LED {value:.0} below {:.0} % of {r:.0} for {:.2} s (intensity {at}): centring", 100.0 * p.sag_fraction, p.sag_for_ns as f64 * 1e-9));
                    self.begin_centring(settings.offset_us, now);
                }
            }
            Some((r, at)) => {
                self.sag_since = None;
                self.reference_energy = Some((r + 0.02 * (value - r), at));
            }
        }
    }

    /// One usable frame of a centring (see the module documentation).
    fn centring_step(&mut self, settings: &mut LedSyncSettings, obs: &LedObservation, now: u64) {
        let p = self.phase;
        let Some(mut c) = self.centring.take() else {
            self.state = PhaseState::Hold;
            return;
        };
        c.frames += 1;
        if obs.seen {
            c.seen += 1;
            c.sum += Self::brightness_per_led(obs);
        }
        let at_origin = c.verifying.is_some() || c.distance_us == 0;
        let max_frames = if at_origin { p.verify_max_frames } else { p.probe_max_frames };
        if c.seen < p.probe_frames && c.frames < max_frames {
            self.centring = Some(c);
            return;
        }
        let value = if c.seen > 0 { c.sum / c.seen as f32 } else { 0.0 };
        let at = if c.verifying.is_some() { 0 } else { c.side * c.distance_us };
        c.probes.push((at, value));
        c.frames = 0;
        c.seen = 0;
        c.sum = 0.0;
        if let Some((side, distance, below)) = c.verifying.take() {
            // The origin measured again after a probe that showed nothing.
            if value <= 0.0 {
                // Nothing at the origin either: the controller left the view (or turned
                // away); its probes say nothing about the phase. (In a replay of a guided
                // session without this check, a hand leaving the view during the start's
                // centring passed for the plateau's dark edge, and the loop locked 3.8 ms
                // into the dim tail.)
                self.because("not seen at the origin again: out of view, centring abandoned");
                self.state = PhaseState::Hold;
                self.set_offset(settings, c.before_us, now);
                return;
            }
            // Seen at the origin: the probe was dark indeed.
            c.side = side;
            c.distance_us = distance;
            c.below = below;
            self.advance_centring(settings, c, now);
            return;
        }
        if c.distance_us == 0 {
            if value <= 0.0 {
                // Lost it again at the origin: back to holding (and sweeping if it stays
                // unseen).
                self.because("not seen at the origin: centring abandoned");
                self.state = PhaseState::Hold;
                self.set_offset(settings, c.before_us, now);
                return;
            }
            c.max = value;
            c.side = -1;
            c.distance_us = p.edge_step_us;
            self.set_offset(settings, c.origin_us + c.side * c.distance_us, now);
            self.centring = Some(c);
            return;
        }
        c.max = c.max.max(value);
        if value <= 0.0 {
            // Dark, or out of view: the origin is measured again to tell which.
            c.verifying = Some((c.side, c.distance_us, c.below + 1));
            self.set_offset(settings, c.origin_us, now);
            self.centring = Some(c);
            return;
        }
        // The earlier side ends only where the LEDs go dark: walking back from the dim
        // tail, the tail's own unevenness must not end it before the plateau is reached (in
        // a replay of a guided session a centring begun in the tail stopped after two
        // tail probes a little dimmer than the first). The later side ends where the
        // brightness falls below the edge.
        let outside = c.side > 0 && value < p.edge_fraction * c.max;
        c.below = if outside { c.below + 1 } else { 0 };
        self.advance_centring(settings, c, now);
    }

    /// The next probe of a centring (or its end), after a probe judged inside or outside.
    fn advance_centring(&mut self, settings: &mut LedSyncSettings, mut c: Centring, now: u64) {
        let p = self.phase;
        if c.below >= p.edge_probes || c.distance_us >= p.max_edge_us {
            if c.side < 0 {
                // The earlier side first: the dim tail lies after the plateau, so a
                // controller found in the tail is led back across the plateau before the
                // other side is tried.
                c.side = 1;
                c.distance_us = p.edge_step_us;
                c.below = 0;
            } else {
                self.finish_centring(settings, &c, now);
                return;
            }
        } else {
            c.distance_us += p.edge_step_us;
        }
        self.set_offset(settings, c.origin_us + c.side * c.distance_us, now);
        self.centring = Some(c);
    }

    /// The centre of the stretch of probes around the brightest that stay within
    /// [`PhaseLoopConfig::edge_fraction`] of it.
    fn finish_centring(&mut self, settings: &mut LedSyncSettings, c: &Centring, now: u64) {
        let p = self.phase;
        let mut probes = c.probes.clone();
        probes.sort_by_key(|(d, _)| *d);
        let best = probes.iter().enumerate().max_by(|a, b| a.1.1.total_cmp(&b.1.1)).map_or(0, |(k, _)| k);
        let limit = p.edge_fraction * probes[best].1;
        let mut lo = best;
        while lo > 0 && probes[lo - 1].1 >= limit {
            lo -= 1;
        }
        let mut hi = best;
        while hi + 1 < probes.len() && probes[hi + 1].1 >= limit {
            hi += 1;
        }
        let centre = wrap_us(c.origin_us + (probes[lo].0 + probes[hi].0) / 2, p.period_us);
        let shift = wrap_us(centre - c.before_us, p.period_us);
        self.state = PhaseState::Hold;
        self.reference_energy = None;
        self.sag_since = None;
        let summary = format!(
            "centring from {} us: lit {:+} to {:+} us around the brightest probe ({:.0} at {:+} us), {} probes",
            c.origin_us,
            probes[lo].0,
            probes[hi].0,
            probes[best].1,
            probes[best].0,
            probes.len()
        );
        if self.locked && shift.abs() > p.max_locked_shift_us {
            self.because(format!("{summary}: centre {centre} us is {shift:+} us away, more than {} us while locked: rejected, offset kept", p.max_locked_shift_us));
            self.set_offset(settings, c.before_us, now);
            return;
        }
        self.because(format!("{summary}: centre {centre} us"));
        self.good_us = Some(centre);
        self.centred_here = true;
        if self.locked {
            self.locked_us = Some(centre);
        }
        self.centrings += 1;
        self.fresh_centrings += 1;
        self.set_offset(settings, centre, now);
    }

    /// The highest intensity the boost on brisk motion may set.
    fn boost_cap(&self) -> u16 {
        let b = self.brightness;
        (self.good_intensity.unwrap_or(b.acquire_intensity) + b.boost_above_good).min(b.max_intensity)
    }

    fn begin_centring(&mut self, origin_us: i64, now: u64) {
        self.state = PhaseState::Centre;
        self.centring = Some(Centring {
            origin_us,
            before_us: origin_us,
            side: 1,
            distance_us: 0,
            probes: Vec::new(),
            max: 0.0,
            below: 0,
            verifying: None,
            frames: 0,
            seen: 0,
            sum: 0.0,
        });
        // Measure the origin first (after the settling time from now).
        self.changed_ns = now;
    }
}

/// The LED sync of both controllers.
pub struct LedSync {
    anchor: Arc<Mutex<Option<FrameAnchor>>>,
    cadence: Mutex<Cadence>,
    hands: [Arc<LedControl>; 2],
    loops: [Mutex<HandLoop>; 2],
    /// Every observation, when kept (offline analysis: `hmd-tool led-eval --sync-csv`):
    /// hand, observation, host time it was made.
    observations: Mutex<Option<Vec<(Hand, LedObservation, u64)>>>,
}

impl std::fmt::Debug for LedSync {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LedSync").field("anchor", &self.anchor()).field("left", &self.hands[0]).field("right", &self.hands[1]).finish_non_exhaustive()
    }
}

impl LedSync {
    /// Both hands with `settings`; no frames known yet.
    pub fn new(settings: LedSyncSettings) -> Arc<Self> {
        let anchor: Arc<Mutex<Option<FrameAnchor>>> = Arc::default();
        let make = || {
            let a = anchor.clone();
            Arc::new(LedControl::new(settings, Arc::new(move || *a.lock().unwrap_or_else(|e| e.into_inner()))))
        };
        let hands = [make(), make()];
        let loops = [Hand::Left, Hand::Right].map(|hand| Mutex::new(HandLoop { hand, ..HandLoop::new(PhaseLoopConfig::default(), BrightnessConfig::default()) }));
        Arc::new(Self { anchor, cadence: Mutex::default(), hands, loops, observations: Mutex::default() })
    }

    /// Keeps (or stops keeping) every observation of both hands, for offline analysis
    /// (unbounded: not for live sessions).
    pub fn keep_observations(&self, keep: bool) {
        let mut o = self.observations.lock().unwrap_or_else(|e| e.into_inner());
        *o = if keep { Some(o.take().unwrap_or_default()) } else { None };
    }

    /// The observations kept since the last call (hand, observation, host time).
    pub fn take_observations(&self) -> Vec<(Hand, LedObservation, u64)> {
        self.observations.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Keeps (or stops keeping) both loops' timelines ([`SyncEvent`]); take them with
    /// [`take_events`](Self::take_events).
    pub fn set_timeline(&self, keep: bool) {
        for l in &self.loops {
            l.lock().unwrap_or_else(|e| e.into_inner()).set_timeline(keep);
        }
    }

    /// Both loops' timeline events since the last call, in time order, and how many were
    /// dropped because they were not taken in time.
    pub fn take_events(&self) -> (Vec<SyncEvent>, u64) {
        let mut all = Vec::new();
        let mut dropped = 0;
        for l in &self.loops {
            let (events, d) = l.lock().unwrap_or_else(|e| e.into_inner()).take_events();
            all.extend(events);
            dropped += d;
        }
        all.sort_by_key(|e| e.host_ns);
        (all, dropped)
    }

    /// Writes `text` into both loops' timelines (with each hand's settings now), e.g.
    /// when a scripted measurement sets the offsets and intensities itself.
    pub fn note(&self, host_ns: u64, text: &str) {
        for (i, l) in self.loops.iter().enumerate() {
            let settings = self.hands[i].settings();
            l.lock().unwrap_or_else(|e| e.into_inner()).note(host_ns, &settings, text);
        }
    }

    /// Both hands with `settings` and loops with these settings (see
    /// [`observe`](Self::observe)).
    pub fn with_loops(settings: LedSyncSettings, phase: PhaseLoopConfig, brightness: BrightnessConfig) -> Arc<Self> {
        let sync = Self::new(settings);
        for l in &sync.loops {
            let mut l = l.lock().unwrap_or_else(|e| e.into_inner());
            *l = HandLoop { hand: l.hand, ..HandLoop::new(phase, brightness) };
        }
        sync
    }

    /// What the tracker saw of `hand`'s controller in a controller frame set: the hand's
    /// loop may change its offset and intensity (see the module documentation). Only
    /// while its sync is on. `now_ns`: host time now.
    pub fn observe(&self, hand: Hand, observation: &LedObservation, now_ns: u64) {
        let control = &self.hands[hand_index(hand)];
        let mut settings = control.settings();
        if !settings.enabled {
            return;
        }
        if let Some(o) = self.observations.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            o.push((hand, *observation, now_ns));
        }
        let before = settings;
        self.loops[hand_index(hand)].lock().unwrap_or_else(|e| e.into_inner()).observe(&mut settings, observation, now_ns);
        if settings != before {
            control.set(settings);
        }
    }

    /// Switches both hands' loops' phase and brightness parts on or off.
    pub fn set_loops_enabled(&self, phase: bool, brightness: bool) {
        for l in &self.loops {
            l.lock().unwrap_or_else(|e| e.into_inner()).set_enabled(phase, brightness);
        }
    }

    /// A controller (re)started for `hand` at host time `host_ns`: its phase is found
    /// again.
    pub fn controller_started(&self, hand: Hand, host_ns: u64) {
        let settings = self.hands[hand_index(hand)].settings();
        let mut l = self.loops[hand_index(hand)].lock().unwrap_or_else(|e| e.into_inner());
        let mut settings = settings;
        if let Some((offset_us, intensity)) = l.restart() {
            settings.offset_us = offset_us;
            settings.intensity = intensity;
            self.hands[hand_index(hand)].set(settings);
        }
        if l.timeline.is_some() {
            l.record(host_ns, "restart".into(), &settings, None, "the controller (re)started: a fresh start (start offset and intensity, nothing locked, to be centred)".into());
        }
    }

    /// `hand`'s controller was activated by its menu tap (see [`HandLoop::activated`]).
    pub fn controller_activated(&self, hand: Hand, host_ns: u64) {
        let settings = self.hands[hand_index(hand)].settings();
        let mut l = self.loops[hand_index(hand)].lock().unwrap_or_else(|e| e.into_inner());
        l.activated();
        if l.timeline.is_some() {
            l.record(host_ns, "note".into(), &settings, None, "menu tap: the controller activated (brightness references dropped; timing kept)".into());
        }
    }

    /// Where `hand`'s loop stands.
    pub fn loop_status(&self, hand: Hand) -> HandLoopStatus {
        self.loops[hand_index(hand)].lock().unwrap_or_else(|e| e.into_inner()).status()
    }

    /// The control to hand to `hand`'s controller driver.
    pub fn control(&self, hand: Hand) -> Arc<LedControl> {
        self.hands[hand_index(hand)].clone()
    }

    /// Sets both hands' settings.
    pub fn set_all(&self, settings: LedSyncSettings) {
        for h in &self.hands {
            h.set(settings);
        }
    }

    /// Whether either hand's sync is on.
    pub fn enabled(&self) -> bool {
        self.hands.iter().any(|h| h.settings().enabled)
    }

    /// The pipeline's view of one frame set: its kind, sequence and the host time of
    /// the middle of its exposure. A controller frame that follows a room frame (the
    /// first of the two in a cycle) becomes the anchor the timesyncs count from.
    pub fn note_frame_set(&self, kind: CameraFrameKind, sequence: u64, host_midpoint_ns: u64) {
        let anchor = self.cadence.lock().unwrap_or_else(|e| e.into_inner()).note(kind, sequence, host_midpoint_ns);
        if let Some(a) = anchor {
            *self.anchor.lock().unwrap_or_else(|e| e.into_inner()) = Some(a);
        }
    }

    /// The newest anchor.
    pub fn anchor(&self) -> Option<FrameAnchor> {
        *self.anchor.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Brightness feedback for `hand` (see
    /// [`LedControl::report_brightness`](codebrix_hmd_wmr::controller::led::LedControl::report_brightness));
    /// only while its sync is on. Returns the intensity now.
    pub fn report_brightness(&self, hand: Hand, mean_peak: Option<f32>) -> u16 {
        let control = &self.hands[hand_index(hand)];
        if control.settings().enabled { control.report_brightness(mean_peak) } else { control.settings().intensity }
    }

    /// The reference's boost on brisk motion (Jan Schmidt's Monado branch,
    /// `wmr_controller_base_handle_imu_sample`): an acceleration above 20 m/s^2 (the
    /// accelerometer's magnitude, gravity included; the caller passes the largest of a
    /// motion report's samples) raises the intensity by 10, while the sync and automatic
    /// intensity are on. This project's additions: at most once per
    /// [`BrightnessConfig::boost_interval_ns`], never while the loop is centring, and at
    /// most [`BrightnessConfig::boost_above_good`] above the last intensity at which the
    /// LEDs were seen in range (above [`BrightnessConfig::acquire_intensity`] before one
    /// is known). `host_ns`: host time of the motion report.
    pub fn report_acceleration(&self, hand: Hand, accel_mps2: f32, host_ns: u64) {
        let control = &self.hands[hand_index(hand)];
        let s = control.settings();
        if s.enabled && s.auto_intensity && accel_mps2 > 20.0 {
            let mut l = self.loops[hand_index(hand)].lock().unwrap_or_else(|e| e.into_inner());
            if let Some((raised, cap)) = l.boost(&s, host_ns) {
                let settings = LedSyncSettings { intensity: raised, ..s };
                control.set(settings);
                if l.timeline.is_some() {
                    l.record(host_ns, "intensity,boost".into(), &settings, None, format!("acceleration {accel_mps2:.1} m/s^2 over 20: +10, cap {cap}"));
                }
            }
        }
    }
}

fn hand_index(hand: Hand) -> usize {
    match hand {
        Hand::Left => 0,
        Hand::Right => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The LEDs as the guided sessions showed them, per controller: against the
    /// offset from the controller's own (unknown) phase, the shape of the Odyssey
    /// profile's measured pulse (`controllers.ledPulse`: dark until 1.625 ms before the phase, rising over 0.75 ms
    /// to the lit plateau within 0.875 ms of it, falling steeply over 0.5 ms to the dim
    /// tail at 9 %, the tail lasting to 4.5 ms after the phase, dark beyond); the energy
    /// per LED grows with the intensity to the power 0.7 (a least-squares fit on
    /// logarithms to the five intensity steps of the stepped re-run, per-LED energy
    /// 597, 1605, 2588, 3946, 4486 at 20, 60, 120, 250, 399, gives 0.68; the growth flattens
    /// towards high intensities, so single pairs give 0.9 at the low end and 0.3 at the
    /// top) and falls with the square of the distance. An offset change takes effect
    /// 50 ms after the loop decides it (an assumption of this simulation, see
    /// [`PhaseLoopConfig::settle_ns`]).
    struct Hardware {
        phase_us: [f64; 2],
        /// Applied offsets: (from host ns, offset) per hand.
        applied: [Vec<(u64, i64)>; 2],
    }

    /// The Odyssey controllers' measured pulse, from their profile.
    fn level(d_us: f64) -> f64 {
        static PULSE: std::sync::OnceLock<codebrix_hmd_profile::PulseModel> = std::sync::OnceLock::new();
        PULSE
            .get_or_init(|| codebrix_hmd_profile::testing::odyssey().controllers.and_then(|c| c.led_pulse).expect("the Odyssey profile states its pulse"))
            .level(d_us)
    }

    impl Hardware {
        fn level(&self, hand: usize, offset_us: i64) -> f64 {
            level(wrap_us(offset_us - self.phase_us[hand].round() as i64, 11_111) as f64)
        }
        fn offset_at(&self, hand: usize, t: u64) -> i64 {
            self.applied[hand].iter().rev().find(|(from, _)| *from <= t).map_or(0, |a| a.1)
        }
    }

    /// What one frame shows: in view or not, the LEDs facing the cameras, the distance.
    #[derive(Clone, Copy)]
    struct View {
        in_view: bool,
        leds: usize,
        distance_m: f32,
    }

    const NEAR: View = View { in_view: true, leds: 16, distance_m: 0.35 };

    /// Runs `seconds` of controller frames (60 per second per hand); `view(hand, t_s)`,
    /// `drift(hand, t_s)` (the controller's phase moving, us). Returns per hand the
    /// fraction of frames on the lit plateau (level at least 0.6) among those in view,
    /// per second.
    fn run(sync: &LedSync, hw: &mut Hardware, from_s: f64, seconds: f64, view: &dyn Fn(usize, f64) -> View, drift: &dyn Fn(usize, f64) -> f64) -> [Vec<f64>; 2] {
        let n = seconds.ceil() as usize;
        let mut lit_per_second: [Vec<(u32, u32)>; 2] = [vec![(0, 0); n], vec![(0, 0); n]];
        let frames = (seconds * 60.0) as u64;
        let base = hw.phase_us;
        for k in 0..frames {
            let t_s = from_s + k as f64 / 60.0;
            let t = (t_s * 1e9) as u64 + 1_000_000_000;
            for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
                hw.phase_us[i] = base[i] + drift(i, t_s);
                let lit = hw.level(i, hw.offset_at(i, t));
                let intensity = f64::from(sync.control(hand).settings().intensity);
                let v = view(i, t_s);
                let per_led = 30.0 * intensity.powf(0.7) * lit / f64::from(v.distance_m * v.distance_m);
                let seen = v.in_view && lit >= 0.05 && v.leds >= 4;
                let obs = LedObservation {
                    host_ns: t,
                    seen,
                    matched: if seen { v.leds } else { 0 },
                    mean_peak: if seen { (per_led / 20.0).min(255.0) as f32 } else { 0.0 },
                    energy: if seen { (per_led * v.leds as f64) as f32 } else { 0.0 },
                    distance_m: if seen { v.distance_m } else { 0.0 },
                };
                let now = t + 28_000_000;
                sync.observe(hand, &obs, now);
                let o = sync.control(hand).settings().offset_us;
                if hw.applied[i].last().is_none_or(|a| a.1 != o) {
                    hw.applied[i].push((now + 50_000_000, o));
                }
                if v.in_view {
                    let slot = &mut lit_per_second[i][((t_s - from_s) as usize).min(n - 1)];
                    slot.0 += u32::from(lit >= 0.6);
                    slot.1 += 1;
                }
            }
        }
        hw.phase_us = base;
        lit_per_second.map(|v| v.iter().map(|(a, n)| f64::from(*a) / f64::from((*n).max(1))).collect())
    }

    fn start(offset_us: i64) -> (Arc<LedSync>, Hardware, impl Fn(i64, i64) -> Hardware) {
        let sync = LedSync::new(LedSyncSettings { enabled: true, offset_us, intensity: 120, ..Default::default() });
        let make = move |left: i64, right: i64| Hardware { phase_us: [left as f64, right as f64], applied: [vec![(0, offset_us)], vec![(0, offset_us)]] };
        (sync, make(0, 0), make)
    }

    fn off_centre(sync: &LedSync, hand: Hand, phase_us: f64) -> i64 {
        wrap_us(sync.control(hand).settings().offset_us - phase_us.round() as i64, 11_111)
    }

    #[test]
    fn a_controller_at_the_start_offset_is_centred_and_locked_one_far_off_is_swept_for() {
        // The left's phase 300 us from the start offset (lit at once), the right's about
        // 5.5 ms away (dark): the right is found by the sweep after the 3 s wait.
        let (sync, _, make) = start(-3_550);
        let mut hw = make(-3_250, 2_100);
        let all = |_: usize, _: f64| NEAR;
        let still = |_: usize, _: f64| 0.0;
        let lit = run(&sync, &mut hw, 0.0, 10.0, &all, &still);
        // (The centring's outer probes leave the plateau for a few frames: about 2.5 s of
        // probing, a quarter of it off the plateau.)
        assert!(lit[0][..3].iter().sum::<f64>() / 3.0 > 0.6 && lit[0][3..].iter().all(|f| *f > 0.95), "{:?}", lit[0]);
        // (The right: 3 s at the start offset, then the sweep, then the centring.)
        assert!(lit[1][8..].iter().all(|f| *f > 0.95), "{:?}", lit[1]);
        for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            let st = sync.loop_status(hand);
            assert_eq!(st.state, PhaseState::Hold, "{hand:?}: {st:?}");
            assert!(st.locked, "{hand:?}: {st:?}");
            assert!(off_centre(&sync, hand, hw.phase_us[i]).abs() <= 250, "{hand:?}: {} us off", off_centre(&sync, hand, hw.phase_us[i]));
        }
        assert_eq!(sync.loop_status(Hand::Left).sweeps, 0);
    }

    /// As in a guided session: both controllers came into view 2.3 s after the start, by
    /// then their sweeps stood in the dim tail, and the old loop stayed there. Here the
    /// controller is first seen 2.5 ms after its plateau (in the tail): the centring must
    /// lead it back to the plateau.
    #[test]
    fn a_controller_first_seen_in_the_dim_tail_is_centred_on_the_bright_plateau() {
        let (sync, _, make) = start(-1_000);
        let mut hw = make(-3_500, -3_500);
        let all = |_: usize, _: f64| NEAR;
        let still = |_: usize, _: f64| 0.0;
        // At the start the LEDs are faint but seen: the tail.
        assert!((0.05..0.2).contains(&hw.level(0, -1_000)));
        let lit = run(&sync, &mut hw, 0.0, 6.0, &all, &still);
        for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            let off = off_centre(&sync, hand, hw.phase_us[i]);
            assert!(off.abs() <= 250, "{hand:?}: {off} us from the plateau's centre ({:?})", sync.loop_status(hand));
            assert!(lit[i][4..].iter().all(|f| *f > 0.95), "{hand:?}: {:?}", lit[i]);
            // The brightness loop did not run away while the LEDs were in the tail.
            assert!(sync.control(hand).settings().intensity < 300, "{hand:?}: {}", sync.control(hand).settings().intensity);
        }
    }

    /// With the earlier loop, in a play session and a guided session, dozens of centrings
    /// walked the offsets off their plateaus during ordinary play. Here a minute of play: the
    /// distance changing between 30 and 70 cm, the LEDs facing the cameras between 4 and
    /// 16, brief losses, the brightness loop moving the intensity, the clock's phase
    /// wandering by 0.4 ms. The offset must stay on the plateau.
    #[test]
    fn ordinary_play_keeps_the_offset_on_the_plateau() {
        let (sync, _, make) = start(-3_550);
        let mut hw = make(-3_400, -3_700);
        let still = |_: usize, _: f64| 0.0;
        run(&sync, &mut hw, 0.0, 5.0, &|_, _| NEAR, &still);
        let centrings_before = [Hand::Left, Hand::Right].map(|h| sync.loop_status(h).centrings);
        let play = |i: usize, t: f64| {
            let phase = t * 1.3 + i as f64;
            View {
                in_view: (t * 7.0 + i as f64 * 3.0).sin() > -0.85,
                leds: (10.0 + 6.0 * (t * 2.3 + i as f64).sin()).round() as usize,
                distance_m: (0.5 + 0.2 * phase.sin()) as f32,
            }
        };
        let wander = |_: usize, t: f64| 400.0 * (t * 0.05).sin();
        let lit = run(&sync, &mut hw, 5.0, 60.0, &play, &wander);
        for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            let mean: f64 = lit[i].iter().sum::<f64>() / lit[i].len() as f64;
            assert!(mean > 0.97, "{hand:?}: {:?}", lit[i]);
            let st = sync.loop_status(hand);
            assert!(st.centrings - centrings_before[i] <= 3, "{hand:?}: {} centrings in a minute", st.centrings - centrings_before[i]);
            assert_eq!(st.sweeps, 0, "{hand:?}");
        }
    }

    /// Once locked, a centring on bad data cannot carry the offset more than
    /// [`PhaseLoopConfig::max_locked_shift_us`] away.
    #[test]
    fn a_locked_loop_rejects_a_centring_that_would_move_it_far() {
        let mut l = HandLoop::new(PhaseLoopConfig::default(), BrightnessConfig::default());
        let mut s = LedSyncSettings { enabled: true, offset_us: -3_500, intensity: 120, ..Default::default() };
        let mut t = 1_000_000_000u64;
        let frame = |l: &mut HandLoop, s: &mut LedSyncSettings, value: f32, t: &mut u64| {
            *t += 16_666_667;
            let obs = LedObservation { host_ns: *t, seen: value > 0.0, matched: 12, mean_peak: 100.0, energy: value * 12.0, distance_m: 0.0 };
            l.observe(s, &obs, *t + 28_000_000);
        };
        // The plateau within 875 us of -3500: centred there, then locked.
        let plateau = |o: i64| if wrap_us(o + 3_500, 11_111).abs() <= 875 { 1000.0 } else { 0.0 };
        for _ in 0..600 {
            let v = plateau(s.offset_us);
            frame(&mut l, &mut s, v, &mut t);
        }
        assert!(l.status().locked, "{:?}", l.status());
        let locked_at = s.offset_us;
        // A sag starts a centring; the probes then show a bright stretch 2 ms later (a
        // hand turning towards the cameras while the later probes were measured).
        for _ in 0..60 {
            frame(&mut l, &mut s, 300.0, &mut t);
        }
        assert_eq!(l.status().state, PhaseState::Centre);
        while l.status().state == PhaseState::Centre {
            let d = wrap_us(s.offset_us - locked_at, 11_111);
            frame(&mut l, &mut s, if (1_500..=2_500).contains(&d) { 3000.0 } else { 300.0 }, &mut t);
        }
        assert_eq!(s.offset_us, locked_at);
    }

    /// The intensity: a floor that grows with the distance, raised towards the
    /// acquisition level while not seen (also when locked), and the boost capped, rate
    /// limited and held while centring.
    #[test]
    fn the_intensity_follows_the_distance_and_the_boost_is_bounded() {
        let b = BrightnessConfig::default();
        assert_eq!(b.floor_at(0.35), 60);
        assert_eq!(b.floor_at(0.7), 240);
        assert_eq!(b.floor_at(0.1), b.min_intensity);
        let mut l = HandLoop::new(PhaseLoopConfig { enabled: false, ..PhaseLoopConfig::default() }, b);
        let mut s = LedSyncSettings { enabled: true, offset_us: -3_500, intensity: 200, ..Default::default() };
        let mut t = 1_000_000_000u64;
        // Near and bright: lowered, but not below the floor for 35 cm.
        for _ in 0..300 {
            t += 16_666_667;
            l.observe(&mut s, &LedObservation { host_ns: t, seen: true, matched: 16, mean_peak: 230.0, energy: 1.0, distance_m: 0.35 }, t + 28_000_000);
        }
        assert_eq!(s.intensity, 60);
        // At 70 cm, still bright: raised to the floor there.
        for _ in 0..60 {
            t += 16_666_667;
            l.observe(&mut s, &LedObservation { host_ns: t, seen: true, matched: 12, mean_peak: 200.0, energy: 1.0, distance_m: 0.7 }, t + 28_000_000);
        }
        assert_eq!(s.intensity, 240);
        // Back near at 20 and then hidden: raised to the acquisition level, no further.
        s.intensity = 20;
        for _ in 0..60 {
            t += 16_666_667;
            l.observe(&mut s, &LedObservation { host_ns: t, ..Default::default() }, t + 28_000_000);
        }
        assert_eq!(s.intensity, b.acquire_intensity);
        // The boost: capped at the acquisition level plus 60 before an in-range intensity
        // was seen, at most every 100 ms.
        let mut fresh = HandLoop::new(PhaseLoopConfig::default(), b);
        let s = LedSyncSettings { enabled: true, intensity: 170, ..Default::default() };
        assert_eq!(fresh.boost(&s, 1_000), Some((180, 180)));
        assert_eq!(fresh.boost(&LedSyncSettings { intensity: 175, ..s }, 50_000_000), None, "within 100 ms");
        assert_eq!(fresh.boost(&LedSyncSettings { intensity: 180, ..s }, 200_000_000), None, "at the cap");
        fresh.begin_centring(0, 0);
        assert_eq!(fresh.boost(&LedSyncSettings { intensity: 100, ..s }, 400_000_000), None, "while centring");
    }

    /// Once locked, a controller out of view (and shaken hard) for 10 s causes no sweep
    /// and keeps its offset, and is lit in its first frame back; one never seen still
    /// sweeps (after the wait for a controller never seen).
    #[test]
    fn a_locked_controller_out_of_view_holds_its_offset() {
        let (sync, _, make) = start(-3_550);
        let mut hw = make(-3_480, -3_700);
        let still = |_: usize, _: f64| 0.0;
        run(&sync, &mut hw, 0.0, 8.0, &|_, _| NEAR, &still);
        for hand in [Hand::Left, Hand::Right] {
            assert!(sync.loop_status(hand).locked, "{hand:?}: {:?}", sync.loop_status(hand));
        }
        let held = [Hand::Left, Hand::Right].map(|h| (sync.control(h).settings().offset_us, sync.loop_status(h).sweeps));
        for k in 0..200 {
            sync.report_acceleration(Hand::Left, 30.0, k * 10_000_000);
        }
        let away = |_: usize, t: f64| View { in_view: !(8.0..18.0).contains(&t), ..NEAR };
        let lit = run(&sync, &mut hw, 8.0, 11.0, &away, &still);
        for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            let s = sync.control(hand).settings();
            assert_eq!(s.offset_us, held[i].0, "{hand:?}");
            assert_eq!(sync.loop_status(hand).sweeps, held[i].1, "{hand:?} swept");
            assert!(s.intensity <= 399);
            assert!(lit[i][10] > 0.9, "{hand:?}: {:?}", lit[i]);
        }
        let (fresh, _, make) = start(-3_550);
        let mut hw = make(2_100, 2_100);
        run(&fresh, &mut hw, 0.0, 4.0, &|_, _| View { in_view: false, ..NEAR }, &still);
        assert!(fresh.loop_status(Hand::Left).sweeps >= 1);
    }

    /// As at a guided session's start: start-up centrings were abandoned when the tracker
    /// found no pose for a few frames (LEDs lit) or when a controller being raised left the
    /// view again. A gap of 7 frames at the origin does not abandon the centring, and a
    /// controller seen with only a few LEDs for moments is not centred on.
    #[test]
    fn a_brief_gap_does_not_abandon_a_centring_and_a_flickering_sighting_starts_none() {
        let plateau = |o: i64| wrap_us(o + 3_500, 11_111).abs() <= 875;
        let frame = |l: &mut HandLoop, s: &mut LedSyncSettings, t: &mut u64, seen: bool, leds: usize| {
            *t += 16_666_667;
            let obs = LedObservation { host_ns: *t, seen, matched: if seen { leds } else { 0 }, mean_peak: 100.0, energy: if seen { 1000.0 * leds as f32 } else { 0.0 }, distance_m: 0.4 };
            l.observe(s, &obs, *t + 28_000_000);
        };
        // Flickering: 5 LEDs in one frame of three for 0.6 s (a controller being raised,
        // as observed at a guided session's start): no centring starts.
        let mut l = HandLoop::new(PhaseLoopConfig::default(), BrightnessConfig::default());
        let mut s = LedSyncSettings { enabled: true, offset_us: -3_550, intensity: 120, ..Default::default() };
        let mut t = 1_000_000_000u64;
        for k in 0..36 {
            frame(&mut l, &mut s, &mut t, k % 3 == 0, 5);
        }
        assert_eq!(l.status().state, PhaseState::Hold);
        assert_eq!((l.status().centrings, s.offset_us), (0, -3_550));
        // Steady, then a gap of 7 frames (lit, but no pose) after every return to the origin.
        let mut gap_left = 0u32;
        let mut last_offset = s.offset_us;
        for _ in 0..600 {
            if s.offset_us != last_offset {
                if s.offset_us == -3_550 {
                    // (5 frames still settling, then 7 without a pose: more than the 6 a
                    // probe was allowed before.)
                    gap_left = 5 + 7;
                }
                last_offset = s.offset_us;
            }
            let lit = plateau(s.offset_us);
            let seen = lit && gap_left == 0;
            gap_left = gap_left.saturating_sub(1);
            frame(&mut l, &mut s, &mut t, seen, 14);
        }
        assert_eq!(l.status().centrings, 1, "{:?}", l.status());
        assert!(wrap_us(s.offset_us + 3_500, 11_111).abs() <= 250, "{}", s.offset_us);
    }

    /// As in a play session: the start offset on the edge of the lit plateau, the controller
    /// seen steadily but with only 4 to 6 LEDs: it must be centred (it was not, for the
    /// whole 69 s session, when a centring needed 8 LEDs).
    #[test]
    fn a_controller_seen_steadily_but_poorly_at_the_plateau_edge_is_centred() {
        let (sync, _, make) = start(-3_550);
        // The plateau's centre 1.25 ms later than the start offset: the start is on the
        // rising edge (level 0.5 by the model).
        let mut hw = make(-2_300, -2_300);
        assert!((0.3..0.7).contains(&hw.level(0, -3_550)));
        // LEDs seen in proportion to how lit they are: 4 to 6 at the edge, 16 on the plateau.
        let n = 360u64;
        for k in 0..n {
            let t = 1_000_000_000 + k * 16_666_667;
            for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
                let lit = hw.level(i, hw.offset_at(i, t));
                let leds = (lit * 16.0).round() as usize;
                let seen = lit >= 0.05 && leds >= 4;
                let intensity = f64::from(sync.control(hand).settings().intensity);
                let per_led = 30.0 * intensity.powf(0.7) * lit / 0.16;
                let obs = LedObservation { host_ns: t, seen, matched: if seen { leds } else { 0 }, mean_peak: (per_led / 20.0).min(255.0) as f32, energy: if seen { (per_led * leds as f64) as f32 } else { 0.0 }, distance_m: 0.4 };
                sync.observe(hand, &obs, t + 28_000_000);
                let o = sync.control(hand).settings().offset_us;
                if hw.applied[i].last().is_none_or(|a| a.1 != o) {
                    hw.applied[i].push((t + 78_000_000, o));
                }
            }
        }
        for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            let st = sync.loop_status(hand);
            assert!(st.centrings >= 1, "{hand:?}: {st:?}");
            assert!(off_centre(&sync, hand, hw.phase_us[i]).abs() <= 250, "{hand:?}: {} us off", off_centre(&sync, hand, hw.phase_us[i]));
        }
    }

    /// As the left controller of a play session: locked on its plateau, out of view for
    /// 30 s, then back in view at full intensity, where the pulse's dim tail shows it too
    /// (4 to 6 LEDs, mean peaks under 60). The sweep's finds in the tail must not become
    /// its home or its lock: it goes back to the locked offset and locks there again.
    #[test]
    fn after_a_long_absence_a_dim_find_in_the_tail_returns_to_the_locked_offset() {
        let (sync, _, make) = start(-3_800);
        let mut hw = make(-3_800, -3_800);
        let mut locks = Vec::new();
        // It comes back into view while the sweep probes the tail (as the left did), and
        // (the hard case) is then seen ONLY in the tail: wherever the plateau is probed it
        // happens to be out of view (in that session the left left the view during each
        // centring that began from a tail find).
        let mut back = [false; 2];
        let n = (60.0 / 0.016_666_667) as u64;
        for k in 0..n {
            let t = 1_000_000_000 + k * 16_666_667;
            let secs = k as f64 / 60.0;
            for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
                let lit = hw.level(i, hw.offset_at(i, t));
                let intensity = f64::from(sync.control(hand).settings().intensity);
                // LEDs found grow with the light: the tail (0.09) shows 5 to 8 of them with
                // mean peaks of 20 to 40, as in that session.
                let leds = (16.0 * (lit * intensity / 25.0).min(1.0)).round() as usize;
                if secs >= 38.0 && (0.05..0.2).contains(&lit) {
                    back[i] = true;
                }
                let in_view = secs < 8.0 || (back[i] && lit < 0.2);
                let seen = in_view && leds >= 4;
                let per_led = 30.0 * intensity.powf(0.7) * lit / 0.16;
                let obs = LedObservation { host_ns: t, seen, matched: if seen { leds } else { 0 }, mean_peak: if seen { (per_led / 20.0).min(255.0) as f32 } else { 0.0 }, energy: if seen { (per_led * leds as f64) as f32 } else { 0.0 }, distance_m: 0.5 };
                sync.observe(hand, &obs, t + 28_000_000);
                let o = sync.control(hand).settings().offset_us;
                if hw.applied[i].last().is_none_or(|a| a.1 != o) {
                    hw.applied[i].push((t + 78_000_000, o));
                }
                let st = sync.loop_status(hand);
                if st.locked {
                    locks.push((secs, off_centre(&sync, hand, hw.phase_us[i])));
                }
            }
        }
        // Locked before the absence; never, before or after, more than 250 us off the
        // plateau's centre while locked.
        assert!(locks.iter().any(|(t, _)| *t < 8.0), "{:?}", locks.last());
        assert!(locks.iter().all(|(_, off)| off.abs() <= 250), "{:?}", locks.iter().find(|(_, off)| off.abs() > 250));
        assert!(back.iter().all(|b| *b));
        for hand in [Hand::Left, Hand::Right] {
            assert!(sync.loop_status(hand).sweeps >= 1, "{:?}", sync.loop_status(hand));
        }
    }

    /// A controller held far out at 0.8 m (the distance floor takes the intensity to 313),
    /// then hanging out of view for 20 s, then back: after 5 s unseen the intensity comes
    /// down to the acquisition level (120), and back in view it is seen at once and
    /// raised again for the distance; the phase stays locked throughout.
    #[test]
    fn an_unseen_controller_drops_to_the_acquisition_intensity_and_is_found_again() {
        let (sync, _, make) = start(-3_550);
        let mut hw = make(-3_550, -3_550);
        let mut at = Vec::new();
        let n = (40.0 / 0.016_666_667) as u64;
        let mut seen_back = None;
        for k in 0..n {
            let t = 1_000_000_000 + k * 16_666_667;
            let secs = k as f64 / 60.0;
            let in_view = !(10.0..30.0).contains(&secs);
            for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
                let lit = hw.level(i, hw.offset_at(i, t));
                let intensity = f64::from(sync.control(hand).settings().intensity);
                // At 0.8 m: the light per LED a quarter of that at 0.4 m.
                let per_led = 30.0 * intensity.powf(0.7) * lit / 0.16 / 4.0;
                let leds = if lit > 0.5 { 12 } else { 0 };
                let seen = in_view && leds > 0;
                let obs = LedObservation { host_ns: t, seen, matched: if seen { leds } else { 0 }, mean_peak: if seen { (per_led / 20.0).min(255.0) as f32 } else { 0.0 }, energy: if seen { (per_led * leds as f64) as f32 } else { 0.0 }, distance_m: 0.8 };
                sync.observe(hand, &obs, t + 28_000_000);
                let o = sync.control(hand).settings().offset_us;
                if hw.applied[i].last().is_none_or(|a| a.1 != o) {
                    hw.applied[i].push((t + 78_000_000, o));
                }
                if i == 0 {
                    at.push((secs, sync.control(hand).settings().intensity));
                    if secs >= 30.0 && seen && seen_back.is_none() {
                        seen_back = Some(secs);
                    }
                }
            }
        }
        let intensity_at = |s: f64| at.iter().find(|(t, _)| *t >= s).map(|a| a.1).unwrap();
        assert!(intensity_at(9.9) >= 250, "far out: {}", intensity_at(9.9));
        assert!(intensity_at(14.0) >= 250, "unseen 4 s: kept ({})", intensity_at(14.0));
        assert_eq!(intensity_at(29.0), 120, "unseen 19 s: the acquisition level");
        assert!(seen_back.is_some_and(|t| t < 30.2), "{seen_back:?}");
        assert!(intensity_at(39.0) >= 250, "raised again: {}", intensity_at(39.0));
        assert!(sync.loop_status(Hand::Left).locked);
    }

    /// A controller that reconnects (its link dropped) starts afresh: start offset and
    /// intensity, nothing locked, no good offset, and a centring of its own before it
    /// locks again (with an earlier form, a left controller whose link dropped in a play
    /// session came back holding its old state).
    #[test]
    fn a_reconnected_controller_starts_afresh() {
        let (sync, _, make) = start(-3_550);
        let mut hw = make(-3_300, -3_300);
        let all = |_: usize, _: f64| NEAR;
        let still = |_: usize, _: f64| 0.0;
        run(&sync, &mut hw, 0.0, 8.0, &all, &still);
        let before = sync.loop_status(Hand::Left);
        assert!(before.locked && before.centrings >= 1, "{before:?}");
        sync.control(Hand::Left).set(LedSyncSettings { intensity: 399, offset_us: 4_811, ..sync.control(Hand::Left).settings() });
        sync.controller_started(Hand::Left, 9_000_000_000);
        let st = sync.loop_status(Hand::Left);
        assert!(!st.locked && st.good_offset_us.is_none(), "{st:?}");
        let set = sync.control(Hand::Left).settings();
        assert_eq!((set.offset_us, set.intensity), (-3_550, 120));
        hw.applied[0].push((9_000_000_000, -3_550));
        run(&sync, &mut hw, 9.0, 18.0, &all, &still);
        let after = sync.loop_status(Hand::Left);
        assert!(after.locked && after.centrings > before.centrings, "{after:?}");
        assert!(off_centre(&sync, Hand::Left, hw.phase_us[0]).abs() <= 250);
    }

    #[test]
    fn the_first_controller_frame_of_each_cycle_is_the_anchor() {
        let sync = LedSync::new(LedSyncSettings { enabled: true, ..Default::default() });
        let period = 11_111_111u64;
        let start = 5_000_000_000u64;
        let mut anchors = Vec::new();
        for seq in 0..300u64 {
            let kind = if seq % 3 == 0 { CameraFrameKind::RoomTracking } else { CameraFrameKind::ControllerTracking };
            // Some jitter on the midpoints.
            let jitter = seq * 7919 % 200_000;
            sync.note_frame_set(kind, seq, start + seq * period + jitter);
            if seq % 3 == 1 {
                anchors.push(sync.anchor().unwrap());
            }
        }
        assert!(anchors.iter().all(|a| (a.host_ns - start) % period < 200_000));
        let last = anchors.last().unwrap();
        assert!((last.period_ns as i64 - 33_333_333).abs() < 100_000, "{}", last.period_ns);
        // The controls of both hands see it.
        assert_eq!(sync.control(Hand::Left).anchor(), Some(*last));
        assert_eq!(sync.control(Hand::Right).anchor(), Some(*last));
    }

    #[test]
    fn brightness_and_motion_feedback_only_while_on() {
        let sync = LedSync::new(LedSyncSettings::default());
        assert_eq!(sync.report_brightness(Hand::Left, None), 200);
        sync.set_all(LedSyncSettings { enabled: true, ..Default::default() });
        assert_eq!(sync.report_brightness(Hand::Left, Some(90.0)), 197);
        assert_eq!(sync.control(Hand::Right).settings().intensity, 200);
        // 200 is above the boost's cap before an in-range intensity is known (120 + 60).
        sync.report_acceleration(Hand::Right, 25.0, 0);
        assert_eq!(sync.control(Hand::Right).settings().intensity, 200);
        sync.set_all(LedSyncSettings { enabled: true, intensity: 150, ..Default::default() });
        sync.report_acceleration(Hand::Right, 25.0, 0);
        assert_eq!(sync.control(Hand::Right).settings().intensity, 160);
        sync.report_acceleration(Hand::Right, 12.0, 500_000_000);
        assert_eq!(sync.control(Hand::Right).settings().intensity, 160);
    }
}
