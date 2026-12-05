//! The `controller-track` subcommand: optical tracking of the motion
//! controllers over a camera recording and a file of the controllers' raw
//! reports (`hmd-tool controllers --raw`), offline.
//!
//! 1. One pass over the recording runs the head tracker (`codebrix-hmd-vio`) for
//!    the head pose at every moment, finds the bright blobs in every
//!    chosen frame and collects the motion sensor's clock observations.
//! 2. The controllers' reports are decoded and calibrated; their device
//!    times are put on the host clock (lower envelope of host minus device
//!    time) and from there on the headset motion sensor's clock.
//! 3. The constellation tracker (`codebrix-hmd-constellation`) runs over frames and
//!    controller motion samples in time order. From its optical
//!    orientations and the gyroscopes the controller-to-camera time offset
//!    is estimated, and the tracker runs again with it.
//! 4. A per-frame summary goes to `DIR/controller-track/frames.csv`, debug
//!    images (blobs, identified LEDs, the reprojected model, the
//!    controller axes) to `DIR/controller-track/`.
//!
//! This is the first, self-contained offline evaluator, built for recordings
//! whose LEDs were found in the room frames. It calls the constellation
//! tracker directly, with its own clock mapping and time-offset estimate,
//! and none of the live path's machinery (no LED sync, no fast path and
//! background search, no render-side smoothing). `led-eval` (ledeval.rs)
//! runs the live path itself (`codebrix_hmd_tracking::controller_position`) over a
//! recording and is the one whose figures describe what the live applications
//! (hmd-demo, the runtime) do.
//!
//! It needs no device. Its remaining use is as an independent cross-check of the live
//! path (its own clock mapping and time-offset estimate against the library's), and its
//! debug images, which show for one frame at a time what the cameras saw and what the
//! constellation search made of it: the first place to look when a new controller model's
//! LED positions or the camera extrinsics are in doubt (the reprojected model should sit
//! on the blobs). A recording made with `record` (no LED sync) shows the LEDs only in the
//! room frames (`--frames room`, the default).

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use codebrix_hmd_constellation::blobs::{Blob, BlobConfig, GreyImage, detect_blobs};
use codebrix_hmd_constellation::geometry::Isometry;
use codebrix_hmd_constellation::head::{HeadSample, HeadTrack, HeadTrackConfig};
use codebrix_hmd_constellation::model::LedModel;
use codebrix_hmd_constellation::rig::CameraRig;
use codebrix_hmd_constellation::search::{LedMatch, SolveMethod};
use codebrix_hmd_constellation::time_offset::{GyroSample, OrientationSample, estimate_time_offset};
use codebrix_hmd_constellation::tracker::{ConstellationTracker, HeadPose, PositionState, TrackerConfig};
use codebrix_hmd_core::glam::{DQuat, DVec3};
use codebrix_hmd_core::{CameraFrameKind, ClockEstimator, ControllerIdentity, Hand, HmdError, HmdResult, ImuSample};
use codebrix_hmd_record::{Poll, Replay, ReplayPace, SensorEvent, SensorSource};
use codebrix_hmd_vio::{TrackingStatus, Vio, VioConfig};
use codebrix_hmd_wmr::controller::config::WmrControllerConfig;
use codebrix_hmd_wmr::controller::protocol::{OgInputReport, STATUS_REPORT, TimestampGuard};

use crate::png;

/// Which frames to look for LEDs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameChoice {
    /// The normally exposed room-tracking frames.
    Room,
    /// The short controller-tracking frames. They are black unless the
    /// recording gave them an exposure (`record --controller-frames
    /// --controller-exposure`), and the LEDs show in them only if the
    /// recording also sent LED timesyncs (as `led-session` and `led-check` do).
    Controller,
}

/// Options of the `controller-track` subcommand.
#[derive(Debug, Clone, PartialEq)]
pub struct CtrlTrackOptions {
    dir: PathBuf,
    controllers: PathBuf,
    left: PathBuf,
    right: PathBuf,
    frames: FrameChoice,
    debug_images: usize,
    debug_seqs: Vec<u64>,
    time_offset_ms: Option<f64>,
    seconds: Option<f64>,
}

impl CtrlTrackOptions {
    /// Parses `DIR --controllers FILE --left CAL --right CAL [--frames
    /// room|controller] [--debug-images K] [--debug-seq A,B,...]
    /// [--time-offset MS] [--seconds S]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let (dir, rest) = args.split_first().ok_or("controller-track needs a recording directory")?;
        let mut controllers = None;
        let (mut left, mut right) = (None, None);
        let mut options = CtrlTrackOptions {
            dir: PathBuf::from(dir),
            controllers: PathBuf::new(),
            left: PathBuf::new(),
            right: PathBuf::new(),
            frames: FrameChoice::Room,
            debug_images: 24,
            debug_seqs: Vec::new(),
            time_offset_ms: None,
            seconds: None,
        };
        let mut it = rest.iter();
        while let Some(&flag) = it.next() {
            let value = *it.next().ok_or_else(|| format!("{flag} needs a value"))?;
            let bad = || format!("bad value for {flag}: {value}");
            match flag {
                "--controllers" => controllers = Some(PathBuf::from(value)),
                "--left" => left = Some(PathBuf::from(value)),
                "--right" => right = Some(PathBuf::from(value)),
                "--frames" => {
                    options.frames = match value {
                        "room" => FrameChoice::Room,
                        "controller" => FrameChoice::Controller,
                        _ => return Err(format!("{flag} must be room or controller")),
                    }
                }
                "--debug-images" => {
                    options.debug_images = value.parse().map_err(|_| bad())?;
                    if options.debug_images > 2000 {
                        return Err(format!("{flag} must be at most 2000"));
                    }
                }
                "--debug-seq" => {
                    options.debug_seqs = value.split(',').map(|s| s.trim().parse::<u64>()).collect::<Result<_, _>>().map_err(|_| bad())?;
                }
                "--time-offset" => {
                    let ms: f64 = value.parse().map_err(|_| bad())?;
                    if !(-200.0..=200.0).contains(&ms) {
                        return Err(format!("{flag} must be between -200 and 200 (milliseconds)"));
                    }
                    options.time_offset_ms = Some(ms);
                }
                "--seconds" => {
                    let s: f64 = value.parse().map_err(|_| bad())?;
                    if s.is_nan() || s <= 0.0 {
                        return Err(format!("{flag} must be positive"));
                    }
                    options.seconds = Some(s);
                }
                _ => return Err(format!("unknown option {flag}")),
            }
        }
        options.controllers = controllers.ok_or("--controllers FILE is needed (a raw report file of hmd-tool controllers --raw)")?;
        options.left = left.ok_or("--left CALIBRATION.json is needed")?;
        options.right = right.ok_or("--right CALIBRATION.json is needed")?;
        Ok(options)
    }
}

