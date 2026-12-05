//! The `record` subcommand: record the head-tracking cameras and the motion
//! sensor into a recording directory under `captures/` (the format is
//! `codebrix_hmd_record`'s; `hmd-tool replay` checks one). Room frames run under the
//! automatic exposure unless `--exposure`/`--gain` fix it; with `--fps 90
//! --controller-frames` the short controller-tracking frames are kept too, at
//! their own fixed exposure and gain (black by default: after power-up they
//! have no exposure). This command sends no LED timesyncs, so the controllers'
//! LEDs are not synchronised to those frames; `led-session` and `led-check`
//! record with the LED sync.
//!
//! A recording holds everything the headset delivered from the moment the devices
//! started (the exposure's settling and the countdown included, so that the clock
//! estimate and the exposure can be followed from their start); a note
//! ([`RECORDING_STARTS`]) marks where the countdown ended. It is the raw material for
//! every offline command (`replay`, `timeoffset`, `vio`, `track`, `controller-track`,
//! `controller-live`, `led-eval`), and replays exactly, so a tracking change can be
//! judged on the same data again.
//!
//! What to do while it runs: wait for "Recording now." after the countdown (at least 2 s
//! of settling), then move the headset as the analysis planned for the recording needs:
//! held still (`vio --truth still`), turned about all three axes with brisk head
//! rotations (`timeoffset` needs rotation to find the camera-to-motion-sensor offset),
//! walked in a loop back to the starting point (`vio --truth loop`), or slid along a
//! measured straight line (`--truth slide:METRES`). Keep the cameras' view of a lit room
//! with some texture; a bare wall or a dark room leaves the tracker little to follow.
//!
//! What it prints: once a second the frame and motion-sample rates, the room frames'
//! mean brightness and the automatic exposure's state; at the end the size written
//! (compressed losslessly unless `--raw`), what the writer and the capture dropped or
//! lost, the motion sensor's timestamp gaps, the losses recorded in the stream and the
//! final exposure. A good recording: no frames lost, dropped or damaged, no writer
//! drops, no motion-sensor gaps, the exposure "settled". Writer drops mean the disk or
//! the encoder could not keep up (try `--raw` or a faster disk); "at maximum: scene too
//! dark" means more light is needed. `hmd-tool replay DIR` checks the result.

use std::io::Write;
use std::time::{Duration, Instant};

use codebrix_hmd_core::{CameraFrameKind, HmdError, HmdResult};
use codebrix_hmd_record::recording::utc_now;
use codebrix_hmd_record::{
    ExposureControl, ImageEncoding, LiveConfig, LiveHeadset, LossKind, Note, Poll, RecordingWriter,
    SensorEvent, SensorSource, WriterOptions,
};
use codebrix_hmd_wmr::camera::auto_exposure::{AutoExposureConfig, AutoExposureState, ExposureSettings};
use codebrix_hmd_wmr::camera::{FrameRate, FrameSettings, MAX_EXPOSURE_US, MIN_EXPOSURE_US, MIN_GAIN};
use serde_json::json;

/// Options of the `record` subcommand.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordOptions {
    seconds: f64,
    name: Option<String>,
    frame_rate: FrameRate,
    controller_frames: bool,
    /// The controller frames' exposure; `None`: the model's power-up setting.
    controller_exposure_us: Option<u16>,
    /// The controller frames' gain; `None`: the model's power-up setting.
    controller_gain: Option<u8>,
    controller_sweep: Vec<u16>,
    sweep_step_seconds: f64,
    countdown: u32,
    fixed: Option<ExposureSettings>,
    auto: AutoExposureConfig,
    encoding: ImageEncoding,
}

