//! The `timeoffset` subcommand: estimate the offset between the cameras'
//! frame times and the motion sensor's clock from a recording, or check the
//! estimator on a synthetic recording with a known offset. The estimator is
//! `codebrix_hmd_record::time_offset` (camera rotation between room frames against the
//! integrated gyroscope); its result is what `LiveConfig::camera_time_offset_ns`
//! takes. This is the headset's camera-to-motion-sensor offset, not the
//! controllers' controller-to-camera offset of `codebrix_hmd_tracking`.
//!
//! Why it matters: the frames carry no device time on this family's UVC path (see
//! `codebrix_hmd_wmr::camera`); their exposure middles are estimated from the host arrival
//! time and put on the motion sensor's clock through the clock estimate, so any delay the
//! estimate does not model (USB, kernel) remains as a constant offset between what the
//! cameras saw and the motion samples the tracker pairs them with.
//!
//! The recording it needs: made with `record`, the headset turned briskly about all
//! three axes for most of it (a still recording carries no rotation to match and gives
//! no answer). The output, per camera: the frame pairs used and the rotation speed, the
//! offset with its standard error, the fit (R^2, residual, gyroscope bias), cross-checks
//! (a speed-only fit, the camera-to-sensor rotation the data imply against the
//! calibration's, the next-best minimum) and a confidence; then the correction, the mean
//! over the cameras. A trustworthy answer has both cameras agreeing within their errors,
//! a high R^2 and a clear minimum; a large rotation disagreement points at the calibration
//! or the profile's axis transforms rather than at time. With `--synthetic` a
//! known offset is rendered into a synthetic recording and the estimator must find it
//! (a check of the estimator, not of a device). For the Samsung HMD Odyssey the profile's
//! `tracking.cameraTimeOffsetMs` is 0, CHOSEN: the visual-inertial tracker estimates the
//! remaining offset online (about +0.5 ms on the development headset, as the profile's
//! notes record); a model whose offset is several milliseconds would set it there.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use codebrix_hmd_core::{HmdError, HmdResult};
use codebrix_hmd_record::synthetic::{SyntheticConfig, generate};
use codebrix_hmd_record::time_offset::{CameraOffset, Confidence, TimeOffsetConfig, collect, estimate};
use codebrix_hmd_record::{RecordingWriter, Replay, ReplayPace, SensorSource, WriterOptions};

/// Options of the `timeoffset` subcommand.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeOffsetOptions {
    dir: Option<PathBuf>,
    synthetic: bool,
    truth_ms: f64,
    seconds: f64,
    keep: bool,
    search_ms: f64,
}

impl TimeOffsetOptions {
    /// Parses `DIR [--search MS]` or `--synthetic [--offset MS] [--seconds S]
    /// [--keep] [--search MS]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut o = TimeOffsetOptions {
            dir: None,
            synthetic: false,
            truth_ms: 3.0,
            seconds: 10.0,
            keep: false,
            search_ms: 50.0,
        };
        let mut rest = args.iter();
        while let Some(&arg) = rest.next() {
            let mut number = |name: &str, low: f64, high: f64| -> Result<f64, String> {
                let value = rest.next().ok_or_else(|| format!("{name} needs a value"))?;
                let v: f64 = value.parse().map_err(|_| format!("bad value for {name}: {value}"))?;
                if !(low..=high).contains(&v) {
                    return Err(format!("{name} must be between {low} and {high}"));
                }
                Ok(v)
            };
            match arg {
                "--synthetic" => o.synthetic = true,
                "--keep" => o.keep = true,
                "--offset" => o.truth_ms = number(arg, -40.0, 40.0)?,
                "--seconds" => o.seconds = number(arg, 2.0, 120.0)?,
                "--search" => o.search_ms = number(arg, 1.0, 200.0)?,
                flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
                path if o.dir.is_none() => o.dir = Some(PathBuf::from(path)),
                extra => return Err(format!("unexpected argument {extra}")),
            }
        }
        if o.synthetic == o.dir.is_some() {
            return Err("give either a recording directory or --synthetic".to_string());
        }
        Ok(o)
    }
}

/// Runs the subcommand.
pub fn run(options: &TimeOffsetOptions) -> HmdResult<()> {
    let config = TimeOffsetConfig {
        search_ns: (options.search_ms * 1e6) as i64,
        ..TimeOffsetConfig::default()
    };
    if options.synthetic {
        return synthetic(options, &config);
    }
    let dir = options.dir.as_ref().expect("checked when parsing");
    let results = analyse(dir, &config)?;
    print_results(&results, None);
    Ok(())
}

fn analyse(dir: &Path, config: &TimeOffsetConfig) -> HmdResult<Vec<CameraOffset>> {
    let mut replay = Replay::open(dir, ReplayPace::AsFastAsPossible, crate::profile::for_recordings()?.as_ref())?;
    crate::profile::announce_recording(replay.recording());
    let calibration = replay.calibration().clone();
    println!(
        "Reading {} ({} frames per second) and tracking corners between consecutive room frames...",
        dir.display(),
        replay.info().frame_rate
    );
    let started = Instant::now();
    let measurements = collect(&mut replay, config, |seconds| {
        if (seconds as u64).is_multiple_of(10) {
            println!("  {seconds:.0} s of data read");
        }
    })?;
    println!(
        "{} motion samples, {} room frame sets ({} frames without a sensor-clock time), {} frame pairs with a rotation, {} pairs without (too few tracks); {:.1} s",
        measurements.gyro.len(),
        measurements.frame_sets,
        measurements.frames_without_time,
        measurements.rotations.len(),
        measurements.failed_pairs,
        started.elapsed().as_secs_f64()
    );
    Ok(estimate(&calibration, &measurements, config))
}