/// One frame set's blobs.
struct FrameBlobsRecord {
    sequence: u64,
    /// Recorded exposure midpoint on the headset motion sensor clock.
    time_ns: i64,
    /// Per rig camera.
    blobs: Vec<Vec<Blob>>,
}


/// A controller motion sample with its mapped time.
#[derive(Clone, Copy)]
struct ControllerSample {
    hand: usize,
    /// On the headset motion sensor clock, before the offset correction.
    time_ns: i64,
    sample: ImuSample,
}

/// What one tracking pass produced for one frame set and controller.
#[derive(Clone)]
struct ControllerRow {
    state: PositionState,
    method: Option<SolveMethod>,
    matches: Vec<LedMatch>,
    rms_px: f64,
    unmatched: usize,
    accepted: bool,
    restarted: bool,
    nis: Option<f64>,
    /// Tilt between the solution and the controller's orientation filter.
    tilt_error: Option<f64>,
    /// Head-from-controller pose of the solution.
    solution_pose: Option<Isometry>,
    /// The estimate after the frame (world).
    position: DVec3,
    orientation: DQuat,
    position_tracked: bool,
    /// The estimate relative to the head.
    head_relative: Isometry,
}

struct FrameRow {
    sequence: u64,
    time_ns: i64,
    head: Option<HeadPose>,
    blobs: Vec<usize>,
    controllers: Vec<ControllerRow>,
}

struct PassResult {
    rows: Vec<FrameRow>,
    optical: [Vec<OrientationSample>; 2],
    seconds: f64,
}

