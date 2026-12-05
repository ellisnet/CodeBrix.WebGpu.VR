//! The `vio` subcommand: runs the visual-inertial tracker over a recording
//! as fast as possible and reports how it did: state timeline, tracking
//! and update statistics, processing time, drift under a stated truth
//! model, agreement with the gyroscope-only orientation filter; writes the
//! trajectory as CSV, a top and side view as PNG, and tracked points drawn
//! onto a few frames. Only room frames are used (controller frames are
//! skipped). The tracker is `codebrix_hmd_vio`; the evaluation helpers are
//! `codebrix_hmd_vio::eval`. Unlike `track`, this runs no render loop and no fusion.
//!
//! It needs no device; it is the bench for the head tracker itself, over recordings made
//! with `record` (or by the applications). `--truth` states what really happened during
//! the recording, so that drift can be measured without an outside reference: `still`
//! (the headset did not move: every metre of travel is drift), `rotation` (turned in
//! place: the position should stay within a few centimetres, the turning centre not being
//! the head frame's origin), `loop` (walked back to the starting point: the start-to-end
//! error as a share of the path), `slide:METRES` (moved along a straight line of known
//! length: the scale error). The printed truth line says what the ideal value is. The
//! orientation is also compared with the gyroscope-only filter's, which drifts slowly in
//! heading but not in tilt: a disagreement in tilt points at the tracker. `--no-stereo`,
//! `--no-landmarks`, `--no-fej` and `--simulate-exposure` switch parts of the tracker off
//! or degrade the images, to see what each part contributes on the same data.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::{DQuat, DVec3};
use codebrix_hmd_core::{CameraFrameKind, HmdError, HmdResult, OrientationFilter};
use codebrix_hmd_record::{FrameSet, Poll, Replay, ReplayPace, SensorEvent, SensorSource};
use codebrix_hmd_vio::eval::{
    Canvas, TrajectoryPoint, TruthModel, orientation_agreement, plot_trajectory, score, status_timeline,
};
use codebrix_hmd_vio::linalg::chi_square_quantile;
use codebrix_hmd_vio::{FrameReport, TrackingStatus, Vio, VioConfig, VioOutput};

use crate::png;

/// Options of the `vio` subcommand.
#[derive(Debug, Clone, PartialEq)]
pub struct VioOptions {
    dir: PathBuf,
    plot: Option<PathBuf>,
    csv: Option<PathBuf>,
    truth: TruthModel,
    debug_frames: usize,
    time_offset_ms: f64,
    stereo: bool,
    landmarks: bool,
    fej: bool,
    seconds: Option<f64>,
    frames_csv: Option<PathBuf>,
    simulate_exposure: Option<f64>,
}

impl VioOptions {
    /// Parses `DIR [--plot FILE.png] [--csv FILE] [--frames-csv FILE]
    /// [--truth MODEL] [--debug-frames K] [--time-offset MS] [--seconds S]
    /// [--no-stereo] [--no-landmarks] [--no-fej] [--simulate-exposure F]`.
    pub fn parse(args: &[&str]) -> Result<Self, String> {
        let mut dir = None;
        let mut o = VioOptions {
            dir: PathBuf::new(),
            plot: None,
            csv: None,
            truth: TruthModel::None,
            debug_frames: 0,
            time_offset_ms: 0.0,
            stereo: true,
            landmarks: true,
            fej: true,
            seconds: None,
            frames_csv: None,
            simulate_exposure: None,
        };
        let mut rest = args.iter();
        while let Some(&arg) = rest.next() {
            let mut value = |name: &str| rest.next().copied().ok_or_else(|| format!("{name} needs a value"));
            match arg {
                "--plot" => o.plot = Some(PathBuf::from(value(arg)?)),
                "--csv" => o.csv = Some(PathBuf::from(value(arg)?)),
                "--frames-csv" => o.frames_csv = Some(PathBuf::from(value(arg)?)),
                "--simulate-exposure" => {
                    let v = value(arg)?;
                    let f: f64 = v.parse().map_err(|_| format!("bad value for --simulate-exposure: {v}"))?;
                    if !(0.1..=1.0).contains(&f) {
                        return Err("--simulate-exposure must be between 0.1 and 1".into());
                    }
                    o.simulate_exposure = Some(f);
                }
                "--truth" => o.truth = TruthModel::parse(value(arg)?)?,
                "--debug-frames" => {
                    let v = value(arg)?;
                    o.debug_frames = v.parse().map_err(|_| format!("bad value for --debug-frames: {v}"))?;
                }
                "--time-offset" => {
                    let v = value(arg)?;
                    o.time_offset_ms = v.parse().map_err(|_| format!("bad value for --time-offset: {v}"))?;
                    if !(-50.0..=50.0).contains(&o.time_offset_ms) {
                        return Err("--time-offset must be between -50 and 50 ms".into());
                    }
                }
                "--seconds" => {
                    let v = value(arg)?;
                    let s: f64 = v.parse().map_err(|_| format!("bad value for --seconds: {v}"))?;
                    if s.is_nan() || s <= 0.0 {
                        return Err("--seconds must be positive".into());
                    }
                    o.seconds = Some(s);
                }
                "--no-stereo" => o.stereo = false,
                "--no-landmarks" => o.landmarks = false,
                "--no-fej" => o.fej = false,
                flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
                path if dir.is_none() => dir = Some(PathBuf::from(path)),
                extra => return Err(format!("unexpected argument {extra}")),
            }
        }
        o.dir = dir.ok_or("give a recording directory")?;
        Ok(o)
    }
}

