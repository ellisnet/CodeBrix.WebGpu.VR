//! Automatic exposure and gain for the room-tracking frames.
//!
//! Pure arithmetic: it never touches the device. Its caller (the live capture in
//! `codebrix_hmd_record::live`) feeds it each room-tracking frame's brightness and the
//! exposure and gain that frame's metadata row reports ([`super::FrameMetadata`]), and
//! sends the settings it returns with [`super::WmrCameras::set_exposure_gain`]. The
//! controller-tracking frames are never touched by it: they keep the fixed settings the
//! controller tracking chose.
//!
//! # Policy
//!
//! Feature tracking suffers far more from motion blur than from sensor
//! noise, so the controller looks for the *shortest* exposure that reaches
//! the target brightness. It works on the total amount of light gathered,
//! `exposure x gain / 16` (the gain is close to linear in its value, with 16
//! as unity: observed on the Odyssey's head-tracking cameras, whose brightness above
//! the black level grew in proportion to exposure x gain; the measurement's data is
//! not kept, so treat the linearity as approximate; 16 as the lowest gain is
//! Monado's `WMR_MIN_GAIN`), and splits that total in three stages:
//!
//! 1. at the lowest gain, the exposure grows from its minimum up to the
//!    *knee* ([`AutoExposureConfig::knee_exposure_us`], a few milliseconds);
//! 2. then, with the exposure held at the knee, the gain grows to its
//!    maximum;
//! 3. only then does the exposure grow beyond the knee, up to
//!    [`AutoExposureConfig::max_exposure_us`].
//!
//! Darker scenes walk this path forwards, brighter ones backwards. Setting
//! the knee equal to the maximum exposure gives "exposure first", setting
//! it to the minimum gives "gain first".
//!
//! # Control
//!
//! The brightness measure is the mean grey level without the brightest 2 %
//! of the pixels (lamps and windows do not dominate it), minus the sensor's
//! black level. Every frame reports the exposure and gain it was actually
//! taken with (its metadata row), so each measurement says how much light
//! *that* frame needed: `ideal = actual total x target / measured`. The
//! controller moves its command a fraction of the way towards that ideal
//! (in the logarithm) and never further than a set factor. After each
//! command it waits until a frame shows the commanded settings (or
//! [`AutoExposureConfig::max_wait_frames`] frames have passed) before it
//! decides again, so the delay of a few frames before a command takes
//! effect, and frames whose brightness says little (nearly black ones),
//! cannot pile up corrections.
//!
//! The brightness error is averaged (in the logarithm) over the last
//! [`AutoExposureConfig::average_frames`] frames taken with the same
//! settings, so noisy measurements in a dim scene do not make it hunt; an
//! error of more than a factor of two is acted on after two frames.
//!
//! A hysteresis band keeps it still: it starts correcting only when the
//! brightness is off by more than [`AutoExposureConfig::start_band`] and
//! stops as soon as it is within [`AutoExposureConfig::settle_band`].
//! Exposures are whole sensor lines (set the line time with
//! [`AutoExposure::set_exposure_quantum_us`]); the controller rounds the
//! exposure down to whole lines and makes up the difference with gain, so
//! coarse line steps at very short exposures cannot cause a limit cycle.

use std::fmt;

use codebrix_hmd_core::ImageStatistics;

use super::{MAX_EXPOSURE_US, MAX_GAIN, MIN_EXPOSURE_US, MIN_GAIN};

/// Gain value that amplifies by one.
pub const UNITY_GAIN: f64 = 16.0;