/// Runs the subcommand.
pub fn run(options: &CtrlTrackOptions) -> HmdResult<()> {
    let started = Instant::now();
    let models = [load_model(Hand::Left, &options.left)?, load_model(Hand::Right, &options.right)?];
    let configs = [load_config(&options.left)?, load_config(&options.right)?];
    let mut replay = Replay::open(&options.dir, ReplayPace::AsFastAsPossible, crate::profile::for_recordings()?.as_ref())?;
    crate::profile::announce_recording(replay.recording());
    let calibration = replay.calibration().clone();
    let rig = CameraRig::from_calibration(&calibration)?;
    println!(
        "Recording:        {} ({} frames per second{}); looking for LEDs in the {} frames",
        options.dir.display(),
        replay.info().frame_rate,
        if replay.info().controller_frames { ", controller frames included" } else { "" },
        match options.frames {
            FrameChoice::Room => "room-tracking",
            FrameChoice::Controller => "controller-tracking",
        }
    );
    if options.frames == FrameChoice::Controller && !replay.info().controller_frames {
        return Err(HmdError::InvalidState("the recording has no controller frames".into()));
    }

    // Pass over the recording: head tracker, blobs, clock observations.
    let blob_config = match options.frames {
        FrameChoice::Room => BlobConfig::room(),
        FrameChoice::Controller => BlobConfig::short_exposure(),
    };
    let wanted_kind = match options.frames {
        FrameChoice::Room => CameraFrameKind::RoomTracking,
        FrameChoice::Controller => CameraFrameKind::ControllerTracking,
    };
    let mut vio = Vio::new(&calibration, VioConfig::default().for_headset(replay.profile(), &calibration)?)?;
    // The head poses, made continuous across the head tracker's
    // re-initialisations (as the live path does), the whole recording kept.
    let mut head = HeadTrack::new(HeadTrackConfig { keep_ns: i64::MAX / 4, ..HeadTrackConfig::default() });
    let (mut head_outputs, mut head_with_position) = (0usize, 0usize);
    let mut frames = Vec::new();
    let mut headset_clock = ClockEstimator::new(1_000_000_000, 100_000);
    let mut host_range = (u64::MAX, 0u64);
    let mut first_sensor_ns: Option<u64> = None;
    let mut blob_seconds = 0.0;
    loop {
        let event = match replay.poll(Duration::from_secs(1))? {
            Poll::Event(e) => e,
            Poll::Idle => continue,
            Poll::End => break,
        };
        if let SensorEvent::Imu(packet) = &event {
            headset_clock.add(packet.device_ns(), packet.host_arrival_ns);
            host_range = (host_range.0.min(packet.host_arrival_ns), host_range.1.max(packet.host_arrival_ns));
            first_sensor_ns.get_or_insert(packet.device_ns());
        }
        if let (Some(limit), Some(first), Some(ns)) = (options.seconds, first_sensor_ns, event.sensor_ns())
            && (ns.saturating_sub(first)) as f64 * 1e-9 > limit
        {
            break;
        }
        for out in vio.handle_event(&event) {
            head.add(&HeadSample {
                time_ns: out.timestamp_ns as i64,
                orientation: out.orientation,
                position: out.position.filter(|_| matches!(out.status, TrackingStatus::Tracking | TrackingStatus::Degraded)),
                velocity: out.velocity,
                velocity_sigma: out.velocity_sigma.max_element(),
                position_sigma: out.position_sigma.max_element(),
                time_offset_ns: (out.time_offset * 1e9) as i64,
                resets: out.resets,
                coasting: out.status == TrackingStatus::Degraded,
            });
            head_outputs += 1;
            head_with_position += usize::from(out.position.is_some());
        }
        if let SensorEvent::Frames(set) = &event
            && set.kind() == Some(wanted_kind)
            && let Some(time_ns) = set.sensor_time_ns()
        {
            let t = Instant::now();
            let mut blobs = vec![Vec::new(); rig.cameras.len()];
            for frame in &set.frames {
                if let Some(position) = rig.position_of(frame.camera) {
                    let found = detect_blobs(&GreyImage::of_frame(frame), &blob_config);
                    let camera = &rig.cameras[position];
                    blobs[position] = found.into_iter().filter(|b| camera.unproject(b.centre).is_some()).collect();
                }
            }
            blob_seconds += t.elapsed().as_secs_f64();
            frames.push(FrameBlobsRecord { sequence: set.sequence, time_ns: time_ns as i64, blobs });
        }
    }
    println!(
        "Head tracker:     {} motion samples, position given for {:.1} %; {} frame sets with blobs (mean {:.1} blobs per camera image; detection {:.1} ms per frame set)",
        head_outputs,
        100.0 * head_with_position as f64 / head_outputs.max(1) as f64,
        frames.len(),
        frames.iter().map(|f| f.blobs.iter().map(Vec::len).sum::<usize>()).sum::<usize>() as f64 / (frames.len().max(1) * rig.cameras.len()) as f64,
        1e3 * blob_seconds / frames.len().max(1) as f64
    );

    // Controller reports.
    let samples = read_controller_samples(&options.controllers, &configs, &headset_clock, host_range)?;
    if samples.iter().all(|s| s.is_empty()) {
        return Err(HmdError::InvalidState(
            "no controller motion samples overlap the recording (wrong report file?)".into(),
        ));
    }

    // Tracking passes.
    let offset_ns = match options.time_offset_ms {
        Some(ms) => (ms * 1e6).round() as i64,
        None => {
            let first = track_pass(&rig, &models, &frames, &head, &samples, 0);
            print_pass("Pass 1 (offset 0)", &first, &models);
            let estimate = estimate_offsets(&first, &samples);
            match estimate {
                Some(offset) => offset,
                None => {
                    println!("Time offset:      not enough rotation seen optically to estimate it; 0 used");
                    0
                }
            }
        }
    };
    let pass = track_pass(&rig, &models, &frames, &head, &samples, offset_ns);
    print_pass(&format!("Pass with offset {:+.1} ms", offset_ns as f64 / 1e6), &pass, &models);
    print_plausibility(&pass, &models);

    // Outputs.
    let out_dir = options.dir.join("controller-track");
    fs::create_dir_all(&out_dir)?;
    let csv = out_dir.join("frames.csv");
    write_csv(&csv, &pass, &models)?;
    println!("Per-frame CSV:    {}", csv.display());
    let wanted = choose_debug_frames(&pass, options);
    if !wanted.is_empty() {
        let written = write_debug_images(options, &rig, &models, &frames, &pass, &wanted, wanted_kind, &out_dir)?;
        println!("Debug images:     {written} in {} (frame-SEQ.png: both cameras side by side)", out_dir.display());
    }
    println!("Done in {:.1} s.", started.elapsed().as_secs_f64());
    Ok(())
}

fn load_config(path: &Path) -> HmdResult<WmrControllerConfig> {
    let json = fs::read(path)?;
    WmrControllerConfig::parse(&json).map_err(HmdError::Calibration)
}

fn load_model(hand: Hand, path: &Path) -> HmdResult<LedModel> {
    let config = load_config(path)?;
    let calibration = config.to_core(ControllerIdentity { hand: Some(hand), ..Default::default() });
    if calibration.leds.is_empty() {
        return Err(HmdError::Calibration(format!("{}: no LEDs in the calibration", path.display())));
    }
    Ok(LedModel::from_calibration(hand, &calibration))
}