/// What the cameras reported about one frame set (by its sensor time).
#[derive(Debug, Clone, Copy)]
struct FrameInfo {
    exposure_us: f32,
    gain: u32,
    brightness: f64,
}

/// Everything gathered while running.
struct Run {
    points: Vec<TrajectoryPoint>,
    outputs: Vec<VioOutput>,
    /// The tracker's orientation and the fast path's (a gyroscope-only
    /// filter that takes the tracker's bias over, as the live pipeline's
    /// does), every tenth sample.
    fast_pairs: Vec<(DQuat, DQuat)>,
    /// Per motion sample: the calibrated gyroscope reading (head frame),
    /// the gyroscope-only filter's orientation and its gyroscope bias.
    samples: Vec<(DVec3, Option<DQuat>, DVec3)>,
    frame_info: BTreeMap<u64, FrameInfo>,
    reports: Vec<FrameReport>,
    pairs: Vec<(DQuat, DQuat)>,
    /// Time spent inside the tracker (motion samples and frames).
    imu_seconds: f64,
    wall_seconds: f64,
    duration: f64,
    frame_sets: usize,
    debug_written: Vec<PathBuf>,
    final_time_offset_sigma: Option<f64>,
}

/// Runs the subcommand.
pub fn run(options: &VioOptions) -> HmdResult<()> {
    let mut replay = Replay::open(&options.dir, ReplayPace::AsFastAsPossible, crate::profile::for_recordings()?.as_ref())?;
    crate::profile::announce_recording(replay.recording());
    let calibration = replay.calibration().clone();
    let mut config = VioConfig {
        initial_time_offset: options.time_offset_ms * 1e-3,
        first_estimates: options.fej,
        ..VioConfig::default()
    }
    .for_headset(replay.profile(), &calibration)?;
    config.frontend.stereo = options.stereo;
    if !options.landmarks {
        config.max_landmarks = 0;
    }
    let mut vio = Vio::new(&calibration, config)?;
    println!(
        "Tracking {} ({} frames per second{}) as fast as possible...",
        options.dir.display(),
        replay.info().frame_rate,
        if replay.info().controller_frames { ", controller frames skipped" } else { "" }
    );
    let run = track(&mut replay, &mut vio, options)?;
    print_summary(&run, options);
    if let Some(path) = &options.csv {
        write_csv(path, &run)?;
        println!("Trajectory CSV:   {}", path.display());
    }
    if let Some(path) = &options.frames_csv {
        let camera = &vio.rig().cameras[0];
        let [w, h] = camera.image_size();
        let ppr = camera.pixels_per_radian(codebrix_hmd_core::glam::DVec2::new(f64::from(w) / 2.0, f64::from(h) / 2.0)).unwrap_or(f64::NAN);
        write_frames_csv(path, &run, ppr)?;
        println!("Frames CSV:       {}", path.display());
    }
    if let Some(path) = &options.plot {
        let (canvas, grid) = plot_trajectory(&run.points, 600);
        fs::write(path, png::encode_rgb(canvas.width as u32, canvas.height as u32, canvas.rows()))?;
        println!(
            "Plot:             {} (left: from above, x right, forward (-z) up; right: from the side, forward right, up up; grid {} m; green start, red end; blue tracking, orange degraded)",
            path.display(),
            grid
        );
    }
    for path in &run.debug_written {
        println!("Debug frame:      {}", path.display());
    }
    Ok(())
}