/// Settings of the automatic exposure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoExposureConfig {
    /// Brightness to reach, as a grey level (0 to 255) of the measure
    /// described in the module documentation. The default 80 is chosen; not
    /// derived from a measurement.
    pub target: f64,
    /// Grey level of a pixel that receives no light. The Odyssey's cameras
    /// read about 4: observed on controller frames with no exposure at all
    /// (their power-up setting, 0 lines at gain 16; black whatever is in view),
    /// which read a mean grey of 3.8, median 4.
    pub black_level: f64,
    /// Fraction of the brightest pixels left out of the measure.
    pub ignore_brightest: f64,
    /// Relative brightness error that starts a correction (0.15: off by more
    /// than 15 %).
    pub start_band: f64,
    /// Relative brightness error at which a correction ends.
    pub settle_band: f64,
    /// Fraction (in the logarithm) of the way to the ideal setting the
    /// command moves per frame, 0 to 1.
    pub damping: f64,
    /// Largest factor by which one command may change the total light.
    pub max_step: f64,
    /// Most frames to wait for a command to show in the frames' metadata
    /// before deciding again anyway.
    pub max_wait_frames: u32,
    /// Frames with the same settings whose brightness errors are averaged.
    pub average_frames: u32,
    /// Shortest exposure in microseconds.
    pub min_exposure_us: f64,
    /// Exposure up to which exposure is raised before gain (see the module
    /// documentation), in microseconds. The default 2000 us is chosen; not
    /// derived from a measurement (the policy it serves is in the module
    /// documentation). The other defaults (bands 15 % and 5 %, damping 0.6,
    /// a step of at most x2, waiting at most 6 frames, averaging 4 frames, 2 %
    /// of the brightest pixels left out) are chosen as well; the unit tests
    /// below check that they settle without hunting on a simulated camera.
    pub knee_exposure_us: f64,
    /// Longest exposure in microseconds.
    pub max_exposure_us: f64,
    /// Lowest gain.
    pub min_gain: u8,
    /// Highest gain.
    pub max_gain: u8,
}

impl Default for AutoExposureConfig {
    fn default() -> Self {
        Self {
            target: 80.0,
            black_level: 4.0,
            ignore_brightest: 0.02,
            start_band: 0.15,
            settle_band: 0.05,
            damping: 0.6,
            max_step: 2.0,
            max_wait_frames: 6,
            average_frames: 4,
            min_exposure_us: MIN_EXPOSURE_US as f64,
            knee_exposure_us: 2000.0,
            max_exposure_us: MAX_EXPOSURE_US as f64,
            min_gain: MIN_GAIN,
            max_gain: MAX_GAIN,
        }
    }
}

impl AutoExposureConfig {
    /// Checks that the settings make sense.
    pub fn validate(&self) -> Result<(), String> {
        let c = self;
        if !(c.target > c.black_level + 1.0 && c.target < 255.0) {
            return Err(format!(
                "target {} must lie between the black level + 1 and 255",
                c.target
            ));
        }
        if !(0.0..0.5).contains(&c.ignore_brightest) {
            return Err("ignore_brightest must be between 0 and 0.5".to_string());
        }
        if !(c.settle_band > 0.0 && c.start_band > c.settle_band) {
            return Err("need 0 < settle_band < start_band".to_string());
        }
        if !(c.damping > 0.0 && c.damping <= 1.0)
            || c.max_step <= 1.0
            || c.max_wait_frames == 0
            || c.average_frames == 0
        {
            return Err(
                "need 0 < damping <= 1, max_step > 1, max_wait_frames > 0 and average_frames > 0"
                    .to_string(),
            );
        }
        if !(MIN_EXPOSURE_US as f64 <= c.min_exposure_us
            && c.min_exposure_us <= c.knee_exposure_us
            && c.knee_exposure_us <= c.max_exposure_us
            && c.max_exposure_us <= MAX_EXPOSURE_US as f64)
        {
            return Err(format!(
                "need {MIN_EXPOSURE_US} <= min_exposure_us <= knee_exposure_us <= max_exposure_us <= {MAX_EXPOSURE_US}"
            ));
        }
        if !(MIN_GAIN <= c.min_gain && c.min_gain <= c.max_gain) {
            return Err(format!("need {MIN_GAIN} <= min_gain <= max_gain"));
        }
        Ok(())
    }
}

