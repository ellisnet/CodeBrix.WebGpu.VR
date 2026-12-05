//! Synthetic motion controllers for tests and self-tests: scripted rotation, input,
//! battery, connection times and calibration time, behind the same [`Controller`] trait
//! and [`ControllerSource`] as the real Bluetooth controllers.
//!
//! Every script takes the time in seconds since the [`SyntheticControllerSource`]'s start
//! (an [`Instant`] the caller chooses, so that a self-test can line the controllers' scripts
//! up with its own clock). Motion samples are those a perfect sensor following the scripted
//! rotation would report ([`SyntheticHeadset::sample_at`]), at
//! [`SyntheticControllerSpec::sample_rate_hz`] (200 per second, like the real controllers:
//! measured, one sample every 4.99 to 5.03 ms).
//! Outside its connection intervals a controller is not listed, and once its interval ends
//! an open controller fails its reads, as a hidraw device of a switched-off controller does.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::{Quat, Vec3};
use codebrix_hmd_core::{
    BatteryLevel, Controller, ControllerCalibration, ControllerEvent, ControllerIdentity, ControllerInput, Hand,
    HmdError, HmdResult, SyntheticHeadset, TrackingLed,
};

use crate::controllers::{ControllerCandidate, ControllerSource};

/// A scripted orientation (controller frame to world) at a time in seconds.
pub type OrientationScript = Arc<dyn Fn(f64) -> Quat + Send + Sync>;
/// Scripted buttons and axes at a time in seconds.
pub type InputScript = Arc<dyn Fn(f64) -> ControllerInput + Send + Sync>;

/// What one synthetic controller does.
#[derive(Clone)]
pub struct SyntheticControllerSpec {
    /// The hand it says it is for (`None`: it does not say).
    pub hand: Option<Hand>,
    /// Its name in the listing.
    pub name: String,
    /// Serial number in its calibration.
    pub serial: String,
    /// When it is connected: (from, until) in seconds; `f64::INFINITY` for "to the end".
    pub present: Vec<(f64, f64)>,
    /// How long reading its calibration takes.
    pub calibration_time: Duration,
    /// Motion samples per second.
    pub sample_rate_hz: f64,
    /// Its rotation.
    pub orientation: OrientationScript,
    /// Its buttons and axes.
    pub input: InputScript,
    /// Battery byte reported (0 to 255), without a percentage, so that
    /// `ControllerView::battery_percent` reads it as 0 to 255 (the real driver gives the
    /// percentage itself, `raw * 100 / 255` rounded).
    pub battery_raw: u8,
    /// How many times opening it fails before it works.
    pub fail_opening: usize,
    /// From this time on (seconds) it stops sending anything but stays connected.
    pub silent_from: Option<f64>,
}

impl SyntheticControllerSpec {
    /// A controller connected all the time, calibrating in 0.1 s, held level and pointing
    /// forward (-Z), nothing pressed, battery byte 200, 200 samples per second.
    pub fn new(hand: Option<Hand>, name: &str) -> Self {
        Self {
            hand,
            name: name.to_string(),
            serial: format!("SYNTH-{name}"),
            present: vec![(0.0, f64::INFINITY)],
            calibration_time: Duration::from_millis(100),
            sample_rate_hz: 200.0,
            orientation: Arc::new(|_| Quat::IDENTITY),
            input: Arc::new(|_| ControllerInput::default()),
            battery_raw: 200,
            fail_opening: 0,
            silent_from: None,
        }
    }

    /// The connection interval containing `t`, if any.
    fn interval_at(&self, t: f64) -> Option<(f64, f64)> {
        self.present.iter().copied().find(|(from, until)| (*from..*until).contains(&t))
    }

