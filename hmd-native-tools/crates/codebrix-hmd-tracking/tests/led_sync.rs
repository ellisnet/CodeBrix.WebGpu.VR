//! The LED sync and the scripted session in simulation: a headset at 90 frames per
//! second (room, controller, controller), two controllers whose clocks run apart from
//! the host's, Bluetooth delays both ways, the driver's timesync and keepalive logic
//! (`LedSyncDriver`, exactly as the real driver runs it) and a model of the
//! controllers' LEDs. The session plan runs adaptively as `hmd-tool led-session` runs
//! it, and the analysis must recover what the model did.
//!
//! The synced LEDs follow the MEASURED pulse of the 2017 Odyssey controllers
//! ([`measured_pulse_level`]: the Odyssey profile's `controllers.ledPulse`, the same
//! model `codebrix_hmd_tracking::led_sync`'s own tests and `hmd-tool led-sync-shadow`
//! use; the measurements are in `led_sync`'s module documentation): a lit plateau about
//! 1.75 ms wide, a steep fall and a dim tail at 7 to 10 % of the plateau's energy,
//! centred a fixed (to the host unknown) firmware delay after the moment the last
//! timesync named, with the intensity acting as a drive level (energy per LED growing
//! with the intensity to the power 0.7, as fitted to the intensity steps of a guided
//! session's re-run with both hands still). The 5 ms firmware delay, the 2 to 6 ms
//! report and 3 to 5 ms packet transport delays and the clock offsets and drifts below
//! are CHOSEN values of the simulation, not measurements. With LED train type 1, the
//! default, each
//! controller pulses once per 11.1 ms frame period, as measured; the second synced model
//! pulses once per 33.3 ms cycle, in the first controller frame only, which is close to
//! what train type 2 was measured to do. The two other models are what the session's
//! first experiment must tell apart from synced pulses and were not seen on this
//! hardware: LEDs that are simply on, and pulses that run free of the timesync.

use std::sync::Arc;

use glam::Vec3;
use codebrix_hmd_core::{CameraFrameKind, ControllerEvent, Hand, ImuSample};
use codebrix_hmd_tracking::led_session::{Experiment, FrameMeasure, SessionPlan, SessionStep, StepResult, analyse, next_steps};
use codebrix_hmd_tracking::led_sync::{LedSync, LedSyncSettings};
use codebrix_hmd_wmr::controller::led::{LedSyncDriver, decode_timesync};

const FRAME_NS: f64 = 1e9 / 90.0;
const CYCLE_NS: f64 = 3.0 * FRAME_NS;

/// What the LEDs do.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Leds {
    /// Always on.
    Constant,
    /// Pulses every `period_ns` from a fixed phase, whatever the host sends.
    FreeRunning { period_ns: f64 },
    /// Pulses of the measured shape placed by the timesyncs: the plateau's centre
    /// `delay_ns` after the named time, then every `period_ns` ([`FRAME_NS`]: LED train
    /// type 1; [`CYCLE_NS`]: one pulse per cycle).
    Synced { delay_ns: f64, period_ns: f64 },
}

struct Controller {
    /// device = host - clock_offset (+ drift)
    clock_offset_ns: f64,
    drift: f64,
    driver: LedSyncDriver,
    /// Packets on their way: (arrival host time, bytes).
    in_flight: Vec<(f64, Vec<u8>)>,
    /// Device time of the newest named frame, and the intensity.
    phase: Option<(f64, u16)>,
    next_report_device_ns: f64,
}

impl Controller {
    fn device(&self, host: f64) -> f64 {
        host * (1.0 + self.drift) - self.clock_offset_ns
    }
    fn host(&self, device: f64) -> f64 {
        (device + self.clock_offset_ns) / (1.0 + self.drift)
    }
}

