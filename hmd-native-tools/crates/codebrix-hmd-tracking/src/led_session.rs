//! The scripted LED hardware session and its analysis: which settings to try, in
//! what order, how each controller frame set is measured, and how the measurements
//! answer the open questions (are the LEDs pulsed or constant; does the timesync take
//! effect; the best exposure, gain, intensity and pulse offset; can the two
//! controllers be told apart by frame).
//!
//! `hmd-tool led-session` runs the steps live while recording everything (each step
//! starts with a [`SessionStep::note`] in the recording); `hmd-tool led-analyse`
//! measures the recording again and calls [`analyse`]. The same plan and analysis run
//! in the simulation tests. This is maintainer tooling for bringing up a controller
//! model, not part of live tracking: a person adapting the code to a sibling controller
//! would run it first, to learn whether and how that controller's LEDs follow the
//! timesync, before trusting [`crate::led_sync`]'s loops with it.
//!
//! The measurement needs no pose: in a controller frame set the controllers' LEDs and
//! any bright clutter are the only blobs, the clutter does not change with the pulse
//! offset, so the steps where the pulses miss the exposure give the clutter's level.
//! The experiments keep the numbers of the plan they were designed in, E1, E2, E3 and E5
//! (that plan's E4, brightness against distance, and E6, the controller clock, are not
//! steps of this session); [`Experiment`] says what each one does. What the first run of
//! this session showed on the Samsung HMD Odyssey (2017) controllers is written up in
//! [`codebrix_hmd_wmr::controller::led`]; in short (OBSERVED): unsynced, the LEDs pulse on
//! their own and are hardly seen in 100 to 400 us exposures; with the timesync each
//! controller pulses
//! once per camera frame period, so both controller frames of a cycle are lit alike and
//! the two controllers cannot be told apart by frame (E5).
//!
//! The session drives one pulse offset for both controllers at a time (except E5 and
//! the `led-check` re-runs); the live applications instead start each controller at its
//! own offset and let [`crate::led_sync`] find each phase.

use codebrix_hmd_constellation::{BlobConfig, GreyImage, detect_blobs};
use codebrix_hmd_core::CameraFrameKind;
use codebrix_hmd_record::FrameSet;

/// Which experiment a step belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Experiment {
    /// E1: no timesync, the controller frames' exposure stepped.
    Exposure,
    /// E2, coarse: timesync on, the pulse offset stepped over a whole cycle at a long
    /// exposure (so that a short pulse cannot fall between two steps).
    PhaseCoarse,
    /// E2, fine: around the best coarse offset, at the working exposure.
    PhaseFine,
    /// E3: the intensity stepped at the best offset (pulse length or drive current?).
    Intensity,
    /// E5: the right controller one controller frame later than the left.
    Split,
    /// The working settings with the brightness loop on, for tracking.
    Final,
    /// `led-check`'s re-run: the left controller's offset swept around the one its
    /// phase loop found, the right one held.
    SweepLeft,
    /// The same for the right controller.
    SweepRight,
}

impl Experiment {
    /// Short name used in the recording's notes.
    pub fn name(self) -> &'static str {
        match self {
            Self::Exposure => "E1",
            Self::PhaseCoarse => "E2c",
            Self::PhaseFine => "E2f",
            Self::Intensity => "E3",
            Self::Split => "E5",
            Self::Final => "final",
            Self::SweepLeft => "E2L",
            Self::SweepRight => "E2R",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        [Self::Exposure, Self::PhaseCoarse, Self::PhaseFine, Self::Intensity, Self::Split, Self::Final, Self::SweepLeft, Self::SweepRight].into_iter().find(|e| e.name() == s)
    }
}

/// One step of the session: the settings held for `seconds`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SessionStep {
    /// Its experiment.
    pub experiment: Experiment,
    /// Controller frames' exposure, microseconds.
    pub exposure_us: u16,
    /// Controller frames' gain.
    pub gain: u8,
    /// Timesyncs sent.
    pub sync: bool,
    /// Pulse offset per hand (left, right), microseconds.
    pub offset_us: [i64; 2],
    /// LED intensity (the start value when automatic).
    pub intensity: u16,
    /// Brightness loop on.
    pub auto_intensity: bool,
    /// How long, seconds.
    pub seconds: f64,
}

/// Prefix of a step's note in the recording.
pub const NOTE_PREFIX: &str = "led-session step";
/// Prefix of a phase's note in a `led-check` recording (the phase letter and its
/// description follow); `led-check phase end` closes the last one.
pub const CHECK_NOTE_PREFIX: &str = "led-check phase";