    /// A calibration with 32 LEDs evenly spaced on a ring of 57 mm radius in the
    /// controller's XY plane, facing outwards. Only the LED count matches the real
    /// controllers: their LEDs are irregularly spaced (1 to 19 degrees apart), at 45 to
    /// 59 mm from the ring's axis and staggered over about 16 mm along it (measured from
    /// the two controllers' factory calibrations, the test fixtures
    /// `crates/codebrix-hmd-wmr/tests/fixtures/odyssey-controller-*-calibration.json`).
    /// This regular ring is symmetric, so it does not suit tests of LED identification.
    pub fn calibration(&self) -> ControllerCalibration {
        let leds = (0..32)
            .map(|i| {
                let a = i as f32 / 32.0 * std::f32::consts::TAU;
                let radial = Vec3::new(a.cos(), a.sin(), 0.0);
                TrackingLed { position: radial * 0.057, normal: radial }
            })
            .collect();
        ControllerCalibration {
            identity: ControllerIdentity {
                hand: self.hand,
                model_name: "synthetic controller".into(),
                device_name: self.name.clone(),
                serial: self.serial.clone(),
                firmware_revision: None,
            },
            inertial_sensors: Vec::new(),
            leds,
        }
    }
}

/// A [`ControllerSource`] of synthetic controllers.
pub struct SyntheticControllerSource {
    start: Instant,
    specs: Vec<SyntheticControllerSpec>,
    opened: AtomicUsize,
    failures_left: Mutex<Vec<usize>>,
}

impl SyntheticControllerSource {
    /// Controllers following `specs`, with every script's time counted from `start`.
    pub fn new(start: Instant, specs: Vec<SyntheticControllerSpec>) -> Self {
        let failures_left = Mutex::new(specs.iter().map(|s| s.fail_opening).collect());
        Self { start, specs, opened: AtomicUsize::new(0), failures_left }
    }

    /// Seconds since the scripts' start.
    pub fn time(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// How long since the scripts' start.
    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    /// How many times a controller was opened (failed openings included).
    pub fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }
}

impl ControllerSource for SyntheticControllerSource {
    fn enumerate(&self) -> HmdResult<Vec<ControllerCandidate>> {
        let t = self.time();
        Ok(self
            .specs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.interval_at(t).is_some())
            .map(|(i, s)| ControllerCandidate { key: format!("synthetic/{i}"), hand: s.hand, name: s.name.clone() })
            .collect())
    }

    fn open(&self, candidate: &ControllerCandidate) -> HmdResult<Box<dyn Controller>> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        let index: usize = candidate
            .key
            .strip_prefix("synthetic/")
            .and_then(|i| i.parse().ok())
            .filter(|i| *i < self.specs.len())
            .ok_or_else(|| HmdError::NotFound(format!("no synthetic controller {}", candidate.key)))?;
        {
            let mut failures = self.failures_left.lock().unwrap_or_else(|e| e.into_inner());
            if failures[index] > 0 {
                failures[index] -= 1;
                return Err(HmdError::Io(io::Error::new(io::ErrorKind::PermissionDenied, "scripted failure")));
            }
        }
        let spec = self.specs[index].clone();
        let (_, until) = spec.interval_at(self.time()).ok_or_else(gone)?;
        Ok(Box::new(SyntheticController { spec, start: self.start, until, next_sample: None, sent_input: None, sent_battery: false }))
    }
}

fn gone() -> HmdError {
    HmdError::Io(io::Error::new(io::ErrorKind::NotConnected, "synthetic controller switched off"))
}

/// One opened synthetic controller.
struct SyntheticController {
    spec: SyntheticControllerSpec,
    start: Instant,
    /// End of the connection interval it was opened in.
    until: f64,
    next_sample: Option<u64>,
    sent_input: Option<ControllerInput>,
    sent_battery: bool,
}

impl SyntheticController {
    fn time(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }
}

impl Controller for SyntheticController {
    fn model_name(&self) -> &str {
        "synthetic controller"
    }

    fn hand(&self) -> Option<Hand> {
        self.spec.hand
    }

    fn read_calibration(&mut self) -> HmdResult<ControllerCalibration> {
        let done = Instant::now() + self.spec.calibration_time;
        while Instant::now() < done {
            if self.time() >= self.until {
                return Err(gone());
            }
            std::thread::sleep(Duration::from_millis(5).min(done.saturating_duration_since(Instant::now())));
        }
        Ok(self.spec.calibration())
    }