impl RecordOptions {
    /// Parses `[--seconds N] [--name NAME] [--fps 30|90]
    /// [--controller-frames [--controller-exposure US] [--controller-gain G]
    /// [--controller-sweep US,US,... [--sweep-step S]]]
    /// [--countdown S] [--exposure E --gain G] [--target B] [--knee US]
    /// [--max-exposure US] [--raw]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut options = RecordOptions {
            seconds: 20.0,
            name: None,
            frame_rate: FrameRate::Hz30,
            controller_frames: false,
            controller_exposure_us: None,
            controller_gain: None,
            controller_sweep: Vec::new(),
            sweep_step_seconds: 5.0,
            countdown: 3,
            fixed: None,
            auto: AutoExposureConfig::default(),
            encoding: ImageEncoding::Rice1,
        };
        let (mut exposure, mut gain) = (None, None);
        let mut controller_set = false;
        let mut rest = args.iter();
        while let Some(&flag) = rest.next() {
            match flag {
                "--controller-frames" => {
                    options.controller_frames = true;
                    continue;
                }
                "--raw" => {
                    options.encoding = ImageEncoding::Raw;
                    continue;
                }
                _ => {}
            }
            let value = *rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
            let bad = || format!("bad value for {flag}: {value}");
            match flag {
                "--seconds" => {
                    options.seconds = value.parse().map_err(|_| bad())?;
                    if !(options.seconds > 0.0 && options.seconds <= 600.0) {
                        return Err(format!("{flag} must be more than 0 and at most 600"));
                    }
                }
                "--name" => {
                    if !crate::valid_name(value) {
                        return Err(format!(
                            "{flag}: use letters, digits, '-', '_' and '.' only (not first)"
                        ));
                    }
                    options.name = Some(value.to_string());
                }
                "--fps" => {
                    options.frame_rate = match value {
                        "30" => FrameRate::Hz30,
                        "90" => FrameRate::Hz90,
                        _ => return Err(format!("{flag} must be 30 or 90")),
                    }
                }
                "--countdown" => {
                    options.countdown = value.parse().map_err(|_| bad())?;
                    if options.countdown > 60 {
                        return Err(format!("{flag} must be at most 60"));
                    }
                }
                "--exposure" => {
                    let e: u16 = value.parse().map_err(|_| bad())?;
                    if !(MIN_EXPOSURE_US..=MAX_EXPOSURE_US).contains(&e) {
                        return Err(format!(
                            "{flag} must be between {MIN_EXPOSURE_US} and {MAX_EXPOSURE_US} (microseconds)"
                        ));
                    }
                    exposure = Some(e);
                }
                "--gain" => {
                    let g: u8 = value.parse().map_err(|_| bad())?;
                    if g < MIN_GAIN {
                        return Err(format!("{flag} must be between {MIN_GAIN} and 255"));
                    }
                    gain = Some(g);
                }
                "--controller-exposure" => {
                    let e: u16 = value.parse().map_err(|_| bad())?;
                    if e > MAX_EXPOSURE_US {
                        return Err(format!("{flag} must be between 0 and {MAX_EXPOSURE_US} (microseconds)"));
                    }
                    options.controller_exposure_us = Some(e);
                    controller_set = true;
                }
                "--controller-sweep" => {
                    let steps: Result<Vec<u16>, _> = value.split(',').map(|v| v.trim().parse::<u16>()).collect();
                    let steps = steps.map_err(|_| bad())?;
                    if steps.is_empty() || steps.len() > 20 || steps.iter().any(|e| *e > MAX_EXPOSURE_US) {
                        return Err(format!("{flag}: 1 to 20 exposures between 0 and {MAX_EXPOSURE_US} (microseconds)"));
                    }
                    options.controller_sweep = steps;
                    controller_set = true;
                }
                "--sweep-step" => {
                    options.sweep_step_seconds = value.parse().map_err(|_| bad())?;
                    if !(options.sweep_step_seconds >= 0.5 && options.sweep_step_seconds <= 60.0) {
                        return Err(format!("{flag} must be between 0.5 and 60 seconds"));
                    }
                }
                "--controller-gain" => {
                    let g: u8 = value.parse().map_err(|_| bad())?;
                    if g < MIN_GAIN {
                        return Err(format!("{flag} must be between {MIN_GAIN} and 255"));
                    }
                    options.controller_gain = Some(g);
                    controller_set = true;
                }
                "--target" => options.auto.target = value.parse().map_err(|_| bad())?,
                "--knee" => options.auto.knee_exposure_us = value.parse().map_err(|_| bad())?,
                "--max-exposure" => {
                    options.auto.max_exposure_us = value.parse().map_err(|_| bad())?;
                    options.auto.knee_exposure_us =
                        options.auto.knee_exposure_us.min(options.auto.max_exposure_us);
                }
                _ => return Err(format!("unknown option {flag}")),
            }
        }
        match (exposure, gain) {
            (Some(exposure_us), Some(gain)) => {
                options.fixed = Some(ExposureSettings { exposure_us, gain })
            }
            (None, None) => options.auto.validate()?,
            _ => return Err("--exposure and --gain go together (fixed exposure)".to_string()),
        }
        if options.controller_frames && options.frame_rate != FrameRate::Hz90 {
            return Err("--controller-frames needs --fps 90 (at 30 there are none)".to_string());
        }
        if controller_set && !options.controller_frames {
            return Err("--controller-exposure, --controller-gain and --controller-sweep need --controller-frames".to_string());
        }
        if let Some(first) = options.controller_sweep.first() {
            options.controller_exposure_us = Some(*first);
        }
        Ok(options)
    }

    /// The controller frames' settings: as given, else the model's power-up settings
    /// (`power_up`, from its profile), else no exposure at the cameras' unity gain.
    fn controller_settings(&self, power_up: Option<FrameSettings>) -> FrameSettings {
        FrameSettings {
            exposure_us: self.controller_exposure_us.or(power_up.map(|p| p.exposure_us)).unwrap_or(0),
            gain: self.controller_gain.or(power_up.map(|p| p.gain)).unwrap_or(MIN_GAIN),
        }
    }
}