/// Exposure and gain as commanded to the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExposureSettings {
    /// Exposure in microseconds.
    pub exposure_us: u16,
    /// Gain (16 is unity).
    pub gain: u8,
}

impl ExposureSettings {
    /// Total light gathered, `exposure x gain / 16`, in microseconds at
    /// unity gain.
    pub fn total(&self) -> f64 {
        self.exposure_us as f64 * self.gain as f64 / UNITY_GAIN
    }
}

impl fmt::Display for ExposureSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} us, gain {}", self.exposure_us, self.gain)
    }
}

/// One frame's brightness and the settings it was actually taken with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measurement {
    /// The brightness measure (see [`AutoExposure::brightness`]).
    pub brightness: f64,
    /// Exposure the frame was taken with, in microseconds (from its
    /// metadata).
    pub exposure_us: f64,
    /// Gain the frame was taken with (from its metadata).
    pub gain: f64,
}

/// What the controller is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoExposureState {
    /// No measurement yet.
    Starting,
    /// Within the tolerance; holding still.
    Settled,
    /// Correcting.
    Adjusting,
    /// The scene is too dark: longest exposure and highest gain allowed.
    AtMaximum,
    /// The scene is too bright: shortest exposure and lowest gain.
    AtMinimum,
}

/// The automatic exposure controller (see the module documentation).
#[derive(Debug, Clone)]
pub struct AutoExposure {
    config: AutoExposureConfig,
    command: ExposureSettings,
    quantum_us: f64,
    adjusting: bool,
    state: AutoExposureState,
    last_error: f64,
    commands: u64,
    /// Frames seen since the last command, while waiting for it to show.
    waiting: Option<u32>,
    /// Recent brightness errors (log ratios) of frames with the settings
    /// `window_settings` (exposure, gain as reported).
    window: Vec<f64>,
    window_settings: (f64, f64),
}

impl AutoExposure {
    /// Creates the controller, starting from the settings the cameras were
    /// last given.
    ///
    /// # Panics
    ///
    /// If the configuration does not [validate](AutoExposureConfig::validate).
    pub fn new(config: AutoExposureConfig, initial: ExposureSettings) -> Self {
        if let Err(e) = config.validate() {
            panic!("invalid automatic exposure settings: {e}");
        }
        Self {
            config,
            command: initial,
            quantum_us: 0.0,
            adjusting: false,
            state: AutoExposureState::Starting,
            last_error: 0.0,
            commands: 0,
            waiting: None,
            window: Vec::new(),
            window_settings: (f64::NAN, f64::NAN),
        }
    }

    /// The configuration.
    pub fn config(&self) -> &AutoExposureConfig {
        &self.config
    }

    /// The settings last commanded.
    pub fn command(&self) -> ExposureSettings {
        self.command
    }

    /// What the controller is doing.
    pub fn state(&self) -> AutoExposureState {
        self.state
    }

    /// The last measured brightness error as a ratio (1.0: on target, 2.0:
    /// twice as bright as wanted), black level removed.
    pub fn last_error_ratio(&self) -> f64 {
        self.last_error.exp()
    }

    /// Number of changed settings issued so far.
    pub fn command_count(&self) -> u64 {
        self.commands
    }

    /// Tells the controller that exposures are whole multiples of
    /// `quantum_us` (the sensor's line time; 0: continuous).
    pub fn set_exposure_quantum_us(&mut self, quantum_us: f64) {
        self.quantum_us = quantum_us.max(0.0);
    }

    /// The brightness measure of an image: its mean grey level without the
    /// brightest pixels.
    pub fn brightness(&self, statistics: &ImageStatistics) -> f64 {
        statistics.trimmed_mean(self.config.ignore_brightest)
    }

    fn min_total(&self) -> f64 {
        self.config.min_exposure_us * self.config.min_gain as f64 / UNITY_GAIN
    }