fn track(replay: &mut Replay, vio: &mut Vio, options: &VioOptions) -> HmdResult<Run> {
    let started = Instant::now();
    let mut gyro_filter = OrientationFilter::default();
    let mut fast_filter = OrientationFilter::default();
    let mut noise_state = 0x2545_f491_4f6c_dd1du64;
    let mut handover = codebrix_hmd_tracking::BiasHandover::default();
    let mut run = Run {
        points: Vec::new(),
        outputs: Vec::new(),
        fast_pairs: Vec::new(),
        samples: Vec::new(),
        frame_info: BTreeMap::new(),
        reports: Vec::new(),
        pairs: Vec::new(),
        imu_seconds: 0.0,
        wall_seconds: 0.0,
        duration: 0.0,
        frame_sets: 0,
        debug_written: Vec::new(),
        final_time_offset_sigma: None,
    };
    let mut first_ns: Option<u64> = None;
    let mut sample_index = 0u64;
    // Frames kept for drawing, by sensor time.
    let mut held: BTreeMap<u64, FrameSet> = BTreeMap::new();
    let debug_dir = options.dir.join("vio-debug");
    let mut next_debug = 1.0;
    loop {
        let event = match replay.poll(Duration::from_millis(100))? {
            Poll::Event(e) => e,
            Poll::Idle => continue,
            Poll::End => break,
        };
        match &event {
            SensorEvent::Imu(packet) => {
                for s in &packet.samples {
                    let first = *first_ns.get_or_insert(s.sample.timestamp_ns);
                    let t = (s.sample.timestamp_ns.saturating_sub(first)) as f64 * 1e-9;
                    if options.seconds.is_some_and(|limit| t > limit) {
                        continue;
                    }
                    gyro_filter.update(&s.sample);
                    fast_filter.update(&s.sample);
                    let clock = Instant::now();
                    let out = vio.add_imu(&s.sample);
                    run.imu_seconds += clock.elapsed().as_secs_f64();
                    if let Some(bias) = handover.offer(&out) {
                        fast_filter.set_gyro_bias(bias);
                    }
                    run.duration = t;
                    run.points.push(TrajectoryPoint {
                        t,
                        status: out.status,
                        position: out.position,
                        orientation: out.orientation,
                    });
                    run.outputs.push(out);
                    run.samples.push((
                        s.sample.gyro.as_dvec3(),
                        gyro_filter.is_initialized().then(|| gyro_filter.orientation().as_dquat()),
                        gyro_filter.gyro_bias().as_dvec3(),
                    ));
                    sample_index += 1;
                    if sample_index.is_multiple_of(10)
                        && let Some(q) = out.orientation
                        && gyro_filter.is_initialized()
                    {
                        run.pairs.push((q, gyro_filter.orientation().as_dquat()));
                        run.fast_pairs.push((q, fast_filter.orientation().as_dquat()));
                    }
                }
            }
            SensorEvent::Frames(set) if set.kind() == Some(CameraFrameKind::RoomTracking) => {
                run.frame_sets += 1;
                if options.frames_csv.is_some()
                    && let (Some(t), Some(f)) = (set.sensor_time_ns(), set.frames.first())
                {
                    let n = set.frames.len().max(1) as f64;
                    run.frame_info.insert(
                        t,
                        FrameInfo {
                            exposure_us: f.exposure_us,
                            gain: f.gain,
                            brightness: set.frames.iter().map(|f| f.statistics(8).mean()).sum::<f64>() / n,
                        },
                    );
                }
                if run.debug_written.len() < 2 * options.debug_frames
                    && let (Some(t), Some(first)) = (set.sensor_time_ns(), first_ns)
                {
                    let seconds = t.saturating_sub(first) as f64 * 1e-9;
                    if seconds >= next_debug {
                        held.insert(t, set.clone());
                        next_debug = seconds + 2.5;
                    }
                }
                let darkened = options.simulate_exposure.map(|f| shorter_exposure(set, f, &mut noise_state));
                let clock = Instant::now();
                vio.add_frames(darkened.as_ref().unwrap_or(set));
                run.imu_seconds += clock.elapsed().as_secs_f64();
            }
            _ => {}
        }
        let reports = vio.take_reports();
        if let Some(last) = reports.last()
            && let Some(set) = held.remove(&last.time_ns)
        {
            run.debug_written.extend(draw_debug(vio, &set, &debug_dir)?);
        }
        held.retain(|t, _| reports.last().is_none_or(|r| *t > r.time_ns));
        run.reports.extend(reports);
    }
    run.wall_seconds = started.elapsed().as_secs_f64();
    run.final_time_offset_sigma = vio.filter().map(|f| f.cov[(codebrix_hmd_vio::filter::TD, codebrix_hmd_vio::filter::TD)].sqrt());
    Ok(run)
}