/// Reads a raw report file and returns, per hand (left, right), the
/// calibrated motion samples whose host time lies in `host_range` (with 1 s
/// to spare), their times mapped onto the headset motion sensor clock.
fn read_controller_samples(
    path: &Path,
    configs: &[WmrControllerConfig; 2],
    headset_clock: &ClockEstimator,
    host_range: (u64, u64),
) -> HmdResult<[Vec<ControllerSample>; 2]> {
    let file = fs::File::open(path)?;
    let mut raw: [Vec<(u64, OgInputReport)>; 2] = [Vec::new(), Vec::new()];
    let mut skipped = 0usize;
    for line in BufReader::new(file).lines() {
        let line = line?;
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let mut fields = line.split_whitespace();
        let (Some(host), Some(label), Some(direction), Some(_length)) = (fields.next(), fields.next(), fields.next(), fields.next()) else {
            skipped += 1;
            continue;
        };
        if direction != "in" {
            continue;
        }
        let hand = match label {
            "Left" => 0,
            "Right" => 1,
            _ => {
                skipped += 1;
                continue;
            }
        };
        let Ok(host_ns) = host.parse::<u64>() else {
            skipped += 1;
            continue;
        };
        let bytes: Result<Vec<u8>, _> = fields.map(|b| u8::from_str_radix(b, 16)).collect();
        let Ok(bytes) = bytes else {
            skipped += 1;
            continue;
        };
        if bytes.first() != Some(&STATUS_REPORT) {
            continue;
        }
        if let Ok(report) = OgInputReport::decode(&bytes) {
            raw[hand].push((host_ns, report));
        }
    }
    let mut out: [Vec<ControllerSample>; 2] = [Vec::new(), Vec::new()];
    for hand in 0..2 {
        // The guard drops implausible device timestamps (a controller's first
        // status report after the start commands can carry its old clock); the
        // estimator keeps one-second buckets for the whole file (100 000 buckets
        // is more than any recording), so the fit covers the whole session.
        let mut guard = TimestampGuard::default();
        let mut clock = ClockEstimator::new(1_000_000_000, 100_000);
        let mut device: Vec<Option<(u64, u64)>> = Vec::with_capacity(raw[hand].len());
        for (host_ns, report) in &raw[hand] {
            let entry = guard.accept(report.timestamp_ticks).map(|device_ns| (device_ns, *host_ns));
            if let Some((device_ns, host_ns)) = entry {
                clock.add(device_ns, host_ns);
            }
            device.push(entry);
        }
        let config = &configs[hand];
        let (lo, hi) = (host_range.0.saturating_sub(1_000_000_000), host_range.1 + 1_000_000_000);
        let mut delays = Vec::new();
        for (entry, (_, report)) in device.iter().zip(&raw[hand]) {
            let Some((device_ns, host_ns)) = entry else { continue };
            if *host_ns < lo || *host_ns > hi {
                continue;
            }
            let Some(host_time) = clock.device_to_host(*device_ns) else { continue };
            delays.push((*host_ns as f64 - host_time as f64) * 1e-6);
            let Some(sensor) = headset_clock.host_to_device(host_time) else { continue };
            out[hand].push(ControllerSample {
                hand,
                time_ns: sensor as i64,
                sample: ImuSample {
                    timestamp_ns: sensor,
                    accel: config.calibrate_accel(report.accel_raw()),
                    gyro: config.calibrate_gyro(report.gyro_raw()),
                },
            });
        }
        out[hand].sort_by_key(|s| s.time_ns);
        delays.sort_by(f64::total_cmp);
        let pct = |p: f64| delays.get(((delays.len() as f64 - 1.0) * p).round() as usize).copied().unwrap_or(f64::NAN);
        println!(
            "{:5} controller: {} reports in the file ({} implausible timestamps), {} motion samples during the recording; device clock {:+.1} ppm against the host; arrival delay beyond the shortest: median {:.1} ms, 90 % {:.1} ms, max {:.1} ms",
            if hand == 0 { "Left" } else { "Right" },
            raw[hand].len(),
            guard.rejected(),
            out[hand].len(),
            clock.drift_ppm().unwrap_or(f64::NAN),
            pct(0.5),
            pct(0.9),
            pct(1.0)
        );
    }
    if skipped > 0 {
        println!("Report file:      {skipped} unreadable lines skipped");
    }
    Ok(out)
}

fn track_pass(
    rig: &CameraRig,
    models: &[LedModel; 2],
    frames: &[FrameBlobsRecord],
    head: &HeadTrack,
    samples: &[Vec<ControllerSample>; 2],
    offset_ns: i64,
) -> PassResult {
    let started = Instant::now();
    let mut tracker = ConstellationTracker::new(rig.clone(), models.to_vec(), TrackerConfig::default());
    let mut merged: Vec<ControllerSample> = samples.iter().flatten().copied().collect();
    merged.sort_by_key(|s| s.time_ns);
    let mut next = 0usize;
    let mut rows = Vec::with_capacity(frames.len());
    let mut optical: [Vec<OrientationSample>; 2] = [Vec::new(), Vec::new()];
    for frame in frames {
        while next < merged.len() && merged[next].time_ns + offset_ns <= frame.time_ns {
            let s = &merged[next];
            let mut sample = s.sample;
            sample.timestamp_ns = (s.time_ns + offset_ns).max(0) as u64;
            tracker.add_imu(s.hand, &sample);
            next += 1;
        }
        let head_pose = head.at(frame.time_ns);
        let blob_counts = frame.blobs.iter().map(Vec::len).collect();
        let Some(head_pose) = head_pose else {
            rows.push(FrameRow { sequence: frame.sequence, time_ns: frame.time_ns, head: None, blobs: blob_counts, controllers: Vec::new() });
            continue;
        };
        let reports = tracker.add_frame(frame.time_ns, frame.blobs.clone(), &head_pose);
        let mut controllers = Vec::new();
        for (hand, report) in reports.iter().enumerate() {
            let estimate = tracker.estimate(hand, frame.time_ns, &head_pose);
            let (position, orientation, tracked) = estimate.map_or((DVec3::ZERO, DQuat::IDENTITY, false), |e| (e.position, e.orientation, e.position_tracked));
            if report.accepted
                && let Some(s) = &report.solution
            {
                optical[hand].push(OrientationSample {
                    time_ns: frame.time_ns,
                    orientation: (head_pose.world_from_head.rotation * s.pose.rotation).normalize(),
                });
            }
            controllers.push(ControllerRow {
                state: report.state,
                method: report.solution.as_ref().map(|s| s.method),
                matches: report.solution.as_ref().map(|s| s.matches.clone()).unwrap_or_default(),
                rms_px: report.solution.as_ref().map_or(f64::NAN, |s| s.rms_px),
                unmatched: report.solution.as_ref().map_or(0, |s| s.unmatched_facing),
                accepted: report.accepted,
                restarted: report.restarted,
                nis: report.nis,
                tilt_error: report
                    .solution
                    .as_ref()
                    .and_then(|s| tracker.tilt_disagreement(hand, head_pose.world_from_head.rotation * s.pose.rotation)),
                solution_pose: report.solution.as_ref().map(|s| s.pose),
                position,
                orientation,
                position_tracked: tracked,
                head_relative: head_pose.world_from_head.inverse().mul(&Isometry::new(orientation, position)),
            });
        }
        rows.push(FrameRow { sequence: frame.sequence, time_ns: frame.time_ns, head: Some(head_pose), blobs: blob_counts, controllers });
    }
    PassResult { rows, optical, seconds: started.elapsed().as_secs_f64() }
}