    fn max_total(&self) -> f64 {
        self.config.max_exposure_us * self.config.max_gain as f64 / UNITY_GAIN
    }

    /// Total light the device really gathers with `settings`: the exposure
    /// rounded down to whole lines, times the gain.
    pub fn effective_total(&self, settings: ExposureSettings) -> f64 {
        let q = self.quantum_us;
        let exposure = if q > 0.0 {
            (settings.exposure_us as f64 / q).floor() * q
        } else {
            settings.exposure_us as f64
        };
        exposure * settings.gain as f64 / UNITY_GAIN
    }

    /// Splits a total amount of light into exposure and gain following the
    /// policy in the module documentation.
    pub fn split(&self, total: f64) -> ExposureSettings {
        let c = &self.config;
        let total = total.clamp(self.min_total(), self.max_total());
        let g_min = c.min_gain as f64 / UNITY_GAIN;
        let g_max = c.max_gain as f64 / UNITY_GAIN;
        let mut exposure = if total <= c.knee_exposure_us * g_min {
            total / g_min
        } else if total <= c.knee_exposure_us * g_max {
            c.knee_exposure_us
        } else {
            total / g_max
        };
        exposure = exposure.clamp(c.min_exposure_us, c.max_exposure_us);
        let q = self.quantum_us;
        let command_us = if q > 0.0 {
            // Whole lines, rounded down (the gain makes up the rest), but
            // at least the minimum; command the middle of the line so the
            // device's own rounding cannot pick a neighbour.
            let min_lines = (c.min_exposure_us / q).ceil().max(1.0);
            let max_lines = (c.max_exposure_us / q).floor().max(min_lines);
            let lines = (exposure / q).floor().clamp(min_lines, max_lines);
            exposure = lines * q;
            ((lines + 0.5) * q).min(c.max_exposure_us.max(exposure))
        } else {
            exposure
        };
        let gain = (total / exposure * UNITY_GAIN)
            .round()
            .clamp(c.min_gain as f64, c.max_gain as f64);
        ExposureSettings {
            exposure_us: command_us.round().clamp(1.0, u16::MAX as f64) as u16,
            gain: gain as u8,
        }
    }

    /// Takes one frame's measurement; returns new settings to command, if
    /// they changed.
    pub fn update(&mut self, m: Measurement) -> Option<ExposureSettings> {
        let c = self.config;
        if let Some(frames) = self.waiting {
            if self.shows_command(&m) || frames + 1 >= c.max_wait_frames {
                self.waiting = None;
            } else {
                self.waiting = Some(frames + 1);
                return None;
            }
        }
        let signal = (m.brightness - c.black_level).max(0.25);
        let wanted = c.target - c.black_level;
        if self.window_settings != (m.exposure_us, m.gain) {
            self.window.clear();
            self.window_settings = (m.exposure_us, m.gain);
        }
        if self.window.len() >= c.average_frames as usize {
            self.window.remove(0);
        }
        self.window.push((signal / wanted).ln());
        let error = self.window.iter().sum::<f64>() / self.window.len() as f64;
        self.last_error = error;
        let enough = self.window.len() >= c.average_frames as usize
            || (self.window.len() >= 2 && error.abs() > 2f64.ln())
            || self.state == AutoExposureState::Starting;
        if !enough {
            return None;
        }
        if self.adjusting {
            if error.abs() < (1.0 + c.settle_band).ln() {
                self.adjusting = false;
            }
        } else if error.abs() > (1.0 + c.start_band).ln() {
            self.adjusting = true;
        }
        if !self.adjusting {
            self.state = AutoExposureState::Settled;
            return None;
        }
        let actual = (m.exposure_us * m.gain / UNITY_GAIN).max(1e-3);
        let ideal = actual * (-error).exp();
        let current = self.effective_total(self.command).max(1e-3);
        let limit = c.max_step.ln();
        let step = (c.damping * (ideal / current).ln()).clamp(-limit, limit);
        let next = self.split(current * step.exp());
        let at_max = self.split(f64::INFINITY);
        let at_min = self.split(0.0);
        self.state = if ideal >= self.max_total() && next == at_max {
            AutoExposureState::AtMaximum
        } else if ideal <= self.min_total() && next == at_min {
            AutoExposureState::AtMinimum
        } else {
            AutoExposureState::Adjusting
        };
        if next == self.command {
            return None;
        }
        self.command = next;
        self.commands += 1;
        self.waiting = Some(0);
        Some(next)
    }