/// Read noise (variance, grey levels squared) and shot noise (variance per
/// grey level of signal) of the head-tracking cameras at gain 255, fitted
/// to the per-image noise the front end measured on one development recording of the
/// Samsung HMD Odyssey worn in a room (automatic exposure, at its maximum of about 9000 us and gain 255 by the
/// end) against the images' brightness (noise^2 = 3.4 + 0.49 brightness).
/// MEASURED once, on one headset and room; a rough model.
const READ_NOISE_VARIANCE: f64 = 3.4;
/// See [`READ_NOISE_VARIANCE`].
const SHOT_NOISE_PER_LEVEL: f64 = 0.49;

/// The frame set as a `factor` times shorter exposure at the same gain
/// would have taken it: each pixel scaled by `factor`, plus the noise the
/// sensor would have added beyond the scaled-down noise already in it
/// (read noise unchanged, shot noise following the smaller signal). Motion
/// blur is not taken out: this shows only what the darker, noisier images
/// cost the tracking.
fn shorter_exposure(set: &FrameSet, factor: f64, state: &mut u64) -> FrameSet {
    let Some((buffer, stride, _)) = set.combined() else { return set.clone() };
    let mut gaussian = || {
        let mut uniform = || {
            *state ^= *state << 13;
            *state ^= *state >> 7;
            *state ^= *state << 17;
            ((*state >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        };
        let (u1, u2) = (uniform(), uniform());
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    };
    let mut data = buffer.to_vec();
    for v in data[stride.min(buffer.len())..].iter_mut() {
        let signal = f64::from(*v);
        let extra = READ_NOISE_VARIANCE * (1.0 - factor * factor) + SHOT_NOISE_PER_LEVEL * signal * factor * (1.0 - factor);
        *v = (signal * factor + gaussian() * extra.max(0.0).sqrt()).round().clamp(0.0, 255.0) as u8;
    }
    let data: std::sync::Arc<[u8]> = data.into();
    let frames = set
        .frames
        .iter()
        .map(|f| {
            let mut g = codebrix_hmd_core::CameraFrame::new(data.clone(), f.buffer_offset(), f.stride(), f.width, f.height);
            g.camera = f.camera;
            g.kind = f.kind;
            g.sequence = f.sequence;
            g.host_arrival_ns = f.host_arrival_ns;
            g.host_exposure_midpoint_ns = f.host_exposure_midpoint_ns;
            g.sensor_exposure_midpoint_ns = f.sensor_exposure_midpoint_ns;
            g.exposure_us = f.exposure_us * factor as f32;
            g.gain = f.gain;
            g
        })
        .collect();
    FrameSet { sequence: set.sequence, host_delivered_ns: set.host_delivered_ns, frames }
}

/// Draws the tracked points onto the frames of a set: yellow new, green
/// tracked, cyan seen by both cameras, magenta landmarks.
fn draw_debug(vio: &Vio, set: &FrameSet, dir: &Path) -> HmdResult<Vec<PathBuf>> {
    fs::create_dir_all(dir)?;
    let points: Vec<_> = vio.frontend().points().copied().collect();
    let landmarks: Vec<u64> = vio.filter().map_or(Vec::new(), |f| f.landmarks.iter().map(|l| l.id).collect());
    let mut written = Vec::new();
    for frame in &set.frames {
        let Some(c) = vio.rig().camera_by_calibration_index(frame.camera) else { continue };
        let mut canvas = Canvas::from_grey(frame.width as usize, frame.height as usize, &frame.to_vec());
        for p in points.iter().filter(|p| p.camera == c) {
            let both = points.iter().filter(|q| q.id == p.id).count() > 1;
            let colour = if landmarks.contains(&p.id) {
                [255, 0, 255]
            } else if p.age == 0 {
                [255, 230, 0]
            } else if both {
                [0, 220, 255]
            } else {
                [0, 220, 0]
            };
            canvas.circle(p.pixel.x, p.pixel.y, 4.0, colour);
            canvas.dot(p.pixel.x, p.pixel.y, 0, colour);
        }
        let path = dir.join(format!("frame-{:06}-{}.png", set.sequence, vio.rig().cameras[c].location));
        fs::write(&path, png::encode_rgb(canvas.width as u32, canvas.height as u32, canvas.rows()))?;
        written.push(path);
    }
    Ok(written)
}

fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p).round() as usize]
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (s, n) = values.fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    if n == 0 { f64::NAN } else { s / n as f64 }
}