/// Counters for the once-a-second progress line.
#[derive(Default)]
struct Window {
    frames: u64,
    imu_samples: u64,
    brightness_sum: f64,
    brightness_count: u64,
}

fn state_name(state: Option<AutoExposureState>) -> &'static str {
    match state {
        None => "fixed",
        Some(AutoExposureState::Starting) => "starting",
        Some(AutoExposureState::Settled) => "settled",
        Some(AutoExposureState::Adjusting) => "adjusting",
        Some(AutoExposureState::AtMaximum) => "at maximum: scene too dark",
        Some(AutoExposureState::AtMinimum) => "at minimum: scene too bright",
    }
}

/// Runs the subcommand.
pub fn run(options: &RecordOptions) -> HmdResult<()> {
    let name = options
        .name
        .clone()
        .unwrap_or_else(|| format!("rec-{}", utc_now().replace([':', '-'], "").replace('T', "-").trim_end_matches('Z')));
    let captures = super::captures_dir();
    std::fs::create_dir_all(&captures)?;
    let dir = captures.canonicalize()?.join(&name);
    if dir.exists() {
        return Err(HmdError::InvalidState(format!(
            "{} exists already; choose another --name",
            dir.display()
        )));
    }
    let profile = crate::profile::required()?;
    let model = codebrix_hmd_wmr::camera::CameraModel::from_profile(&profile)?;
    if options.controller_frames && model.controller_frame_rate() != Some(options.frame_rate) {
        return Err(HmdError::InvalidState(format!(
            "the headset has no controller frames at {} frames per second",
            options.frame_rate.per_second()
        )));
    }
    let controller_settings = options.controller_settings(model.controller_power_up());
    let config = LiveConfig {
        frame_rate: options.frame_rate,
        controller_frames: options.controller_frames,
        controller_frame_settings: Some(controller_settings),
        exposure: match options.fixed {
            Some(s) => ExposureControl::Fixed(s),
            None => ExposureControl::Auto(options.auto),
        },
        ..LiveConfig::default()
    };
    // Frames actually recorded: at 90 per second without --controller-frames the two
    // controller frames of each cycle are left out, so only the 30 room frames remain.
    // Each frame is one grey image of both cameras and the metadata row; the size
    // estimate below assumes the Samsung HMD Odyssey's 1280 x 481 (fixed here, not taken
    // from the profile: another model's estimate is off by its frame-size ratio).
    let frames_per_second = match (options.frame_rate, options.controller_frames) {
        (FrameRate::Hz30, _) => 30.0,
        (FrameRate::Hz90, false) => 30.0,
        (FrameRate::Hz90, true) => 90.0,
    };
    println!(
        "Recording {} s to {} ({} frames per second{}, {} exposure, images {})",
        options.seconds,
        dir.display(),
        options.frame_rate.per_second(),
        if options.frame_rate == FrameRate::Hz90 {
            if options.controller_frames {
                format!(
                    ": room and controller frames, controller frames at {} us gain {}",
                    controller_settings.exposure_us, controller_settings.gain
                )
            } else {
                ": room frames only".to_string()
            }
        } else {
            String::new()
        },
        match options.fixed {
            Some(s) => format!("fixed {s}"),
            None => format!(
                "automatic (target {}, exposure up to {} us before gain, at most {} us)",
                options.auto.target, options.auto.knee_exposure_us, options.auto.max_exposure_us
            ),
        },
        options.encoding.name()
    );
    println!(
        "Expected size: about {:.0} MB uncompressed ({:.1} MB per second)",
        options.seconds * frames_per_second * 1280.0 * 481.0 / 1e6,
        frames_per_second * 1280.0 * 481.0 / 1e6
    );
    let mut live = LiveHeadset::open(profile, config)?;
    println!(
        "Headset: {} (serial {}); cameras and motion sensor running",
        live.info().model,
        live.info().identity.serial
    );
    // Everything the headset delivers is recorded from here on, the
    // settling and countdown included (so the clock estimate and the
    // exposure can be followed from their start); a note marks the end of
    // the countdown.
    let writer = RecordingWriter::create(
        &dir,
        live.info(),
        live.calibration_json(),
        &WriterOptions {
            encoding: options.encoding,
            software: format!("hmd-tool {}", env!("CARGO_PKG_VERSION")),
            ..WriterOptions::default()
        },
    );
    let mut writer = match writer {
        Ok(w) => w,
        Err(e) => {
            let _ = live.stop();
            return Err(e);
        }
    };
    let before = live.stats();
    let mut tally = Tally::default();
    let recorded = countdown(&mut live, &mut writer, options, &mut tally)
        .and_then(|()| record_loop(controller_settings.gain, &mut live, &mut writer, options, &mut tally));
    // Stop and release on every path, then close the recording.
    let settings = live.exposure();
    let state = live.auto_exposure().map(|a| a.state());
    let brightness = live.last_brightness();
    let stopped = live.stop();
    let wall = recorded.as_ref().map_or(0.0, |w| *w);
    let losses = &tally.losses;
    let extra = json!({
        "requested_seconds": options.seconds,
        "recorded_wall_seconds": wall,
        "live": stopped.as_ref().ok().map(|s| s.to_json()),
        "live_at_start": before.to_json(),
        "losses_in_stream": losses.iter().map(|(k, n)| json!({ "kind": format!("{k:?}"), "count": n })).collect::<Vec<_>>(),
        "sensor": tally.sensor_json(),
        "final_exposure": { "exposure_us": settings.exposure_us, "gain": settings.gain, "state": state_name(state) },
        "final_brightness": brightness,
        "error": recorded.as_ref().err().map(|e| e.to_string()),
    });
    let finished = writer.finish(extra);
    println!("Camera stream stopped, devices released.");
    recorded?;
    let live_stats = stopped?;
    let stats = finished?;
    let size = stats.bytes_written as f64 / 1e6;
    println!("--- summary ---");
    println!("Directory:        {}", dir.canonicalize()?.display());
    println!(
        "Written:          {} events ({} frame sets) in {:.1} s; {:.1} MB, {:.1} MB/s",
        stats.events_written,
        stats.frames_written,
        wall,
        size,
        size / wall.max(1e-9)
    );
    println!(
        "Images:           {:.1} MB raw stored as {:.1} MB: compression ratio {:.2}; encoding took {:.1} s, writing {:.1} s of the writer thread",
        stats.image_bytes_raw as f64 / 1e6,
        stats.image_bytes_stored as f64 / 1e6,
        stats.compression_ratio(),
        stats.encode_ns as f64 / 1e9,
        stats.write_ns as f64 / 1e9
    );
    println!(
        "Writer:           {} frame sets and {} other events dropped (queue full); most queued at once: {}",
        stats.frames_dropped, stats.events_dropped, stats.queue_high_water
    );
    let c = &live_stats.capture;
    println!(
        "Capture:          {} frames lost by the device/USB/kernel, {} dropped (capture queue), {} damaged (whole run including settling); {} controller frame sets left out",
        c.lost, c.dropped_queue_full, c.corrupt, live_stats.controller_frames_skipped
    );
    println!(
        "Motion sensor:    {} samples; {} gaps over 1.5 ms (longest {:.3} ms, about {} samples missing); {} non-increasing timestamps",
        tally.samples,
        tally.gaps,
        tally.longest_gap_ns as f64 / 1e6,
        tally.missing_samples,
        tally.non_increasing
    );
    if losses.is_empty() {
        println!("Losses recorded:  none");
    }
    for (kind, count) in losses {
        println!("Losses recorded:  {count} {}", kind.describe());
    }
    println!(
        "Exposure:         {} ({}), brightness {}",
        settings,
        state_name(state),
        brightness.map_or("-".to_string(), |b| format!("{b:.1}"))
    );
    println!("Check it with:    hmd-tool replay {}", dir.display());
    Ok(())
}

