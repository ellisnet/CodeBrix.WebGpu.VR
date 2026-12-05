//! Lens separation: the headset's interpupillary-distance (IPD) setting.
//!
//! Some headsets have a dial or slider that moves the two lenses apart and
//! report its position as a raw number. A driver that knows how that number
//! maps to a distance says so with a [`LensSeparationScale`]
//! ([`Headset::lens_separation_scale`](crate::Headset::lens_separation_scale));
//! [`TrackingService`](crate::TrackingService) then publishes the newest
//! reading as a [`LensSeparation`]. A headset without such a setting never
//! reports one.
//!
//! The setting changes in steps while it is being turned;
//! [`SeparationSmoother`] turns the steps into a smooth motion for
//! rendering (for example of the eye separation used for the view transforms,
//! when it follows the lens separation).

use std::time::{Duration, Instant};

/// How a headset's raw lens-separation reading maps to a distance: linearly,
/// from `raw_min..=raw_max` to `min_metres..=max_metres`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensSeparationScale {
    /// The raw reading at one end of the range.
    pub raw_min: u16,
    /// The raw reading at the other end of the range.
    pub raw_max: u16,
    /// The lens separation at `raw_min`, in metres.
    pub min_metres: f64,
    /// The lens separation at `raw_max`, in metres.
    pub max_metres: f64,
}

impl LensSeparationScale {
    /// The lens separation, in metres, of a raw reading. Readings outside
    /// the raw range are clamped to it.
    pub fn metres(&self, raw: u16) -> f64 {
        if self.raw_max == self.raw_min {
            return self.min_metres;
        }
        let (lo, hi) = (self.raw_min.min(self.raw_max), self.raw_min.max(self.raw_max));
        let raw = f64::from(raw.clamp(lo, hi));
        let t = (raw - f64::from(self.raw_min)) / (f64::from(self.raw_max) - f64::from(self.raw_min));
        self.min_metres + t * (self.max_metres - self.min_metres)
    }
}

/// A lens-separation reading from the headset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensSeparation {
    /// The raw reading, as the device reported it.
    pub raw: u16,
    /// The lens separation in metres, if the driver knows how to convert the
    /// raw reading ([`LensSeparationScale`]).
    pub metres: Option<f64>,
    /// When the reading arrived (host time).
    pub received: Instant,
}

/// Follows a distance that changes in steps (such as a lens separation)
/// with a smooth, exponential motion, so rendering does not jolt when it
/// moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeparationSmoother {
    /// How quickly the output follows a change: after one time constant the
    /// output has covered 63 % of a step, after three 95 %.
    pub time_constant: Duration,
    current: Option<f32>,
}

impl Default for SeparationSmoother {
    /// A time constant of 120 ms (chosen; not derived from a measurement: a
    /// step is 95 % covered in about a third of a second).
    fn default() -> Self {
        Self::new(Duration::from_millis(120))
    }
}

impl SeparationSmoother {
    /// A smoother with the given time constant and no value yet.
    pub fn new(time_constant: Duration) -> Self {
        Self { time_constant, current: None }
    }

    /// Moves the output towards `target` for `elapsed` time and returns it.
    /// The first call returns `target` itself.
    pub fn update(&mut self, target: f32, elapsed: Duration) -> f32 {
        let next = match self.current {
            None => target,
            Some(current) => {
                let tau = self.time_constant.as_secs_f32();
                let follow = if tau <= 0.0 { 1.0 } else { 1.0 - (-elapsed.as_secs_f32() / tau).exp() };
                let next = current + (target - current) * follow;
                // Snap the last fraction of a micrometre.
                if (target - next).abs() < 1e-7 { target } else { next }
            }
        };
        self.current = Some(next);
        next
    }

    /// The current output, if any.
    pub fn current(&self) -> Option<f32> {
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Samsung HMD Odyssey's range, as its control device declares it.
    const ODYSSEY: LensSeparationScale =
        LensSeparationScale { raw_min: 0, raw_max: 1856, min_metres: 0.059499, max_metres: 0.072215 };

    #[test]
    fn raw_readings_map_linearly_and_are_clamped() {
        assert!((ODYSSEY.metres(0) - 0.059499).abs() < 1e-12);
        assert!((ODYSSEY.metres(1856) - 0.072215).abs() < 1e-12);
        assert!((ODYSSEY.metres(928) - (0.059499 + 0.072215) / 2.0).abs() < 1e-12);
        assert_eq!(ODYSSEY.metres(4095), ODYSSEY.metres(1856));
        let reversed = LensSeparationScale { raw_min: 100, raw_max: 0, min_metres: 0.06, max_metres: 0.07 };
        assert!((reversed.metres(0) - 0.07).abs() < 1e-12);
        assert!((reversed.metres(200) - 0.06).abs() < 1e-12);
    }

    #[test]
    fn smoother_follows_steps_without_jumping() {
        let mut s = SeparationSmoother::new(Duration::from_millis(100));
        assert_eq!(s.update(0.066, Duration::ZERO), 0.066);
        let frame = Duration::from_micros(11_111);
        let first = s.update(0.068, frame);
        // One 90 Hz frame covers about a tenth of the step.
        assert!(first > 0.066 && first < 0.0663, "{first}");
        let mut value = first;
        for _ in 0..90 {
            let next = s.update(0.068, frame);
            assert!(next >= value && next <= 0.068);
            value = next;
        }
        assert!((value - 0.068).abs() < 1e-6, "{value}");
        assert_eq!(s.current(), Some(value));
    }
}