impl SessionStep {
    /// The note that marks the step's start in the recording.
    pub fn note(&self) -> String {
        format!(
            "{NOTE_PREFIX} {} exposure={} gain={} sync={} offset={},{} intensity={} auto={} seconds={}",
            self.experiment.name(),
            self.exposure_us,
            self.gain,
            u8::from(self.sync),
            self.offset_us[0],
            self.offset_us[1],
            self.intensity,
            u8::from(self.auto_intensity),
            self.seconds
        )
    }

    /// Reads a note written by [`note`](Self::note).
    pub fn parse_note(text: &str) -> Option<Self> {
        let rest = text.strip_prefix(NOTE_PREFIX)?.trim();
        let mut words = rest.split_whitespace();
        let experiment = Experiment::parse(words.next()?)?;
        let mut step = SessionStep { experiment, exposure_us: 0, gain: 0, sync: false, offset_us: [0, 0], intensity: 0, auto_intensity: false, seconds: 0.0 };
        for w in words {
            let (k, v) = w.split_once('=')?;
            match k {
                "exposure" => step.exposure_us = v.parse().ok()?,
                "gain" => step.gain = v.parse().ok()?,
                "sync" => step.sync = v == "1",
                "offset" => {
                    let (l, r) = v.split_once(',')?;
                    step.offset_us = [l.parse().ok()?, r.parse().ok()?];
                }
                "intensity" => step.intensity = v.parse().ok()?,
                "auto" => step.auto_intensity = v == "1",
                "seconds" => step.seconds = v.parse().ok()?,
                _ => {}
            }
        }
        Some(step)
    }
}

/// The session's fixed numbers. The defaults were CHOSEN for the first session, before
/// any measurement on this hardware (most follow the plan the experiments were designed
/// in, as noted per field; two come from the reference driver, as noted).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SessionPlan {
    /// Controller frames' gain throughout (default 24: chosen within the 16 to 32 the
    /// plan proposed for E1; Jan Schmidt's Monado branch uses gain 1).
    pub gain: u8,
    /// The offset the coarse sweep is centred on, microseconds (default -3704: a third of
    /// a frame period before the anchor, the first controller frame of a cycle: FROM THE
    /// REFERENCE DRIVER, Jan Schmidt's Monado branch, which aims its timesync at the next
    /// first controller frame minus a third of a frame period; the coarse sweep covers a
    /// whole cycle, so the centre only orders the steps).
    pub centre_offset_us: i64,
    /// Exposures of E1 (default 100, 200, 400, 1000 and 3000 us: the plan's list).
    pub exposures_us: [u16; 5],
    /// Seconds per E1 step.
    pub exposure_step_s: f64,
    /// Exposure of the coarse phase sweep.
    pub coarse_exposure_us: u16,
    /// Coarse offset step, microseconds; the sweep covers one cycle (33.3 ms).
    pub coarse_step_us: i64,
    /// Exposure of the fine sweep and after (the working exposure; default 400 us: FROM
    /// THE REFERENCE DRIVER, the controller-frame exposure of Jan Schmidt's Monado branch,
    /// `DEFAULT_CTRL_EXPOSURE` 0x0190; upstream Monado's WMR driver does not set the
    /// controller frames).
    pub working_exposure_us: u16,
    /// Fine offset step, microseconds.
    pub fine_step_us: i64,
    /// Fine sweep half-width, microseconds.
    pub fine_half_width_us: i64,
    /// Seconds per phase step.
    pub phase_step_s: f64,
    /// Intensities of E3 (default 50 to 399: five steps across the timesync's range of 1
    /// to 399).
    pub intensities: [u16; 5],
    /// Seconds per E3 step.
    pub intensity_step_s: f64,
    /// Seconds of E5.
    pub split_s: f64,
    /// Seconds of the final step.
    pub final_s: f64,
    /// Seconds at the start of every step not measured (the controllers take the new
    /// settings with the next packets).
    pub settle_s: f64,
}

impl Default for SessionPlan {
    fn default() -> Self {
        Self {
            gain: 24,
            centre_offset_us: -3_704,
            exposures_us: [100, 200, 400, 1000, 3000],
            exposure_step_s: 4.0,
            coarse_exposure_us: 1000,
            coarse_step_us: 1000,
            working_exposure_us: 400,
            fine_step_us: 250,
            fine_half_width_us: 2000,
            phase_step_s: 1.5,
            intensities: [50, 100, 200, 300, 399],
            intensity_step_s: 3.0,
            split_s: 6.0,
            final_s: 15.0,
            settle_s: 0.5,
        }
    }
}

