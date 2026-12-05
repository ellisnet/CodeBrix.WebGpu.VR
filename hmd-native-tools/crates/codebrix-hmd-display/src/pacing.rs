//! When does a frame's light leave the panel?
//!
//! The panel's vertical blanking is not observable directly (the Vulkan
//! driver owns the leased CRTC), but under Fifo with a two-image swapchain
//! `begin_frame` blocks until the previous image has been latched, which
//! happens at a vertical blank: when it returns after a real wait, it
//! returns a little after a vblank. [`VblankClock`] keeps the lower envelope
//! of those return times on a grid of the mode's exact refresh period, so it
//! knows the vblank phase (plus the smallest wake-up delay, which cannot be
//! seen). From the vblank at which a frame is latched, [`PanelTimeline`]
//! gives the times its rows light up.
//!
//! The timeline assumes the latch happens at the start of the vertical
//! blanking, so the first active line lights `vtotal - height` lines later
//! and the last one a full period after the latch (at 2880x1600 @ 90 Hz:
//! 24 blank lines of 1624, top row 0.16 ms and middle row 5.64 ms after the
//! vblank). The line counts come from the mode timings the X server reports
//! for the output (`vtotal`, `height`), so they are the mode's own; the
//! assumption that light follows the scan-out of the active lines, and the
//! same 1600-of-1624 proportion, are FROM THE REFERENCE DRIVER (Monado's
//! WMR driver, `scanout_multiplier = 1600.0 / 1624.0` for the Odyssey) and
//! were never measured here (no photodiode or camera timing of the panel was
//! made). Which panels scan out row by row is the caller's knowledge
//! ([`codebrix_hmd_core::PanelScanout`]; for a headset model its profile's
//! `display.scanout`, applied by [`crate::options_for_profile`]; the
//! Odyssey's "rolling, top to bottom" is also taken from Monado). No
//! photon-latency value is known for the Odyssey: its stored configuration
//! has `VBlankToPhotonLatency` 0.

use std::time::{Duration, Instant};

use codebrix_hmd_core::PanelScanout;

use crate::output::ModeTimings;

/// A `begin_frame` wait at least this long counts as "released by a vblank".
/// A shorter wait means an image was already free, so its end says nothing
/// about the vblank phase. (A chosen value, well below the 11.1 ms period.)
pub(crate) const MIN_BLOCKED_WAIT: Duration = Duration::from_micros(500);

/// Lower-envelope estimate of the vblank grid.
#[derive(Debug, Clone)]
pub(crate) struct VblankClock {
    period: f64,
    base: Option<Instant>,
    observations: u64,
}

impl VblankClock {
    /// Fraction of a positive residual the estimate moves per observation
    /// (lets it follow a drift between the CPU clock and the pixel clock).
    const CREEP: f64 = 0.01;

    pub(crate) fn new(period: Duration) -> Self {
        Self { period: period.as_secs_f64(), base: None, observations: 0 }
    }

    pub(crate) fn period(&self) -> Duration {
        Duration::from_secs_f64(self.period)
    }

    /// Records that a wait ended at `t`, released by a vblank.
    pub(crate) fn observe(&mut self, t: Instant) {
        self.observations += 1;
        let Some(base) = self.base else {
            self.base = Some(t);
            return;
        };
        let r = self.residual(base, t);
        self.base = Some(if r < 0.0 {
            shift(base, r)
        } else {
            shift(base, r * Self::CREEP)
        });
    }

    /// How many waits have been observed.
    pub(crate) fn observations(&self) -> u64 {
        self.observations
    }

    /// Offset of `t` from the nearest grid point, in seconds (-period/2 ..
    /// period/2).
    fn residual(&self, base: Instant, t: Instant) -> f64 {
        let dt = signed_secs(base, t);
        dt - (dt / self.period).round() * self.period
    }

    /// The first estimated vblank at or after `t`; without any
    /// observation, `t` plus one period.
    pub(crate) fn next_after(&self, t: Instant) -> Instant {
        match self.base {
            None => t + self.period(),
            Some(base) => {
                let dt = signed_secs(base, t);
                let n = (dt / self.period).ceil();
                shift(base, n * self.period)
            }
        }
    }

    /// The vblank that follows `vblank` by `frames` periods.
    pub(crate) fn later(&self, vblank: Instant, frames: u32) -> Instant {
        vblank + Duration::from_secs_f64(self.period * f64::from(frames))
    }
}