/// What was recorded: losses reported in the stream and gaps in the motion
/// sensor's timestamps.
#[derive(Debug, Default)]
struct Tally {
    losses: Vec<(LossKind, u64)>,
    last_sample_ns: Option<u64>,
    samples: u64,
    gaps: u64,
    longest_gap_ns: u64,
    missing_samples: u64,
    non_increasing: u64,
}

impl Tally {
    fn note(&mut self, event: &SensorEvent) {
        match event {
            SensorEvent::Imu(p) => {
                for s in &p.samples {
                    let t = s.sample.timestamp_ns;
                    // The headset's motion sensor gives 1000 samples per second
                    // (1 ms apart, four per report): a step over 1.5 ms is a gap, and
                    // its length in whole milliseconds less one is the samples missing.
                    if let Some(last) = self.last_sample_ns {
                        if t <= last {
                            self.non_increasing += 1;
                        } else if t - last > 1_500_000 {
                            self.gaps += 1;
                            self.longest_gap_ns = self.longest_gap_ns.max(t - last);
                            self.missing_samples += ((t - last) as f64 / 1e6).round() as u64 - 1;
                        }
                    }
                    self.last_sample_ns = Some(t);
                    self.samples += 1;
                }
            }
            SensorEvent::Loss(loss) => match self.losses.iter_mut().find(|(k, _)| *k == loss.kind) {
                Some(entry) => entry.1 += loss.count,
                None => self.losses.push((loss.kind, loss.count)),
            },
            _ => {}
        }
    }