fn estimate_offsets(pass: &PassResult, samples: &[Vec<ControllerSample>; 2]) -> Option<i64> {
    let mut found = Vec::new();
    for hand in 0..2 {
        let gyro: Vec<GyroSample> = samples[hand].iter().map(|s| GyroSample { time_ns: s.time_ns, gyro: s.sample.gyro.as_dvec3() }).collect();
        let estimate = estimate_time_offset(&pass.optical[hand], &gyro, 150_000_000, 1_000_000, (100_000_000, 300_000_000), 0.05);
        match &estimate {
            Some(e) => {
                println!(
                    "Time offset {:5}: {:+.1} ms from {} pairs of optical orientations (misfit {:.2} deg there, {:.2} deg at 0)",
                    if hand == 0 { "left" } else { "right" },
                    e.offset_ns as f64 / 1e6,
                    e.pairs,
                    e.rms_at_best.to_degrees(),
                    e.rms_at_zero.to_degrees()
                );
                let curve: Vec<String> = e.curve.iter().filter(|(o, _)| o % 10_000_000 == 0).map(|(o, c)| format!("{:+}:{:.2}", o / 1_000_000, c.to_degrees())).collect();
                println!("    misfit (deg) by offset (ms): {}", curve.join(" "));
            }
            None => println!(
                "Time offset {:5}: too few optical orientation pairs ({} accepted poses)",
                if hand == 0 { "left" } else { "right" },
                pass.optical[hand].len()
            ),
        }
        if let Some(e) = estimate {
            found.push((e.offset_ns, e.pairs));
        }
    }
    let total: usize = found.iter().map(|f| f.1).sum();
    (total > 0).then(|| (found.iter().map(|(o, n)| *o as f64 * *n as f64).sum::<f64>() / total as f64).round() as i64)
}

fn print_pass(label: &str, pass: &PassResult, models: &[LedModel; 2]) {
    let with_head = pass.rows.iter().filter(|r| r.head.is_some()).count();
    println!("--- {label}: {} frame sets ({} with a head pose), {:.1} s ---", pass.rows.len(), with_head, pass.seconds);
    for (hand, model) in models.iter().enumerate() {
        let rows: Vec<&ControllerRow> = pass.rows.iter().filter_map(|r| r.controllers.get(hand)).collect();
        let n = rows.len().max(1) as f64;
        let solved = rows.iter().filter(|c| c.method.is_some()).count();
        let accepted = rows.iter().filter(|c| c.accepted).count();
        let searched = rows.iter().filter(|c| c.method == Some(SolveMethod::Searched)).count();
        let restarts = rows.iter().filter(|c| c.restarted).count();
        let mut states: BTreeMap<&str, usize> = BTreeMap::new();
        for c in &rows {
            *states.entry(c.state.name()).or_default() += 1;
        }
        let mut rms: Vec<f64> = rows.iter().filter(|c| c.accepted).map(|c| c.rms_px).collect();
        rms.sort_by(f64::total_cmp);
        let mut matches: Vec<usize> = rows.iter().filter(|c| c.accepted).map(|c| c.matches.len()).collect();
        matches.sort_unstable();
        let pct = |v: &[f64], p: f64| v.get(((v.len() as f64 - 1.0) * p).round() as usize).copied().unwrap_or(f64::NAN);
        let rejected = rows.iter().filter(|c| c.method.is_some() && !c.accepted).count();
        let mut unmatched: Vec<f64> = rows.iter().filter(|c| c.accepted).map(|c| c.unmatched as f64).collect();
        unmatched.sort_by(f64::total_cmp);
        let mut tilt: Vec<f64> = rows.iter().filter(|c| c.accepted).filter_map(|c| c.tilt_error.map(f64::to_degrees)).collect();
        tilt.sort_by(f64::total_cmp);
        println!(
            "{:5}: pose solved in {:.1} % of frame sets ({solved}; {searched} by search, {restarts} filter (re)starts), accepted {:.1} %, rejected by the filter {rejected}; LEDs matched median {} (min {}, max {}); reprojection error median {:.2} px, 90 % {:.2} px",
            hand_name(model.hand),
            100.0 * solved as f64 / n,
            100.0 * accepted as f64 / n,
            matches.get(matches.len() / 2).copied().unwrap_or(0),
            matches.first().copied().unwrap_or(0),
            matches.last().copied().unwrap_or(0),
            pct(&rms, 0.5),
            pct(&rms, 0.9)
        );
        println!(
            "       LEDs expected to be seen but not matched: median {}, 90 % {}; tilt of the accepted poses against the motion sensor's: median {:.1} deg, 90 % {:.1} deg",
            pct(&unmatched, 0.5),
            pct(&unmatched, 0.9),
            pct(&tilt, 0.5),
            pct(&tilt, 0.9)
        );
        println!(
            "       states: {}",
            states.iter().map(|(k, v)| format!("{k} {:.1} %", 100.0 * *v as f64 / n)).collect::<Vec<_>>().join(", ")
        );
    }
}

fn hand_name(hand: Hand) -> &'static str {
    match hand {
        Hand::Left => "Left",
        Hand::Right => "Right",
    }
}