    /// Whether a frame was taken with the settings last commanded.
    fn shows_command(&self, m: &Measurement) -> bool {
        let q = self.quantum_us;
        let exposure_matches = if q > 0.0 {
            (self.command.exposure_us as f64 / q).floor() == (m.exposure_us / q).round()
        } else {
            (self.command.exposure_us as f64 - m.exposure_us).abs() < 50.0
        };
        exposure_matches && (self.command.gain as f64 - m.gain).abs() < 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A simulated camera: brightness = black + light x exposure x
    /// (gain / 16)^gamma, with noise, saturation, whole sensor lines, and
    /// commands taking effect `latency` frames later.
    struct SimCamera {
        light: f64,
        gamma: f64,
        noise: f64,
        line_us: f64,
        latency: usize,
        pending: VecDeque<ExposureSettings>,
        applied: ExposureSettings,
        frame: u64,
    }

    impl SimCamera {
        fn new(light: f64, initial: ExposureSettings) -> Self {
            Self {
                light,
                gamma: 1.0,
                noise: 0.02,
                line_us: 38.67,
                latency: 3,
                pending: VecDeque::new(),
                applied: initial,
                frame: 0,
            }
        }

        fn command(&mut self, settings: ExposureSettings) {
            self.pending.push_back(settings);
        }

        /// The next frame's measurement (with the settings it was really
        /// taken with).
        fn next(&mut self) -> Measurement {
            self.frame += 1;
            while self.pending.len() >= self.latency {
                self.applied = self.pending.pop_front().unwrap();
            }
            let lines = (self.applied.exposure_us as f64 / self.line_us).floor();
            let exposure_us = lines * self.line_us;
            let gain = self.applied.gain as f64;
            // Deterministic pseudo-random noise in [-1, 1].
            let r = ((self.frame.wrapping_mul(2_654_435_761) % 2001) as f64 - 1000.0) / 1000.0;
            let signal = self.light * exposure_us * (gain / UNITY_GAIN).powf(self.gamma);
            let brightness = (4.0 + signal * (1.0 + self.noise * r)).clamp(0.0, 255.0);
            Measurement {
                brightness,
                exposure_us,
                gain,
            }
        }
    }

    fn controller() -> AutoExposure {
        let mut ae = AutoExposure::new(
            AutoExposureConfig::default(),
            ExposureSettings {
                exposure_us: 6000,
                gain: 127,
            },
        );
        ae.set_exposure_quantum_us(38.67);
        ae
    }

    /// Runs `frames` frames; returns the measurements and the commands
    /// (frame index, settings).
    fn run(
        ae: &mut AutoExposure,
        camera: &mut SimCamera,
        frames: usize,
    ) -> (Vec<Measurement>, Vec<(usize, ExposureSettings)>) {
        let mut measurements = Vec::new();
        let mut commands = Vec::new();
        for i in 0..frames {
            let m = camera.next();
            measurements.push(m);
            if let Some(settings) = ae.update(m) {
                camera.command(settings);
                commands.push((i, settings));
            } else {
                camera.command(ae.command());
            }
        }
        (measurements, commands)
    }

    fn relative_error(m: &Measurement) -> f64 {
        (m.brightness - 4.0) / 76.0 - 1.0
    }

    /// Number of times the total light commanded changes direction.
    fn reversals(commands: &[(usize, ExposureSettings)]) -> usize {
        let totals: Vec<f64> = commands.iter().map(|c| c.1.total()).collect();
        let signs: Vec<bool> = totals.windows(2).map(|w| w[1] > w[0]).collect();
        signs.windows(2).filter(|s| s[0] != s[1]).count()
    }

    #[test]
    fn converges_and_then_holds_still() {
        // An ordinary room: target reached at about 3 ms and gain 16.
        let mut ae = controller();
        let mut camera = SimCamera::new(76.0 / 3000.0, ae.command());
        let (m, commands) = run(&mut ae, &mut camera, 60);
        assert!(
            relative_error(m.last().unwrap()).abs() < 0.08,
            "{:?}",
            m.last()
        );
        assert_eq!(reversals(&commands), 0, "{commands:?}");
        // Then a long stretch with 2 % noise: no command at all.
        let before = ae.command_count();
        let (m, _) = run(&mut ae, &mut camera, 600);
        assert_eq!(ae.command_count(), before);
        assert_eq!(ae.state(), AutoExposureState::Settled);
        assert!(m.iter().all(|m| relative_error(m).abs() < 0.08));
    }

    #[test]
    fn shortest_exposure_policy() {
        let ae = controller();
        let c = *ae.config();
        let mut last = 0.0;
        for i in 0..400 {
            let total = 2.0 * 1.03f64.powi(i);
            let s = ae.split(total);
            // More light never means less exposure x gain, and the split
            // gathers what was asked for (to within one gain step).
            let effective = ae.effective_total(s);
            assert!(effective >= last * 0.97, "{total}: {s:?}");
            if (80.0..140_000.0).contains(&total) {
                assert!((effective / total - 1.0).abs() < 0.07, "{total}: {s:?}");
            }
            last = effective;
            // Exposure beyond the knee only at the highest gain.
            if s.exposure_us as f64 > c.knee_exposure_us + 38.67 {
                assert_eq!(s.gain, c.max_gain, "{total}: {s:?}");
            }
            // Gain above the lowest only once the exposure reached the knee,
            // or to make up for whole lines at very short exposures.
            if s.gain > c.min_gain + 1 {
                let lines = (s.exposure_us as f64 / 38.67).floor();
                assert!(
                    s.exposure_us as f64 >= c.knee_exposure_us - 38.67
                        || s.gain as f64 <= c.min_gain as f64 * (lines + 1.0) / lines + 1.0,
                    "{total}: {s:?}"
                );
            }
            assert!(s.exposure_us as f64 <= c.max_exposure_us);
            assert!(s.exposure_us as f64 >= c.min_exposure_us);
        }
    }

    #[test]
    fn a_dark_room_ends_at_the_limit_without_hunting() {
        let mut ae = controller();
        // Even 9 ms at gain 255 gives only 20 grey levels.
        let mut camera = SimCamera::new(20.0 / (9000.0 * 255.0 / 16.0), ae.command());
        let (_, commands) = run(&mut ae, &mut camera, 100);
        assert_eq!(ae.state(), AutoExposureState::AtMaximum);
        let last = commands.last().unwrap();
        assert!(last.0 < 30, "still commanding at frame {}", last.0);
        assert_eq!(last.1.gain, 255);
        assert!(last.1.exposure_us >= 8960);
        assert_eq!(reversals(&commands), 0);
    }

    #[test]
    fn a_bright_room_uses_short_exposures() {
        let mut ae = controller();
        // Target reached at 400 us and the lowest gain.
        let mut camera = SimCamera::new(76.0 / 400.0, ae.command());
        let (m, commands) = run(&mut ae, &mut camera, 80);
        let last = ae.command();
        assert!(relative_error(m.last().unwrap()).abs() < 0.08, "{:?}", m.last());
        assert!(last.exposure_us < 500 && last.gain <= 20, "{last:?}");
        assert_eq!(reversals(&commands), 0, "{commands:?}");
        // Far too bright: the minimum, and then quiet.
        let mut camera = SimCamera::new(76.0 / 20.0, ae.command());
        let (_, commands) = run(&mut ae, &mut camera, 80);
        assert_eq!(ae.state(), AutoExposureState::AtMinimum);
        assert!(commands.last().unwrap().0 < 40);
    }

    #[test]
    fn follows_a_change_of_light_without_overshoot() {
        let mut ae = controller();
        let mut camera = SimCamera::new(76.0 / 3000.0, ae.command());
        run(&mut ae, &mut camera, 60);
        // The lights go down by a factor of 8.
        camera.light /= 8.0;
        let (m, commands) = run(&mut ae, &mut camera, 80);
        assert_eq!(reversals(&commands), 0, "{commands:?}");
        // Approach from below only: never more than the band above target.
        assert!(m.iter().all(|m| relative_error(m) < 0.08));
        assert!(relative_error(m.last().unwrap()).abs() < 0.08);
        // The extra light came from gain, with the exposure at the knee.
        let s = ae.command();
        assert!(s.gain > 40 && (s.exposure_us as f64 - 2000.0).abs() < 40.0, "{s:?}");
    }

    #[test]
    fn copes_with_a_nonlinear_gain_and_a_long_delay() {
        let mut ae = controller();
        let mut camera = SimCamera::new(76.0 / (2000.0 * 6.0), ae.command());
        camera.gamma = 0.7;
        camera.latency = 5;
        let (m, commands) = run(&mut ae, &mut camera, 150);
        assert!(relative_error(m.last().unwrap()).abs() < 0.08, "{:?}", m.last());
        assert!(reversals(&commands) <= 1, "{commands:?}");
        let before = ae.command_count();
        run(&mut ae, &mut camera, 300);
        assert_eq!(ae.command_count(), before);
    }

    #[test]
    fn coarse_lines_at_short_exposures_do_not_cause_a_limit_cycle() {
        let mut ae = controller();
        // Target needs 2.4 lines at the lowest gain.
        let mut camera = SimCamera::new(76.0 / (2.4 * 38.67), ae.command());
        camera.noise = 0.0;
        run(&mut ae, &mut camera, 100);
        let before = ae.command_count();
        let (m, _) = run(&mut ae, &mut camera, 300);
        assert_eq!(ae.command_count(), before, "still changing settings");
        assert!(relative_error(m.last().unwrap()).abs() < 0.08, "{:?}", m.last());
    }

    #[test]
    fn a_noisy_dim_measurement_does_not_make_it_hunt() {
        let mut ae = controller();
        // Target reached at 6 ms and gain 255, measurement noise +-30 %.
        let mut camera = SimCamera::new(76.0 / (6000.0 * 255.0 / 16.0), ae.command());
        camera.noise = 0.3;
        run(&mut ae, &mut camera, 100);
        let (_, commands) = run(&mut ae, &mut camera, 600);
        let totals: Vec<f64> = commands.iter().map(|c| ae.effective_total(c.1)).collect();
        let low = totals.iter().copied().fold(f64::INFINITY, f64::min);
        let high = totals.iter().copied().fold(0.0, f64::max);
        assert!(commands.len() < 60, "{} commands in 600 frames", commands.len());
        assert!(commands.is_empty() || high / low < 1.6, "settings wander from {low} to {high}");
    }

    #[test]
    fn invalid_settings_are_refused() {
        let ok = AutoExposureConfig::default();
        assert!(ok.validate().is_ok());
        for bad in [
            AutoExposureConfig { target: 300.0, ..ok },
            AutoExposureConfig { settle_band: 0.2, ..ok },
            AutoExposureConfig { knee_exposure_us: 10_000.0, ..ok },
            AutoExposureConfig { min_gain: 3, ..ok },
            AutoExposureConfig { damping: 0.0, ..ok },
            AutoExposureConfig { max_wait_frames: 0, ..ok },
            AutoExposureConfig { average_frames: 0, ..ok },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }
}