    fn start(&mut self) -> HmdResult<()> {
        self.next_sample = Some((self.time() * self.spec.sample_rate_hz).ceil() as u64);
        Ok(())
    }

    fn poll_events(&mut self, timeout: Duration, events: &mut Vec<ControllerEvent>) -> HmdResult<usize> {
        let Some(next) = self.next_sample else {
            return Err(HmdError::InvalidState("not started".into()));
        };
        let period = 1.0 / self.spec.sample_rate_hz;
        let due = next as f64 * period;
        let now = self.time();
        if now >= self.until {
            return Err(gone());
        }
        if due > now {
            std::thread::sleep(Duration::from_secs_f64(due - now).min(timeout));
        }
        let now = self.time();
        if self.spec.silent_from.is_some_and(|s| now >= s) {
            return Ok(0);
        }
        let before = events.len();
        let mut k = next;
        while k as f64 * period <= now {
            let t = k as f64 * period;
            let input = (self.spec.input)(t);
            if self.sent_input.is_none_or(|s| s.differs_from(&input, 0.005)) {
                self.sent_input = Some(input);
                events.push(ControllerEvent::Input(input));
            }
            events.push(ControllerEvent::Imu(SyntheticHeadset::sample_at(&*self.spec.orientation, t)));
            k += 1;
        }
        self.next_sample = Some(k);
        if !self.sent_battery {
            self.sent_battery = true;
            events.push(ControllerEvent::Battery(BatteryLevel { raw: self.spec.battery_raw, percent: None }));
        }
        Ok(events.len() - before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_core::{ButtonSet, ControllerButton};

    #[test]
    fn controllers_are_listed_only_while_connected() {
        let mut spec = SyntheticControllerSpec::new(Some(Hand::Left), "a");
        spec.present = vec![(0.0, 0.05), (10.0, 11.0)];
        let source = SyntheticControllerSource::new(Instant::now(), vec![spec]);
        assert_eq!(source.enumerate().unwrap().len(), 1);
        std::thread::sleep(Duration::from_millis(60));
        assert!(source.enumerate().unwrap().is_empty());
        let candidate = ControllerCandidate { key: "synthetic/0".into(), hand: None, name: "a".into() };
        assert!(source.open(&candidate).is_err());
    }

    #[test]
    fn samples_and_input_follow_the_scripts_until_switched_off() {
        let mut spec = SyntheticControllerSpec::new(Some(Hand::Right), "b");
        spec.present = vec![(0.0, 0.25)];
        spec.calibration_time = Duration::ZERO;
        spec.orientation = Arc::new(|t| Quat::from_rotation_y(t as f32));
        spec.input = Arc::new(|t| ControllerInput {
            buttons: ButtonSet::EMPTY.with(ControllerButton::Grip, t > 0.05),
            trigger: 0.5,
            ..Default::default()
        });
        let source = SyntheticControllerSource::new(Instant::now(), vec![spec]);
        let candidate = source.enumerate().unwrap().remove(0);
        let mut c = source.open(&candidate).unwrap();
        assert_eq!(c.read_calibration().unwrap().leds.len(), 32);
        c.start().unwrap();
        let mut events = Vec::new();
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_millis(150) {
            c.poll_events(Duration::from_millis(5), &mut events).unwrap();
        }
        let samples: Vec<_> = events.iter().filter_map(|e| if let ControllerEvent::Imu(s) = e { Some(*s) } else { None }).collect();
        assert!((25..=35).contains(&samples.len()), "{}", samples.len());
        assert!(samples.iter().all(|s| (s.gyro.y - 1.0).abs() < 1e-3));
        let inputs = events.iter().filter(|e| matches!(e, ControllerEvent::Input(_))).count();
        assert_eq!(inputs, 2, "released, then grip held");
        assert!(events.iter().any(|e| matches!(e, ControllerEvent::Battery(b) if b.raw == 200)));
        std::thread::sleep(Duration::from_millis(120));
        assert!(c.poll_events(Duration::from_millis(5), &mut events).is_err());
    }
}