/// Trajectory checks: where the controllers are relative to the head, how
/// fast they move, jumps between frames, and the two controllers' order.
fn print_plausibility(pass: &PassResult, models: &[LedModel; 2]) {
    for (hand, model) in models.iter().enumerate() {
        let tracked: Vec<(i64, &ControllerRow)> = pass
            .rows
            .iter()
            .filter_map(|r| r.controllers.get(hand).map(|c| (r.time_ns, c)))
            .filter(|(_, c)| c.position_tracked)
            .collect();
        if tracked.is_empty() {
            println!("{:5}: never tracked", hand_name(model.hand));
            continue;
        }
        let rel: Vec<DVec3> = tracked.iter().map(|(_, c)| c.head_relative.translation).collect();
        let range = |f: fn(&DVec3) -> f64| {
            let mut v: Vec<f64> = rel.iter().map(f).collect();
            v.sort_by(f64::total_cmp);
            (v[v.len() / 20], v[v.len() / 2], v[v.len() * 19 / 20])
        };
        let (x, y, z) = (range(|p| p.x), range(|p| p.y), range(|p| p.z));
        let mut speeds = Vec::new();
        let mut jumps = 0;
        for w in tracked.windows(2) {
            let dt = (w[1].0 - w[0].0) as f64 * 1e-9;
            if dt <= 0.0 || dt > 0.05 {
                continue;
            }
            let d = (w[1].1.position - w[0].1.position).length();
            speeds.push(d / dt);
            if d > 0.05 {
                jumps += 1;
            }
        }
        speeds.sort_by(f64::total_cmp);
        let p = |q: f64| speeds.get(((speeds.len() as f64 - 1.0) * q) as usize).copied().unwrap_or(f64::NAN);
        println!(
            "{:5}: tracked in {} frame sets; relative to the head (5 %, median, 95 %): x {:+.2} {:+.2} {:+.2} m, y {:+.2} {:+.2} {:+.2} m, z {:+.2} {:+.2} {:+.2} m; speed median {:.2} m/s, 95 % {:.2} m/s; jumps over 5 cm between frame sets: {jumps}",
            hand_name(model.hand),
            tracked.len(),
            x.0,
            x.1,
            x.2,
            y.0,
            y.1,
            y.2,
            z.0,
            z.1,
            z.2,
            p(0.5),
            p(0.95)
        );
    }
    let both: Vec<f64> = pass
        .rows
        .iter()
        .filter(|r| r.controllers.len() == 2 && r.controllers.iter().all(|c| c.position_tracked))
        .map(|r| r.controllers[1].head_relative.translation.x - r.controllers[0].head_relative.translation.x)
        .collect();
    if !both.is_empty() {
        println!(
            "Both tracked:     {} frame sets; right controller to the right of the left one (head x) in {:.1} % of them",
            both.len(),
            100.0 * both.iter().filter(|d| **d > 0.0).count() as f64 / both.len() as f64
        );
    }
}

fn write_csv(path: &Path, pass: &PassResult, models: &[LedModel; 2]) -> HmdResult<()> {
    let mut out = std::io::BufWriter::new(fs::File::create(path)?);
    let mut header = String::from("sequence,time_s,head_known,blobs_cam0,blobs_cam1");
    for model in models {
        let h = hand_name(model.hand).to_lowercase();
        for f in [
            "state", "method", "leds", "rms_px", "unmatched_facing", "accepted", "restarted", "nis", "tracked", "px", "py", "pz", "qw", "qx",
            "qy", "qz", "head_x", "head_y", "head_z",
        ] {
            header.push_str(&format!(",{h}_{f}"));
        }
    }
    writeln!(out, "{header}")?;
    let t0 = pass.rows.first().map_or(0, |r| r.time_ns);
    for row in &pass.rows {
        let mut line = format!(
            "{},{:.4},{},{},{}",
            row.sequence,
            (row.time_ns - t0) as f64 * 1e-9,
            row.head.map_or("", |h| if h.position_known { "1" } else { "0" }),
            row.blobs.first().copied().unwrap_or(0),
            row.blobs.get(1).copied().unwrap_or(0)
        );
        for hand in 0..2 {
            match row.controllers.get(hand) {
                Some(c) => {
                    let q = c.orientation;
                    let rel = c.head_relative.translation;
                    line.push_str(&format!(
                        ",{},{},{},{:.3},{},{},{},{},{},{:.4},{:.4},{:.4},{:.5},{:.5},{:.5},{:.5},{:.4},{:.4},{:.4}",
                        c.state.name(),
                        match c.method {
                            Some(SolveMethod::Tracked) => "tracked",
                            Some(SolveMethod::Searched) => "searched",
                            None => "",
                        },
                        c.matches.len(),
                        c.rms_px,
                        c.unmatched,
                        u8::from(c.accepted),
                        u8::from(c.restarted),
                        c.nis.map_or(String::new(), |n| format!("{n:.2}")),
                        u8::from(c.position_tracked),
                        c.position.x,
                        c.position.y,
                        c.position.z,
                        q.w,
                        q.x,
                        q.y,
                        q.z,
                        rel.x,
                        rel.y,
                        rel.z
                    ));
                }
                None => line.push_str(&",".repeat(19)),
            }
        }
        writeln!(out, "{line}")?;
    }
    Ok(())
}

/// Frame sequences to draw: the ones asked for, else evenly spaced ones
/// among the frame sets with blobs.
fn choose_debug_frames(pass: &PassResult, options: &CtrlTrackOptions) -> Vec<u64> {
    if !options.debug_seqs.is_empty() {
        return options.debug_seqs.clone();
    }
    let k = options.debug_images;
    let candidates: Vec<u64> = pass.rows.iter().filter(|r| r.head.is_some()).map(|r| r.sequence).collect();
    if k == 0 || candidates.is_empty() {
        return Vec::new();
    }
    (0..k).map(|i| candidates[(i * candidates.len()) / k + candidates.len() / (2 * k)]).collect()
}