/// One cycle of room frame plus two controller frames at 90 frames per second, us.
pub const CYCLE_US: i64 = 33_333;
/// One frame at 90 frames per second, us.
pub const FRAME_US: i64 = 11_111;

impl SessionPlan {
    /// E1 and the coarse E2: fixed.
    pub fn opening(&self) -> Vec<SessionStep> {
        let base = SessionStep {
            experiment: Experiment::Exposure,
            exposure_us: 0,
            gain: self.gain,
            sync: false,
            offset_us: [self.centre_offset_us; 2],
            intensity: 200,
            auto_intensity: false,
            seconds: self.exposure_step_s,
        };
        let mut steps: Vec<SessionStep> = self.exposures_us.iter().map(|&e| SessionStep { exposure_us: e, ..base }).collect();
        let n = CYCLE_US / self.coarse_step_us;
        for k in -(n / 2)..(n - n / 2) {
            let offset = self.centre_offset_us + k * self.coarse_step_us;
            steps.push(SessionStep {
                experiment: Experiment::PhaseCoarse,
                exposure_us: self.coarse_exposure_us,
                sync: true,
                offset_us: [offset; 2],
                seconds: self.phase_step_s,
                ..base
            });
        }
        steps
    }

    /// The fine E2 around `best_offset_us`.
    pub fn fine(&self, best_offset_us: i64) -> Vec<SessionStep> {
        let n = self.fine_half_width_us / self.fine_step_us;
        (-n..=n)
            .map(|k| SessionStep {
                experiment: Experiment::PhaseFine,
                exposure_us: self.working_exposure_us,
                gain: self.gain,
                sync: true,
                offset_us: [best_offset_us + k * self.fine_step_us; 2],
                intensity: 200,
                auto_intensity: false,
                seconds: self.phase_step_s,
            })
            .collect()
    }

    /// E3, E5 and the final step at `best_offset_us`.
    pub fn closing(&self, best_offset_us: i64) -> Vec<SessionStep> {
        let base = SessionStep {
            experiment: Experiment::Intensity,
            exposure_us: self.working_exposure_us,
            gain: self.gain,
            sync: true,
            offset_us: [best_offset_us; 2],
            intensity: 200,
            auto_intensity: false,
            seconds: self.intensity_step_s,
        };
        let mut steps: Vec<SessionStep> = self.intensities.iter().map(|&i| SessionStep { intensity: i, ..base }).collect();
        steps.push(SessionStep { experiment: Experiment::Split, offset_us: [best_offset_us, best_offset_us + FRAME_US], seconds: self.split_s, ..base });
        steps.push(SessionStep { experiment: Experiment::Final, auto_intensity: true, seconds: self.final_s, ..base });
        steps
    }

    /// Total length of all steps, seconds.
    pub fn seconds(&self) -> f64 {
        let all: Vec<SessionStep> = self.opening().into_iter().chain(self.fine(0)).chain(self.closing(0)).collect();
        all.iter().map(|s| s.seconds).sum()
    }
}

/// The steps to run next, given the results so far: the opening steps first, then
/// the fine sweep around the best coarse offset (the plan's centre when there was
/// no plateau), then the closing steps at the best offset; `None` when done.
pub fn next_steps(plan: &SessionPlan, results: &[StepResult]) -> Option<Vec<SessionStep>> {
    match results.last().map(|r| r.step.experiment) {
        None => Some(plan.opening()),
        Some(Experiment::PhaseCoarse) => Some(plan.fine(best_coarse_offset(results).unwrap_or(plan.centre_offset_us))),
        Some(Experiment::PhaseFine) => {
            let best = best_fine_offset(results).or_else(|| best_coarse_offset(results)).unwrap_or(plan.centre_offset_us);
            Some(plan.closing(best))
        }
        Some(_) => None,
    }
}

/// What one controller frame set showed.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrameMeasure {
    /// Seconds since the step started.
    pub t: f64,
    /// 1 for the first controller frame after a room frame, 2 for the second, 0
    /// when not known.
    pub position: u8,
    /// Blobs in all cameras.
    pub blobs: usize,
    /// Sum of the blobs' energy (brightness above background).
    pub energy: f32,
    /// Mean peak of the (up to) eight brightest blobs, 0 when none.
    pub top_peak: f32,
}