fn print_summary(run: &Run, options: &VioOptions) {
    let reports = &run.reports;
    let frames = reports.len().max(1) as f64;
    println!(
        "Recording:        {:.1} s, {} motion samples, {} room frame sets ({} processed)",
        run.duration,
        run.outputs.len(),
        run.frame_sets,
        reports.len()
    );
    // State timeline.
    let mut line = String::new();
    for span in status_timeline(&run.points) {
        let _ = write!(line, "{} {:.1}-{:.1} s; ", span.status.name(), span.start, span.end);
    }
    println!("States:           {}", line.trim_end_matches("; "));
    let mut totals: BTreeMap<TrackingStatus, usize> = BTreeMap::new();
    for p in &run.points {
        *totals.entry(p.status).or_default() += 1;
    }
    let shares: Vec<String> = totals
        .iter()
        .map(|(s, n)| format!("{} {:.1} %", s.name(), 100.0 * *n as f64 / run.points.len().max(1) as f64))
        .collect();
    println!(
        "                  {}; resets {}",
        shares.join(", "),
        run.outputs.last().map_or(0, |o| o.resets)
    );
    // Tracking.
    let cameras = reports.iter().map(|r| r.cameras.len()).max().unwrap_or(0);
    for c in 0..cameras {
        let get = |f: &dyn Fn(&codebrix_hmd_vio::CameraReport) -> f64| mean(reports.iter().filter_map(|r| r.cameras.get(c)).map(f));
        println!(
            "Camera {c}:         per frame: {:.1} tracked on, {:.1} new ({:.1} matched in the other camera); lost {:.1} tracking, {:.1} forward-backward, {:.1} geometry; median residual flow {:.2} px",
            get(&|r| r.tracked as f64),
            get(&|r| r.detected as f64),
            get(&|r| r.stereo_matched as f64),
            get(&|r| r.lost_tracking as f64),
            get(&|r| r.lost_backward as f64),
            get(&|r| r.lost_geometry as f64),
            percentile(&reports.iter().filter_map(|r| r.cameras.get(c).and_then(|x| x.residual_flow)).collect::<Vec<_>>(), 0.5),
        );
    }
    for c in 0..cameras {
        let mut sums = [0usize; 5];
        for r in reports.iter().filter_map(|r| r.cameras.get(c)) {
            for (s, v) in sums.iter_mut().zip(r.stereo_attempts) {
                *s += v;
            }
        }
        println!(
            "Camera {c} matching: {} searches in the other camera; failed: {} tracking, {} tracking back, {} epipolar test, {} behind a camera",
            sums[0], sums[1], sums[2], sums[3], sums[4]
        );
    }
    println!(
        "Points:           {:.1} per frame set in all cameras, {:.1} seen by both cameras",
        mean(reports.iter().map(|r| r.points as f64)),
        mean(reports.iter().map(|r| r.stereo_points as f64))
    );
    // Updates.
    let used: usize = reports.iter().map(|r| r.features_used).sum();
    let candidates: usize = reports.iter().map(|r| r.candidates).sum();
    let gated: usize = reports.iter().map(|r| r.rejected_gate).sum();
    let tri = reports.iter().fold([0usize; 3], |a, r| {
        [a[0] + r.triangulation_failures[0], a[1] + r.triangulation_failures[1], a[2] + r.triangulation_failures[2]]
    });
    println!(
        "Updates:          {:.1} features per frame used ({} of {} candidates; {} rejected by the chi-square gate; triangulation failed {} low parallax, {} bad depth, {} large residual); {:.1} landmark observations per frame, {:.1} landmarks on average; {} zero-velocity updates ({:.0} % of frames still)",
        used as f64 / frames,
        used,
        candidates,
        gated,
        tri[0],
        tri[1],
        tri[2],
        reports.iter().map(|r| r.landmark_observations).sum::<usize>() as f64 / frames,
        mean(reports.iter().map(|r| r.landmarks as f64)),
        reports.iter().filter(|r| r.zupt).count(),
        100.0 * reports.iter().filter(|r| r.still).count() as f64 / frames
    );
    let nis: Vec<(f64, usize)> = reports.iter().filter_map(|r| r.nis).collect();
    let above = nis.iter().filter(|(n, d)| *n > chi_square_quantile(*d, 0.95)).count();
    println!(
        "Innovation:       {} updates, mean NIS per degree of freedom {:.2} (1 if the noise model fits), {:.0} % above their 95 % chi-square bound (5 % if it fits); mean {:.0} rows",
        nis.len(),
        mean(nis.iter().map(|(n, d)| n / *d as f64)),
        100.0 * above as f64 / nis.len().max(1) as f64,
        mean(reports.iter().filter(|r| r.update_rows > 0).map(|r| r.update_rows as f64)),
    );
    let last = run.outputs.last();
    if let Some(o) = last {
        println!(
            "Estimates:        time offset {:+.2} ms (+- {:.2} ms; added to the recorded frame times); gyroscope bias ({:+.4}, {:+.4}, {:+.4}) rad/s; accelerometer bias ({:+.3}, {:+.3}, {:+.3}) m/s^2",
            o.time_offset * 1e3,
            run.final_time_offset_sigma.unwrap_or(f64::NAN) * 1e3,
            o.gyro_bias.x,
            o.gyro_bias.y,
            o.gyro_bias.z,
            o.accel_bias.x,
            o.accel_bias.y,
            o.accel_bias.z
        );
    }
    // Processing time.
    let total: Vec<f64> = reports.iter().map(|r| 1e3 * (r.frontend_seconds + r.filter_seconds)).collect();
    let fe: Vec<f64> = reports.iter().map(|r| 1e3 * r.frontend_seconds).collect();
    let fi: Vec<f64> = reports.iter().map(|r| 1e3 * r.filter_seconds).collect();
    let frame_time_total: f64 = total.iter().sum::<f64>() * 1e-3;
    let other = (run.imu_seconds - frame_time_total).max(0.0);
    println!(
        "Processing:       per frame set mean {:.2} ms, p99 {:.2} ms, max {:.2} ms (front end mean {:.2} / p99 {:.2} ms, filter mean {:.2} / p99 {:.2} ms); motion-sample handling {:.1} us per sample; whole tracker {:.1} % of one core at the recording's rate; replay with decoding {:.1} s for {:.1} s of data",
        mean(total.iter().copied()),
        percentile(&total, 0.99),
        percentile(&total, 1.0),
        mean(fe.iter().copied()),
        percentile(&fe, 0.99),
        mean(fi.iter().copied()),
        percentile(&fi, 0.99),
        1e6 * other / run.outputs.len().max(1) as f64,
        100.0 * run.imu_seconds / run.duration.max(1e-9),
        run.wall_seconds,
        run.duration
    );
    let part = |k: usize| 1e3 * mean(reports.iter().map(|r| r.cameras.iter().map(|c| c.seconds[k]).sum::<f64>()));
    println!(
        "Front end parts:  per frame set, all cameras: images {:.2} ms, tracking {:.2} ms, detection {:.2} ms, cross-camera search {:.2} ms",
        part(0),
        part(1),
        part(2),
        part(3)
    );
    // Truth model.
    match score(&run.points, options.truth) {
        None => println!("Position:         never given"),
        Some(s) => {
            println!(
                "Position:         given for {:.1} % of the time after the first; start ({:+.3}, {:+.3}, {:+.3}) m, end ({:+.3}, {:+.3}, {:+.3}) m; path length {:.3} m",
                100.0 * s.claimed_fraction,
                s.start.x,
                s.start.y,
                s.start.z,
                s.end.x,
                s.end.y,
                s.end.z,
                s.path_length
            );
            let d = s.end - s.start;
            let horizontal = DVec3::new(d.x, 0.0, d.z).length();
            match options.truth {
                TruthModel::None => println!(
                    "Truth:            none stated; end {:.3} m from start ({:.3} m horizontally), farthest {:.3} m",
                    s.end_distance, horizontal, s.max_distance
                ),
                TruthModel::Still => println!(
                    "Truth (still):    final drift {:.4} m, largest drift {:.4} m (both should be 0)",
                    s.end_distance, s.max_distance
                ),
                TruthModel::Rotation => println!(
                    "Truth (turning in place): end {:.4} m from start, farthest {:.4} m (should stay within a few cm: the turning centre is not the head frame's origin)",
                    s.end_distance, s.max_distance
                ),
                TruthModel::Loop => println!(
                    "Truth (loop):     start-to-end error {:.4} m ({:.4} m horizontally, {:+.4} m vertically); farthest point {:.3} m from start; error {:.2} % of the path length",
                    s.end_distance,
                    horizontal,
                    d.y,
                    s.max_distance,
                    100.0 * s.end_distance / s.path_length.max(1e-9)
                ),
                TruthModel::Slide(m) => println!(
                    "Truth (slide {m} m): measured travel {:.4} m, error {:+.4} m ({:+.1} %); largest distance from the straight line {:.4} m; vertical change {:+.4} m",
                    s.end_distance,
                    s.slide_error.unwrap_or(f64::NAN),
                    100.0 * s.slide_error.unwrap_or(f64::NAN) / m,
                    s.slide_off_line.unwrap_or(f64::NAN),
                    d.y
                ),
            }
        }
    }
    match orientation_agreement(&run.pairs) {
        Some(a) => println!(
            "Orientation:      versus the gyroscope-only filter (codebrix-hmd-core OrientationFilter), constant offset removed: RMS {:.2} deg, max {:.2} deg, at the end {:.2} deg; tilt only RMS {:.2} deg, max {:.2} deg",
            a.rms.to_degrees(),
            a.max.to_degrees(),
            a.last.to_degrees(),
            a.tilt_rms.to_degrees(),
            a.tilt_max.to_degrees()
        ),
        None => println!("Orientation:      no comparison (never initialised)"),
    }
    if let Some(a) = orientation_agreement(&run.fast_pairs) {
        println!(
            "                  versus the same filter taking the tracker's gyroscope bias over (as the live fast path does): RMS {:.2} deg, max {:.2} deg, at the end {:.2} deg; tilt only RMS {:.2} deg, max {:.2} deg",
            a.rms.to_degrees(),
            a.max.to_degrees(),
            a.last.to_degrees(),
            a.tilt_rms.to_degrees(),
            a.tilt_max.to_degrees()
        );
    }
}

