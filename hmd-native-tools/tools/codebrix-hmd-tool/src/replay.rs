//! The `replay` subcommand: read a recording back, check it and report on
//! it (integrity and digest, motion sensor gaps, frame counters and rates per
//! camera and frame kind, brightness, the clock relationship), and optionally
//! export frames as PNG files. The recording format is `codebrix_hmd_record`'s.
//!
//! It needs no device; run it on every new recording before trusting an analysis of it.
//! A sound recording reads back with no damaged records, every image matching its CRC,
//! the end record present and the digest IDENTICAL to the one in summary.json; no motion
//! sensor gaps and no frame counter gaps; the rates the recording asked for; and the
//! frames' recorded sensor-clock times reproduced from the clock observations by the live
//! estimator (the clock section). "CUT SHORT" means the program that wrote it ended
//! without closing it (a crash or a kill): what was written is still readable. A digest
//! that is DIFFERENT, or damaged records, mean the file was changed or the disk failed.
//! `--export-frames K` writes K frames per camera and kind as PNG into `DIR/frames` for a
//! look at what the cameras saw.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use codebrix_hmd_core::{CameraFrame, CameraFrameKind, ClockEstimator, HmdResult, ImageStatistics};
use codebrix_hmd_record::{LossKind, Recording, SensorEvent};
use codebrix_hmd_wmr::camera::auto_exposure::AutoExposureConfig;
use serde_json::Value;

use crate::png;
use crate::record::RECORDING_STARTS;

/// Options of the `replay` subcommand.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplayOptions {
    dir: PathBuf,
    summary_only: bool,
    export: usize,
}

impl ReplayOptions {
    /// Parses `DIR [--summary] [--export-frames K]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut dir = None;
        let mut summary_only = false;
        let mut export = 0;
        let mut rest = args.iter();
        while let Some(&arg) = rest.next() {
            match arg {
                "--summary" => summary_only = true,
                "--export-frames" => {
                    let value = rest.next().ok_or("--export-frames needs a value")?;
                    export = value
                        .parse()
                        .map_err(|_| format!("bad value for --export-frames: {value}"))?;
                    if export > 1000 {
                        return Err("--export-frames must be at most 1000".to_string());
                    }
                }
                flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
                path if dir.is_none() => dir = Some(PathBuf::from(path)),
                extra => return Err(format!("unexpected argument {extra}")),
            }
        }
        Ok(Self {
            dir: dir.ok_or("replay needs a recording directory")?,
            summary_only,
            export,
        })
    }
}