    fn sensor_json(&self) -> serde_json::Value {
        json!({
            "samples": self.samples,
            "gaps_over_1_5_ms": self.gaps,
            "longest_gap_ms": self.longest_gap_ns as f64 / 1e6,
            "missing_samples_estimate": self.missing_samples,
            "non_increasing_timestamps": self.non_increasing,
        })
    }
}

/// Text of the note that marks the end of the countdown.
pub const RECORDING_STARTS: &str = "countdown over: the recording proper starts";

/// Lets the exposure settle and the clock estimate fill while counting
/// down (at least 2 s), recording everything.
fn countdown(
    live: &mut LiveHeadset,
    writer: &mut RecordingWriter,
    options: &RecordOptions,
    tally: &mut Tally,
) -> HmdResult<()> {
    let settle = Duration::from_secs(options.countdown.max(2) as u64);
    let started = Instant::now();
    let mut announced = None;
    while started.elapsed() < settle {
        let left = (settle - started.elapsed()).as_secs_f64().ceil() as u32;
        if announced != Some(left) {
            announced = Some(left);
            if left <= options.countdown {
                println!("Recording starts in {left}...");
            } else {
                println!("Settling the exposure ({left} s)...");
            }
            let _ = std::io::stdout().flush();
        }
        if let Poll::Event(event) = live.poll(Duration::from_millis(5))? {
            if let SensorEvent::Exposure(change) = &event {
                println!(
                    "  exposure {} (brightness was {:.1}; {})",
                    change.settings,
                    change.brightness,
                    state_name(Some(change.state))
                );
            }
            tally.note(&event);
            writer.push(event)?;
        }
    }
    writer.push(SensorEvent::Note(Note {
        host_ns: codebrix_hmd_record::monotonic_ns(),
        text: RECORDING_STARTS.to_string(),
    }))?;
    println!("Recording now.");
    Ok(())
}