#[allow(clippy::too_many_arguments)]
fn write_debug_images(
    options: &CtrlTrackOptions,
    rig: &CameraRig,
    models: &[LedModel; 2],
    frames: &[FrameBlobsRecord],
    pass: &PassResult,
    wanted: &[u64],
    kind: CameraFrameKind,
    out_dir: &Path,
) -> HmdResult<usize> {
    let mut replay = Replay::open(&options.dir, ReplayPace::AsFastAsPossible, crate::profile::for_recordings()?.as_ref())?;
    let rows: BTreeMap<u64, &FrameRow> = pass.rows.iter().map(|r| (r.sequence, r)).collect();
    let blobs: BTreeMap<u64, &FrameBlobsRecord> = frames.iter().map(|f| (f.sequence, f)).collect();
    let last = wanted.iter().copied().max().unwrap_or(0);
    let mut written = 0;
    loop {
        let event = match replay.poll(Duration::from_secs(1))? {
            Poll::Event(e) => e,
            Poll::Idle => continue,
            Poll::End => break,
        };
        let SensorEvent::Frames(set) = event else { continue };
        if set.sequence > last {
            break;
        }
        if set.kind() != Some(kind) || !wanted.contains(&set.sequence) {
            continue;
        }
        let (Some(row), Some(record)) = (rows.get(&set.sequence), blobs.get(&set.sequence)) else { continue };
        let width: usize = set.frames.iter().map(|f| f.width as usize).sum();
        let height = set.frames.iter().map(|f| f.height as usize).max().unwrap_or(0);
        let mut canvas = Canvas::new(width, height);
        let mut x0 = 0usize;
        let mut origins = vec![0usize; rig.cameras.len()];
        for frame in &set.frames {
            for (y, line) in frame.rows().enumerate() {
                for (x, &p) in line.iter().enumerate() {
                    canvas.set(x0 + x, y, [p, p, p]);
                }
            }
            if let Some(position) = rig.position_of(frame.camera) {
                origins[position] = x0;
            }
            x0 += frame.width as usize;
        }
        draw_overlay(&mut canvas, rig, models, record, row, &origins);
        let path = out_dir.join(format!("frame-{:06}.png", set.sequence));
        fs::write(&path, png::encode_rgb(canvas.width as u32, canvas.height as u32, canvas.rows()))?;
        written += 1;
    }
    Ok(written)
}

const LEFT_COLOUR: [u8; 3] = [40, 220, 255];
const RIGHT_COLOUR: [u8; 3] = [255, 60, 220];
const BLOB_COLOUR: [u8; 3] = [255, 220, 0];

fn draw_overlay(canvas: &mut Canvas, rig: &CameraRig, models: &[LedModel; 2], record: &FrameBlobsRecord, row: &FrameRow, origins: &[usize]) {
    // All blobs: small yellow circles.
    for (c, blobs) in record.blobs.iter().enumerate() {
        for b in blobs {
            canvas.circle(b.centre.x + origins[c] as f64, b.centre.y, 5.0, BLOB_COLOUR);
        }
    }
    for (hand, model) in models.iter().enumerate() {
        let Some(c) = row.controllers.get(hand) else { continue };
        let colour = if hand == 0 { LEFT_COLOUR } else { RIGHT_COLOUR };
        // The solved pose: the reprojected model (LEDs facing a camera) and the axes.
        if let Some(pose) = c.solution_pose {
            for (ci, camera) in rig.cameras.iter().enumerate() {
                let camera_from_head = camera.head_from_camera.inverse();
                let viewpoint = pose.inverse().transform_point(camera.head_from_camera.translation);
                let ox = origins[ci] as f64;
                for led in 0..model.leds.len() {
                    let p = camera_from_head.transform_point(pose.transform_point(model.leds[led].position));
                    let Some(px) = camera.project(p).filter(|px| camera.in_image(*px, 0.0)) else { continue };
                    if model.facing(led, viewpoint) >= 0.1 {
                        canvas.cross(px.x + ox, px.y, 3.0, colour);
                    } else {
                        canvas.set_f(px.x + ox, px.y, [colour[0] / 2, colour[1] / 2, colour[2] / 2]);
                    }
                }
                // Only what falls inside this camera's image (the images sit
                // side by side on the canvas).
                let origin = camera.project(camera_from_head.transform_point(pose.translation)).filter(|px| camera.in_image(*px, 0.0));
                for (axis, axis_colour) in [(DVec3::X, [255, 40, 40]), (DVec3::Y, [40, 255, 40]), (DVec3::Z, [60, 100, 255])] {
                    let end = camera
                        .project(camera_from_head.transform_point(pose.transform_point(axis * 0.05)))
                        .filter(|px| camera.in_image(*px, 0.0));
                    if let (Some(a), Some(b)) = (origin, end) {
                        canvas.line(a.x + ox, a.y, b.x + ox, b.y, axis_colour);
                    }
                }
            }
            // Matched blobs: a circle in the hand's colour and the LED number.
            for m in &c.matches {
                let b = record.blobs[m.camera][m.blob].centre;
                let x = b.x + origins[m.camera] as f64;
                canvas.circle(x, b.y, 7.0, colour);
                canvas.text(x as i64 + 8, b.y as i64 - 5, &m.led.to_string(), colour, 1);
            }
        }
    }
    let state = |hand: usize| {
        row.controllers.get(hand).map_or("NO HEAD POSE".to_string(), |c| {
            format!(
                "{} {} {} LEDS {}",
                if hand == 0 { "L" } else { "R" },
                c.state.name().to_uppercase(),
                match c.method {
                    Some(SolveMethod::Tracked) => "TRACKED",
                    Some(SolveMethod::Searched) => "SEARCHED",
                    None => "NONE",
                },
                c.matches.len()
            ) + &if c.rms_px.is_finite() { format!(" RMS {:.1}", c.rms_px) } else { String::new() }
        })
    };
    canvas.text(4, 4, &format!("SEQ {}", row.sequence), [255, 255, 255], 2);
    canvas.text(4, 18, &state(0), LEFT_COLOUR, 2);
    canvas.text(4, 32, &state(1), RIGHT_COLOUR, 2);
}