/// Measures a controller frame set (any other kind gives `None`).
pub fn measure_frame_set(set: &FrameSet, config: &BlobConfig) -> Option<FrameMeasure> {
    if set.kind() != Some(CameraFrameKind::ControllerTracking) {
        return None;
    }
    let mut peaks: Vec<u8> = Vec::new();
    let mut m = FrameMeasure::default();
    for f in &set.frames {
        for b in detect_blobs(&GreyImage::of_frame(f), config) {
            m.blobs += 1;
            m.energy += b.energy;
            peaks.push(b.peak);
        }
    }
    peaks.sort_unstable_by(|a, b| b.cmp(a));
    let top = &peaks[..peaks.len().min(8)];
    m.top_peak = if top.is_empty() { 0.0 } else { top.iter().map(|&p| f32::from(p)).sum::<f32>() / top.len() as f32 };
    Some(m)
}

/// Tells which controller frame of a cycle a frame set is.
#[derive(Debug, Clone, Copy, Default)]
pub struct CyclePosition {
    since_room: Option<u8>,
}

impl CyclePosition {
    /// Takes the next frame set's kind; returns its position (1 or 2 for controller
    /// frames, 0 for room frames or when not known).
    pub fn next(&mut self, kind: Option<CameraFrameKind>) -> u8 {
        match kind {
            Some(CameraFrameKind::RoomTracking) => {
                self.since_room = Some(0);
                0
            }
            Some(CameraFrameKind::ControllerTracking) => {
                let p = self.since_room.map_or(0, |n| n.saturating_add(1));
                self.since_room = self.since_room.map(|n| n.saturating_add(1));
                if p <= 2 { p } else { 0 }
            }
            None => 0,
        }
    }
}

/// A step with its measurements.
#[derive(Debug, Clone, PartialEq)]
pub struct StepResult {
    /// The settings.
    pub step: SessionStep,
    /// The controller frame sets after the settling time.
    pub frames: Vec<FrameMeasure>,
}

impl StepResult {
    fn mean(&self, f: impl Fn(&FrameMeasure) -> f32, position: Option<u8>) -> f32 {
        let v: Vec<f32> = self.frames.iter().filter(|m| position.is_none_or(|p| m.position == p)).map(f).collect();
        if v.is_empty() { 0.0 } else { v.iter().sum::<f32>() / v.len() as f32 }
    }

    /// Mean energy per frame set.
    pub fn energy(&self) -> f32 {
        self.mean(|m| m.energy, None)
    }

    /// Coefficient of variation of the energy from frame set to frame set, among the
    /// frames of the same place in the cycle (1st or 2nd controller frame; the less
    /// steady of the two), so that LEDs lighting only one of them do not count as
    /// flicker.
    pub fn energy_variation(&self) -> f32 {
        let cv = |position: Option<u8>| {
            let v: Vec<f32> = self.frames.iter().filter(|m| position.is_none_or(|p| m.position == p)).map(|m| m.energy).collect();
            let mean = if v.is_empty() { 0.0 } else { v.iter().sum::<f32>() / v.len() as f32 };
            if v.len() < 2 || mean <= 0.0 {
                return None;
            }
            let var = v.iter().map(|e| (e - mean).powi(2)).sum::<f32>() / (v.len() - 1) as f32;
            Some(var.sqrt() / mean)
        };
        match (cv(Some(1)), cv(Some(2))) {
            (Some(a), Some(b)) => a.max(b),
            _ => cv(None).unwrap_or(0.0),
        }
    }
}

/// The answers.
#[derive(Debug, Clone, PartialEq)]
pub struct LedAnalysis {
    /// One line per finding, in plain words.
    pub lines: Vec<String>,
    /// Whether the timesync visibly moves the LED pulses (a clear plateau in E2).
    pub sync_takes_effect: Option<bool>,
    /// What the LEDs do without timesync: "constant", "pulsed, free-running" or
    /// "unclear".
    pub without_sync: &'static str,
    /// Best offset found (fine sweep if it ran, else coarse), microseconds.
    pub best_offset_us: Option<i64>,
    /// The pulse length estimated from the lit energy at the coarse and the working
    /// exposures, microseconds; when the pulse fits in the working exposure, that
    /// exposure (an upper bound).
    pub pulse_length_us: Option<i64>,
    /// Intensity whose LEDs came closest to a peak of 50 without clipping.
    pub best_intensity: Option<u16>,
    /// Whether the right controller, set one frame period later than the left, lit the
    /// second controller frame of a cycle in a way the same offset for both did not
    /// (OBSERVED on the Odyssey controllers: no, each pulses once per frame period).
    pub split_works: Option<bool>,
}