fn print_results(results: &[CameraOffset], truth_ms: Option<f64>) {
    if results.is_empty() {
        println!("No camera gave any usable frame pair.");
    }
    for r in results {
        println!("--- camera {} ---", r.location);
        println!(
            "Pairs:            {} measured, {} poorly tracked, {} used; rotation speed RMS {:.3} rad/s ({:.1} deg/s)",
            r.pairs,
            r.pairs_poorly_tracked,
            r.pairs_used,
            r.rotation_rate_rms,
            r.rotation_rate_rms.to_degrees()
        );
        match r.offset_ns {
            None => println!("Offset:           none ({})", r.reason),
            Some(offset) => {
                println!(
                    "Offset:           {:+.3} ms +- {:.3} ms (true exposure midpoint minus recorded: the recorded frame times are {} by this much)",
                    offset / 1e6,
                    r.std_error_ns / 1e6,
                    if offset >= 0.0 { "early" } else { "late" }
                );
                if let Some(truth) = truth_ms {
                    println!(
                        "Truth:            {truth:+.3} ms; error {:+.3} ms",
                        offset / 1e6 - truth
                    );
                }
                println!(
                    "Fit:              R^2 {:.4}, residual {:.3} mrad per pair, gyroscope bias ({:+.4}, {:+.4}, {:+.4}) rad/s",
                    r.r_squared,
                    r.residual_rms_rad * 1e3,
                    r.gyro_bias.x,
                    r.gyro_bias.y,
                    r.gyro_bias.z
                );
                println!(
                    "Checks:           speed-only fit {}; camera-to-sensor rotation from the data differs from the calibration by {}; next-best minimum {}",
                    r.speed_only_offset_ns
                        .map_or("-".to_string(), |s| format!("{:+.1} ms", s / 1e6)),
                    r.rotation_disagreement_deg
                        .map_or("-".to_string(), |d| format!("{d:.2} deg")),
                    if r.uniqueness.is_finite() {
                        format!("{:.1}x the best", r.uniqueness)
                    } else {
                        "none in the search range".to_string()
                    }
                );
                println!("Confidence:       {:?} ({})", r.confidence, r.reason);
                let curve: Vec<String> = r
                    .curve
                    .iter()
                    .filter(|(ms, _)| (ms - offset / 1e6).abs() <= 10.5)
                    .map(|(ms, c)| format!("{ms:+.0}:{c:.3e}"))
                    .collect();
                println!("Cost near the best (ms:cost): {}", curve.join(" "));
            }
        }
    }
    let usable: Vec<f64> = results
        .iter()
        .filter(|r| r.confidence >= Confidence::Medium)
        .filter_map(|r| r.offset_ns)
        .collect();
    if !usable.is_empty() {
        let mean = usable.iter().sum::<f64>() / usable.len() as f64;
        println!(
            "Correction:       add {:+.0} ns to the frame times on the sensor clock (LiveConfig::camera_time_offset_ns), mean of {} camera(s)",
            mean,
            usable.len()
        );
    }
}

fn synthetic(options: &TimeOffsetOptions, config: &TimeOffsetConfig) -> HmdResult<()> {
    let truth_ns = (options.truth_ms * 1e6).round() as i64;
    println!(
        "Generating {} s of synthetic data (two 640x480 cameras at 30 frames per second, 1000 motion samples per second, true offset {:+.3} ms)...",
        options.seconds, options.truth_ms
    );
    let started = Instant::now();
    let synthetic = generate(&SyntheticConfig {
        seconds: options.seconds,
        time_offset_ns: truth_ns,
        ..SyntheticConfig::default()
    });
    println!("  generated in {:.1} s", started.elapsed().as_secs_f64());
    // Through the whole pipeline: written as a recording, read back.
    let captures = super::captures_dir();
    fs::create_dir_all(&captures)?;
    let dir = captures.canonicalize()?.join(format!(
        "synthetic-timeoffset-{}us",
        truth_ns / 1000
    ));
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    let mut writer = RecordingWriter::create(
        &dir,
        &synthetic.info,
        &synthetic.calibration_json,
        &WriterOptions {
            queue_depth: 1 << 20,
            ..WriterOptions::default()
        },
    )?;
    for event in synthetic.events {
        if !writer.push(event)? {
            return Err(HmdError::InvalidState("the writer dropped an event".into()));
        }
    }
    let stats = writer.finish(serde_json::json!({ "synthetic_true_offset_ns": truth_ns }))?;
    println!(
        "  written to {}: {:.1} MB, compression ratio {:.2}",
        dir.canonicalize()?.display(),
        stats.bytes_written as f64 / 1e6,
        stats.compression_ratio()
    );
    let results = analyse(&dir, config);
    if !options.keep {
        fs::remove_dir_all(&dir)?;
        println!("  (synthetic recording deleted; --keep keeps it)");
    }
    print_results(&results?, Some(options.truth_ms));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed() {
        let o = TimeOffsetOptions::parse(&["captures/r"]).unwrap();
        assert_eq!(o.dir, Some(PathBuf::from("captures/r")));
        let o = TimeOffsetOptions::parse(&["--synthetic", "--offset", "-2.5", "--seconds", "8", "--keep"]).unwrap();
        assert!(o.synthetic && o.keep);
        assert_eq!((o.truth_ms, o.seconds), (-2.5, 8.0));
        assert!(TimeOffsetOptions::parse(&[]).is_err());
        assert!(TimeOffsetOptions::parse(&["x", "--synthetic"]).is_err());
        assert!(TimeOffsetOptions::parse(&["--synthetic", "--offset", "100"]).is_err());
        assert!(TimeOffsetOptions::parse(&["--synthetic", "--bogus"]).is_err());
    }
}