/// An RGB image to draw on.
struct Canvas {
    width: usize,
    height: usize,
    data: Vec<u8>,
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        Self { width, height, data: vec![0; width * height * 3] }
    }

    fn rows(&self) -> impl Iterator<Item = &[u8]> {
        self.data.chunks(self.width * 3)
    }

    fn set(&mut self, x: usize, y: usize, colour: [u8; 3]) {
        if x < self.width && y < self.height {
            let i = (y * self.width + x) * 3;
            self.data[i..i + 3].copy_from_slice(&colour);
        }
    }

    fn set_f(&mut self, x: f64, y: f64, colour: [u8; 3]) {
        if x >= 0.0 && y >= 0.0 {
            self.set(x.round() as usize, y.round() as usize, colour);
        }
    }

    fn line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, colour: [u8; 3]) {
        let steps = ((x1 - x0).abs().max((y1 - y0).abs()).ceil() as usize).clamp(1, 4000);
        for i in 0..=steps {
            let f = i as f64 / steps as f64;
            self.set_f(x0 + (x1 - x0) * f, y0 + (y1 - y0) * f, colour);
        }
    }

    fn circle(&mut self, x: f64, y: f64, r: f64, colour: [u8; 3]) {
        let steps = (r * 8.0).ceil() as usize;
        for i in 0..steps {
            let a = i as f64 * std::f64::consts::TAU / steps as f64;
            self.set_f(x + r * a.cos(), y + r * a.sin(), colour);
        }
    }

    fn cross(&mut self, x: f64, y: f64, r: f64, colour: [u8; 3]) {
        self.line(x - r, y, x + r, y, colour);
        self.line(x, y - r, x, y + r, colour);
    }

    /// Draws text in a 3 x 5 pixel font (upper case, digits, a few signs),
    /// each pixel `scale` x `scale`, on a black outline.
    fn text(&mut self, x: i64, y: i64, text: &str, colour: [u8; 3], scale: i64) {
        for pass in 0..2 {
            let mut cx = x;
            for ch in text.chars() {
                let glyph = glyph(ch);
                for (row, bits) in glyph.iter().enumerate() {
                    for col in 0..3 {
                        if bits & (4 >> col) == 0 {
                            continue;
                        }
                        for dy in 0..scale {
                            for dx in 0..scale {
                                let px = cx + col * scale + dx;
                                let py = y + row as i64 * scale + dy;
                                if pass == 0 {
                                    for (ox, oy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                                        if px + ox >= 0 && py + oy >= 0 {
                                            self.set((px + ox) as usize, (py + oy) as usize, [0, 0, 0]);
                                        }
                                    }
                                } else if px >= 0 && py >= 0 {
                                    self.set(px as usize, py as usize, colour);
                                }
                            }
                        }
                    }
                }
                cx += 4 * scale;
            }
        }
    }
}

/// A 3 x 5 glyph: five rows, the top three bits of each (left to right).
fn glyph(c: char) -> [u8; 5] {
    match c.to_ascii_uppercase() {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 3, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 2, 2, 2],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        'A' => [2, 5, 7, 5, 5],
        'B' => [6, 5, 6, 5, 6],
        'C' => [3, 4, 4, 4, 3],
        'D' => [6, 5, 5, 5, 6],
        'E' => [7, 4, 6, 4, 7],
        'F' => [7, 4, 6, 4, 4],
        'G' => [3, 4, 5, 5, 3],
        'H' => [5, 5, 7, 5, 5],
        'I' => [7, 2, 2, 2, 7],
        'J' => [1, 1, 1, 5, 2],
        'K' => [5, 5, 6, 5, 5],
        'L' => [4, 4, 4, 4, 7],
        'M' => [5, 7, 7, 5, 5],
        'N' => [6, 5, 5, 5, 5],
        'O' => [2, 5, 5, 5, 2],
        'P' => [6, 5, 6, 4, 4],
        'Q' => [2, 5, 5, 6, 3],
        'R' => [6, 5, 6, 5, 5],
        'S' => [3, 4, 2, 1, 6],
        'T' => [7, 2, 2, 2, 2],
        'U' => [5, 5, 5, 5, 7],
        'V' => [5, 5, 5, 5, 2],
        'W' => [5, 5, 7, 7, 5],
        'X' => [5, 5, 2, 5, 5],
        'Y' => [5, 5, 2, 2, 2],
        'Z' => [7, 1, 2, 4, 7],
        '.' => [0, 0, 0, 0, 2],
        ':' => [0, 2, 0, 2, 0],
        '-' => [0, 0, 7, 0, 0],
        '+' => [0, 2, 7, 2, 0],
        '/' => [1, 1, 2, 4, 4],
        _ => [0, 0, 0, 0, 0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed() {
        let o = CtrlTrackOptions::parse(&["captures/x", "--controllers", "c.txt", "--left", "l.json", "--right", "r.json"]).unwrap();
        assert_eq!(o.frames, FrameChoice::Room);
        assert_eq!(o.debug_images, 24);
        let o = CtrlTrackOptions::parse(&[
            "d", "--controllers", "c", "--left", "l", "--right", "r", "--frames", "controller", "--debug-seq", "5,9", "--time-offset", "-12.5",
        ])
        .unwrap();
        assert_eq!(o.debug_seqs, vec![5, 9]);
        assert_eq!(o.time_offset_ms, Some(-12.5));
        assert!(CtrlTrackOptions::parse(&["d", "--left", "l", "--right", "r"]).is_err());
        assert!(CtrlTrackOptions::parse(&["d", "--controllers", "c", "--left", "l", "--right", "r", "--frames", "x"]).is_err());
        assert!(CtrlTrackOptions::parse(&[]).is_err());
    }
}