/// The plateau of `values` over equally spaced offsets: the longest run of values
/// at least half-way from the lowest to the highest (circular when `circular`).
/// Returns (centre index as a fraction, weighted by each value's height above the
/// lowest; run length), or `None` when there is no clear contrast (the highest less than
/// `min_signal` above the lowest, or less than twice the lowest).
fn plateau(values: &[f32], circular: bool, min_signal: f32) -> Option<(f64, usize)> {
    let n = values.len();
    if n == 0 {
        return None;
    }
    let lo = values.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if !(hi - lo >= min_signal && hi >= 2.0 * lo.max(0.0)) {
        return None;
    }
    let above: Vec<bool> = values.iter().map(|&v| v >= lo + 0.5 * (hi - lo)).collect();
    let mut best: Option<(usize, usize)> = None;
    let span = if circular { 2 * n } else { n };
    let mut i = 0;
    while i < span {
        if above[i % n] {
            let start = i;
            while i < span && above[i % n] && i - start < n {
                i += 1;
            }
            let len = i - start;
            if best.is_none_or(|(_, l)| len > l) {
                best = Some((start, len));
            }
        } else {
            i += 1;
        }
    }
    let (start, len) = best?;
    // Weighted centre within the run.
    let (mut sw, mut s) = (0.0f64, 0.0f64);
    for k in start..start + len {
        let w = f64::from(values[k % n] - lo);
        sw += w;
        s += w * k as f64;
    }
    let centre = if sw > 0.0 { s / sw } else { start as f64 + (len as f64 - 1.0) / 2.0 };
    Some((centre.rem_euclid(n as f64), len))
}

/// Least energy above the clutter's that counts as LEDs (per frame set; energy as
/// `codebrix_hmd_constellation`'s blob detector sums it: brightness above the background
/// over a blob's pixels, summed over all blobs and cameras). CHOSEN, 150, before the
/// first session; not derived from a measurement. In that session the coarse phase sweep
/// ran from about 2760 (darkest step, clutter only) to 77747 (brightest), far above it,
/// so the value never decided anything there.
pub const MIN_LED_ENERGY: f32 = 150.0;

/// Best offset of a sweep (steps in order of offset), with the plateau length.
fn best_of_sweep(steps: &[&StepResult], circular: bool) -> Option<(i64, usize)> {
    if steps.len() < 3 {
        return None;
    }
    let values: Vec<f32> = steps.iter().map(|s| s.energy()).collect();
    let (centre, len) = plateau(&values, circular, MIN_LED_ENERGY)?;
    let step = steps[1].step.offset_us[0] - steps[0].step.offset_us[0];
    let first = steps[0].step.offset_us[0];
    let offset = first as f64 + centre * step as f64;
    Some((offset.round() as i64, len))
}

/// The best coarse offset (for choosing the fine sweep live).
pub fn best_coarse_offset(results: &[StepResult]) -> Option<i64> {
    let coarse: Vec<&StepResult> = results.iter().filter(|r| r.step.experiment == Experiment::PhaseCoarse).collect();
    best_of_sweep(&coarse, true).map(|(o, _)| o)
}

/// The best fine offset (for the closing steps live).
pub fn best_fine_offset(results: &[StepResult]) -> Option<i64> {
    let fine: Vec<&StepResult> = results.iter().filter(|r| r.step.experiment == Experiment::PhaseFine).collect();
    best_of_sweep(&fine, false).map(|(o, _)| o)
}