/// Records for the requested time; returns the wall time it took.
fn record_loop(
    controller_gain: u8,
    live: &mut LiveHeadset,
    writer: &mut RecordingWriter,
    options: &RecordOptions,
    tally: &mut Tally,
) -> HmdResult<f64> {
    let duration = Duration::from_secs_f64(options.seconds);
    let started = Instant::now();
    let mut next_report = started + Duration::from_secs(1);
    let mut window = Window::default();
    let mut frames_total = 0u64;
    let mut sweep_step = 0usize;
    while started.elapsed() < duration {
        // Controller-frame exposure sweep: the next step every few seconds,
        // cycling; a note marks every change.
        if !options.controller_sweep.is_empty() {
            let step = (started.elapsed().as_secs_f64() / options.sweep_step_seconds) as usize % options.controller_sweep.len();
            if step != sweep_step {
                sweep_step = step;
                let settings = FrameSettings { exposure_us: options.controller_sweep[step], gain: controller_gain };
                live.set_controller_frame_settings(settings)?;
                let text = format!("controller frames now {} us, gain {}", settings.exposure_us, settings.gain);
                println!("  {text}");
                writer.push(SensorEvent::Note(Note { host_ns: codebrix_hmd_record::monotonic_ns(), text }))?;
            }
        }
        let event = match live.poll(Duration::from_millis(5))? {
            Poll::Event(e) => e,
            Poll::Idle => {
                maybe_report(live, writer, &mut window, &mut next_report, started, frames_total);
                continue;
            }
            Poll::End => break,
        };
        match &event {
            SensorEvent::Imu(p) => window.imu_samples += p.samples.len() as u64,
            SensorEvent::Frames(set) => {
                window.frames += 1;
                frames_total += 1;
                if set.kind() == Some(CameraFrameKind::RoomTracking)
                    && let Some(b) = live.last_brightness()
                {
                    window.brightness_sum += b;
                    window.brightness_count += 1;
                }
            }
            _ => {}
        }
        tally.note(&event);
        writer.push(event)?;
        maybe_report(live, writer, &mut window, &mut next_report, started, frames_total);
    }
    Ok(started.elapsed().as_secs_f64())
}