/// Mean, standard deviation, minimum, maximum.
fn summary(values: &[f64]) -> Option<(f64, f64, f64, f64)> {
    if values.is_empty() {
        return None;
    }
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let sd = (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt();
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Some((mean, sd, min, max))
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn intervals_ms(times: &[u64]) -> Vec<f64> {
    times.windows(2).map(|w| (w[1] as f64 - w[0] as f64) / 1e6).collect()
}

fn kind_name(kind: CameraFrameKind) -> &'static str {
    match kind {
        CameraFrameKind::RoomTracking => "room",
        CameraFrameKind::ControllerTracking => "controller",
    }
}

/// What one camera's frames of one kind looked like.
#[derive(Default)]
struct Series {
    sequences: Vec<u64>,
    sensor_ns: Vec<u64>,
    arrival_ns: Vec<u64>,
    without_sensor_time: u64,
    brightness: Vec<f64>,
    histogram: ImageStatistics,
    exposure_us: Vec<f32>,
    gain: Vec<u32>,
}

#[derive(Default)]
struct Report {
    events: u64,
    first_host: Option<u64>,
    last_host: u64,
    start_marker: Option<u64>,
    imu_reports: u64,
    imu_times: Vec<u64>,
    observations: Vec<(u64, u64)>,
    series: BTreeMap<(usize, CameraFrameKind), Series>,
    frame_sets: u64,
    losses: BTreeMap<LossKind, u64>,
    exposure_changes: Vec<(u64, String)>,
    notes: Vec<(u64, String)>,
    /// Recorded sensor midpoint minus the live estimate reproduced from the
    /// observations before it (ns).
    reproduced: Vec<f64>,
    unreproducible: u64,
    /// (host midpoint, recorded sensor midpoint) of every frame.
    frame_times: Vec<(u64, u64)>,
}

/// Runs the subcommand.
pub fn run(options: &ReplayOptions) -> HmdResult<()> {
    let recording = Recording::open(&options.dir, crate::profile::for_recordings()?.as_ref())?;
    crate::profile::announce_recording(&recording);
    print_header(&recording);
    if options.summary_only {
        print_summary_file(&recording);
        return Ok(());
    }
    let ae = AutoExposureConfig::default();
    let offset_ns = recording.header.source.clock["camera_time_offset_ns"]
        .as_i64()
        .unwrap_or(0);
    let started = Instant::now();
    let mut reader = recording.events()?;
    let mut report = Report::default();
    // The live clock estimate, rebuilt from the observations in order with the
    // estimator the live path uses (`ClockEstimator::default()`, as the recording's
    // header describes it). A recording made by a build with a different estimator
    // (one without the outlier rejection, for example) will not reproduce exactly.
    let mut live_clock = ClockEstimator::default();
    for event in &mut reader {
        let event = event?;
        report.events += 1;
        let host = event.host_ns();
        report.first_host.get_or_insert(host);
        report.last_host = report.last_host.max(host);
        match &event {
            SensorEvent::Imu(p) => {
                report.imu_reports += 1;
                report.imu_times.extend(p.samples.iter().map(|s| s.sample.timestamp_ns));
                report.observations.push((p.device_ns(), p.host_arrival_ns));
                live_clock.add(p.device_ns(), p.host_arrival_ns);
            }
            SensorEvent::Frames(set) => {
                report.frame_sets += 1;
                for frame in &set.frames {
                    let s = report.series.entry((frame.camera, frame.kind)).or_default();
                    s.sequences.push(frame.sequence);
                    s.arrival_ns.push(frame.host_arrival_ns);
                    match frame.sensor_exposure_midpoint_ns {
                        Some(t) => {
                            s.sensor_ns.push(t);
                            report.frame_times.push((frame.host_exposure_midpoint_ns, t));
                            match live_clock.host_to_device(frame.host_exposure_midpoint_ns) {
                                Some(d) => report
                                    .reproduced
                                    .push(t as f64 - d.saturating_add_signed(offset_ns) as f64),
                                None => report.unreproducible += 1,
                            }
                        }
                        None => s.without_sensor_time += 1,
                    }
                    let stats = frame.statistics(4);
                    s.brightness.push(stats.trimmed_mean(ae.ignore_brightest));
                    s.histogram.merge(&stats);
                    s.exposure_us.push(frame.exposure_us);
                    s.gain.push(frame.gain);
                }
            }
            SensorEvent::Exposure(e) => report
                .exposure_changes
                .push((host, format!("{} after brightness {:.1} ({:?})", e.settings, e.brightness, e.state))),
            SensorEvent::Loss(l) => *report.losses.entry(l.kind).or_default() += l.count,
            SensorEvent::Note(n) => {
                if n.text == RECORDING_STARTS {
                    report.start_marker = Some(host);
                }
                report.notes.push((host, n.text.clone()));
            }
        }
    }
    let read = reader.stats();
    let elapsed = started.elapsed().as_secs_f64();
    println!("--- stream ---");
    println!(
        "Read:             {} records, {} events, {:.1} MB in {:.1} s ({:.0} MB/s, {:.0}x real time)",
        read.records,
        read.events,
        read.bytes as f64 / 1e6,
        elapsed,
        read.bytes as f64 / 1e6 / elapsed.max(1e-9),
        (report.last_host.saturating_sub(report.first_host.unwrap_or(0))) as f64 / 1e9 / elapsed.max(1e-9)
    );
    println!(
        "Integrity:        {} damaged records, {} images not matching their recorded CRC, {}",
        read.bad_records,
        read.image_mismatches,
        if read.truncated {
            "stream CUT SHORT (no end record)".to_string()
        } else {
            "end record present".to_string()
        }
    );
    let summary_digest = recording
        .summary
        .as_ref()
        .and_then(|s| s["writer"]["digest"].as_str().map(str::to_string));
    match read.end {
        Some((events, digest)) => println!(
            "Digest:           written {digest:016x} over {events} events; read back {:016x} over {} events; summary.json {}: {}",
            read.digest,
            read.events,
            summary_digest.as_deref().unwrap_or("missing"),
            if read.intact() == Some(true) && summary_digest.as_deref() == Some(&format!("{digest:016x}")) {
                "IDENTICAL"
            } else {
                "DIFFERENT"
            }
        ),
        None => println!("Digest:           no end record, cannot compare"),
    }
    print_timing(&report);
    print_frames(&recording, &report);
    print_clock(&report);
    print_losses(&recording, &report);
    if options.export > 0 {
        export(&recording, &report, options.export)?;
    }
    Ok(())
}

fn print_header(recording: &Recording) {
    let h = &recording.header;
    let s = &h.source;
    println!("Recording:        {}", recording.dir.display());
    println!(
        "Made:             {} by {}; format version {}; images {}",
        h.created,
        h.software,
        h.format_version,
        h.image_encoding.name()
    );
    println!(
        "Device:           {} ({} {}, serial {})",
        s.model, s.identity.manufacturer, s.identity.device, s.identity.serial
    );
    println!(
        "Capture:          {} frames per second, controller frames {}, combined frame {}x{}; cameras {}",
        s.frame_rate,
        if s.controller_frames { "included" } else { "not included" },
        s.combined_width,
        s.combined_height,
        s.cameras
            .iter()
            .map(|c| format!("{} ({}x{} at x {})", c.location, c.width, c.height, c.x))
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!("Exposure control: {}", s.exposure);
}

fn print_summary_file(recording: &Recording) {
    match &recording.summary {
        None => println!("summary.json:     missing (the recording was cut short)"),
        Some(v) => {
            let w = &v["writer"];
            println!(
                "summary.json:     complete {}; {} events, {} frame sets written; {} frame sets and {} events dropped by the writer; {:.1} MB; compression ratio {:.2}; digest {}",
                v["complete"],
                w["events_written"],
                w["frames_written"],
                w["frames_dropped"],
                w["events_dropped"],
                w["bytes_written"].as_f64().unwrap_or(0.0) / 1e6,
                w["compression_ratio"].as_f64().unwrap_or(0.0),
                w["digest"].as_str().unwrap_or("-")
            );
            let extra = &v["extra"];
            if !extra.is_null() {
                println!(
                    "                  final exposure {}; live counters {}",
                    extra["final_exposure"],
                    extra.get("live").unwrap_or(&Value::Null)
                );
                if let Some(e) = extra["error"].as_str() {
                    println!("                  ended with an error: {e}");
                }
            }
        }
    }
}

fn print_timing(report: &Report) {
    println!("--- timing ---");
    let first = report.first_host.unwrap_or(0);
    println!(
        "Duration:         {:.3} s of host time{}",
        (report.last_host - first) as f64 / 1e9,
        match report.start_marker {
            Some(t) => format!(
                " ({:.3} s settling and countdown, then {:.3} s recording proper)",
                (t - first) as f64 / 1e9,
                (report.last_host - t) as f64 / 1e9
            ),
            None => String::new(),
        }
    );
    let times = &report.imu_times;
    if times.len() < 2 {
        println!("Motion sensor:    no samples");
        return;
    }
    let span = (times[times.len() - 1] - times[0]) as f64 / 1e9;
    let steps = intervals_ms(times);
    // Samples are 1 ms apart (1000 per second): a step over 1.5 ms is a gap.
    let gaps: Vec<f64> = steps.iter().copied().filter(|&d| d > 1.5).collect();
    let non_increasing = steps.iter().filter(|&&d| d <= 0.0).count();
    let (mean, sd, min, max) = summary(&steps).unwrap_or_default();
    println!(
        "Motion sensor:    {} reports, {} samples over {span:.3} s of sensor time = {:.1} samples/s",
        report.imu_reports,
        times.len(),
        (times.len() - 1) as f64 / span.max(1e-9)
    );
    println!(
        "                  sample spacing mean {mean:.4} ms, sd {sd:.4}, min {min:.3}, max {max:.3}; {} gaps over 1.5 ms (longest {:.3} ms, {:.1} ms missing in all); {non_increasing} non-increasing",
        gaps.len(),
        gaps.iter().copied().fold(0.0, f64::max),
        gaps.iter().fold(0.0, |sum, g| sum + g - 1.0)
    );
}

fn print_frames(recording: &Recording, report: &Report) {
    println!("--- camera frames ---");
    println!("Frame sets:       {}", report.frame_sets);
    let source = &recording.header.source;
    for ((camera, kind), s) in &report.series {
        let name = recording
            .calibration
            .cameras
            .get(*camera)
            .map_or("?", |c| c.location.as_str());
        let n = s.sequences.len();
        // Expected counter step: every frame at 30 frames per second; at 90,
        // room frames every third, controller frames two of three.
        let step = match (source.frame_rate, kind) {
            (90, CameraFrameKind::RoomTracking) => 3,
            _ => 1,
        };
        let mut lost = 0u64;
        let mut irregular = 0u64;
        let mut where_irregular = Vec::new();
        for w in s.sequences.windows(2) {
            let d = w[1].saturating_sub(w[0]);
            match (source.frame_rate, kind) {
                (90, CameraFrameKind::ControllerTracking) => {
                    // Steps of 1 and 2 alternate; anything else lost frames.
                    if d > 2 {
                        lost += d - 2;
                    }
                }
                _ => {
                    if d != step {
                        irregular += 1;
                        lost += d.saturating_sub(step) / step;
                        if where_irregular.len() < 5 {
                            where_irregular.push(format!("{} -> {}", w[0], w[1]));
                        }
                    }
                }
            }
        }
        let span = match (s.sensor_ns.first(), s.sensor_ns.last()) {
            (Some(a), Some(b)) if s.sensor_ns.len() > 1 => (b - a) as f64 / 1e9,
            _ => 0.0,
        };
        println!(
            "{name} {:10}: {n} frames, {:.2} per second, counter {} to {}, {lost} missing by the counter ({irregular} irregular steps), {} without a sensor-clock time",
            kind_name(*kind),
            if span > 0.0 { (s.sensor_ns.len() - 1) as f64 / span } else { 0.0 },
            s.sequences.first().unwrap_or(&0),
            s.sequences.last().unwrap_or(&0),
            s.without_sensor_time
        );
        if !where_irregular.is_empty() {
            println!("    irregular counter steps: {}", where_irregular.join(", "));
        }
        if let Some((mean, sd, min, max)) = summary(&intervals_ms(&s.sensor_ns)) {
            println!(
                "    exposure midpoints (sensor clock): interval mean {mean:.4} ms, sd {sd:.4}, min {min:.3}, max {max:.3}"
            );
        }
        if let Some((mean, sd, min, max)) = summary(&intervals_ms(&s.arrival_ns)) {
            println!("    arrival (host clock): interval mean {mean:.4} ms, sd {sd:.4}, min {min:.3}, max {max:.3}");
        }
        let h = &s.histogram;
        let mut sorted = s.brightness.clone();
        sorted.sort_by(f64::total_cmp);
        println!(
            "    pixels (every 4th of every 4th row): mean {:.1}, sd {:.1}, 5% {} / median {} / 95% {} / 99% {}, at 250 or more {:.3}%, at 255 {:.3}%",
            h.mean(),
            h.std_dev(),
            h.percentile(0.05),
            h.percentile(0.5),
            h.percentile(0.95),
            h.percentile(0.99),
            100.0 * h.fraction_at_or_above(250),
            100.0 * h.fraction_at_or_above(255)
        );
        println!(
            "    brightness per frame (mean without the brightest 2%): {:.1} to {:.1}, median {:.1}; first {:.1}, last {:.1}",
            percentile(&sorted, 0.0),
            percentile(&sorted, 1.0),
            percentile(&sorted, 0.5),
            s.brightness.first().unwrap_or(&f64::NAN),
            s.brightness.last().unwrap_or(&f64::NAN)
        );
        let exposure = |f: fn(f32, f32) -> f32| s.exposure_us.iter().copied().fold(s.exposure_us[0], f);
        println!(
            "    exposure {:.0} to {:.0} us (last {:.0}), gain {} to {} (last {})",
            exposure(f32::min),
            exposure(f32::max),
            s.exposure_us.last().unwrap_or(&0.0),
            s.gain.iter().min().unwrap_or(&0),
            s.gain.iter().max().unwrap_or(&0),
            s.gain.last().unwrap_or(&0)
        );
    }
    let first = report.first_host.unwrap_or(0);
    println!("Exposure changes: {}", report.exposure_changes.len());
    for (t, text) in report.exposure_changes.iter().take(40) {
        println!("    [{:7.3} s] {text}", (t - first) as f64 / 1e9);
    }
    if report.exposure_changes.len() > 40 {
        let (t, text) = report.exposure_changes.last().expect("not empty");
        println!("    ... last [{:7.3} s] {text}", (t - first) as f64 / 1e9);
    }
}

fn print_clock(report: &Report) {
    println!("--- clocks ---");
    if report.observations.len() < 2 {
        println!("Too few motion sensor reports to relate the clocks.");
        return;
    }
    // A fit over the whole recording: 1 s buckets, up to a million kept (every bucket
    // of any recording); the estimator's 10 ms outlier rule still applies.
    let mut whole = ClockEstimator::new(1_000_000_000, 1_000_000);
    let mut observations = report.observations.clone();
    observations.sort();
    for &(device, host) in &observations {
        whole.add(device, host);
    }
    let mut residuals: Vec<f64> = observations
        .iter()
        .filter_map(|&(d, h)| whole.offset_ns(d).map(|o| (h as f64 - d as f64 - o) / 1e6))
        .collect();
    residuals.sort_by(f64::total_cmp);
    println!(
        "Whole-recording fit: host clock {:+.2} ppm against the sensor clock; host - sensor {:.6} s at the start",
        whole.drift_ppm().unwrap_or(0.0),
        whole.offset_ns(observations[0].0).unwrap_or(0.0) / 1e9
    );
    println!(
        "    report delay beyond the fitted minimum (ms): min {:.3}, median {:.3}, 95% {:.3}, 99% {:.3}, max {:.3} ({} observations)",
        percentile(&residuals, 0.0),
        percentile(&residuals, 0.5),
        percentile(&residuals, 0.95),
        percentile(&residuals, 0.99),
        percentile(&residuals, 1.0),
        residuals.len()
    );
    let differences: Vec<f64> = report
        .frame_times
        .iter()
        .filter_map(|&(host_mid, sensor)| whole.host_to_device(host_mid).map(|d| (sensor as f64 - d as f64) / 1e3))
        .collect();
    if let Some((mean, sd, min, max)) = summary(&differences) {
        println!(
            "    recorded frame times minus the whole-recording fit (us): mean {mean:.1}, sd {sd:.1}, min {min:.1}, max {max:.1} (the live estimate used only the past)"
        );
    }
    let exact = report.reproduced.iter().filter(|d| d.abs() < 0.5).count();
    let worst = report.reproduced.iter().map(|d| d.abs()).fold(0.0, f64::max);
    println!(
        "Live estimate reproduced from the recorded observations: {exact} of {} frames exactly (largest difference {worst:.0} ns){}",
        report.reproduced.len(),
        if report.unreproducible > 0 {
            format!(", {} before the first observation", report.unreproducible)
        } else {
            String::new()
        }
    );
}

fn print_losses(recording: &Recording, report: &Report) {
    println!("--- losses ---");
    if report.losses.is_empty() {
        println!("None recorded in the stream.");
    }
    for (kind, count) in &report.losses {
        println!("{count:8}  {}", kind.describe());
    }
    if let Some(s) = &recording.summary {
        let u = &s["unreported_drops_at_end"];
        let n = u["frames"].as_u64().unwrap_or(0) + u["events"].as_u64().unwrap_or(0);
        if n > 0 {
            println!("{n:8}  dropped by the writer just before the end (in summary.json only)");
        }
        if let Some(skipped) = s["extra"]["live"]["controller_frames_skipped"].as_u64()
            && skipped > 0
        {
            println!("{skipped:8}  controller-tracking frame sets left out on purpose (not recorded)");
        }
    }
    let other: Vec<&(u64, String)> = report
        .notes
        .iter()
        .filter(|(_, t)| t != RECORDING_STARTS)
        .collect();
    if !other.is_empty() {
        println!("Notes ({}):", other.len());
        let first = report.first_host.unwrap_or(0);
        for (t, text) in other.iter().take(10) {
            println!("    [{:7.3} s] {text}", (t - first) as f64 / 1e9);
        }
    }
}

fn export(recording: &Recording, report: &Report, per_series: usize) -> HmdResult<()> {
    let out = recording.dir.join("frames");
    fs::create_dir_all(&out)?;
    // Frame number (within its series) to keep: evenly spaced.
    let wanted: BTreeMap<(usize, CameraFrameKind), Vec<usize>> = report
        .series
        .iter()
        .map(|(key, s)| {
            let n = s.sequences.len();
            let k = per_series.min(n);
            (*key, (0..k).map(|j| ((j as f64 + 0.5) * n as f64 / k as f64) as usize).collect())
        })
        .collect();
    let mut seen: BTreeMap<(usize, CameraFrameKind), usize> = BTreeMap::new();
    let mut saved = 0;
    for event in recording.events()? {
        let SensorEvent::Frames(set) = event? else { continue };
        for frame in &set.frames {
            let key = (frame.camera, frame.kind);
            let index = seen.entry(key).or_default();
            if wanted.get(&key).is_some_and(|w| w.contains(index)) {
                let path = save(recording, &out, frame)?;
                let stats = frame.statistics(1);
                println!(
                    "Saved {} (brightness mean {:.1}, median {}, 99% {}; exposure {:.0} us, gain {})",
                    path.display(),
                    stats.mean(),
                    stats.percentile(0.5),
                    stats.percentile(0.99),
                    frame.exposure_us,
                    frame.gain
                );
                saved += 1;
            }
            *index += 1;
        }
    }
    println!("{saved} frames exported to {}", out.display());
    Ok(())
}

fn save(recording: &Recording, dir: &Path, frame: &CameraFrame) -> HmdResult<PathBuf> {
    let location = recording
        .calibration
        .cameras
        .get(frame.camera)
        .map_or("camera", |c| c.location.as_str());
    let path = dir.join(format!(
        "{location}-{}-seq{:06}.png",
        kind_name(frame.kind),
        frame.sequence
    ));
    fs::write(&path, png::encode_grey(frame.width, frame.height, frame.rows()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed() {
        let o = ReplayOptions::parse(&["captures/x", "--export-frames", "4"]).unwrap();
        assert_eq!(o.dir, PathBuf::from("captures/x"));
        assert_eq!((o.summary_only, o.export), (false, 4));
        assert!(ReplayOptions::parse(&["x", "--summary"]).unwrap().summary_only);
        assert!(ReplayOptions::parse(&[]).is_err());
        assert!(ReplayOptions::parse(&["x", "y"]).is_err());
        assert!(ReplayOptions::parse(&["x", "--export-frames"]).is_err());
        assert!(ReplayOptions::parse(&["x", "--bogus"]).is_err());
    }

    #[test]
    fn helpers() {
        assert_eq!(percentile(&[1.0, 2.0, 3.0], 0.5), 2.0);
        assert_eq!(intervals_ms(&[0, 2_000_000]), vec![2.0]);
        assert_eq!(summary(&[1.0, 3.0]), Some((2.0, 1.0, 1.0, 3.0)));
    }
}