/// Answers the questions from all steps' measurements.
pub fn analyse(results: &[StepResult]) -> LedAnalysis {
    let mut lines = Vec::new();
    let of = |e: Experiment| results.iter().filter(move |r| r.step.experiment == e).collect::<Vec<_>>();
    let coarse = of(Experiment::PhaseCoarse);
    let fine = of(Experiment::PhaseFine);
    // The clutter's level: the darkest coarse step (the pulses miss the exposure).
    let clutter = coarse.iter().map(|r| r.energy()).fold(f32::INFINITY, f32::min);
    let coarse_best = best_of_sweep(&coarse, true);
    let fine_best = best_of_sweep(&fine, false);
    // A real plateau is steady within its steps (free-running pulses that drift through
    // the exposures can light a few steps by chance, flickering) and is found again by
    // the fine sweep.
    let lit_variation = {
        let hi = coarse.iter().map(|r| r.energy()).fold(0.0f32, f32::max);
        coarse.iter().filter(|r| r.energy() >= clutter + 0.5 * (hi - clutter)).map(|r| r.energy_variation()).fold(0.0f32, f32::max)
    };
    let steady = lit_variation < 0.5;
    let confirmed = fine.is_empty() || fine_best.is_some();
    let sync_takes_effect = (!coarse.is_empty()).then_some(coarse_best.is_some() && steady && confirmed);
    if coarse_best.is_some() && !(steady && confirmed) {
        lines.push(format!(
            "E2: some steps were bright, but {} - not counted as a timesync effect",
            if steady { "the fine sweep did not find them again" } else { "they flickered within the steps (free-running pulses drifting through?)" }
        ));
    }
    if let Some(e) = sync_takes_effect {
        let hi = coarse.iter().map(|r| r.energy()).fold(0.0f32, f32::max);
        lines.push(format!(
            "E2 phase sweep ({} steps at {} us): energy per frame set {:.0} (darkest) to {:.0} (brightest) -> {}",
            coarse.len(),
            coarse[0].step.exposure_us,
            clutter,
            hi,
            if e { "a clear plateau: the timesync moves the LED pulses" } else { "no plateau: the timesync has no visible effect" }
        ));
    }
    // E1: without sync.
    let e1 = of(Experiment::Exposure);
    let mut without_sync = "unclear";
    if e1.len() >= 2 {
        let first = e1.first().expect("two");
        let last = e1.last().expect("two");
        let ratio_exposure = f32::from(last.step.exposure_us) / f32::from(first.step.exposure_us.max(1));
        // The LED part: minus the clutter scaled to the exposure when the coarse sweep
        // gave its level.
        let led = |r: &StepResult| {
            let c = if clutter.is_finite() && !coarse.is_empty() {
                clutter * f32::from(r.step.exposure_us) / f32::from(coarse[0].step.exposure_us.max(1))
            } else {
                0.0
            };
            (r.energy() - c).max(0.0)
        };
        let growth = if led(first) > 0.0 { led(last) / led(first) } else { f32::NAN };
        let variation = e1.iter().filter(|r| r.energy() >= MIN_LED_ENERGY).map(|r| r.energy_variation()).fold(0.0f32, f32::max);
        for r in &e1 {
            lines.push(format!(
                "E1 no sync, {:>4} us: energy {:>7.0} per frame set (variation {:.2}), {:.1} blobs",
                r.step.exposure_us,
                r.energy(),
                r.energy_variation(),
                r.mean(|m| m.blobs as f32, None)
            ));
        }
        without_sync = if variation > 0.35 {
            "pulsed, free-running"
        } else if led(last) < MIN_LED_ENERGY {
            "unclear"
        } else if growth.is_finite() && growth < 0.35 * ratio_exposure {
            "pulsed, free-running"
        } else if growth.is_finite() && growth > 0.6 * ratio_exposure {
            "constant"
        } else {
            "unclear"
        };
        lines.push(format!(
            "E1 verdict without timesync: {without_sync} (LED energy grew {:.1}x for {:.0}x the exposure; largest frame-to-frame variation {:.2})",
            growth, ratio_exposure, variation
        ));
    }
    let best_offset_us = if sync_takes_effect == Some(true) { fine_best.map(|(o, _)| o).or(coarse_best.map(|(o, _)| o)) } else { None };
    if let Some(o) = best_offset_us {
        lines.push(format!("best pulse offset {o} us ({})", if fine_best.is_some() { "fine sweep" } else { "coarse sweep" }));
    }
    // Pulse length. From the fine sweep's fully lit stretch when it has one: with a
    // pulse longer than the exposure the energy is flat while the exposure lies inside
    // the pulse, over (pulse - exposure); so pulse = that width + exposure (the first run
    // of this session: flat from -4.23 to -2.73 ms at 400 us, about 1.9 ms; later sessions
    // showed the pulse is not a clean box: after the bright plateau it falls steeply to a
    // dim tail at 7 to 10 % for about 4.5 ms, see `crate::led_sync`). Otherwise from the
    // lit energy at the coarse (long) and the working exposure, k * min(exposure, pulse)
    // (an underestimate when the blobs saturate, as they did in that run: 0.68 ms).
    let pulse_length_us = (sync_takes_effect == Some(true) && !fine.is_empty()).then(|| {
        let (ec, ef) = (f32::from(coarse[0].step.exposure_us), f32::from(fine[0].step.exposure_us));
        let hi = fine.iter().map(|r| r.energy()).fold(0.0f32, f32::max);
        let peak_c = coarse.iter().map(|r| r.energy()).fold(0.0f32, f32::max) - clutter;
        let clutter_f = clutter * ef / ec.max(1.0);
        let ratio = (hi - clutter_f) / peak_c.max(1.0);
        // The flat top is |pulse - exposure| wide: longer than the exposure when the long
        // exposure gathered clearly more light.
        let flat: Vec<i64> = fine.iter().filter(|r| r.energy() >= 0.9 * hi).map(|r| r.step.offset_us[0]).collect();
        let width = flat.iter().max().zip(flat.iter().min()).map_or(0, |(a, b)| a - b);
        if ratio <= 0.85 && flat.len() >= 2 {
            let pulse = width + ef as i64;
            lines.push(format!(
                "the LEDs were fully lit over {:.2} ms of offsets at {ef:.0} us, and gave {:.0} % of their energy at {ec:.0} us: the pulse is longer than the exposure, about {:.2} ms (lit fully within {:.2} ms of the plateau's centre)",
                width as f64 / 1000.0,
                100.0 * ratio,
                pulse as f64 / 1000.0,
                width as f64 / 2000.0
            ));
            pulse
        } else if ratio > 0.85 {
            lines.push(format!("the LEDs were as bright at {ef:.0} us as at {ec:.0} us: the pulse fits in {ef:.0} us (no shorter bound from these steps)"));
            ef as i64
        } else {
            let w = (ef / ratio.max(0.01)).min(ec);
            lines.push(format!("the LEDs gave {:.0} % at {ef:.0} us of their energy at {ec:.0} us: the pulse is about {w:.0} us long (an underestimate when the blobs saturate)", 100.0 * ratio));
            w as i64
        }
    });
    // E3: intensity.
    let e3 = of(Experiment::Intensity);
    let mut best_intensity = None;
    if !e3.is_empty() {
        let mut best: Option<(f32, u16)> = None;
        for r in &e3 {
            let peak = r.mean(|m| m.top_peak, None);
            lines.push(format!("E3 intensity {:>3}: brightest blobs' peak {:.0}, energy {:.0}", r.step.intensity, peak, r.energy()));
            if peak < 250.0 {
                let d = (peak - 50.0).abs();
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, r.step.intensity));
                }
            }
        }
        best_intensity = best.map(|b| b.1);
        if e3.len() >= 2 {
            let (a, b) = (e3[0], e3[e3.len() - 1]);
            let (ea, eb) = (a.energy(), b.energy());
            lines.push(format!(
                "E3: energy x{:.1} for intensity x{:.1} ({})",
                eb / ea.max(1.0),
                f32::from(b.step.intensity) / f32::from(a.step.intensity.max(1)),
                if pulse_length_us.is_some_and(|p| p <= i64::from(fine.first().map_or(400, |f| f.step.exposure_us))) {
                    "the pulse fits in the exposure: growth means a longer pulse or a stronger current"
                } else {
                    "the pulse fills the exposure: growth means a stronger drive current"
                }
            ));
        }
    }
    // E5: split.
    let split_works = of(Experiment::Split).first().map(|r| {
        let (one, two) = (r.mean(|m| m.energy, Some(1)), r.mean(|m| m.energy, Some(2)));
        let reference = of(Experiment::Intensity).into_iter().find(|s| s.step.intensity == 200);
        let (ref_one, ref_two) = reference.map_or((one, two), |s| (s.mean(|m| m.energy, Some(1)), s.mean(|m| m.energy, Some(2))));
        lines.push(format!(
            "E5 right one frame later: 1st controller frame {one:.0}, 2nd {two:.0} (both at the same offset: {ref_one:.0}, {ref_two:.0})"
        ));
        // Impossible when one offset already lights both controller frames alike (each
        // controller pulses every frame period: in the first run of this session the
        // reference step's frames carried 4811 and 4831); otherwise it works when the 2nd
        // frame now
        // carries a share it did not carry before.
        let lit = |e: f32| e - clutter.min(e);
        let both_alike = lit(ref_one) > MIN_LED_ENERGY && (lit(ref_one) - lit(ref_two)).abs() < 0.3 * lit(ref_one).max(lit(ref_two));
        !both_alike && lit(two) > 0.3 * lit(one) && ref_two < 0.7 * two
    });
    if let Some(w) = split_works {
        lines.push(format!("E5 verdict: {}", if w { "the controllers can be lit in different controller frames" } else { "no separation by frame" }));
    }
    // led-check's per-controller sweeps: where each controller's plateau is, against the
    // offset its loop had found (the middle step).
    for (hand, experiment) in [(0usize, Experiment::SweepLeft), (1, Experiment::SweepRight)] {
        let steps = of(experiment);
        if steps.len() < 3 {
            continue;
        }
        let hi = steps.iter().map(|r| r.energy()).fold(0.0f32, f32::max);
        let lo = steps.iter().map(|r| r.energy()).fold(f32::INFINITY, f32::min);
        let full: Vec<i64> = steps.iter().filter(|r| r.energy() >= lo + 0.9 * (hi - lo)).map(|r| r.step.offset_us[hand]).collect();
        let half: Vec<i64> = steps.iter().filter(|r| r.energy() >= lo + 0.5 * (hi - lo)).map(|r| r.step.offset_us[hand]).collect();
        let found = steps[steps.len() / 2].step.offset_us[hand];
        let range = |v: &[i64]| v.iter().min().zip(v.iter().max()).map(|(a, b)| (*a, *b));
        if let (Some((a, b)), Some((c, d))) = (range(&full), range(&half)) {
            lines.push(format!(
                "{} controller: lit fully from {a} to {b} us (centre {}), half from {c} to {d} us; its loop had chosen {found} us ({:+} us from the centre)",
                if hand == 0 { "left" } else { "right" },
                (a + b) / 2,
                found - (a + b) / 2
            ));
        }
    }
    LedAnalysis { lines, sync_takes_effect, without_sync, best_offset_us, pulse_length_us, best_intensity, split_works }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_round_trip_and_the_plan_takes_about_two_minutes() {
        let plan = SessionPlan::default();
        for s in plan.opening().into_iter().chain(plan.fine(-1234)).chain(plan.closing(-1234)) {
            assert_eq!(SessionStep::parse_note(&s.note()), Some(s));
        }
        let seconds = plan.seconds();
        assert!((100.0..170.0).contains(&seconds), "{seconds}");
        assert!(SessionStep::parse_note("something else").is_none());
    }

    #[test]
    fn plateaus_are_found_also_across_the_wrap() {
        let v = [10.0, 10.0, 300.0, 320.0, 310.0, 10.0, 10.0];
        let (c, len) = plateau(&v, true, 100.0).unwrap();
        assert_eq!(len, 3);
        assert!((c - 3.0).abs() < 0.1);
        let w = [300.0, 10.0, 10.0, 10.0, 10.0, 310.0];
        let (c, len) = plateau(&w, true, 100.0).unwrap();
        assert_eq!(len, 2);
        assert!((c - 5.5).abs() < 0.1 || (c + 0.5).abs() < 0.1, "{c}");
        assert!(plateau(&[10.0, 12.0, 11.0], true, 100.0).is_none());
    }

    #[test]
    fn controller_frames_are_measured_by_their_blobs() {
        use codebrix_hmd_core::CameraFrame;
        use std::sync::Arc;
        let (w, h) = (64usize, 48usize);
        let mut data = vec![3u8; w * h];
        for (cx, cy, v) in [(10usize, 10usize, 120u8), (40, 20, 200), (30, 40, 60)] {
            for y in cy - 1..=cy + 1 {
                for x in cx - 1..=cx + 1 {
                    data[y * w + x] = if (x, y) == (cx, cy) { v } else { v / 2 };
                }
            }
        }
        let data: Arc<[u8]> = data.into();
        let mut frame = CameraFrame::new(data, 0, w, w as u32, h as u32);
        frame.kind = CameraFrameKind::ControllerTracking;
        let set = FrameSet { sequence: 1, host_delivered_ns: 0, frames: vec![frame.clone()] };
        let m = measure_frame_set(&set, &BlobConfig::short_exposure()).unwrap();
        assert_eq!(m.blobs, 3);
        assert!((m.top_peak - (120.0 + 200.0 + 60.0) / 3.0).abs() < 1.0, "{}", m.top_peak);
        assert!(m.energy > 0.0);
        frame.kind = CameraFrameKind::RoomTracking;
        assert!(measure_frame_set(&FrameSet { frames: vec![frame], ..set }, &BlobConfig::short_exposure()).is_none());
    }

    #[test]
    fn cycle_positions() {
        let mut p = CyclePosition::default();
        let room = Some(CameraFrameKind::RoomTracking);
        let ctrl = Some(CameraFrameKind::ControllerTracking);
        assert_eq!(p.next(ctrl), 0);
        assert_eq!([p.next(room), p.next(ctrl), p.next(ctrl), p.next(room), p.next(ctrl)], [0, 1, 2, 0, 1]);
    }
}