/// Simple deterministic noise.
struct Rng(u64);
impl Rng {
    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Overlap of [a0, a1] with box pulses of `width` starting at `start + k * period` (the
/// free-running model).
fn overlap(a0: f64, a1: f64, start: f64, period: f64, width: f64) -> f64 {
    let k0 = ((a0 - start - width) / period).floor() as i64;
    (k0..=k0 + 2)
        .map(|k| {
            let p0 = start + k as f64 * period;
            (a1.min(p0 + width) - a0.max(p0)).max(0.0)
        })
        .sum()
}

/// The Samsung HMD Odyssey controllers' measured pulse, from their profile
/// (`controllers.ledPulse`).
fn measured_pulse_level(d_us: f64) -> f64 {
    static PULSE: std::sync::OnceLock<codebrix_hmd_profile::PulseModel> = std::sync::OnceLock::new();
    PULSE
        .get_or_init(|| codebrix_hmd_profile::testing::odyssey().controllers.and_then(|c| c.led_pulse).expect("the Odyssey profile states its pulse"))
        .level(d_us)
}

/// Light gathered over [a0, a1] (nanoseconds of full brightness) from pulses of the
/// measured shape ([`measured_pulse_level`]) centred at `centre + k * period`.
fn measured_overlap(a0: f64, a1: f64, centre: f64, period: f64) -> f64 {
    let n = ((a1 - a0) / 10_000.0).ceil().max(1.0) as usize;
    let w = (a1 - a0) / n as f64;
    (0..n)
        .map(|i| {
            let d = (a0 + (i as f64 + 0.5) * w - centre).rem_euclid(period);
            let d = if d > period / 2.0 { d - period } else { d };
            measured_pulse_level(d / 1000.0) * w
        })
        .sum()
}

/// Pulse length of the free-running model per intensity unit (200 -> 100 us).
const NS_PER_INTENSITY: f64 = 500.0;
/// The synced model's drive: energy per LED relative to intensity 200, to the power 0.7.
fn drive(intensity: u16) -> f64 {
    (f64::from(intensity) / 200.0).powf(0.7)
}
const MIN_DELAY_NS: f64 = 2.0e6;
const FIRMWARE_DELAY_NS: f64 = 5.0e6;

struct Outcome {
    results: Vec<StepResult>,
    timesyncs: u64,
    keepalives: u64,
}

fn run_session(leds: Leds, plan: &SessionPlan, time_scale: f64, seed: u64) -> Outcome {
    let sync = LedSync::new(LedSyncSettings::default());
    let mut rng = Rng(seed);
    let mut controllers: Vec<Controller> = (0..2)
        .map(|i| Controller {
            clock_offset_ns: 4.0e9 + i as f64 * 1.3e9,
            drift: if i == 0 { 25e-6 } else { -40e-6 },
            driver: LedSyncDriver::default(),
            in_flight: Vec::new(),
            phase: None,
            next_report_device_ns: 0.0,
        })
        .collect();
    for c in &mut controllers {
        c.next_report_device_ns = c.device(0.0).max(0.0);
    }
    let free_phase = [1.7e6, 9.3e6];
    let mut results: Vec<StepResult> = Vec::new();
    let mut frame_index: u64 = 0;
    let mut host = 0.0f64;
    let mut timesyncs = 0;
    let mut keepalives = 0;
    while let Some(steps) = next_steps(plan, &results) {
        for step in steps {
            let seconds = step.seconds * time_scale;
            apply(&sync, &step);
            let step_start = host;
            let mut frames: Vec<FrameMeasure> = Vec::new();
            while host < step_start + seconds * 1e9 {
                let frame_host = frame_index as f64 * FRAME_NS + 1e9;
                // Everything that happens before this frame: status reports and packets.
                for c in &mut controllers {
                    loop {
                        let report_host = c.host(c.next_report_device_ns);
                        if report_host >= frame_host {
                            break;
                        }
                        let arrival = report_host + MIN_DELAY_NS + rng.uniform() * 4.0e6;
                        let events = [ControllerEvent::Imu(ImuSample { timestamp_ns: c.next_report_device_ns as u64, accel: Vec3::ZERO, gyro: Vec3::ZERO })];
                        let mut out = Vec::new();
                        c.driver.after_report(&sync.control(c_hand(c.clock_offset_ns)), &events, None, arrival as u64, &mut out);
                        for p in out {
                            c.in_flight.push((arrival + 3.0e6 + rng.uniform() * 2.0e6, p));
                        }
                        c.next_report_device_ns += 5.0e6;
                    }
                    c.in_flight.sort_by(|a, b| a.0.total_cmp(&b.0));
                    while c.in_flight.first().is_some_and(|p| p.0 < frame_host) {
                        let (_, p) = c.in_flight.remove(0);
                        if let Some(f) = decode_timesync(&p) {
                            c.phase = Some((f.ts_us as f64 * 1000.0, f.intensity));
                        }
                    }
                }
                let kind = if frame_index.is_multiple_of(3) { CameraFrameKind::RoomTracking } else { CameraFrameKind::ControllerTracking };
                // The pipeline's view: the exposure midpoint with a little jitter.
                sync.note_frame_set(kind, frame_index, (frame_host + rng.uniform() * 50e3) as u64);
                if kind == CameraFrameKind::ControllerTracking && host >= step_start + plan.settle_s * time_scale * 1e9 {
                    let exposure = f64::from(step.exposure_us) * 1000.0;
                    let (a0, a1) = (frame_host - exposure / 2.0, frame_host + exposure / 2.0);
                    // Clutter: 50 energy per 1000 us of exposure.
                    let mut energy = 50.0 * exposure / 1e6;
                    let mut peak: f64 = 30.0 * exposure / 1e6;
                    for (i, c) in controllers.iter().enumerate() {
                        let lit = match leds {
                            Leds::Constant => exposure,
                            Leds::FreeRunning { period_ns } => {
                                let width = 200.0 * NS_PER_INTENSITY;
                                overlap(c.device(a0), c.device(a1), free_phase[i], period_ns, width)
                            }
                            Leds::Synced { delay_ns, period_ns } => match c.phase {
                                Some((named, intensity)) if step.sync => {
                                    drive(intensity) * measured_overlap(c.device(a0), c.device(a1), named + delay_ns, period_ns)
                                }
                                // Before any timesync: off.
                                _ => 0.0,
                            },
                        };
                        // 4 energy per lit microsecond per controller.
                        energy += 4.0 * lit / 1000.0;
                        peak = peak.max((0.6 * lit / 1000.0).min(255.0));
                    }
                    energy *= 1.0 + 0.05 * (rng.uniform() - 0.5);
                    let position = if frame_index % 3 == 1 { 1 } else { 2 };
                    frames.push(FrameMeasure { t: (host - step_start) / 1e9, position, blobs: 4, energy: energy as f32, top_peak: peak as f32 });
                }
                frame_index += 1;
                host = frame_host;
            }
            results.push(StepResult { step, frames });
        }
    }
    for c in &controllers {
        timesyncs += c.driver.counters().timesyncs;
        keepalives += c.driver.counters().keepalives;
    }
    Outcome { results, timesyncs, keepalives }
}

// The two controllers are told apart by their clock offsets (4.0 s: left, 5.3 s: right).
fn c_hand(clock_offset_ns: f64) -> Hand {
    if clock_offset_ns < 5.0e9 { Hand::Left } else { Hand::Right }
}

fn apply(sync: &Arc<LedSync>, step: &SessionStep) {
    for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
        sync.control(hand).set(LedSyncSettings {
            enabled: step.sync,
            intensity: step.intensity,
            offset_us: step.offset_us[i],
            auto_intensity: step.auto_intensity,
            ..LedSyncSettings::default()
        });
    }
}

#[test]
fn synced_pulses_are_found_and_the_best_offset_lines_them_up_with_the_exposure() {
    let plan = SessionPlan::default();
    let out = run_session(Leds::Synced { delay_ns: FIRMWARE_DELAY_NS, period_ns: FRAME_NS }, &plan, 0.4, 7);
    let a = analyse(&out.results);
    for l in &a.lines {
        eprintln!("{l}");
    }
    assert!(out.timesyncs > 100 && out.keepalives > 100, "{} timesyncs, {} keepalives", out.timesyncs, out.keepalives);
    assert_eq!(a.sync_takes_effect, Some(true));
    // The plateau's centre on the exposure's middle: named + delay = frame,
    // named = frame - min transport delay (the clock estimate's bias) + offset.
    let truth = (MIN_DELAY_NS - FIRMWARE_DELAY_NS) / 1000.0;
    let best = a.best_offset_us.expect("an offset");
    assert!((best as f64 - truth).abs() < 350.0, "best {best} us, truth {truth:.0} us");
    // At the best offset the LEDs light every controller frame (final step).
    let last = out.results.last().unwrap();
    assert_eq!(last.step.experiment, Experiment::Final);
    let lit = last.frames.iter().filter(|f| f.energy > 300.0).count();
    assert!(lit as f64 >= 0.95 * last.frames.len() as f64, "{lit} of {}", last.frames.len());
    // Each controller pulses every frame period, so one offset lights both controller
    // frames alike: no separation by frame (as on the hardware).
    assert_eq!(a.split_works, Some(false));
    assert!(a.best_intensity.is_some());
    // The pulse length the session reports: the lit plateau's width at the working
    // exposure plus that exposure. On the hardware this analysis gave about 1.9 ms (the
    // first run of the session with the Odyssey controllers); the model gives the same.
    let pulse = a.pulse_length_us.expect("a pulse length");
    assert!((1700..=2100).contains(&pulse), "pulse {pulse} us");
    // Without timesync these LEDs are dark: E1 cannot tell.
    assert_eq!(a.without_sync, "unclear");
}

#[test]
fn one_pulse_per_cycle_lets_the_two_controllers_use_different_frames() {
    // The coarse sweep narrowed to about +-5 ms around its centre (300 us steps instead of
    // 1000), so that the plateau found is the one in the FIRST controller frame. The
    // split step moves the right controller one frame later than the best offset, which
    // assumes exactly that; with one pulse per cycle the default +-16 ms sweep can find
    // the second controller frame's plateau just as bright, and the split then moves the
    // right one into the room frame and reports no separation. (A limitation of the
    // session plan; it does not arise with LED train type 1, whose pulses light every
    // frame and which cannot be split by frame anyway.)
    let plan = SessionPlan { coarse_step_us: 300, ..SessionPlan::default() };
    let out = run_session(Leds::Synced { delay_ns: FIRMWARE_DELAY_NS, period_ns: CYCLE_NS }, &plan, 0.4, 11);
    let a = analyse(&out.results);
    for l in &a.lines {
        eprintln!("{l}");
    }
    assert_eq!(a.sync_takes_effect, Some(true));
    assert_eq!(a.split_works, Some(true));
}

#[test]
fn constant_leds_show_no_plateau_and_grow_with_the_exposure() {
    let plan = SessionPlan::default();
    let out = run_session(Leds::Constant, &plan, 0.3, 3);
    let a = analyse(&out.results);
    for l in &a.lines {
        eprintln!("{l}");
    }
    assert_eq!(a.sync_takes_effect, Some(false));
    assert_eq!(a.without_sync, "constant");
}

#[test]
fn free_running_pulses_flicker_and_ignore_the_timesync() {
    let plan = SessionPlan::default();
    // 33.40 ms instead of 33.33: the pulses drift through the exposures.
    let out = run_session(Leds::FreeRunning { period_ns: 33.40e6 }, &plan, 0.3, 5);
    let a = analyse(&out.results);
    for l in &a.lines {
        eprintln!("{l}");
    }
    assert_eq!(a.without_sync, "pulsed, free-running");
    assert_eq!(a.sync_takes_effect, Some(false));
    assert_eq!(a.best_offset_us, None);
}