fn maybe_report(
    live: &LiveHeadset,
    writer: &RecordingWriter,
    window: &mut Window,
    next_report: &mut Instant,
    started: Instant,
    frames_total: u64,
) {
    if Instant::now() < *next_report {
        return;
    }
    let stats = live.stats();
    let w = writer.stats();
    let settings = live.exposure();
    println!(
        "[{:5.1} s] frames {frames_total:5} ({:2}/s)  sensor {:4} samples/s  brightness {:5.1}  exposure {:4} us gain {:3} ({})  lost {} dropped {} writer-dropped {} queued {}  {:.0} MB",
        started.elapsed().as_secs_f64(),
        window.frames,
        window.imu_samples,
        window.brightness_sum / window.brightness_count.max(1) as f64,
        settings.exposure_us,
        settings.gain,
        state_name(live.auto_exposure().map(|a| a.state())),
        stats.capture.lost,
        stats.capture.dropped_queue_full + stats.capture.corrupt,
        w.frames_dropped + w.events_dropped,
        writer.queued(),
        w.bytes_written as f64 / 1e6
    );
    *window = Window::default();
    *next_report += Duration::from_secs(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed() {
        let o = RecordOptions::parse(&[]).unwrap();
        assert_eq!((o.seconds, o.countdown, o.frame_rate), (20.0, 3, FrameRate::Hz30));
        assert!(o.fixed.is_none() && !o.controller_frames);
        let o = RecordOptions::parse(&[
            "--seconds", "60", "--name", "desk-turn_1", "--fps", "90", "--controller-frames",
            "--countdown", "5", "--raw",
        ])
        .unwrap();
        assert_eq!(o.seconds, 60.0);
        assert_eq!(o.name.as_deref(), Some("desk-turn_1"));
        assert!(o.controller_frames);
        assert_eq!((o.controller_exposure_us, o.controller_gain), (None, None));
        assert_eq!(o.controller_settings(Some(FrameSettings { exposure_us: 0, gain: 16 })), FrameSettings { exposure_us: 0, gain: 16 });
        assert_eq!(o.encoding, ImageEncoding::Raw);
        let o = RecordOptions::parse(&[
            "--fps", "90", "--controller-frames", "--controller-exposure", "300", "--controller-gain", "64",
        ])
        .unwrap();
        assert_eq!(o.controller_settings(None), FrameSettings { exposure_us: 300, gain: 64 });
        let o = RecordOptions::parse(&[
            "--fps", "90", "--controller-frames", "--controller-gain", "255", "--controller-sweep", "100,200,400", "--sweep-step", "4",
        ])
        .unwrap();
        assert_eq!(o.controller_sweep, vec![100, 200, 400]);
        assert_eq!((o.controller_exposure_us, o.sweep_step_seconds), (Some(100), 4.0));
        let o = RecordOptions::parse(&["--exposure", "3000", "--gain", "200"]).unwrap();
        assert_eq!(o.fixed, Some(ExposureSettings { exposure_us: 3000, gain: 200 }));
        let o = RecordOptions::parse(&["--target", "60", "--max-exposure", "4000"]).unwrap();
        assert_eq!((o.auto.target, o.auto.max_exposure_us), (60.0, 4000.0));
        for bad in [
            &["--seconds", "601"][..],
            &["--seconds", "0"],
            &["--name", "../x"],
            &["--name", ".hidden"],
            &["--fps", "60"],
            &["--controller-frames"],
            &["--controller-exposure", "300"],
            &["--fps", "90", "--controller-frames", "--controller-sweep", "100,x"],
            &["--fps", "90", "--controller-frames", "--controller-sweep", "100", "--sweep-step", "0.1"],
            &["--fps", "90", "--controller-frames", "--controller-exposure", "9001"],
            &["--fps", "90", "--controller-frames", "--controller-gain", "15"],
            &["--exposure", "3000"],
            &["--gain", "3", "--exposure", "100"],
            &["--target", "2"],
            &["--countdown", "61"],
            &["--bogus", "1"],
        ] {
            assert!(RecordOptions::parse(bad).is_err(), "{bad:?}");
        }
    }
}