fn write_csv(path: &Path, run: &Run) -> HmdResult<()> {
    let mut text = String::from(
        "time_s,status,px,py,pz,qw,qx,qy,qz,vx,vy,vz,sigma_px,sigma_py,sigma_pz,sigma_vx,sigma_vy,sigma_vz,gyro_bias_x,gyro_bias_y,gyro_bias_z,accel_bias_x,accel_bias_y,accel_bias_z,time_offset_ms,resets,gyro_x,gyro_y,gyro_z,gyro_only_qw,gyro_only_qx,gyro_only_qy,gyro_only_qz,gyro_only_bias_x,gyro_only_bias_y,gyro_only_bias_z\n",
    );
    for ((p, o), (gyro, gyro_only, gyro_only_bias)) in run.points.iter().zip(&run.outputs).zip(&run.samples) {
        let pos = o.position.map_or(",,".to_string(), |x| format!("{:.5},{:.5},{:.5}", x.x, x.y, x.z));
        let q = o.orientation.map_or(",,,".to_string(), |q| format!("{:.6},{:.6},{:.6},{:.6}", q.w, q.x, q.y, q.z));
        let _ = writeln!(
            text,
            "{:.4},{},{pos},{q},{:.4},{:.4},{:.4},{:.5},{:.5},{:.5},{:.4},{:.4},{:.4},{:.5},{:.5},{:.5},{:.4},{:.4},{:.4},{:.4},{}",
            p.t,
            o.status.name(),
            o.velocity.x,
            o.velocity.y,
            o.velocity.z,
            o.position_sigma.x,
            o.position_sigma.y,
            o.position_sigma.z,
            o.velocity_sigma.x,
            o.velocity_sigma.y,
            o.velocity_sigma.z,
            o.gyro_bias.x,
            o.gyro_bias.y,
            o.gyro_bias.z,
            o.accel_bias.x,
            o.accel_bias.y,
            o.accel_bias.z,
            o.time_offset * 1e3,
            o.resets
        );
        text.pop();
        let q = gyro_only.map_or(",,,".to_string(), |q| format!("{:.6},{:.6},{:.6},{:.6}", q.w, q.x, q.y, q.z));
        let b = gyro_only_bias;
        let _ = writeln!(text, ",{:.5},{:.5},{:.5},{q},{:.5},{:.5},{:.5}", gyro.x, gyro.y, gyro.z, b.x, b.y, b.z);
    }
    fs::write(path, text).map_err(|e| HmdError::InvalidState(format!("cannot write {}: {e}", path.display())))
}