fn signed_secs(from: Instant, to: Instant) -> f64 {
    if to >= from { (to - from).as_secs_f64() } else { -(from - to).as_secs_f64() }
}

fn shift(t: Instant, secs: f64) -> Instant {
    if secs >= 0.0 { t + Duration::from_secs_f64(secs) } else { t - Duration::from_secs_f64(-secs) }
}

/// When the rows of a frame latched at a vblank light up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PanelTimeline {
    period: f64,
    /// Fraction of the period from the vblank to the first active line.
    blank_fraction: f64,
    /// Fraction of the period the active lines take.
    active_fraction: f64,
    scanout: PanelScanout,
    photon_latency: Duration,
}

impl PanelTimeline {
    pub(crate) fn new(mode: &ModeTimings, scanout: PanelScanout, photon_latency: Duration) -> Self {
        let vtotal = f64::from(mode.vtotal.max(mode.height).max(1));
        let active = f64::from(mode.height) / vtotal;
        Self {
            period: 1.0 / mode.refresh_hz().max(1.0),
            blank_fraction: 1.0 - active,
            active_fraction: active,
            scanout,
            photon_latency,
        }
    }

    /// Times the top and bottom rows of the frame latched at `vblank` light
    /// up. For a global panel both are the same: the middle of the scan-out.
    pub(crate) fn rows(&self, vblank: Instant) -> (Instant, Instant) {
        let start = self.blank_fraction * self.period;
        let span = self.active_fraction * self.period;
        let at = |s: f64| vblank + Duration::from_secs_f64(s) + self.photon_latency;
        match self.scanout {
            PanelScanout::RollingTopToBottom => (at(start), at(start + span)),
            PanelScanout::Global => {
                let mid = at(start + span / 2.0);
                (mid, mid)
            }
        }
    }

    /// The time the middle row lights up: the moment to predict the head
    /// orientation for when rendering the frame.
    pub(crate) fn middle(&self, vblank: Instant) -> Instant {
        let (top, bottom) = self.rows(vblank);
        top + (bottom - top) / 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode() -> ModeTimings {
        ModeTimings {
            id: 1,
            name: String::new(),
            width: 2880,
            height: 1600,
            dot_clock_hz: 449_600_000,
            hsync_start: 2994,
            hsync_end: 3026,
            htotal: 3076,
            hskew: 0,
            vsync_start: 1610,
            vsync_end: 1612,
            vtotal: 1624,
            flags: 0,
        }
    }

    #[test]
    fn clock_locks_onto_the_earliest_wake_ups() {
        let period = Duration::from_micros(11_111);
        let mut clock = VblankClock::new(period);
        let t0 = Instant::now();
        // Vblanks at t0 + n * period; wake-ups 0.2 .. 1.0 ms late.
        for n in 0..200u32 {
            let late = Duration::from_micros(200 + u64::from(n * 37 % 800));
            clock.observe(t0 + period * n + late);
        }
        let probe = t0 + period * 300 + Duration::from_micros(10);
        let next = clock.next_after(probe);
        let expected = t0 + period * 300 + Duration::from_micros(200);
        let error = if next > expected { next - expected } else { expected - next };
        assert!(error < Duration::from_micros(60), "{error:?}");
        assert_eq!(clock.later(next, 2) - next, period * 2);
    }

    #[test]
    fn rolling_rows_span_the_active_lines() {
        let timeline = PanelTimeline::new(&mode(), PanelScanout::RollingTopToBottom, Duration::ZERO);
        let v = Instant::now();
        let (top, bottom) = timeline.rows(v);
        let period = 1.0 / mode().refresh_hz();
        assert!(((top - v).as_secs_f64() - period * 24.0 / 1624.0).abs() < 1e-6);
        assert!(((bottom - v).as_secs_f64() - period).abs() < 1e-6);
        let middle = (timeline.middle(v) - v).as_secs_f64() * 1000.0;
        assert!((middle - 5.637).abs() < 0.01, "{middle}");
        let global = PanelTimeline::new(&mode(), PanelScanout::Global, Duration::from_millis(2));
        let (a, b) = global.rows(v);
        assert_eq!(a, b);
        assert!(((a - v).as_secs_f64() * 1000.0 - 7.637).abs() < 0.01);
    }
}