/// Mean rotation rate (bias removed, rad/s) over `[t0, t1]` (sensor clock,
/// nanoseconds) from the tracker's outputs.
fn mean_rate(outputs: &[VioOutput], t0: u64, t1: u64) -> Option<f64> {
    let start = outputs.partition_point(|o| o.timestamp_ns < t0);
    let rates: Vec<f64> = outputs[start..].iter().take_while(|o| o.timestamp_ns <= t1).map(|o| o.angular_velocity.length()).collect();
    (!rates.is_empty()).then(|| rates.iter().sum::<f64>() / rates.len() as f64)
}

/// One row per processed frame set: what the cameras saw, what the front
/// end and the filter did with it, and how fast the head turned during
/// the exposure (and the blur that makes, in pixels at the image centre).
fn write_frames_csv(path: &Path, run: &Run, pixels_per_radian: f64) -> HmdResult<()> {
    let first = run.outputs.first().map_or(0, |o| o.timestamp_ns);
    let mut text = String::from(
        "time_s,status,exposure_us,gain,brightness,rate_exposure,rate_frame,blur_px,noise,points,stereo_points,tracked,lost_tracking,lost_backward,lost_geometry,detected,stereo_matched,residual_flow,candidates,features_used,rejected_gate,low_parallax,bad_depth,large_residual,landmark_obs,landmarks,still,zupt,nis,nis_dof,update_rows,position_sigma_mm,frontend_ms,filter_ms\n",
    );
    for r in &run.reports {
        let info = run.frame_info.get(&r.time_ns).copied();
        let td = (r.time_offset * 1e9) as i64;
        let mid = (r.time_ns as i64 + td).max(0) as u64;
        let half = info.map_or(0, |i| (f64::from(i.exposure_us) * 500.0) as u64);
        let rate_exposure = mean_rate(&run.outputs, mid.saturating_sub(half), mid + half);
        // Over one 30-per-second room frame period (33.3 ms) around the midpoint.
        let rate_frame = mean_rate(&run.outputs, mid.saturating_sub(16_667_000), mid + 16_667_000);
        // Motion blur: rotation during the exposure times the lens' pixels
        // per radian at the image centre.
        let blur = match (rate_exposure, info) {
            (Some(w), Some(i)) => w * f64::from(i.exposure_us) * 1e-6 * pixels_per_radian,
            _ => f64::NAN,
        };
        let sum = |f: fn(&codebrix_hmd_vio::CameraReport) -> usize| r.cameras.iter().map(f).sum::<usize>();
        let flow = r.cameras.iter().filter_map(|c| c.residual_flow).fold(f64::NAN, f64::max);
        let noise = r.cameras.iter().map(|c| f64::from(c.noise)).sum::<f64>() / r.cameras.len().max(1) as f64;
        let opt = |v: Option<f64>| v.map_or(String::new(), |v| format!("{v:.4}"));
        let _ = writeln!(
            text,
            "{:.4},{},{},{},{},{},{},{:.2},{:.2},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{:.2},{:.3},{:.3}",
            r.time_ns.saturating_sub(first) as f64 * 1e-9,
            r.status.map_or("-", |s| s.name()),
            info.map_or(String::new(), |i| format!("{:.0}", i.exposure_us)),
            info.map_or(String::new(), |i| i.gain.to_string()),
            info.map_or(String::new(), |i| format!("{:.1}", i.brightness)),
            opt(rate_exposure),
            opt(rate_frame),
            blur,
            noise,
            r.points,
            r.stereo_points,
            sum(|c| c.tracked),
            sum(|c| c.lost_tracking),
            sum(|c| c.lost_backward),
            sum(|c| c.lost_geometry),
            sum(|c| c.detected),
            sum(|c| c.stereo_matched),
            if flow.is_nan() { String::new() } else { format!("{flow:.3}") },
            r.candidates,
            r.features_used,
            r.rejected_gate,
            r.triangulation_failures[0],
            r.triangulation_failures[1],
            r.triangulation_failures[2],
            r.landmark_observations,
            r.landmarks,
            u8::from(r.still),
            u8::from(r.zupt),
            r.nis.map_or(String::new(), |(n, _)| format!("{n:.3}")),
            r.nis.map_or(String::new(), |(_, d)| d.to_string()),
            r.update_rows,
            r.position_sigma * 1e3,
            r.frontend_seconds * 1e3,
            r.filter_seconds * 1e3,
        );
    }
    fs::write(path, text).map_err(|e| HmdError::InvalidState(format!("cannot write {}: {e}", path.display())))
}
